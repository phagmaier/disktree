use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{
        Arc,
        mpsc::{Receiver, TryRecvError, channel},
    },
    thread,
};

use rustix::fs::{CWD, Mode, OFlags, openat, syncfs};

use crate::{
    cleanup::{Home, InTrash, Problem, Reviewed, Skipped, TRASH, Trashed},
    findings::Findings,
    format,
    nix::{
        Generation, Holdings, LINKS, Machine, Nix, Plan, Removal, STORE, package_name, packages_in,
        remove,
    },
    reclaim,
    scan::{Usage, current_usage},
    tree::{Move, Tree},
};

const LEAST_TOLD_GAIN: u64 = 1_000_000;

#[derive(Clone)]
pub struct Wanted {
    pub shown: String,
    pub steps_before: usize,
    pub is_reclaimable: bool,
}

pub struct Survey {
    pub items: HashMap<String, Result<Reviewed, Problem>>,
    pub trash: Result<Vec<InTrash>, String>,
    pub refused_trash: HashMap<PathBuf, Problem>,
}

#[derive(Default)]
pub struct TrashChanges {
    added: Vec<InTrash>,
    removed: HashSet<PathBuf>,
}

pub struct Chosen {
    pub shown: String,
    pub reviewed: Reviewed,
    pub bytes: u64,
}

pub enum Action {
    Trash(Vec<Chosen>),
    Undo,
    Empty {
        items: Vec<InTrash>,
        is_everything: bool,
    },
    Collect {
        machine: Arc<dyn Machine>,
        generations: Vec<Generation>,
        kept: usize,
    },
}

#[derive(Clone, Default)]
pub struct History {
    pub moves: Vec<Move>,
    restored: Vec<(String, String)>,
    pub undoable: Vec<Vec<Trashed>>,
    pub partly_removed: HashSet<PathBuf>,
    pub holdings: Option<Result<Arc<Holdings>, String>>,
}

impl History {
    pub fn new_scan(&mut self) {
        *self = Self {
            undoable: std::mem::take(&mut self.undoable),
            ..Self::default()
        };
    }

    fn applied_to(&self, scanned: &Arc<Findings>, home: &Home) -> Arc<Findings> {
        if self.moves.is_empty() && self.restored.is_empty() && self.holdings.is_none() {
            return scanned.clone();
        }
        Arc::new(scanned.after(
            &self.moves,
            &self.restored,
            &home.folder,
            self.holdings.as_ref(),
        ))
    }
}

#[derive(Default)]
pub struct Notice {
    pub text: String,
    pub left: Vec<(String, String)>,
}

pub struct Outcome {
    pub history: History,
    pub findings: Arc<Findings>,
    pub trashed: Vec<String>,
    pub refused: Vec<(String, Problem)>,
    pub refused_trash: Vec<Skipped>,
    pub notice: Notice,
    pub usage: Usage,
    pub trash: TrashChanges,
    pub collection: Option<Collection>,
}

pub enum Collection {
    Finished,
    Stopped(Result<Plan, String>),
}

pub struct Task<T>(Receiver<T>);

pub enum Answer<T> {
    Pending,
    Ready(T),
    Lost,
}

impl<T: Send + 'static> Task<T> {
    pub fn start(
        notify: impl FnOnce() + Send + 'static,
        work: impl FnOnce() -> T + Send + 'static,
    ) -> Self {
        let (sender, receiver) = channel();
        thread::spawn(move || {
            let notify = NotifyOnDrop(Some(notify));
            let _ = sender.send(work());
            drop(sender);
            drop(notify);
        });
        Self(receiver)
    }

    pub fn answer(&self) -> Answer<T> {
        match self.0.try_recv() {
            Ok(value) => Answer::Ready(value),
            Err(TryRecvError::Empty) => Answer::Pending,
            Err(TryRecvError::Disconnected) => Answer::Lost,
        }
    }
}

struct NotifyOnDrop<F: FnOnce()>(Option<F>);

impl<F: FnOnce()> Drop for NotifyOnDrop<F> {
    fn drop(&mut self) {
        if let Some(notify) = self.0.take() {
            notify();
        }
    }
}

pub fn survey(
    home: Arc<Home>,
    wanted: Vec<Wanted>,
    notify: impl FnOnce() + Send + 'static,
) -> Task<Survey> {
    Task::start(notify, move || Survey::of(&home, &wanted))
}

pub fn plan(
    machine: Arc<dyn Machine>,
    findings: Arc<Findings>,
    kept: usize,
    notify: impl FnOnce() + Send + 'static,
) -> Task<Result<Plan, String>> {
    Task::start(notify, move || {
        let holdings = Holdings::new(machine.installed()?);
        let on_disk = machine.packages_on_disk().ok();
        plan_now(&findings, &holdings, on_disk.as_ref(), kept)
    })
}

fn plan_now(
    findings: &Findings,
    holdings: &Holdings,
    on_disk: Option<&HashSet<String>>,
    kept: usize,
) -> Result<Plan, String> {
    let on_disk = on_disk.ok_or("The Nix store couldn't be read.")?;
    match &findings.nix {
        Nix::Found(store) => Ok(store.plan_now(holdings, on_disk, &findings.tree, kept)),
        Nix::Unknown(reason) => Err(reason.clone()),
        Nix::Pending | Nix::Absent => Ok(Plan::default()),
    }
}

pub fn run(
    action: Action,
    home: Arc<Home>,
    scanned: Arc<Findings>,
    history: History,
    notify: impl FnOnce() + Send + 'static,
) -> Task<Outcome> {
    Task::start(notify, move || {
        let free_before = current_usage().free;
        let mut work = Work {
            home: &home,
            history,
            trash: TrashChanges::default(),
            trashed: Vec::new(),
            refused: Vec::new(),
            refused_trash: Vec::new(),
        };
        let mut stopped = None;
        let mut is_collected = false;
        let notice = match action {
            Action::Trash(chosen) => work.trash(chosen),
            Action::Undo => work.undo(),
            Action::Empty {
                items,
                is_everything,
            } => work.empty(&items, is_everything),
            Action::Collect {
                machine,
                generations,
                kept,
            } => {
                let removal = remove(&*machine, &generations, kept);
                is_collected = removal.problem.is_none();
                let notice = work.collect(&removal, &scanned.tree, free_before);
                stopped = (!is_collected).then_some((removal, kept));
                notice
            }
        };
        let Work {
            history,
            trash,
            trashed,
            refused,
            refused_trash,
            ..
        } = work;
        let findings = history.applied_to(&scanned, &home);
        let collection = if is_collected {
            Some(Collection::Finished)
        } else {
            stopped.map(|(removal, kept)| {
                let on_disk = removal.on_disk.as_ref();
                let plan = removal
                    .holdings
                    .and_then(|holdings| plan_now(&findings, &holdings, on_disk, kept));
                Collection::Stopped(plan)
            })
        };
        Outcome {
            collection,
            trash,
            usage: current_usage(),
            history,
            findings,
            trashed,
            refused,
            refused_trash,
            notice,
        }
    })
}

impl Survey {
    pub fn update_trash(&mut self, changes: TrashChanges) {
        for path in changes.added.iter().map(|item| &item.path) {
            self.refused_trash.remove(path);
        }
        for path in &changes.removed {
            self.refused_trash.remove(path);
        }
        if let Ok(items) = &mut self.trash {
            if !changes.removed.is_empty() {
                items.retain(|item| !changes.removed.contains(&item.path));
            }
            if !items.is_empty() && !changes.added.is_empty() {
                let added: HashSet<_> = changes.added.iter().map(|item| &item.path).collect();
                items.retain(|item| !added.contains(&item.path));
            }
            items.extend(changes.added);
        }
    }

    pub fn refuse(&mut self, refused: Vec<(String, Problem)>, refused_trash: Vec<Skipped>) {
        let refused = refused.into_iter();
        self.items
            .extend(refused.map(|(shown, problem)| (shown, Err(problem))));
        let refused_trash = refused_trash.into_iter();
        self.refused_trash
            .extend(refused_trash.map(|skipped| (skipped.path, skipped.problem)));
    }

    pub fn removable_trash(&self) -> Vec<InTrash> {
        let items = self.trash.iter().flatten();
        items
            .filter(|item| !self.refused_trash.contains_key(&item.path))
            .cloned()
            .collect()
    }

    fn of(home: &Home, wanted: &[Wanted]) -> Self {
        let review = |wanted: &Wanted| {
            let mut path = home.locate(&wanted.shown)?;
            if wanted.is_reclaimable {
                path = reclaim::folder_named_in(wanted.steps_before, &path, &home.folder);
            }
            home.review(&path)
        };
        let trash = home
            .review_trash()
            .map_err(|error| format!("The trash can't be read: {error}."));
        let unremovable = home.unremovable_trash(trash.as_deref().unwrap_or_default());
        Self {
            items: wanted
                .iter()
                .map(|wanted| (wanted.shown.clone(), review(wanted)))
                .collect(),
            trash,
            refused_trash: unremovable
                .into_iter()
                .map(|skipped| (skipped.path, skipped.problem))
                .collect(),
        }
    }
}

struct Work<'a> {
    home: &'a Home,
    history: History,
    trash: TrashChanges,
    trashed: Vec<String>,
    refused: Vec<(String, Problem)>,
    refused_trash: Vec<Skipped>,
}

impl Work<'_> {
    fn trash(&mut self, chosen: Vec<Chosen>) -> Notice {
        let items: Vec<_> = chosen.iter().map(|item| item.reviewed.clone()).collect();
        let moved = self.home.move_to_trash(&items);
        let home = &self.home.folder;
        self.trash.added = moved
            .trashed
            .iter()
            .map(|item| item.in_trash(home))
            .collect();
        self.refused_trash = self.home.unremovable_trash(&self.trash.added);
        let mut bytes = 0;
        for item in &chosen {
            let is_moved = |trashed: &&Trashed| trashed.original == item.reviewed.path;
            if let Some(trashed) = moved.trashed.iter().find(is_moved) {
                self.trashed.push(item.shown.clone());
                let path = trashed.path_in_trash(home);
                if self.refused_trash.iter().all(|stays| stays.path != path) {
                    bytes += item.bytes;
                }
            }
        }
        let text = match moved.trashed.len() {
            0 => "Nothing was moved to the trash.".to_owned(),
            count if self.refused_trash.len() == count => format!(
                "Moved {} to the trash, but your account can't empty it.",
                items_counted(count)
            ),
            count => format!(
                "Moved {} to the trash. Empty it to free up to {}.",
                items_counted(count),
                format::size(bytes)
            ),
        };
        self.history
            .moves
            .extend(moved.trashed.iter().map(|item| Move {
                from: item.original.to_string_lossy().into_owned(),
                name_in_trash: Some(item.name.to_string_lossy().into_owned()),
            }));
        if !moved.trashed.is_empty() {
            self.history.undoable.push(moved.trashed);
        }
        let left = explained(&moved.skipped);
        for skipped in moved.skipped {
            let mut chosen = chosen.iter();
            if let Some(item) = chosen.find(|item| item.reviewed.path == skipped.path) {
                self.refused.push((item.shown.clone(), skipped.problem));
            }
        }
        Notice { text, left }
    }

    fn undo(&mut self) -> Notice {
        let batch = self.history.undoable.pop().unwrap_or_default();
        let skipped = self.home.undo(&batch);
        let (left, restored): (Vec<_>, Vec<_>) = batch
            .into_iter()
            .partition(|item| skipped.iter().any(|skipped| skipped.path == item.original));
        for item in &restored {
            self.trash
                .removed
                .insert(item.path_in_trash(&self.home.folder));
            let from = item.original.to_string_lossy();
            let name = item.name.to_string_lossy();
            let moves = &mut self.history.moves;
            if let Some(index) = moves.iter().position(|moved| {
                moved.from == from && moved.name_in_trash.as_deref() == Some(&*name)
            }) {
                moves.remove(index);
            } else {
                let trash = self.home.folder.join(TRASH);
                let trash = trash.to_string_lossy();
                self.history
                    .restored
                    .push((format!("{trash}/files/{name}"), from.into_owned()));
                moves.push(Move {
                    from: format!("{trash}/info/{name}.trashinfo"),
                    name_in_trash: None,
                });
            }
        }
        let text = match (restored.len(), left.len()) {
            (_, 0) => "Everything from that move is back where it was.".to_owned(),
            (0, _) => "Nothing could be put back.".to_owned(),
            (1, _) => "1 item is back where it was.".to_owned(),
            (count, _) => format!("{count} items are back where they were."),
        };
        let is_gone = |item: &Trashed| {
            skipped.iter().any(|skipped| {
                skipped.path == item.original && matches!(skipped.problem, Problem::Gone)
            })
        };
        let retryable: Vec<_> = left.into_iter().filter(|item| !is_gone(item)).collect();
        if !retryable.is_empty() {
            self.history.undoable.insert(0, retryable);
        }
        Notice {
            text,
            left: explained(&skipped),
        }
    }

    fn empty(&mut self, items: &[InTrash], is_everything: bool) -> Notice {
        let trash = self.home.folder.join(TRASH);
        let before = current_usage().free;
        let skipped = self.home.empty_trash(items);
        let mut partly_removed = 0;
        for item in items {
            match skipped.iter().find(|skipped| skipped.path == item.path) {
                None => self.forget(&trash, item),
                Some(skipped) if matches!(skipped.problem, Problem::PartlyRemoved(_)) => {
                    partly_removed += 1;
                    self.forget_way_back(item);
                    self.history.partly_removed.insert(item.path.clone());
                }
                Some(_) => {}
            }
        }
        self.history.undoable.retain(|batch| !batch.is_empty());
        finish_freeing(&trash);
        let gained = current_usage().free.saturating_sub(before);
        let removed = items_counted(items.len() - skipped.len());
        let partly = items_counted(partly_removed);
        let text = match (items.len() - skipped.len(), partly_removed) {
            _ if skipped.is_empty() && is_everything => "Emptied the trash.".to_owned(),
            (0, 0) => "Nothing in the trash was removed.".to_owned(),
            (0, _) => format!("Removed only part of {partly} in the trash."),
            (_, 0) => format!("Removed {removed} from the trash."),
            _ => format!("Removed {removed} from the trash, and only part of {partly}."),
        };
        let left = explained(&skipped);
        self.refused_trash = skipped;
        Notice {
            text: with_gain(text, gained),
            left,
        }
    }

    fn collect(&mut self, removal: &Removal, scanned: &Tree, free_before: u64) -> Notice {
        if let Some(on_disk) = &removal.on_disk {
            let gone = packages_in(scanned)
                .map(|package| package_name(scanned, package))
                .filter(|name| !on_disk.contains(*name))
                .map(|name| Move {
                    from: format!("{STORE}/{name}"),
                    name_in_trash: None,
                });
            let links = format!("{STORE}/{LINKS}");
            let moves = &mut self.history.moves;
            moves.retain(|moved| moved.from == links || !Path::new(&moved.from).starts_with(STORE));
            moves.extend(gone);
            if removal.problem.is_none() {
                moves.push(Move {
                    from: links,
                    name_in_trash: None,
                });
            }
        }
        if removal.has_changed || removal.holdings.is_ok() {
            self.history.holdings = Some(removal.holdings.clone());
        }
        finish_freeing(Path::new(STORE));
        let gained = current_usage().free.saturating_sub(free_before);
        let removed: Vec<_> = [
            (removal.generations, "generation"),
            (removal.packages, "package"),
        ]
        .into_iter()
        .filter(|&(count, _)| count > 0)
        .map(|(count, what)| counted(count, what))
        .collect();
        let text = if !removed.is_empty() {
            format!("Removed {}.", removed.join(" and "))
        } else if removal.problem.is_some() {
            "Nothing was removed.".to_owned()
        } else {
            "There was nothing left to remove.".to_owned()
        };
        let stopped = |reason: &String| ("Stopped before finishing".to_owned(), reason.clone());
        Notice {
            text: with_gain(text, gained),
            left: removal.problem.iter().map(stopped).collect(),
        }
    }

    fn forget(&mut self, trash: &Path, item: &InTrash) {
        self.trash.removed.insert(item.path.clone());
        self.forget_way_back(item);
        self.history.partly_removed.remove(&item.path);
        let Some(name) = item.path.file_name() else {
            return;
        };
        let name = name.to_string_lossy();
        let mut moves = self.history.moves.iter_mut();
        match moves.find(|moved| moved.name_in_trash.as_deref() == Some(&*name)) {
            Some(moved) => moved.name_in_trash = None,
            None => {
                let trash = trash.to_string_lossy();
                for from in [
                    format!("{trash}/files/{name}"),
                    format!("{trash}/info/{name}.trashinfo"),
                ] {
                    self.history.moves.push(Move {
                        from,
                        name_in_trash: None,
                    });
                }
            }
        }
    }

    fn forget_way_back(&mut self, item: &InTrash) {
        for batch in &mut self.history.undoable {
            batch.retain(|trashed| Some(trashed.name.as_os_str()) != item.path.file_name());
        }
    }
}

pub fn items_counted(count: usize) -> String {
    counted(count, "item")
}

pub fn counted(count: usize, what: &str) -> String {
    match count {
        1 => format!("1 {what}"),
        count => format!("{count} {what}s"),
    }
}

fn with_gain(text: String, gained: u64) -> String {
    if gained >= LEAST_TOLD_GAIN {
        format!("{text} {} more is free.", format::size(gained))
    } else {
        text
    }
}

fn explained(skipped: &[Skipped]) -> Vec<(String, String)> {
    skipped
        .iter()
        .map(|skipped| {
            let path = skipped.path.to_string_lossy().into_owned();
            (path, skipped.problem.explain())
        })
        .collect()
}

fn finish_freeing(trash: &Path) {
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC;
    if let Ok(folder) = openat(CWD, trash, flags, Mode::empty()) {
        let _ = syncfs(folder);
    }
}
