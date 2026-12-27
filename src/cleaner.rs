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
    format, reclaim,
    scan::{Usage, current_usage},
    tree::Move,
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
}

pub struct Chosen {
    pub shown: String,
    pub reviewed: Reviewed,
    pub bytes: u64,
}

pub enum Action {
    Trash(Vec<Chosen>),
    Undo,
    Empty(Vec<InTrash>),
}

#[derive(Clone, Default)]
pub struct History {
    pub moves: Vec<Move>,
    pub undoable: Vec<Vec<Trashed>>,
    pub partly_removed: HashSet<PathBuf>,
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
    pub notice: Notice,
    pub usage: Usage,
    pub survey: Survey,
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

pub fn run(
    action: Action,
    home: Arc<Home>,
    scanned: Arc<Findings>,
    history: History,
    wanted: Vec<Wanted>,
    notify: impl FnOnce() + Send + 'static,
) -> Task<Outcome> {
    Task::start(notify, move || {
        let mut work = Work {
            home: &home,
            history,
            trashed: Vec::new(),
        };
        let notice = match action {
            Action::Trash(chosen) => work.trash(chosen),
            Action::Undo => work.undo(),
            Action::Empty(items) => work.empty(&items),
        };
        let Work {
            history, trashed, ..
        } = work;
        let still_wanted: Vec<_> = wanted
            .into_iter()
            .filter(|wanted| !trashed.contains(&wanted.shown))
            .collect();
        let findings = if history.moves.is_empty() {
            scanned
        } else {
            let trash = home.folder.join(TRASH);
            Arc::new(scanned.after(&history.moves, &trash.to_string_lossy()))
        };
        Outcome {
            survey: Survey::of(&home, &still_wanted),
            usage: current_usage(),
            history,
            findings,
            trashed,
            notice,
        }
    })
}

impl Survey {
    fn of(home: &Home, wanted: &[Wanted]) -> Self {
        let review = |wanted: &Wanted| {
            let mut path = home.locate(&wanted.shown)?;
            if wanted.is_reclaimable {
                path = reclaim::folder_named_in(wanted.steps_before, &path, &home.folder);
            }
            home.review(&path)
        };
        Self {
            items: wanted
                .iter()
                .map(|wanted| (wanted.shown.clone(), review(wanted)))
                .collect(),
            trash: home
                .review_trash()
                .map_err(|error| format!("The trash can't be read: {error}.")),
        }
    }
}

struct Work<'a> {
    home: &'a Home,
    history: History,
    trashed: Vec<String>,
}

impl Work<'_> {
    fn trash(&mut self, chosen: Vec<Chosen>) -> Notice {
        let items: Vec<_> = chosen.iter().map(|item| item.reviewed.clone()).collect();
        let moved = self.home.move_to_trash(&items);
        let mut bytes = 0;
        for item in &chosen {
            let is_moved = |trashed: &Trashed| trashed.original == item.reviewed.path;
            if moved.trashed.iter().any(is_moved) {
                self.trashed.push(item.shown.clone());
                bytes += item.bytes;
            }
        }
        let text = match moved.trashed.len() {
            0 => "Nothing was moved to the trash.".to_owned(),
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
        Notice {
            text,
            left: explained(&moved.skipped),
        }
    }

    fn undo(&mut self) -> Notice {
        let batch = self.history.undoable.pop().unwrap_or_default();
        let skipped = self.home.undo(&batch);
        let (left, restored): (Vec<_>, Vec<_>) = batch
            .into_iter()
            .partition(|item| skipped.iter().any(|skipped| skipped.path == item.original));
        for item in &restored {
            let from = item.original.to_string_lossy();
            let name = item.name.to_string_lossy();
            self.history.moves.retain(|moved| {
                moved.from != from || moved.name_in_trash.as_deref() != Some(&*name)
            });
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

    fn empty(&mut self, items: &[InTrash]) -> Notice {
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
            _ if skipped.is_empty() => "Emptied the trash.".to_owned(),
            (0, 0) => "Nothing in the trash was removed.".to_owned(),
            (0, _) => format!("Removed only part of {partly} in the trash."),
            (_, 0) => format!("Removed {removed} from the trash."),
            _ => format!("Removed {removed} from the trash, and only part of {partly}."),
        };
        Notice {
            text: if gained >= LEAST_TOLD_GAIN {
                format!("{text} {} more is free.", format::size(gained))
            } else {
                text
            },
            left: explained(&skipped),
        }
    }

    fn forget(&mut self, trash: &Path, item: &InTrash) {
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
    match count {
        1 => "1 item".to_owned(),
        count => format!("{count} items"),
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
