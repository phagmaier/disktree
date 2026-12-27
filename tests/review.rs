use std::{
    collections::HashSet,
    fs, io,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

use disktree::{
    app::App,
    changes::Comparison,
    cleanup::Home,
    motion::Motion,
    nix::{Installed, InstalledGeneration, Machine, Measured, Nix, Packages},
    reclaim,
    scan::{Limits, Progress, Scan, Store, Update, Usage},
    tree::{Contents, Items, ROOT_ITEM, Tree},
};
use eframe::egui::{
    CentralPanel, Color32, Context, Event, Frame, Id, Key, Modifiers, MouseWheelSource,
    MouseWheelUnit, PointerButton, Pos2, RawInput, Rect, Shape, TouchPhase, epaint::ClippedShape,
    pos2, vec2,
};
use jiff::Timestamp;
use tempfile::TempDir;

const FRAME: f64 = 0.05;
const SIZE: Rect = Rect::from_min_max(Pos2::ZERO, pos2(1440.0, 1400.0));
const INK: Color32 = Color32::from_rgb(0xe8, 0xe6, 0xe1);
const TRASH: &str = ".local/share/Trash";

struct Session {
    ctx: Context,
    app: App,
    home: PathBuf,
    time: f64,
    size: Rect,
    shapes: Vec<ClippedShape>,
    _folder: TempDir,
}

impl Session {
    fn with_files(files: &[(&str, u64)]) -> Self {
        let mut session = Self::scanning(files);
        session
            .app
            .show_update(session.found(files, Progress::Finished));
        session.wait(0.1);
        session
    }

    fn scanning(files: &[(&str, u64)]) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let home = folder.path().to_owned();
        for (path, _) in files {
            let path = home.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "contents").unwrap();
        }
        let ctx = Context::default();
        let start = |previous, _| {
            let mut idle = Command::new("sleep");
            idle.arg("985.5");
            let nothing_saved = Store::in_folder("/dev/null/disktree".into());
            let scan = Scan::start(idle, nothing_saved, || Err(String::new()), previous, || {});
            scan.wait();
            scan
        };
        let app = App::scanning(&ctx, start)
            .with_motion(Motion::reduced())
            .acting_in(Home::at(home.clone()));
        let mut session = Self {
            ctx,
            app,
            home,
            time: 0.0,
            size: SIZE,
            shapes: Vec::new(),
            _folder: folder,
        };
        let progress = Progress::Scanning { share: None };
        session.app.show_update(session.found(files, progress));
        session.wait(0.1);
        session
    }

    fn with_store(machine: &Arc<FakeMachine>) -> Self {
        Self::with_store_and(machine, &[("notes", 1_000_000_000)])
    }

    fn with_store_and(machine: &Arc<FakeMachine>, files: &[(&str, u64)]) -> Self {
        let mut session = Self::scanning(files);
        session.app = session.app.managing(machine.clone());
        let packages = machine.packages_on_disk().unwrap();
        let packages = packages.iter().map(|name| {
            let gigabytes = if name == "library" { 4 } else { 1 };
            (format!("/nix/store/{name}/file"), gigabytes * 1_000_000_000)
        });
        let packages: Vec<_> = packages.collect();
        let packages = packages.iter().map(|(path, bytes)| (path.as_str(), *bytes));
        let files: Vec<_> = files.iter().copied().chain(packages).collect();
        let mut items = session.items(&files);
        let measured = Measured::of(&mut items, machine.installed().unwrap());
        let tree = Tree::new(&items, &[]);
        session.app.show_update(Update {
            nix: Nix::Found(measured.on(&tree)),
            tree: Arc::new(tree),
            ..session.found(&files, Progress::Finished)
        });
        session.app.show_nix(session.time);
        session.wait(0.1);
        session
    }

    fn items(&self, files: &[(&str, u64)]) -> Items {
        let mut items = Items::default();
        let mut folders = vec![(PathBuf::from("/"), ROOT_ITEM)];
        for (path, bytes) in files {
            let path = self.home.join(path);
            let mut parent = ROOT_ITEM;
            let mut ancestors: Vec<_> = path.ancestors().skip(1).collect();
            ancestors.pop();
            for folder in ancestors.into_iter().rev() {
                let known = folders.iter().find(|(known, _)| known == folder);
                parent = known.map(|(_, item)| *item).unwrap_or_else(|| {
                    let name = folder.file_name().unwrap().to_str().unwrap();
                    let item = items.add(parent, name, 0);
                    folders.push((folder.into(), item));
                    item
                });
            }
            let name = path.file_name().unwrap().to_str().unwrap();
            items.add(parent, name, *bytes);
        }
        items
    }

    fn found(&self, files: &[(&str, u64)], progress: Progress) -> Update {
        let items = self.items(files);
        let contents = Contents::new(&items);
        let reclaimable = reclaim::find(&contents, &self.home);
        Update {
            tree: Arc::new(Tree::described(&contents, &[], &reclaimable)),
            saved_on: None,
            usage: Usage::default(),
            progress,
            limits: None,
            notice: None,
            comparison: Comparison::Missing,
            nix: Nix::Absent,
        }
    }

    fn at(&self, path: &str) -> PathBuf {
        self.home.join(path)
    }

    fn shown(&self, path: &str) -> String {
        self.at(path).to_str().unwrap().to_owned()
    }

    fn send(&mut self, events: Vec<Event>) {
        self.time += FRAME;
        let input = RawInput {
            screen_rect: Some(self.size),
            time: Some(self.time),
            focused: true,
            events,
            ..Default::default()
        };
        let app = &mut self.app;
        let mut output = self.ctx.run_ui(input, |ui| {
            CentralPanel::default()
                .frame(Frame::NONE)
                .show(ui, |ui| app.draw(ui));
        });
        self.shapes = std::mem::take(&mut output.shapes);
        output.drop_without_applying_deltas();
    }

    fn wait(&mut self, seconds: f64) {
        for _ in 0..(seconds / FRAME).round() as usize {
            self.send(vec![]);
        }
    }

    fn wait_until(&mut self, what: &str, is_done: impl Fn(&Self) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !is_done(self) {
            assert!(Instant::now() < deadline, "{what}: {:?}", self.texts());
            thread::sleep(Duration::from_millis(2));
            self.send(vec![]);
        }
    }

    fn pointer(&mut self, pos: Pos2, pressed: bool) {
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

    fn click(&mut self, text: &str) {
        let position = self.position_of(text);
        self.pointer(position, true);
        self.pointer(position, false);
        self.send(vec![]);
    }

    fn hold(&mut self, text: &str, seconds: f64) {
        let position = self.position_of(text);
        self.pointer(position, true);
        self.wait(seconds);
        self.pointer(position, false);
    }

    fn key(&mut self, key: Key, pressed: bool) {
        self.send(vec![Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        }]);
    }

    fn press(&mut self, key: Key) {
        self.key(key, true);
        self.key(key, false);
    }

    fn texts(&self) -> Vec<(String, Rect)> {
        let shapes = self.shapes.iter();
        shapes
            .filter_map(|clipped| match &clipped.shape {
                Shape::Text(text) if clipped.clip_rect.is_positive() => {
                    let rect = Rect::from_min_size(text.pos, text.galley.size());
                    Some((text.galley.text().to_owned(), rect))
                }
                _ => None,
            })
            .collect()
    }

    fn shows(&self, wanted: &str) -> bool {
        self.texts().iter().any(|(text, _)| text.contains(wanted))
    }

    fn position_of(&self, wanted: &str) -> Pos2 {
        let texts = self.texts();
        let found = texts.iter().find(|(text, _)| text.starts_with(wanted));
        let (_, rect) = found.unwrap_or_else(|| panic!("{wanted} isn't shown: {texts:?}"));
        rect.center()
    }

    fn visible(&self, wanted: &str) -> Option<Rect> {
        self.shapes.iter().find_map(|clipped| match &clipped.shape {
            Shape::Text(text) if text.galley.text().starts_with(wanted) => {
                let rect = Rect::from_min_size(text.pos, text.galley.size());
                let window = clipped.clip_rect.intersect(self.size);
                window.expand(1.0).contains_rect(rect).then_some(rect)
            }
            _ => None,
        })
    }

    fn fill_at(&self, point: Pos2) -> Option<Color32> {
        let mut shapes = self.shapes.iter().rev();
        shapes.find_map(|clipped| match &clipped.shape {
            Shape::Rect(rect) if rect.rect.contains(point) && rect.fill != Color32::TRANSPARENT => {
                Some(rect.fill)
            }
            _ => None,
        })
    }

    fn estimate(&self, label: &str) -> Option<String> {
        let texts = self.texts();
        let (_, row) = texts.iter().find(|(text, _)| text == label)?;
        let is_amount = |rect: &Rect| {
            rect.left() > row.right() && (rect.center().y - row.center().y).abs() < 4.0
        };
        let amount = texts.iter().find(|(_, rect)| is_amount(rect));
        amount.map(|(text, _)| text.clone())
    }

    fn scroll(&mut self, points: f32) {
        self.send(vec![
            Event::PointerMoved(pos2(self.size.center().x, self.size.bottom() - 200.0)),
            Event::MouseWheel {
                unit: MouseWheelUnit::Point,
                delta: vec2(0.0, points),
                phase: TouchPhase::Move,
                source: MouseWheelSource::Unknown,
                modifiers: Modifiers::NONE,
            },
        ]);
        self.wait(1.0);
    }

    fn focused(&self) -> Rect {
        let focused = self.ctx.memory(|memory| memory.focused()).unwrap();
        self.ctx.read_response(focused).unwrap().rect
    }

    fn strip_top(&self) -> f32 {
        let strip = self.ctx.read_response(Id::unique("cleanup notice"));
        strip.unwrap().rect.top()
    }

    fn list(&mut self, path: &str) {
        let path = self.shown(path);
        self.app.reveal(&path);
        self.send(vec![]);
        self.press(Key::Space);
        assert!(self.app.cleanup_paths().contains(&path));
    }

    fn list_file_and_return(&mut self, path: &str) {
        self.press(Key::Escape);
        self.send(vec![]);
        self.list(path);
        self.review();
    }

    fn review(&mut self) {
        self.click("Review cleanup");
        assert!(self.app.is_reviewing());
        self.wait_until("the check never ends", |session| {
            !session.shows("Checking these items") && !session.shows("Checking what Nix")
        });
    }

    fn act(&mut self, button: &str) {
        self.hold(button, 1.6);
        self.wait_until("the action never ends", |session| {
            !session.app.is_cleaning()
        });
    }
}

#[test]
fn expanding_the_open_folder_keeps_its_cleanup_action_available() {
    let mut session = Session::with_files(&[
        ("Films/long", 9_000_000_000),
        ("Films/short", 2_000_000_000),
        ("notes", 1_000_000_000),
    ]);
    session.click("Cleanup · 0");
    assert!(!session.app.is_reviewing());
    let films = session.shown("Films");
    session.app.zoom_to(&films, session.time);
    session.wait(0.1);
    assert!(!session.shows("Add to cleanup list"));
    session.click("Details");
    assert!(session.shows("11.0 GB on disk"));
    session.click("Add to cleanup list");
    assert_eq!(session.app.cleanup_paths(), [films]);
    assert!(session.shows("Review cleanup, 11.0 GB"));
    session.click("Hide details");
    assert!(!session.shows("Remove from cleanup list"));
    session.click("Details");
    session.click("Remove from cleanup list");
    assert!(session.shows("Cleanup · 0"));
}

#[test]
fn an_item_goes_from_the_map_through_the_review_to_the_trash_and_back() {
    let mut session = Session::with_files(&[
        ("Films/long", 9_000_000_000),
        ("Films/short", 2_000_000_000),
        ("notes", 1_000_000_000),
    ]);
    assert!(session.shows("Cleanup · 0"));
    session.list("Films/long");
    assert!(session.shows("In cleanup list"));
    assert!(session.shows("Remove from cleanup list"));
    assert!(session.at("Films/long").exists());
    session.review();
    assert!(session.shows(&session.shown("Films/long")));
    assert!(session.shows("Your own files. Not recreated automatically."));

    session.hold("Hold to move 1 item to trash", 1.3);
    session.wait(1.0);
    session.press(Key::Enter);
    session.click("Hold to move 1 item to trash");
    assert!(!session.app.is_cleaning());
    assert!(session.at("Films/long").exists());

    session.act("Hold to move 1 item to trash");
    assert!(!session.at("Films/long").exists());
    assert!(session.at(TRASH).join("files/long").exists());
    assert!(session.shows("Moved 1 item to the trash. Empty it to free up to 9.0 GB."));
    assert!(session.shows("Empty trash"));
    assert!(session.app.cleanup_paths().is_empty());

    session.press(Key::Escape);
    session.send(vec![]);
    assert!(!session.app.is_reviewing());
    assert!(session.shows("Review trash, 9.0 GB"));
    let films = session.shown("Films");
    session.app.zoom_to(&films, session.time);
    session.wait(0.1);
    assert!(!session.shows("long"), "{:?}", session.texts());

    session.click("Review trash");
    session.wait_until("the check never ends", |session| {
        session.shows("Undo moving")
    });
    session.wait_until("the check never ends", |session| {
        session.shows("Hold to permanently delete 1 item")
    });
    session.click("Undo moving 1 item");
    session.wait_until("undo never ends", |session| !session.app.is_cleaning());
    assert!(session.at("Films/long").exists());
    assert!(session.shows("is back where it was."));
    session.press(Key::Escape);
    session.send(vec![]);
    assert!(session.shows("Cleanup · 0"));
    assert!(session.shows("long"));
}

#[test]
fn emptying_removes_the_trash_and_the_way_back() {
    let mut session = Session::with_files(&[
        ("film", 3_000_000_000),
        ("notes", 1_000_000_000),
        (".local/share/Trash/files/old", 2_000_000_000),
        (".local/share/Trash/info/old.trashinfo", 1_000),
    ]);
    assert!(session.shows("Review trash, 2.0 GB"));
    session.list("film");
    session.review();
    session.act("Hold to move 1 item to trash");
    assert!(session.shows("Undo moving 1 item"));
    session.act("Hold to permanently delete 2 items");
    assert!(session.shows("Emptied the trash."));
    assert!(!session.shows("Undo"));
    assert_eq!(
        fs::read_dir(session.at(TRASH).join("files"))
            .unwrap()
            .count(),
        0
    );
    assert_eq!(
        fs::read_dir(session.at(TRASH).join("info"))
            .unwrap()
            .count(),
        0
    );
    assert!(session.at("notes").exists());
    assert!(session.shows("The cleanup list and the trash are empty."));
    session.press(Key::Backspace);
    session.send(vec![]);
    assert!(session.shows("Cleanup · 0"));
}

#[test]
fn a_refused_or_changed_item_is_named_and_stays_while_the_rest_moves() {
    let mut session = Session::with_files(&[
        ("letter", 3_000_000_000),
        ("report", 2_000_000_000),
        ("gone", 1_000_000_000),
    ]);
    for path in ["letter", "report", "gone"] {
        session.list(path);
    }
    fs::remove_file(session.at("gone")).unwrap();
    session.review();
    assert!(session.shows("Stays where it is. It no longer exists."));
    fs::write(session.at("report"), "edited after the review").unwrap();
    session.act("Hold to move 2 items to trash");
    assert!(session.shows("Moved 1 item to the trash."));
    assert!(session.shows("It changed after you reviewed it."));
    assert!(!session.at("letter").exists());
    assert!(session.at("report").exists());
    let left = [session.shown("report"), session.shown("gone")];
    assert_eq!(session.app.cleanup_paths(), left);
}

#[test]
fn emptying_the_trash_does_not_approve_a_replacement_on_the_cleanup_list() {
    let mut session = Session::with_files(&[
        ("report", 2_000_000_000),
        (".local/share/Trash/files/old", 1_000_000_000),
    ]);
    session.list("report");
    session.review();
    let report = session.at("report");
    fs::rename(&report, session.at("original")).unwrap();
    fs::write(&report, "new work").unwrap();
    session.act("Hold to permanently delete 1 item");
    session.act("Hold to move 1 item to trash");
    assert_eq!(fs::read_to_string(&report).unwrap(), "new work");
    assert!(session.shows("It changed after you reviewed it."));
    session.press(Key::Escape);
    session.send(vec![]);
    session.review();
    session.act("Hold to move 1 item to trash");
    assert!(!report.exists());
}

#[test]
fn moving_a_file_does_not_approve_other_changes_in_the_trash() {
    let mut session = Session::with_files(&[
        ("report", 2_000_000_000),
        (".local/share/Trash/files/old", 1_000_000_000),
    ]);
    session.list("report");
    session.review();
    let files = session.at(TRASH).join("files");
    fs::rename(files.join("old"), files.join("renamed")).unwrap();
    fs::write(files.join("old"), "replacement").unwrap();
    session.act("Hold to move 1 item to trash");
    session.act("Hold to permanently delete 2 items");
    assert!(session.shows("It changed after you reviewed it."));
    assert_eq!(
        fs::read_to_string(files.join("old")).unwrap(),
        "replacement"
    );
    assert!(files.join("renamed").exists());
    assert!(!files.join("report").exists());
}

#[test]
fn the_review_names_even_the_smallest_item_before_emptying_the_trash() {
    let paths: Vec<_> = (1..=13)
        .map(|n| format!("{TRASH}/files/item-{n}"))
        .collect();
    let files: Vec<_> = paths
        .iter()
        .enumerate()
        .map(|(index, path)| (path.as_str(), (index as u64 + 1) * 1_000_000))
        .collect();
    let mut session = Session::with_files(&files);
    session.click("Review trash");
    session.wait_until("the trash was not checked", |session| {
        session.shows("Hold to permanently delete 13 items")
    });
    let smallest = session.shown(&paths[0]);
    let texts = session.texts();
    let (_, row) = texts.iter().find(|(text, _)| *text == smallest).unwrap();
    assert!(row.bottom() < session.position_of("Hold to permanently delete").y);
}
#[test]
fn refresh_keeps_the_queue_and_undo_but_not_old_moves_at_reused_paths() {
    let mut session = Session::with_files(&[
        ("Films/long", 9_000_000_000),
        ("letter", 3_000_000_000),
        ("notes", 1_000_000_000),
    ]);
    session.list("Films/long");
    session.list("letter");
    session.review();
    session.act("Hold to move 2 items");
    session.press(Key::Escape);
    session.send(vec![]);
    session.list("notes");
    session.click("Refresh");
    session.click("Refresh");
    assert!(!session.app.is_scanned());
    assert_eq!(session.app.cleanup_paths(), [session.shown("notes")]);
    session.review();
    assert!(session.shows("Ready when this scan finishes."));
    session.click("Refresh");
    session.hold("Hold to move 1 item", 1.7);
    assert!(session.at("notes").exists());
    fs::write(session.at("letter"), "replacement").unwrap();
    let files = [
        ("letter", 5_000_000_000),
        ("notes", 2_000_000_000),
        (".local/share/Trash/files/long", 9_000_000_000),
        (".local/share/Trash/files/letter", 3_000_000_000),
        (".local/share/Trash/info/long.trashinfo", 1_000_000),
    ];
    session.app.show_update(Update {
        limits: Some(Limits {
            reason: "The disk scanner isn't installed.".into(),
            unreadable_bytes: None,
            unreadable_folders: 1,
        }),
        ..session.found(&files, Progress::Finished)
    });
    session.wait(0.1);
    session.wait_until("review did not recheck", |s| {
        !s.shows("Checking these items")
    });
    assert!(session.shows("Limited scan."));
    assert!(session.shows("2.0 GB"));
    session.click("Refresh");
    assert!(session.app.is_scanned());
    session.click("Undo moving 2 items");
    session.wait_until("undo never ends", |s| !s.app.is_cleaning());
    assert_eq!(
        fs::read_to_string(session.at("letter")).unwrap(),
        "replacement"
    );
    assert!(session.at("Films/long").exists());
    session.press(Key::Escape);
    session.send(vec![]);
    assert_eq!(session.app.cleanup_paths(), [session.shown("notes")]);
    session.click("notes");
    session.click("Remove from cleanup list");
    assert!(session.shows("Review trash, 3.0 GB"));
    for (path, size) in [("letter", "5.0 GB"), ("Films/long", "9.0 GB")] {
        session.app.reveal(&session.shown(path));
        session.wait(0.1);
        assert_eq!(session.app.selected_item(), Some(session.shown(path)));
        assert!(session.shows(&format!("{size} on disk")));
    }
}

#[test]
fn nothing_can_be_removed_until_the_scan_finishes() {
    let files = [("letter", 3_000_000_000), ("notes", 1_000_000_000)];
    let mut session = Session::scanning(&files);
    session.list("letter");
    session.review();
    assert!(session.shows("Ready when this scan finishes."));
    session.hold("Hold to move 1 item to trash", 3.0);
    assert!(!session.app.is_cleaning());
    session
        .app
        .show_update(session.found(&files, Progress::Finished));
    session.send(vec![]);
    session.wait_until("the check never ends", |session| {
        !session.shows("Checking these items")
    });
    session.act("Hold to move 1 item to trash");
    assert!(!session.at("letter").exists());
}

#[test]
fn holding_anything_outside_the_review_screen_never_starts_an_action() {
    let files = [
        ("film", 3_000_000_000),
        ("Code/app/target", 2_000_000_000),
        (".local/share/Trash/files/old", 1_000_000_000),
    ];
    let mut names = Vec::new();
    for stop in 1.. {
        let mut session = Session::with_files(&files);
        session.list("film");
        for _ in 0..stop {
            session.press(Key::Tab);
        }
        let focused = session.ctx.memory(|memory| memory.focused());
        let first = names.first().copied().flatten();
        if stop > 1 && focused.map(|id: Id| id.value()) == first {
            break;
        }
        names.push(focused.map(|id| id.value()));
        for key in [Key::Space, Key::Enter] {
            session.key(key, true);
            session.wait(2.0);
            session.key(key, false);
            assert!(!session.app.is_cleaning());
        }
        for (path, _) in files {
            assert!(session.at(path).exists(), "{path} after stop {stop}");
        }
    }
    let (header, folders, map, tabs, rows, detail) = (7, 1, 1, 4, 3, 3);
    assert_eq!(names.len(), header + folders + map + tabs + rows + detail);
}

#[test]
fn the_whole_review_works_from_the_keyboard_and_shows_the_focus() {
    let mut session = Session::with_files(&[
        ("film", 3_000_000_000),
        ("letter", 1_000_000_000),
        (".local/share/Trash/files/old", 2_000_000_000),
    ]);
    session.list("film");
    session.list("letter");
    session.review();
    let has_ring = |session: &Session| {
        session.shapes.iter().any(|clipped| {
            matches!(&clipped.shape, Shape::Rect(rect)
                if rect.stroke.color == INK && rect.stroke.width >= 2.0)
        })
    };
    assert!(!has_ring(&session));
    let (back, keeps, trash, empty) = (1, 2, 1, 1);
    for stop in 0..back + keeps + trash + empty {
        session.press(Key::Tab);
        assert!(has_ring(&session), "stop {stop} is invisible");
    }
    for _ in 0..empty {
        session.ctx.memory_mut(|memory| {
            let focused = memory.focused().unwrap();
            memory.surrender_focus(focused);
        });
    }
    for _ in 0..back + 1 {
        session.press(Key::Tab);
    }
    session.press(Key::Space);
    session.send(vec![]);
    assert_eq!(session.app.cleanup_paths(), [session.shown("letter")]);
    session.press(Key::Tab);
    session.key(Key::Space, true);
    session.wait(1.6);
    session.key(Key::Space, false);
    session.wait_until("the action never ends", |session| {
        !session.app.is_cleaning()
    });
    assert!(!session.at("letter").exists());
    assert!(session.at("film").exists());
}

#[test]
fn a_joined_build_folder_is_shown_and_moved_whole() {
    let mut session = Session::with_files(&[
        ("Code/app/target/debug/binary", 3_000_000_000),
        ("Code/app/target/debug/library", 1_000_000_000),
        ("Code/app/Cargo.toml", 1_000),
        ("notes", 1_000_000),
    ]);
    session.list("Code/app/target/debug");
    session.review();
    let whole = session.shown("Code/app/target");
    assert!(session.texts().iter().any(|(text, _)| *text == whole));
    session.act("Hold to move 1 item to trash");
    assert!(!Path::new(&whole).exists());
    assert!(session.at(TRASH).join("files/target/debug/binary").exists());
    assert!(session.at("Code/app/Cargo.toml").exists());
    session.press(Key::Escape);
    session.send(vec![]);
    assert!(session.shows("Review trash, 4.0 GB"));
}

#[test]
fn an_item_only_partly_removed_is_not_offered_back() {
    let mut session = Session::with_files(&[
        ("project/thesis", 3_000_000_000),
        ("project/closed/notes", 2_000_000_000),
        ("letter", 1_000_000_000),
    ]);
    session.list("project");
    session.review();
    session.act("Hold to move 1 item to trash");
    let project = session.at(TRASH).join("files/project");
    let closed = project.join("closed");
    let subvolume = closed.join("subvolume");
    let created = Command::new("btrfs")
        .args(["subvolume", "create"])
        .arg(&subvolume)
        .output()
        .unwrap();
    assert!(created.status.success(), "{created:?}");
    fs::set_permissions(&closed, fs::Permissions::from_mode(0o000)).unwrap();
    session.act("Hold to permanently delete 1 item");
    assert!(!project.join("thesis").exists());
    assert!(subvolume.exists());
    assert!(session.shows("Removed only part of 1 item in the trash."));
    assert!(session.shows("Only part of it was removed, and that part can't come back."));
    assert!(session.shows("Not measured"));
    assert!(!session.shows("Undo"));
}

#[test]
fn an_item_that_cannot_come_back_does_not_block_undoing_earlier_moves() {
    let mut session = Session::with_files(&[("letter", 3_000_000_000), ("report", 2_000_000_000)]);
    for path in ["letter", "report"] {
        session.list(path);
        session.review();
        session.act("Hold to move 1 item to trash");
        session.press(Key::Escape);
        session.send(vec![]);
    }
    fs::write(session.at("report"), "new").unwrap();
    session.click("Review trash");
    for _ in 0..2 {
        session.wait_until("the check never ends", |session| {
            session.shows("Hold to permanently delete") && !session.shows("Checking these items")
        });
        session.click("Undo moving 1 item");
        session.wait_until("undo never ends", |session| !session.app.is_cleaning());
    }
    assert!(session.at("letter").exists());
    assert_eq!(fs::read_to_string(session.at("report")).unwrap(), "new");
    assert!(session.at(TRASH).join("files/report").exists());
    assert!(session.shows("Undo moving 1 item"));
}

#[test]
fn items_are_checked_again_when_the_scan_finishes_during_the_review() {
    let saved = [
        ("Code/app/target/debug/binary", 4_000_000_000),
        ("Code/app/Cargo.toml", 1_000),
    ];
    let mut session = Session::scanning(&saved);
    session.list("Code/app/target/debug");
    session.review();
    let whole = session.shown("Code/app/target");
    let is_whole = |session: &Session| session.texts().iter().any(|(text, _)| *text == whole);
    session.wait_until("the check never ends", is_whole);
    let release = "Code/app/target/release/binary";
    fs::create_dir_all(session.at(release).parent().unwrap()).unwrap();
    fs::write(session.at(release), "contents").unwrap();
    let finished = [saved[0], saved[1], (release, 6_000_000_000)];
    let update = session.found(&finished, Progress::Finished);
    session.app.show_update(update);
    session.send(vec![]);
    session.wait_until("the check never ends", |session| {
        !session.shows("Checking these items")
    });
    assert!(!is_whole(&session));
    assert!(session.shows("4.0 GB"));
    session.act("Hold to move 1 item to trash");
    assert!(!session.at("Code/app/target/debug").exists());
    assert!(session.at(release).exists());
}

#[test]
fn keeping_space_pressed_on_the_map_changes_the_list_once() {
    let mut session = Session::with_files(&[("letter", 3_000_000_000)]);
    let path = session.shown("letter");
    session.app.reveal(&path);
    session.send(vec![]);
    for _ in 0..4 {
        session.key(Key::Space, true);
        assert_eq!(session.app.cleanup_paths(), std::slice::from_ref(&path));
    }
}

struct FakeMachine(Mutex<FakeStore>);

struct FakeStore {
    generations: Vec<u32>,
    packages: Vec<String>,
    booted: Option<u32>,
    replaced: Option<u32>,
    refused: Option<&'static str>,
    held: Vec<&'static str>,
    is_unreadable: bool,
    is_stopped: bool,
    is_slow: bool,
    breaks_after_deleting: bool,
    commands: Vec<Vec<String>>,
}

impl FakeMachine {
    fn with_generations(count: u32) -> Arc<Self> {
        let systems = (1..=count).map(|number| format!("s{number}"));
        let others = ["library", "unused"].map(str::to_owned);
        Arc::new(Self(Mutex::new(FakeStore {
            generations: (1..=count).collect(),
            packages: systems.chain(others).collect(),
            booted: Some(count),
            replaced: None,
            refused: None,
            held: Vec::new(),
            is_unreadable: false,
            is_stopped: false,
            is_slow: false,
            breaks_after_deleting: false,
            commands: Vec::new(),
        })))
    }

    fn refuse(&self, program: Option<&'static str>) {
        self.0.lock().unwrap().refused = program;
    }

    fn commands(&self) -> Vec<String> {
        let store = self.0.lock().unwrap();
        store.commands.iter().map(|words| words.join(" ")).collect()
    }
}

impl Machine for FakeMachine {
    fn installed(&self) -> Result<Installed, String> {
        let store = self.0.lock().unwrap();
        if store.is_unreadable {
            return Err("Nix is busy.".into());
        }
        let library = store.packages.iter().position(|name| name == "library");
        let keeps = |name: &String| match name.as_str() {
            "s1" | "s2" => library.map(|library| library as u32).into_iter().collect(),
            _ => Vec::new(),
        };
        let newest = *store.generations.last().unwrap();
        let generation = |&number: &u32| InstalledGeneration {
            number,
            created: Timestamp::from_second(i64::from(number) * 86_400).unwrap(),
            system: if store.replaced == Some(number) {
                "different-system".into()
            } else {
                format!("s{number}")
            },
        };
        Ok(Installed {
            packages: Packages {
                keeps: store.packages.iter().map(keeps).collect(),
                names: store.packages.clone(),
            },
            generations: store.generations.iter().map(generation).collect(),
            current: Some(newest),
            running: Some(format!("s{newest}")),
            booted: store.booted.map(|number| format!("s{number}")),
            roots: store.held.iter().map(|&name| name.to_owned()).collect(),
        })
    }

    fn packages_on_disk(&self) -> io::Result<HashSet<String>> {
        Ok(self.0.lock().unwrap().packages.iter().cloned().collect())
    }

    fn run(&self, command: Command) -> Result<(), String> {
        while self.0.lock().unwrap().is_slow {
            thread::sleep(Duration::from_millis(1));
        }
        let mut store = self.0.lock().unwrap();
        let words = [command.get_program()]
            .into_iter()
            .chain(command.get_args());
        let words: Vec<_> = words
            .map(|word| word.to_str().unwrap().to_owned())
            .collect();
        store.commands.push(words.clone());
        if store
            .refused
            .is_some_and(|program| words[0].ends_with(program))
        {
            return Err("The password prompt was cancelled or refused.".into());
        }
        if words[0].ends_with("run0") {
            store.is_unreadable = store.breaks_after_deleting;
            store
                .generations
                .retain(|number| !words.contains(&number.to_string()));
        } else {
            let generations = store.generations.clone();
            let is_kept = |system: &str| {
                let number = system
                    .strip_prefix('s')
                    .and_then(|number| number.parse().ok());
                number.is_some_and(|number| generations.contains(&number))
            };
            let has_library = is_kept("s1") || is_kept("s2");
            let held = store.held.clone();
            store.packages.retain(|name| {
                is_kept(name) || held.contains(&name.as_str()) || name == "library" && has_library
            });
        }
        Ok(())
    }

    fn stop(&self) {
        self.0.lock().unwrap().is_stopped = true;
    }
}

const REMOVE_FIRST_TWO: &str = "/run/current-system/sw/bin/run0 --reset-timestamp --chdir=/ \
     /run/current-system/sw/bin/nix-env --profile /nix/var/nix/profiles/system \
     --delete-generations 2 1";
const COLLECT: &str = "/run/current-system/sw/bin/nix-store --gc";

#[test]
fn old_generations_go_from_the_nix_tab_through_the_review() {
    let machine = FakeMachine::with_generations(7);
    let mut session = Session::with_store(&machine);
    assert!(session.shows("Keep the newest 5, free 7.0 GB"));
    session.click("Add to cleanup list");
    assert!(session.shows("Remove from cleanup list"));
    session.review();
    for expected in [
        "Remove old Nix packages",
        "7.0 GB",
        "asks for your password",
        "2 generations, with the size each holds alone",
        "Generation 2",
        "Generation 1",
        "4 packages that nothing else uses",
        "/nix/store/library",
        "/nix/store/unused",
    ] {
        assert!(session.shows(expected), "{expected}: {:?}", session.texts());
    }
    assert!(!session.shows("Generation 3"));

    let button = "Hold to permanently remove 2 generations";
    session.hold(button, 1.3);
    session.press(Key::Enter);
    session.click(button);
    session.wait(1.0);
    assert!(!session.app.is_cleaning());
    assert!(machine.commands().is_empty());

    session.act(button);
    assert_eq!(machine.commands(), [REMOVE_FIRST_TWO, COLLECT]);
    assert!(session.shows("Removed 2 generations and 4 packages."));
    assert!(!session.shows("Remove old Nix packages"));
    session.press(Key::Escape);
    session.send(vec![]);
    assert!(session.shows("Cleanup · 0"));
    assert!(session.shows("in the Nix store · 5 system generations"));
    assert!(session.shows("Keep the newest 5, free 0 MB"));
    assert!(!session.shows("Add to cleanup list"));
    assert!(!session.shows("library"));
}

#[test]
fn a_cancelled_password_prompt_changes_nothing_and_can_be_tried_again() {
    let machine = FakeMachine::with_generations(7);
    let mut session = Session::with_store(&machine);
    session.click("Add to cleanup list");
    session.review();
    machine.refuse(Some("run0"));
    session.act("Hold to permanently remove 2 generations");
    assert_eq!(machine.commands(), [REMOVE_FIRST_TWO]);
    assert!(session.shows("Nothing was removed."));
    assert!(session.shows("The password prompt was cancelled or refused."));
    assert!(session.shows("4 packages that nothing else uses"));

    machine.refuse(Some("nix-store"));
    session.act("Hold to permanently remove 2 generations");
    assert!(session.shows("Removed 2 generations."));
    machine.refuse(None);
    session.act("Hold to permanently remove 4 packages");
    assert!(session.shows("Removed 4 packages."));
    assert_eq!(
        machine.commands()[1..],
        [REMOVE_FIRST_TWO, COLLECT, COLLECT]
    );
}

#[test]
fn nothing_is_removed_when_a_reviewed_generation_became_protected() {
    let machine = FakeMachine::with_generations(7);
    let mut session = Session::with_store(&machine);
    session.click("Add to cleanup list");
    session.review();
    machine.0.lock().unwrap().booted = Some(2);
    session.act("Hold to permanently remove 2 generations");
    assert!(machine.commands().is_empty());
    assert!(session.shows("The system generations changed after you reviewed them."));
    assert!(session.shows("Hold to permanently remove 1 generation"));
    assert!(!session.shows("Generation 2"));
}

#[test]
fn no_generation_is_removed_if_the_booted_system_cannot_be_identified() {
    let machine = FakeMachine::with_generations(7);
    let mut session = Session::with_store(&machine);
    session.click("Add to cleanup list");
    session.review();
    machine.0.lock().unwrap().booted = None;
    session.act("Hold to permanently remove 2 generations");
    assert!(machine.commands().is_empty());
    assert!(session.shows("couldn't identify the generations that must be kept"));
}

#[test]
fn a_generation_that_moved_into_the_newest_five_is_kept() {
    let machine = FakeMachine::with_generations(7);
    let mut session = Session::with_store(&machine);
    session.click("Add to cleanup list");
    session.review();
    machine.0.lock().unwrap().generations.retain(|&n| n != 4);
    session.act("Hold to permanently remove 2 generations");
    assert!(machine.commands().is_empty());
    assert!(session.shows("The system generations changed after you reviewed them."));
    assert!(session.shows("Hold to permanently remove 1 generation"));
}

#[test]
fn a_generation_with_the_same_number_and_date_but_a_different_system_is_not_removed() {
    let machine = FakeMachine::with_generations(7);
    let mut session = Session::with_store(&machine);
    session.click("Add to cleanup list");
    session.review();
    machine.0.lock().unwrap().replaced = Some(1);
    session.act("Hold to permanently remove 2 generations");
    assert!(machine.commands().is_empty());
    assert!(session.shows("The system generations changed after you reviewed them."));
}

#[test]
fn a_missing_reviewed_generation_stops_both_commands() {
    let machine = FakeMachine::with_generations(7);
    let mut session = Session::with_store(&machine);
    session.click("Add to cleanup list");
    session.review();
    machine.0.lock().unwrap().generations.retain(|&n| n != 1);
    session.act("Hold to permanently remove 2 generations");
    assert!(machine.commands().is_empty());
    assert!(session.shows("The system generations changed after you reviewed them."));
}

#[test]
fn collecting_without_removing_generations_still_requires_readable_records() {
    let machine = FakeMachine::with_generations(3);
    let mut session = Session::with_store(&machine);
    session.click("Add to cleanup list");
    session.review();
    machine.0.lock().unwrap().is_unreadable = true;
    session.act("Hold to permanently remove 1 package");
    assert!(machine.commands().is_empty());
    assert!(session.shows("Nix is busy."));
}
#[test]
fn unused_packages_can_go_while_every_generation_stays() {
    let machine = FakeMachine::with_generations(3);
    let mut session = Session::with_store(&machine);
    assert!(session.shows("Keep the newest 3, free 1.0 GB"));
    session.click("Add to cleanup list");
    session.review();
    assert!(!session.shows("password"));
    session.act("Hold to permanently remove 1 package");
    assert_eq!(machine.commands(), [COLLECT]);
    assert_eq!(machine.0.lock().unwrap().generations, [1, 2, 3]);
}

#[test]
fn the_review_counts_what_changed_in_the_store_since_the_scan() {
    let machine = FakeMachine::with_generations(3);
    let mut session = Session::with_store(&machine);
    session.click("Add to cleanup list");
    {
        let mut store = machine.0.lock().unwrap();
        store.packages.retain(|name| name != "unused");
        store.packages.extend(["fresh".into(), "newer".into()]);
        store.held = vec!["newer"];
    }
    session.review();
    assert!(!session.shows("/nix/store/unused"));
    assert!(session.shows("/nix/store/fresh"));
    assert!(session.shows("Not measured"));
    assert!(session.shows("At least 0 MB"));

    session.list_file_and_return("notes");
    machine.0.lock().unwrap().held.clear();
    session.act("Hold to move 1 item to trash");
    session.wait_until("the check never ends", |session| {
        session.shows("Hold to permanently remove 2 packages")
            && !session.shows("Checking what Nix")
    });
    assert!(session.shows("/nix/store/newer"));
    assert!(machine.commands().is_empty());
}

#[test]
fn a_file_cannot_be_moved_while_the_rest_of_the_review_is_still_being_checked() {
    let machine = FakeMachine::with_generations(7);
    let mut session = Session::with_store(&machine);
    session.click("Add to cleanup list");
    session.list("notes");
    let busy = machine.0.lock().unwrap();
    session.click("Review cleanup");
    session.wait_until("the file check never ends", |session| {
        session.shows("Checking what Nix") && !session.shows("Checking these items")
    });
    session.hold("Hold to move 1 item", 2.0);
    assert!(!session.app.is_cleaning());
    assert!(session.at("notes").exists());
    drop(busy);
    session.wait_until("Nix check never ends", |session| {
        !session.shows("Checking what Nix")
    });
    session.act("Hold to move 1 item");
    assert!(session.at(TRASH).join("files/notes").exists());
}

#[test]
fn unreadable_records_stop_the_removal_and_keep_the_figures() {
    let machine = FakeMachine::with_generations(7);
    let mut session = Session::with_store(&machine);
    session.click("Add to cleanup list");
    session.review();
    machine.0.lock().unwrap().is_unreadable = true;
    session.act("Hold to permanently remove 2 generations");
    assert!(machine.commands().is_empty());
    assert!(session.shows("Nothing was removed."));
    assert!(session.shows("Nix is busy."));
    assert!(!session.shows("Hold to permanently remove"));
    session.press(Key::Escape);
    session.send(vec![]);
    assert!(session.shows("Keep the newest 5, free 7.0 GB"));
}

#[test]
fn what_a_program_started_using_is_kept_and_no_longer_offered() {
    let machine = FakeMachine::with_generations(3);
    let mut session = Session::with_store(&machine);
    machine.0.lock().unwrap().held = vec!["s1"];
    assert!(session.shows("Potentially reclaimable"));
    session.click("Add to cleanup list");
    session.review();
    session.act("Hold to permanently remove 1 package");
    session.press(Key::Escape);
    session.send(vec![]);
    assert!(!session.shows("Potentially reclaimable"));
}

#[test]
fn closing_the_window_stops_the_machine() {
    let machine = FakeMachine::with_generations(3);
    let session = Session::with_store(&machine);
    assert!(!machine.0.lock().unwrap().is_stopped);
    drop(session);
    assert!(machine.0.lock().unwrap().is_stopped);
}

#[test]
fn a_running_removal_cannot_be_started_again_or_left() {
    let machine = FakeMachine::with_generations(7);
    let mut session = Session::with_store(&machine);
    session.click("Add to cleanup list");
    session.review();
    machine.0.lock().unwrap().is_slow = true;
    let button = "Hold to permanently remove 2 generations";
    session.hold(button, 1.6);
    assert!(session.app.is_cleaning());
    session.hold(button, 3.0);
    session.click("Back to map");
    session.press(Key::Escape);
    assert!(session.app.is_cleaning() && session.app.is_reviewing());
    machine.0.lock().unwrap().is_slow = false;
    session.wait_until("the action never ends", |session| {
        !session.app.is_cleaning()
    });
    session.wait(2.0);
    assert_eq!(machine.commands(), [REMOVE_FIRST_TWO, COLLECT]);
}

#[test]
fn removed_generations_are_reported_even_when_everything_after_fails() {
    let machine = FakeMachine::with_generations(7);
    let mut session = Session::with_store(&machine);
    session.click("Add to cleanup list");
    session.review();
    machine.0.lock().unwrap().breaks_after_deleting = true;
    machine.refuse(Some("nix-store"));
    session.act("Hold to permanently remove 2 generations");
    assert!(session.shows("Removed 2 generations."));
    session.press(Key::Escape);
    session.send(vec![]);
    assert!(session.shows("Nix is busy."));
    assert!(!session.shows("Generation 2"));
}

#[test]
fn leftover_files_of_the_store_can_be_collected_alone() {
    let machine = FakeMachine::with_generations(3);
    machine
        .0
        .lock()
        .unwrap()
        .packages
        .retain(|name| name != "unused");
    machine.0.lock().unwrap().packages.push(".links".into());
    let mut session = Session::with_store(&machine);
    session.click("Add to cleanup list");
    session.review();
    session.act("Hold to permanently remove leftover files");
    assert_eq!(machine.commands(), [COLLECT]);
    session.press(Key::Escape);
    session.send(vec![]);
    assert!(session.shows("Keep the newest 3, free 0 MB"));
}

const TRASH_FREES: &str = "Emptying the trash frees now";
const NIX_FREES: &str = "Removing old Nix packages frees now";
const MOVE_FREES: &str = "Moving to trash frees only after you empty it";

#[test]
fn estimates_separate_what_frees_now_from_later_and_leave_out_refused_items() {
    let machine = FakeMachine::with_generations(7);
    let files = [
        ("notes", 1_000_000_000),
        ("gone", 3_000_000_000),
        (".local/share/Trash/files/old", 2_000_000_000),
    ];
    let mut session = Session::with_store_and(&machine, &files);
    session.click("Add to cleanup list");
    session.list("notes");
    session.list("gone");
    fs::remove_file(session.at("gone")).unwrap();
    session.review();
    let amounts = |session: &Session| {
        [TRASH_FREES, NIX_FREES, MOVE_FREES].map(|label| session.estimate(label))
    };
    let some = |amount: &str| Some(amount.to_owned());
    let before = [some("2.0 GB"), some("7.0 GB"), some("Up to 1.0 GB")];
    assert_eq!(amounts(&session), before);

    session.act("Hold to move 1 item to trash");
    assert_eq!(amounts(&session), [some("3.0 GB"), some("7.0 GB"), None]);
    session.wait_until("the check never ends", |session| {
        !session.shows("Checking what Nix")
    });

    session.click("Undo moving 1 item");
    session.wait_until("undo never ends", |session| !session.app.is_cleaning());
    assert_eq!(amounts(&session), [some("2.0 GB"), some("7.0 GB"), None]);
    assert!(session.at("notes").exists());
    assert!(session.at(TRASH).join("files/old").exists());
    assert!(machine.commands().is_empty());
}

#[test]
fn the_result_and_undo_stay_in_view_on_a_long_review_without_covering_it() {
    let names: Vec<_> = (10..40).map(|number| format!("file-{number}")).collect();
    let files = names.iter().map(|name| (name.as_str(), 1_000_000_000));
    let files: Vec<_> = files.chain([("changed", 500_000_000)]).collect();
    let mut session = Session::with_files(&files);
    for (path, _) in &files {
        session.list(path);
    }
    session.size = Rect::from_min_max(Pos2::ZERO, pos2(720.0, 900.0));
    session.review();
    fs::write(session.at("changed"), "edited after the review").unwrap();
    session.scroll(-9_000.0);
    session.act("Hold to move 31 items to trash");
    session.wait(1.0);

    for scrolled in [9_000.0, -9_000.0] {
        session.scroll(scrolled);
        for wanted in ["Moved 30 items to the trash.", "Undo moving 30 items"] {
            assert!(session.visible(wanted).is_some(), "{wanted} at {scrolled}");
        }
    }
    assert_eq!(session.estimate(MOVE_FREES), None);
    assert!(session.shows("Stays where it is. It changed after you reviewed it."));
    let last = session
        .visible("Hold to permanently delete 30 items")
        .unwrap();
    assert!(last.bottom() < session.strip_top());

    session.click("Show why");
    session.wait(0.2);
    let reason = session
        .visible("It changed after you reviewed it.")
        .unwrap();
    assert!(reason.bottom() < session.strip_top());

    session.press(Key::Tab);
    let mut stops = 0;
    while session.ctx.memory(|memory| memory.focused()) != Some(Id::unique("undo")) {
        session.wait(1.0);
        let focused = session.focused();
        let is_in_strip = focused.top() >= session.strip_top();
        assert!(is_in_strip || focused.bottom() <= session.strip_top());
        assert!(session.size.contains_rect(focused), "{focused:?}");
        session.press(Key::Tab);
        stops += 1;
        assert!(stops < 20, "Undo is never reached");
    }
    session.press(Key::Space);
    session.wait_until("undo never ends", |session| !session.app.is_cleaning());
    assert!(names.iter().all(|name| session.at(name).exists()));
}

#[test]
fn shrinking_the_window_keeps_the_focused_control_in_view() {
    let names: Vec<_> = (10..40).map(|number| format!("file-{number}")).collect();
    let files: Vec<_> = names
        .iter()
        .map(|name| (name.as_str(), 1_000_000))
        .collect();
    let mut session = Session::with_files(&files);
    for name in &names {
        session.list(name);
    }
    session.review();
    for _ in 0..15 {
        session.press(Key::Tab);
    }
    session.wait(1.0);
    session.size = Rect::from_min_max(Pos2::ZERO, pos2(1440.0, 700.0));
    session.wait(1.0);
    assert!(session.size.contains_rect(session.focused()));
}

#[test]
fn undo_cannot_start_while_another_action_runs() {
    let machine = FakeMachine::with_generations(7);
    let mut session = Session::with_store(&machine);
    session.click("Add to cleanup list");
    session.list("notes");
    session.review();
    session.act("Hold to move 1 item to trash");
    session.wait_until("the check never ends", |session| {
        !session.shows("Checking what Nix")
    });
    machine.0.lock().unwrap().is_slow = true;
    session.hold("Hold to permanently remove 2 generations", 1.6);
    assert!(session.app.is_cleaning());
    session.click("Undo moving 1 item");
    for _ in 0..6 {
        session.press(Key::Tab);
        session.press(Key::Space);
        session.press(Key::Enter);
    }
    assert!(session.app.is_cleaning());
    assert!(session.shows("Removing 2 generations."));
    machine.0.lock().unwrap().is_slow = false;
    session.wait_until("the action never ends", |session| {
        !session.app.is_cleaning()
    });
    assert!(!session.at("notes").exists());
    assert_eq!(machine.commands(), [REMOVE_FIRST_TWO, COLLECT]);
}

#[test]
fn only_permanent_actions_on_the_review_are_red() {
    let red = Color32::from_rgb(0xff, 0x4a, 0x3d);
    let machine = FakeMachine::with_generations(7);
    let files = [
        ("notes", 1_000_000_000),
        (".local/share/Trash/files/old", 2_000_000_000),
    ];
    let mut session = Session::with_store_and(&machine, &files);
    session.click("Add to cleanup list");
    session.list("notes");
    session.review();
    for (button, held) in [
        ("Hold to move 1 item", INK),
        ("Hold to permanently delete 1 item", red),
        ("Hold to permanently remove 2 generations", red),
    ] {
        let position = session.position_of(button);
        session.pointer(position, true);
        session.wait(1.2);
        assert_eq!(session.fill_at(position), Some(held), "{button}");
        session.pointer(position, false);
        session.wait(0.1);
        assert_ne!(session.fill_at(position), Some(held), "{button}");
    }
    assert!(!session.app.is_cleaning());
}

#[test]
fn trash_that_could_not_be_emptied_leaves_the_estimate_until_the_review_reopens() {
    let mut session = Session::with_files(&[
        (".local/share/Trash/files/film", 5_000_000_000),
        (".local/share/Trash/files/report", 2_000_000_000),
    ]);
    session.click("Review trash");
    session.wait_until("the check never ends", |session| {
        session.shows("Hold to permanently delete 2 items")
    });
    assert_eq!(session.estimate(TRASH_FREES).unwrap(), "7.0 GB");
    let report = session.at(TRASH).join("files/report");
    fs::write(&report, "edited after the review").unwrap();
    session.act("Hold to permanently delete 2 items");
    assert_eq!(session.estimate(TRASH_FREES), None);
    session.hold("Hold to permanently delete 0 items", 1.6);
    assert!(!session.app.is_cleaning() && report.exists());

    session.press(Key::Escape);
    session.send(vec![]);
    session.click("Review trash");
    session.wait_until("the check never ends", |session| {
        session.shows("Hold to permanently delete 1 item")
    });
    assert_eq!(session.estimate(TRASH_FREES).unwrap(), "2.0 GB");
    session.act("Hold to permanently delete 1 item");
    assert!(!report.exists());
}

#[test]
fn trash_that_cannot_be_emptied_is_refused_before_anything_is_tried() {
    let mut session = Session::with_files(&[
        (".local/share/Trash/files/film", 5_000_000_000),
        (".local/share/Trash/files/disk/image", 2_000_000_000),
    ]);
    let created = Command::new("btrfs")
        .args(["subvolume", "create"])
        .arg(session.at(TRASH).join("files/disk/nested"))
        .output()
        .unwrap();
    assert!(created.status.success(), "{created:?}");
    session.click("Review trash");
    session.wait_until("the check never ends", |session| {
        session.shows("Hold to permanently delete 1 item")
    });
    assert_eq!(session.estimate(TRASH_FREES).unwrap(), "5.0 GB");
    assert!(session.shows("It is on, or holds, a mounted folder or nested subvolume."));
    session.act("Hold to permanently delete 1 item");
    assert!(session.shows("Removed 1 item from the trash."));
    assert!(session.at(TRASH).join("files/disk/image").exists());
}

#[test]
fn a_failed_move_says_how_to_try_again() {
    let mut session = Session::with_files(&[
        ("letter", 1_000_000_000),
        (".local/share/Trash/info/old.trashinfo", 1_000),
    ]);
    session.list("letter");
    session.review();
    let records = session.at(TRASH).join("info");
    fs::set_permissions(&records, fs::Permissions::from_mode(0o500)).unwrap();
    session.act("Hold to move 1 item to trash");
    fs::set_permissions(&records, fs::Permissions::from_mode(0o700)).unwrap();
    assert!(session.at("letter").exists());
    assert!(session.shows("Reopen the review to try again."));
    session.press(Key::Escape);
    session.send(vec![]);
    session.review();
    session.act("Hold to move 1 item to trash");
    assert!(!session.at("letter").exists());
}

#[test]
fn small_windows_still_show_the_reasons_and_keep_estimates_apart() {
    let mut session = Session::with_files(&[("film", 101_000_000_000), ("letter", 1_000_000_000)]);
    session.list("film");
    session.list("letter");
    session.review();
    session.size = Rect::from_min_max(Pos2::ZERO, pos2(340.0, 900.0));
    session.wait(0.5);
    let texts = session.texts();
    let area = |wanted: &str| texts.iter().find(|(text, _)| text.starts_with(wanted));
    let (_, label) = area(MOVE_FREES).unwrap();
    let (_, amount) = area("Up to 102 GB").unwrap();
    assert!(label.right() < amount.left(), "{label:?} {amount:?}");

    session.size = SIZE;
    session.wait(0.5);
    fs::write(session.at("letter"), "edited after the review").unwrap();
    session.act("Hold to move 2 items to trash");
    session.size = Rect::from_min_max(Pos2::ZERO, pos2(720.0, 440.0));
    session.wait(0.5);
    session.click("Show why");
    session.wait(0.5);
    let reason = session.visible("It changed after you reviewed it.");
    assert!(reason.unwrap().bottom() < session.strip_top());
}
