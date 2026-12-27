use std::{path::Path, sync::Arc};

use eframe::egui::{Context, Rect, Ui};

use super::App;
use crate::{
    cleaner::{
        self, Action, Answer, Chosen, Collection, History, Notice, Outcome, Survey, Task, Wanted,
        counted, items_counted,
    },
    cleanup::{Home, InTrash, Problem},
    cleanup_list::CleanupList,
    format,
    nix::{Machine, Nix, Plan, Store},
    panel::ListChange,
    reclaim::{Group, Reclaim},
    review::{Choice, Item, OldPackages, Review, TrashContents, TrashItem, View},
};

const OWN_FILES: &str = "Your own files. Not recreated automatically.";

#[derive(Default)]
pub struct Cleaning {
    actor: Option<Arc<Home>>,
    machine: Option<Arc<dyn Machine>>,
    pub list: CleanupList,
    pub collects: bool,
    pub history: History,
    notice: Notice,
    page: Option<Page>,
    running: Option<Task<Outcome>>,
}

impl Drop for Cleaning {
    fn drop(&mut self) {
        if let Some(machine) = &self.machine {
            machine.stop();
        }
    }
}

struct Page {
    review: Review,
    survey: Option<Survey>,
    looking: Option<Task<Survey>>,
    plan: Result<Plan, String>,
    planning: Option<Task<Result<Plan, String>>>,
    is_plan_outdated: bool,
    is_outdated: bool,
}

pub enum HeaderButton {
    Nothing,
    Trash(u64),
    Cleanup(u64),
}

impl HeaderButton {
    pub fn label(&self) -> String {
        match self {
            Self::Nothing => "Cleanup · 0".to_owned(),
            Self::Trash(bytes) => format!("Review trash, {}", format::size(*bytes)),
            Self::Cleanup(bytes) => format!("Review cleanup, {}", format::size(*bytes)),
        }
    }
}

impl App {
    pub fn acting_in(mut self, home: Home) -> Self {
        self.home = Arc::new(home);
        self.cleaning.actor = Some(self.home.clone());
        self
    }

    pub fn managing(mut self, machine: Arc<dyn Machine>) -> Self {
        self.cleaning.machine = Some(machine);
        self
    }

    pub fn is_reviewing(&self) -> bool {
        self.cleaning.page.is_some()
    }

    pub fn is_cleaning(&self) -> bool {
        self.cleaning.running.is_some()
    }

    pub fn cleanup_paths(&self) -> Vec<String> {
        let entries = self.cleaning.list.entries().iter();
        entries.map(|entry| entry.path.clone()).collect()
    }

    pub(super) fn header_button(&self) -> HeaderButton {
        let trash = self.reclaimable.group_bytes(Group::Trash);
        let store = self.listed_store();
        if store.is_some() || !self.cleaning.list.is_empty() {
            let old_packages = store.map_or(0, |store| store.freed(self.kept_generations));
            HeaderButton::Cleanup(self.movable_bytes(None) + old_packages)
        } else if trash > 0 || !self.cleaning.history.undoable.is_empty() {
            HeaderButton::Trash(trash)
        } else {
            HeaderButton::Nothing
        }
    }

    fn listed_store(&self) -> Option<&Store> {
        match &self.shown.nix {
            Nix::Found(store) if self.cleaning.collects => {
                Some(store).filter(|store| store.has_removable(self.kept_generations))
            }
            _ => None,
        }
    }

    fn shown_plan(&self) -> Result<Plan, String> {
        if let Nix::Unknown(reason) = &self.shown.nix {
            return Err(reason.clone());
        }
        let kept = self.kept_generations;
        let plan = self
            .listed_store()
            .map(|store| store.plan(&self.shown.tree, kept));
        Ok(plan.unwrap_or_default())
    }

    fn check_plan(&self, ctx: &Context) -> Option<Task<Result<Plan, String>>> {
        self.listed_store()?;
        let machine = self.cleaning.machine.clone()?;
        let ctx = ctx.clone();
        let notify = move || ctx.request_repaint();
        let findings = self.shown.clone();
        Some(cleaner::plan(
            machine,
            findings,
            self.kept_generations,
            notify,
        ))
    }

    pub(super) fn change_list(&mut self, change: ListChange) {
        let (tree, home) = (&self.shown.tree, &self.home);
        let list = &mut self.cleaning.list;
        match change {
            ListChange::Add(nodes) => {
                nodes
                    .into_iter()
                    .for_each(|node| list.add(tree, home, node));
            }
            ListChange::Remove(nodes) => nodes.into_iter().for_each(|node| list.remove(node)),
        }
    }

    pub(super) fn open_review(&mut self, ctx: &Context) {
        self.cleaning.notice = Notice::default();
        self.cleaning.page = Some(Page {
            review: Review::default(),
            survey: None,
            looking: self.look(ctx),
            plan: self.shown_plan(),
            planning: self.check_plan(ctx),
            is_plan_outdated: false,
            is_outdated: false,
        });
    }

    pub(super) fn outdate_review(&mut self) {
        if let Some(page) = &mut self.cleaning.page {
            page.is_outdated = true;
        }
    }

    pub(super) fn refresh_review(&mut self, ctx: &Context) {
        if let Some(page) = &self.cleaning.page
            && page.is_plan_outdated
        {
            let (plan, planning) = (self.shown_plan(), self.check_plan(ctx));
            if let Some(page) = &mut self.cleaning.page {
                page.plan = plan;
                page.planning = planning;
                page.is_plan_outdated = false;
            }
        }
        let is_outdated = |page: &Page| page.is_outdated;
        if !self.is_scanned() || !self.cleaning.page.as_ref().is_some_and(is_outdated) {
            return;
        }
        let looking = self.look(ctx);
        let (plan, planning) = (self.shown_plan(), self.check_plan(ctx));
        if let Some(page) = &mut self.cleaning.page {
            page.survey = None;
            page.looking = looking;
            page.plan = plan;
            page.planning = planning;
            page.is_outdated = false;
        }
    }

    fn look(&self, ctx: &Context) -> Option<Task<Survey>> {
        let home = self.cleaning.actor.clone()?;
        let ctx = ctx.clone();
        let notify = move || ctx.request_repaint();
        Some(cleaner::survey(home, self.wanted(), notify))
    }

    fn wanted(&self) -> Vec<Wanted> {
        let tree = &self.shown.tree;
        let wanted = |entry: &crate::cleanup_list::Entry| {
            let node = tree.node(entry.node);
            let parent = node
                .parent
                .map_or_else(String::new, |parent| tree.path(parent));
            Wanted {
                shown: entry.path.clone(),
                steps_before: parent.split('/').filter(|step| !step.is_empty()).count(),
                is_reclaimable: node.reclaim.is_some(),
            }
        };
        self.cleaning.list.entries().iter().map(wanted).collect()
    }

    pub(super) fn take_answers(&mut self) {
        if let Some(page) = &mut self.cleaning.page
            && let Some(looking) = &page.looking
        {
            match looking.answer() {
                Answer::Pending => {}
                Answer::Ready(survey) => {
                    page.survey = Some(survey);
                    page.looking = None;
                }
                Answer::Lost => {
                    page.looking = None;
                    self.cleaning.notice.text = "Checking these items failed.".to_owned();
                }
            }
        }
        if let Some(page) = &mut self.cleaning.page
            && let Some(planning) = &page.planning
        {
            match planning.answer() {
                Answer::Pending => {}
                Answer::Ready(plan) => {
                    page.plan = plan;
                    page.planning = None;
                }
                Answer::Lost => {
                    page.plan = Err("Checking what Nix still uses failed.".to_owned());
                    page.planning = None;
                }
            }
        }
        match self.cleaning.running.as_ref().map(Task::answer) {
            None | Some(Answer::Pending) => {}
            Some(Answer::Ready(outcome)) => self.finish(outcome),
            Some(Answer::Lost) => {
                self.cleaning.running = None;
                self.cleaning.history.undoable.clear();
                self.cleaning.notice.text =
                    "The cleanup stopped unexpectedly. Scan again to see what changed.".to_owned();
            }
        }
    }

    fn finish(&mut self, outcome: Outcome) {
        self.cleaning.running = None;
        self.cleaning.history = outcome.history;
        self.cleaning.notice = outcome.notice;
        for path in &outcome.trashed {
            self.cleaning.list.remove_path(path);
        }
        if let Some(Collection::Finished) = outcome.collection {
            self.cleaning.collects = false;
        }
        if let Some(page) = &mut self.cleaning.page {
            if let Some(survey) = &mut page.survey {
                survey.update_trash(outcome.trash);
                survey.refuse(outcome.refused, outcome.refused_trash);
            }
            match outcome.collection {
                Some(Collection::Stopped(plan)) => page.plan = plan,
                Some(Collection::Finished) => {}
                None => page.is_plan_outdated = true,
            }
        }
        self.usage = outcome.usage;
        self.shown = outcome.findings;
        self.show_new_tree();
    }

    pub(super) fn show_review(&mut self, ui: &mut Ui, area: Rect) {
        let Some(mut page) = self.cleaning.page.take() else {
            return;
        };
        let items = self.items(page.survey.as_ref());
        let is_busy = self.is_cleaning();
        let survey = page.survey.as_ref();
        let movable = items.iter().filter(|(_, is_refused)| !is_refused).count();
        let items: Vec<_> = items.into_iter().map(|(item, _)| item).collect();
        let waiting = if self.cleaning.actor.is_none() {
            Some("This window can't verify your home folder, so nothing can be removed.")
        } else if !self.is_scanned() {
            Some("Ready when this scan finishes.")
        } else if is_busy {
            None
        } else if survey.is_none() && page.looking.is_some() {
            Some("Checking these items before anything can be removed.")
        } else if survey.is_none() {
            Some("These items couldn't be checked, so nothing can be removed.")
        } else if page.planning.is_some() {
            Some("Checking what Nix still uses before anything can be removed.")
        } else {
            None
        };
        let old_packages = self.cleaning.collects.then(|| OldPackages {
            plan: page.plan.as_ref().map_err(String::as_str),
            waiting: if self.cleaning.machine.is_none() {
                Some("This window can't remove anything from the Nix store.")
            } else {
                waiting
            },
        });
        let can_collect = !is_busy
            && old_packages
                .as_ref()
                .is_some_and(|packages| packages.waiting.is_none());
        let view = View {
            old_packages,
            total: format::size(self.movable_bytes(survey)),
            items: &items,
            movable,
            trash: self.trash_contents(survey),
            notice: &self.cleaning.notice,
            undoable: self.cleaning.history.undoable.last().map_or(0, Vec::len),
            waiting,
            is_busy,
        };
        let choice = page.review.show(ui, &view, area);
        let can_act = !is_busy && waiting.is_none();
        if choice.is_some() {
            ui.ctx().request_repaint();
        }
        match choice {
            Some(Choice::Back) => return,
            Some(Choice::Keep(path)) if !is_busy => self.cleaning.list.remove_path(&path),
            Some(Choice::Undo) if can_act => {
                let count = view.undoable;
                self.start(
                    Action::Undo,
                    format!("Putting back {}.", items_counted(count)),
                    ui.ctx(),
                );
            }
            Some(Choice::Trash) if can_act => {
                let chosen = self.chosen(survey);
                let text = format!("Moving {} to the trash.", items_counted(chosen.len()));
                self.start(Action::Trash(chosen), text, ui.ctx());
            }
            Some(Choice::Empty) if can_act => {
                let trash = survey.map(Survey::removable_trash).unwrap_or_default();
                if !trash.is_empty() {
                    let text = "Emptying the trash. This can take a few minutes.".to_owned();
                    let is_everything =
                        survey.is_some_and(|survey| survey.refused_trash.is_empty());
                    let action = Action::Empty {
                        items: trash,
                        is_everything,
                    };
                    self.start(action, text, ui.ctx());
                }
            }
            Some(Choice::Collect) if can_collect => {
                if let (Some(machine), Ok(plan)) = (self.cleaning.machine.clone(), &page.plan) {
                    self.collect(machine, plan, ui.ctx());
                }
            }
            _ => {}
        }
        if !is_busy && self.is_cleaning() {
            page.review = Review::default();
        }
        self.cleaning.page = Some(page);
    }

    fn collect(&mut self, machine: Arc<dyn Machine>, plan: &Plan, ctx: &Context) {
        let text = if plan.generations.is_empty() {
            format!("Removing {}.", counted(plan.packages, "package"))
        } else {
            format!(
                "Removing {}. Enter your password when asked.",
                counted(plan.generations.len(), "generation")
            )
        };
        let action = Action::Collect {
            machine,
            generations: plan.generations.clone(),
            kept: self.kept_generations,
        };
        self.start(action, format!("{text} This can take a few minutes."), ctx);
    }

    fn start(&mut self, action: Action, text: String, ctx: &Context) {
        let Some(home) = self.cleaning.actor.clone() else {
            return;
        };
        self.cleaning.notice = Notice {
            text,
            left: Vec::new(),
        };
        let ctx = ctx.clone();
        self.cleaning.running = Some(cleaner::run(
            action,
            home,
            self.scanned.clone(),
            self.cleaning.history.clone(),
            move || ctx.request_repaint(),
        ));
    }

    fn items(&self, survey: Option<&Survey>) -> Vec<(Item, bool)> {
        let tree = &self.shown.tree;
        let describe = |entry: &crate::cleanup_list::Entry| {
            let node = tree.node(entry.node);
            let found = survey.and_then(|survey| survey.items.get(&entry.path));
            let cost = node.reclaim.map_or(OWN_FILES, Reclaim::cost).to_owned();
            let (path, note, is_refused) = match found {
                Some(Ok(reviewed)) => (reviewed.path.to_string_lossy().into_owned(), cost, false),
                Some(Err(problem @ Problem::LeftAt(_))) => {
                    (entry.path.clone(), reason_to_stay(problem), true)
                }
                Some(Err(problem)) => (
                    entry.path.clone(),
                    format!("Stays where it is. {}", reason_to_stay(problem)),
                    true,
                ),
                None => (entry.path.clone(), cost, false),
            };
            let item = Item {
                shown: entry.path.clone(),
                path,
                amount: format::size(node.bytes),
                note,
            };
            (item, is_refused)
        };
        self.cleaning.list.entries().iter().map(describe).collect()
    }

    fn movable_bytes(&self, survey: Option<&Survey>) -> u64 {
        self.cleaning.list.total(&self.shown.tree, |path| {
            let found = survey.and_then(|survey| survey.items.get(path));
            !matches!(found, Some(Err(_)))
        })
    }

    fn chosen(&self, survey: Option<&Survey>) -> Vec<Chosen> {
        let tree = &self.shown.tree;
        let choose = |entry: &crate::cleanup_list::Entry| {
            let reviewed = survey?.items.get(&entry.path)?.as_ref().ok()?;
            Some(Chosen {
                shown: entry.path.clone(),
                reviewed: reviewed.clone(),
                bytes: tree.node(entry.node).bytes,
            })
        };
        let entries = self.cleaning.list.entries().iter();
        entries.filter_map(choose).collect()
    }

    fn trash_contents(&self, survey: Option<&Survey>) -> Result<TrashContents, String> {
        let trash = match survey.map(|survey| &survey.trash) {
            Some(Ok(trash)) => trash.as_slice(),
            Some(Err(reason)) => return Err(reason.clone()),
            None => &[],
        };
        let size = |path: &Path| {
            if self.cleaning.history.partly_removed.contains(path) {
                return None;
            }
            let node = self.shown.tree.find(&path.to_string_lossy())?;
            Some(self.shown.tree.node(node).bytes)
        };
        let mut sizes: Vec<_> = trash.iter().map(|item| (item, size(&item.path))).collect();
        sizes.sort_by_key(|(_, bytes)| std::cmp::Reverse(*bytes));
        let problem_of =
            |item: &InTrash| survey.and_then(|survey| survey.refused_trash.get(&item.path));
        let removable: Vec<_> = sizes
            .iter()
            .filter(|(item, _)| problem_of(item).is_none())
            .map(|(_, bytes)| *bytes)
            .collect();
        let total = format::size(removable.iter().flatten().sum());
        Ok(TrashContents {
            removable: removable.len(),
            amount: if removable.contains(&None) {
                format!("At least {total}")
            } else {
                total
            },
            items: sizes
                .into_iter()
                .map(|(item, bytes)| TrashItem {
                    path: item.path.to_string_lossy().into_owned(),
                    amount: bytes.map_or("Not measured".to_owned(), format::size),
                    note: problem_of(item).map_or_else(String::new, reason_to_stay),
                })
                .collect(),
        })
    }
}

fn reason_to_stay(problem: &Problem) -> String {
    let reason = problem.explain();
    if matches!(problem, Problem::Failed(_)) {
        format!("{reason} Reopen the review to try again.")
    } else {
        reason
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, sync::mpsc::channel, thread, time::Duration};

    use eframe::egui::{
        CentralPanel, Event, Key, Modifiers, PointerButton, Pos2, RawInput, Shape, pos2,
    };

    use super::*;
    use crate::{
        app::Status,
        changes::Comparison,
        findings::Findings,
        nix::Nix,
        scan::Progress,
        tree::{Items, ROOT_ITEM, Tree},
    };

    struct Session {
        ctx: Context,
        app: App,
        time: f64,
        texts: Vec<(String, Pos2)>,
    }

    impl Session {
        fn send(&mut self, events: Vec<Event>) {
            self.time += 0.05;
            let input = RawInput {
                screen_rect: Some(Rect::from_min_max(Pos2::ZERO, pos2(1200.0, 1400.0))),
                time: Some(self.time),
                events,
                ..Default::default()
            };
            let app = &mut self.app;
            let output = self.ctx.run_ui(input, |ui| {
                CentralPanel::default().show(ui, |ui| app.draw(ui));
            });
            let shapes = output.shapes.iter();
            self.texts = shapes
                .filter_map(|clipped| match &clipped.shape {
                    Shape::Text(text) => {
                        let area = Rect::from_min_size(text.pos, text.galley.size());
                        Some((text.galley.text().to_owned(), area.center()))
                    }
                    _ => None,
                })
                .collect();
            output.drop_without_applying_deltas();
        }

        fn position_of(&self, wanted: &str) -> Pos2 {
            let mut texts = self.texts.iter();
            let found = texts.find(|(text, _)| text.starts_with(wanted));
            found
                .unwrap_or_else(|| panic!("{wanted}: {:?}", self.texts))
                .1
        }

        fn hold(&mut self, pos: Pos2) {
            let button = |pressed| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            self.send(vec![Event::PointerMoved(pos), button(true)]);
            (0..40).for_each(|_| self.send(vec![]));
            self.send(vec![button(false)]);
        }

        fn click(&mut self, pos: Pos2) {
            for pressed in [true, false] {
                self.send(vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    },
                ]);
            }
        }
    }

    #[test]
    fn while_an_action_runs_nothing_else_can_be_changed_or_started() {
        let folder = tempfile::tempdir().unwrap();
        let home = folder.path();
        let trash = home.join(crate::cleanup::TRASH).join("files");
        fs::create_dir_all(&trash).unwrap();
        fs::write(trash.join("old"), "").unwrap();
        let mut items = Items::default();
        let mut parent = ROOT_ITEM;
        for step in home.to_str().unwrap().split('/').skip(1) {
            parent = items.add(parent, step, 0);
        }
        for name in ["letter", "report"] {
            fs::write(home.join(name), "").unwrap();
            items.add(parent, name, 1_000_000_000);
        }
        let ctx = Context::default();
        let mut app = App::sample(&ctx).acting_in(Home::at(home.into()));
        app.scanned = Arc::new(Findings {
            tree: Arc::new(Tree::new(&items, &[])),
            comparison: Comparison::Missing,
            nix: Nix::Absent,
        });
        app.shown = app.scanned.clone();
        app.status = Status::Scan(Progress::Finished);
        app.show_new_tree();
        for name in ["letter", "report"] {
            let path = home.join(name);
            let node = app.shown.tree.find(path.to_str().unwrap()).unwrap();
            app.change_list(ListChange::Add(vec![node]));
        }
        app.open_review(&ctx);
        let mut session = Session {
            ctx,
            app,
            time: 0.0,
            texts: Vec::new(),
        };
        let is_surveyed = |session: &Session| {
            let page = session.app.cleaning.page.as_ref();
            page.is_some_and(|page| page.survey.is_some())
        };
        while !is_surveyed(&session) {
            thread::sleep(Duration::from_millis(1));
            session.send(vec![]);
        }
        session.send(vec![]);

        let (finish, finished) = channel::<Outcome>();
        let blocked = move || finished.recv().expect("the test ends this action");
        session.app.cleaning.running = Some(Task::start(|| {}, blocked));
        let listed = session.app.cleanup_paths();
        session.send(vec![]);
        for button in ["Hold to move 2 items", "Hold to permanently delete 1 item"] {
            session.hold(session.position_of(button));
        }
        for button in ["Back to map", "Keep"] {
            session.click(session.position_of(button));
        }
        for key in [
            Key::Escape,
            Key::Backspace,
            Key::Tab,
            Key::Space,
            Key::Enter,
        ] {
            session.send(vec![Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }]);
        }
        assert!(session.app.is_cleaning() && session.app.is_reviewing());
        assert_eq!(session.app.cleanup_paths(), listed);
        assert!(session.texts.iter().all(|(text, _)| text != "Largest"));

        drop(finish);
        while session.app.is_cleaning() {
            thread::sleep(Duration::from_millis(1));
            session.send(vec![]);
        }
        for path in ["letter", "report"].map(|name| home.join(name)) {
            assert!(path.exists(), "{path:?}");
        }
        assert!(trash.join("old").exists());
        session.click(session.position_of("Keep"));
        assert_eq!(session.app.cleanup_paths().len(), 1);
        session.send(vec![]);
        session.hold(session.position_of("Hold to move 1 item"));
        assert!(session.app.cleaning.history.moves.len() == 1 || session.app.is_cleaning());
    }
}
