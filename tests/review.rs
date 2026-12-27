use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use disktree::{
    app::App,
    changes::Comparison,
    cleanup::Home,
    motion::Motion,
    nix::Nix,
    reclaim,
    scan::{Progress, Scan, Store, Update, Usage},
    tree::{Contents, Items, ROOT_ITEM, Tree},
};
use eframe::egui::{
    CentralPanel, Color32, Context, Event, Frame, Id, Key, Modifiers, PointerButton, Pos2,
    RawInput, Rect, Shape, epaint::ClippedShape, pos2,
};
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
        let start = |_| {
            let mut idle = Command::new("sleep");
            idle.arg("985.5");
            let nothing_saved = Store::in_folder("/dev/null/disktree".into());
            let scan = Scan::start(idle, nothing_saved, || Err(String::new()), || {});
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
            shapes: Vec::new(),
            _folder: folder,
        };
        let progress = Progress::Scanning { share: None };
        session.app.show_update(session.found(files, progress));
        session.wait(0.1);
        session
    }

    fn found(&self, files: &[(&str, u64)], progress: Progress) -> Update {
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
            screen_rect: Some(SIZE),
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

    fn list(&mut self, path: &str) {
        let path = self.shown(path);
        self.app.reveal(&path);
        self.send(vec![]);
        self.press(Key::Space);
        assert!(self.app.cleanup_paths().contains(&path));
    }

    fn review(&mut self) {
        self.click("Review cleanup");
        assert!(self.app.is_reviewing());
        self.wait_until("the check never ends", |session| {
            !session.shows("Checking these items")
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
fn an_item_goes_from_the_map_through_the_review_to_the_trash_and_back() {
    let mut session = Session::with_files(&[
        ("Films/long", 9_000_000_000),
        ("Films/short", 2_000_000_000),
        ("notes", 1_000_000_000),
    ]);
    assert!(session.shows("Cleanup list is empty"));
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
    assert!(session.shows("Cleanup list is empty"));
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
    assert!(session.shows("Cleanup list is empty"));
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
    let (header, folders, map, tabs, rows, detail) = (1, 1, 1, 4, 3, 1);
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
