use std::{
    fs,
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use disktree::{
    app::App,
    changes::{Changes, Comparison},
    nix::{Installed, Nix},
    scan::{Limits, Progress, Scan, Store, Update, Usage},
    tree::{Items, Kind, ROOT_ITEM, Tree},
};
use disktree_scanner::protocol::{Message, Subvolume, TOP_LEVEL};
use eframe::egui::{
    CentralPanel, Context, Event, Frame, Id, Key, Modifiers, PointerButton, RawInput, Rect, Shape,
    pos2,
};

fn shown_text(app: &mut App, ctx: &Context) -> String {
    let texts = shown_texts(app, ctx, 1440.0);
    let texts: Vec<_> = texts.into_iter().map(|(text, _)| text).collect();
    texts.join("\n")
}

fn shown_texts(app: &mut App, ctx: &Context, width: f32) -> Vec<(String, Rect)> {
    let input = || RawInput {
        screen_rect: Some(Rect::from_min_max(pos2(0.0, 0.0), pos2(width, 900.0))),
        ..Default::default()
    };
    let mut draw = || {
        ctx.run_ui(input(), |ui| {
            CentralPanel::default()
                .frame(Frame::NONE)
                .show(ui, |ui| app.draw(ui));
        })
    };
    draw().drop_without_applying_deltas();
    let output = draw();
    let text = output
        .shapes
        .iter()
        .filter_map(|clipped| match &clipped.shape {
            Shape::Text(text) => {
                let rect = Rect::from_min_size(text.pos, text.galley.size());
                Some((text.galley.text().to_owned(), rect))
            }
            _ => None,
        })
        .collect();
    output.drop_without_applying_deltas();
    text
}

fn update(folders: &[&str], progress: Progress, limits: Option<Limits>) -> Update {
    let mut items = Items::default();
    for &folder in folders {
        let folder = items.add(ROOT_ITEM, folder, 0);
        items.add(folder, "file", 60_000_000_000);
        items.add(folder, "other file", 20_000_000_000);
    }
    let other = items.add(ROOT_ITEM, "Other", 5_000_000_000);
    items.describe(other, Kind::System, None);
    Update {
        tree: Arc::new(Tree::new(&items, &[])),
        saved_on: None,
        usage: Usage {
            capacity: 900_000_000_000,
            used: 200_000_000_000,
            data: None,
            free: 690_000_000_000,
        },
        progress,
        limits,
        notice: None,
        comparison: Comparison::Pending,
        nix: Nix::Pending,
    }
}

fn no_packages() -> Result<Installed, String> {
    Err("The store wasn't read.".into())
}

fn nothing_saved() -> Store {
    Store::in_folder("/dev/null/disktree".into())
}

#[test]
fn without_the_scanner_the_window_says_what_it_cannot_see() {
    let ctx = Context::default();
    let mut app = App::scanning(&ctx, |_, _| idle_scan());
    let limits = Limits {
        reason: "The disk scanner isn't installed.".into(),
        unreadable_folders: 37,
        unreadable_bytes: Some(12_000_000_000),
    };
    app.show_update(update(&["srv"], Progress::Finished, Some(limits.clone())));
    let text = shown_text(&mut app, &ctx);
    assert!(
        text.contains(
            "Limited scan. The disk scanner isn't installed. \
             Sizes are before compression. 37 folders couldn't be read."
        ),
        "{text}"
    );
    assert!(text.contains("Unreadable\nat least 12.0 GB"), "{text}");

    let limits = Limits {
        unreadable_bytes: None,
        ..limits
    };
    app.show_update(update(&["srv"], Progress::Finished, Some(limits)));
    let text = shown_text(&mut app, &ctx);
    assert!(text.contains("Unreadable\n37 folders"), "{text}");
}

#[test]
fn a_missing_scanner_starts_the_limited_scan() {
    let command = Command::new("/nonexistent/disktree-scan");
    assert_eq!(
        fallback_reason(command),
        "The disk scanner isn't installed."
    );
}

#[test]
fn a_scanner_that_fails_midway_starts_the_limited_scan() {
    let mut failing = Command::new("printf");
    failing.arg(r"\004\004\000\000\000busy");
    assert_eq!(fallback_reason(failing), "The disk scanner stopped: busy.");
    let silent = Command::new("true");
    assert_eq!(
        fallback_reason(silent),
        "The disk scanner stopped before it finished."
    );
}

fn fallback_reason(command: Command) -> String {
    let scan = Scan::start(command, nothing_saved(), no_packages, None, || {});
    std::iter::from_fn(|| scan.wait())
        .find_map(|update| update.limits)
        .unwrap()
        .reason
}

#[test]
fn new_results_keep_the_open_folder_or_its_nearest_surviving_parent() {
    let ctx = Context::default();
    let mut app = App::scanning(&ctx, |_, _| idle_scan());
    app.show_update(update(&["srv", "var"], Progress::Finished, None));
    app.zoom_to("/var", 0.0);
    app.show_update(update(
        &["srv"],
        Progress::Scanning { share: Some(0.5) },
        None,
    ));
    assert_eq!(app.open_folder(), "/");
    app.show_update(update(&["srv", "var"], Progress::Finished, None));
    assert_eq!(app.open_folder(), "/var");
    app.show_update(update(&["srv"], Progress::Finished, None));
    assert_eq!(app.open_folder(), "/");
    assert!(shown_text(&mut app, &ctx).contains("Up to date"));
}

fn idle_scan() -> Scan {
    let mut command = Command::new("sleep");
    command.arg("987.25");
    let scan = Scan::start(command, nothing_saved(), no_packages, None, || {});
    scan.wait();
    scan
}

fn is_running(argument: &str) -> bool {
    fs::read_dir("/proc").unwrap().flatten().any(|process| {
        fs::read(process.path().join("cmdline"))
            .is_ok_and(|line| line == format!("sleep\0{argument}\0").as_bytes())
    })
}

#[test]
fn closing_the_window_stops_the_scanner() {
    let mut command = Command::new("sleep");
    command.arg("986.75");
    let scan = Scan::start(command, nothing_saved(), no_packages, None, || {});
    let deadline = Instant::now() + Duration::from_secs(5);
    while !is_running("986.75") {
        assert!(Instant::now() < deadline, "the scanner never started");
        thread::sleep(Duration::from_millis(5));
    }
    drop(scan);
    assert!(!is_running("986.75"));
}

#[test]
fn refresh_runs_one_worker_keeps_the_map_and_stops_on_close() {
    let ctx = Context::default();
    let starts = Arc::new(AtomicUsize::new(0));
    let count = starts.clone();
    let mut plan = Vec::new();
    Message::Plan(vec![Subvolume {
        id: TOP_LEVEL,
        place: None,
        leaves: vec![0, 1],
    }])
    .write(&mut plan)
    .unwrap();
    Message::Leaf {
        id: 0,
        records: Vec::new(),
    }
    .write(&mut plan)
    .unwrap();
    let folder = tempfile::tempdir().unwrap();
    let messages = folder.path().join("plan");
    fs::write(&messages, plan).unwrap();
    let mut app = App::scanning(&ctx, move |previous, notify| {
        if count.fetch_add(1, Ordering::Relaxed) == 0 {
            return idle_scan();
        }
        let mut command = Command::new("sh");
        command
            .arg("-c")
            .arg("cat \"$0\"; exec sleep 983.25")
            .arg(&messages);
        Scan::start(command, nothing_saved(), no_packages, previous, notify)
    })
    .with_motion(disktree::motion::Motion::reduced());
    app.show_update(update(&["srv", "var"], Progress::Finished, None));
    app.zoom_to("/var", 0.0);
    app.reveal("/var/file");
    let click_refresh = |app: &mut App| {
        let pos = shown_texts(app, &ctx, 720.0)
            .into_iter()
            .find(|(text, _)| text == "Refresh")
            .unwrap()
            .1
            .center();
        for pressed in [true, false] {
            let input = RawInput {
                events: vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    },
                ],
                ..Default::default()
            };
            ctx.run_ui(input, |ui| {
                CentralPanel::default()
                    .frame(Frame::NONE)
                    .show(ui, |ui| app.draw(ui));
            })
            .drop_without_applying_deltas();
        }
    };
    click_refresh(&mut app);
    click_refresh(&mut app);
    assert_eq!(starts.load(Ordering::Relaxed), 2);
    let deadline = Instant::now() + Duration::from_secs(5);
    while !shown_text(&mut app, &ctx).contains("Refreshing 50%") {
        assert!(Instant::now() < deadline, "no progress");
        thread::sleep(Duration::from_millis(10));
    }
    assert!(is_running("983.25"));
    assert_eq!(app.open_folder(), "/var");
    assert_eq!(app.selected_item().as_deref(), Some("/var/file"));
    drop(app);
    assert!(!is_running("983.25"));
}

#[test]
fn a_refresh_leaves_the_users_place_alone() {
    let ctx = Context::default();
    let mut app = App::scanning(&ctx, |_, _| idle_scan());
    let saved = update(&["srv", "var"], Progress::Scanning { share: None }, None);
    let tree = saved.tree.clone();
    let saved_on = Some("2020-12-19T12:00:00Z".parse().unwrap());
    app.show_update(Update { saved_on, ..saved });
    app.zoom_to("/var", 0.0);
    app.show_update(Update {
        tree,
        saved_on,
        ..update(&[], Progress::Scanning { share: Some(0.4) }, None)
    });
    assert_eq!(app.open_folder(), "/var");
    let text = shown_text(&mut app, &ctx);
    assert!(text.contains("From 19 Dec 2020, refreshing 40%"), "{text}");
    app.show_update(update(&["srv", "var"], Progress::Finished, None));
    assert_eq!(app.open_folder(), "/var");
    assert!(shown_text(&mut app, &ctx).contains("Up to date"));
}

#[test]
fn a_refresh_keeps_the_selection_or_its_nearest_surviving_parent() {
    let ctx = Context::default();
    let mut app = App::scanning(&ctx, |_, _| idle_scan());
    let finished = |folders: &[&str]| update(folders, Progress::Finished, None);
    app.show_update(finished(&["srv", "var"]));
    shown_text(&mut app, &ctx);
    app.reveal("/var/file");
    assert_eq!(app.open_folder(), "/");
    app.show_update(finished(&["etc", "srv", "var"]));
    assert_eq!(app.selected_item().as_deref(), Some("/var/file"));

    let halfway = Progress::Scanning { share: Some(0.5) };
    app.show_update(update(&["srv"], halfway, None));
    assert_eq!(app.selected_item(), None);
    app.show_update(finished(&["srv", "var"]));
    assert_eq!(app.selected_item().as_deref(), Some("/var/file"));

    let mut items = Items::default();
    let folder = items.add(ROOT_ITEM, "var", 0);
    items.add(folder, "other file", 20_000_000_000);
    items.add(ROOT_ITEM, "srv", 1_000_000_000);
    app.show_update(Update {
        tree: Arc::new(Tree::new(&items, &[])),
        ..finished(&[])
    });
    assert_eq!(app.open_folder(), "/");
    assert_eq!(app.selected_item().as_deref(), Some("/var"));
}

#[test]
fn replacing_the_scan_cannot_redirect_a_search_to_the_next_match() {
    let ctx = Context::default();
    let mut app = App::sample(&ctx);
    app.show_update(update(&["srv", "var"], Progress::Finished, None));
    let send = |app: &mut App, event| {
        let input = RawInput {
            events: vec![event],
            ..Default::default()
        };
        ctx.run_ui(input, |ui| app.draw(ui))
            .drop_without_applying_deltas();
    };
    let press = |key, modifiers| Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    };
    send(&mut app, press(Key::F, Modifiers::CTRL));
    send(&mut app, Event::Text("other file".into()));
    assert!(shown_text(&mut app, &ctx).contains("/srv/other file"));
    app.show_update(update(&["var"], Progress::Finished, None));
    send(&mut app, press(Key::Enter, Modifiers::NONE));
    let text = shown_text(&mut app, &ctx);
    assert!(!text.contains("/srv/other file"));
    assert!(text.contains("/var/other file"));
    assert_eq!(app.selected_item(), None);
    send(&mut app, press(Key::ArrowDown, Modifiers::NONE));
    send(&mut app, press(Key::Enter, Modifiers::NONE));
    assert_eq!(app.selected_item().as_deref(), Some("/var/other file"));
}

#[test]
fn store_results_keep_the_hash_in_the_path_and_other_has_no_file_actions() {
    let ctx = Context::default();
    let mut app = App::sample(&ctx);
    let mut items = Items::default();
    let store = items.add(ROOT_ITEM, "nix/store", 0);
    let name = "0123456789abcdfghijklmnpqrsvwxyz-firefox-145";
    items.add(store, name, 1_000_000);
    items.add(ROOT_ITEM, "Other", 2_000_000);
    app.show_update(Update {
        tree: Arc::new(Tree::new(&items, &[])),
        ..update(&[], Progress::Finished, None)
    });
    let input = RawInput {
        events: vec![
            Event::Key {
                key: Key::F,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::CTRL,
            },
            Event::Text("FIREFOX".into()),
        ],
        ..Default::default()
    };
    ctx.run_ui(input, |ui| app.draw(ui))
        .drop_without_applying_deltas();
    let text = shown_text(&mut app, &ctx);
    assert!(text.lines().any(|line| line == "firefox-145"), "{text}");
    assert!(text.contains(&format!("/nix/store/{name}")));

    let mut app = App::sample(&ctx);
    app.show_update(update(&["srv"], Progress::Finished, None));
    app.reveal("/Other");
    let text = shown_text(&mut app, &ctx);
    assert_eq!(app.selected_item().as_deref(), Some("/Other"));
    assert!(!text.contains("Copy path") && !text.contains("Open containing folder"));
}

#[test]
fn a_nearly_full_disk_shows_megabytes_and_the_used_percentage() {
    let ctx = Context::default();
    let mut app = App::sample(&ctx);
    let mut scan = update(&["srv"], Progress::Finished, None);
    scan.usage.free = 400_000_000;
    scan.usage.used = scan.usage.capacity - scan.usage.free;
    app.show_update(scan);
    let text = shown_text(&mut app, &ctx);
    assert!(text.starts_with("400 MB\nfree\n"), "{text}");
    assert!(text.contains("99.96% used"), "{text}");
    assert!(text.contains("of 900 GB"), "{text}");
}

#[test]
fn header_text_never_overlaps_or_leaves_the_window() {
    let ctx = Context::default();
    let mut app = App::scanning(&ctx, |_, _| idle_scan());
    app.show_update(Update {
        saved_on: Some("2020-12-19T12:00:00Z".parse().unwrap()),
        notice: Some("The previous scan could not be saved. ".repeat(4)),
        ..update(&["srv"], Progress::Scanning { share: Some(0.4) }, None)
    });
    for width in (360..1500).step_by(35) {
        let width = width as f32;
        let texts = shown_texts(&mut app, &ctx, width);
        let end = texts
            .iter()
            .position(|(text, _)| text == "Whole disk")
            .unwrap();
        let header = &texts[..end];
        assert!(header.len() > 8);
        for (index, (text, rect)) in header.iter().enumerate() {
            assert!(rect.right() <= width, "{text} leaves a width of {width}");
            for (other, other_rect) in &header[index + 1..] {
                let shared = rect.shrink(1.5).intersect(other_rect.shrink(1.5));
                assert!(!shared.is_positive(), "{text} and {other} in {width}");
            }
        }
    }
}

#[test]
fn a_long_selection_and_wrapped_notices_leave_room_for_the_map_and_list() {
    let ctx = Context::default();
    let mut app = App::sample(&ctx);
    let folder = "long-project-name-".repeat(12);
    let scan = update(&[&folder], Progress::Scanning { share: Some(0.5) }, None);
    app.show_update(Update {
        notice: Some("Could not save the previous scan. ".repeat(12)),
        ..scan
    });
    let path = format!("/{folder}/file");
    app.reveal(&path);
    for width in [720.0, 1440.0] {
        let texts = shown_texts(&mut app, &ctx, width);
        let detail = ctx.read_response(Id::unique("detail")).unwrap().rect;
        let map = ctx.read_response(Id::unique("map")).unwrap().rect;
        let row = ctx.read_response(Id::unique(("largest", &path))).unwrap();
        let (_, full_path) = texts
            .iter()
            .find(|(text, rect)| text == &path && detail.contains_rect(*rect))
            .unwrap();
        assert!(full_path.height() > 30.0);
        assert!(row.interact_rect.height() > 0.0);
        assert!(row.interact_rect.bottom() <= detail.top());
        assert!(!map.intersects(detail));
        assert!(map.height() > 180.0);
    }
}

#[test]
fn short_notices_take_only_the_height_they_need() {
    let ctx = Context::default();
    let mut app = App::sample(&ctx);
    app.show_update(Update {
        notice: Some("This scan couldn't be saved.".into()),
        ..update(&["srv"], Progress::Finished, None)
    });
    for width in [720.0, 1440.0] {
        let texts = shown_texts(&mut app, &ctx, width);
        let bottom_of = |wanted: &str| {
            let (_, rect) = texts.iter().find(|(text, _)| text == wanted).unwrap();
            rect.bottom()
        };
        let gap = bottom_of("Whole disk") - bottom_of("This scan couldn't be saved.");
        assert!(gap < 60.0, "{gap} at {width}");
    }
}

#[test]
fn selecting_during_the_first_scan_keeps_the_view_there() {
    let ctx = Context::default();
    let mut app = App::scanning(&ctx, |_, _| idle_scan());
    let scanning = |folders: &[&str]| update(folders, Progress::Scanning { share: None }, None);
    app.show_update(scanning(&["srv", "var"]));
    shown_text(&mut app, &ctx);
    app.reveal("/var/file");
    let home = disktree::scan::home();
    let home = home.to_str().unwrap().trim_start_matches('/');
    app.show_update(scanning(&["srv", "var", home]));
    assert_eq!(app.open_folder(), "/");
    assert_eq!(app.selected_item().as_deref(), Some("/var/file"));
}

#[test]
fn the_changed_tab_says_why_it_is_empty_until_there_is_a_comparison() {
    let ctx = Context::default();
    let mut app = App::scanning(&ctx, |_, _| idle_scan());
    app.show_update(update(&["srv"], Progress::Scanning { share: None }, None));
    shown_text(&mut app, &ctx);
    app.show_changed(0.0);
    let text = shown_text(&mut app, &ctx);
    assert!(text.contains("Ready when this scan finishes."), "{text}");

    let missing = |limits| Update {
        comparison: Comparison::Missing,
        ..update(&["srv"], Progress::Finished, limits)
    };
    app.show_update(missing(None));
    let text = shown_text(&mut app, &ctx);
    assert!(text.contains("needs a full scan"), "{text}");
    let limits = Limits {
        reason: String::new(),
        unreadable_folders: 0,
        unreadable_bytes: None,
    };
    app.show_update(missing(Some(limits)));
    let text = shown_text(&mut app, &ctx);
    assert!(text.contains("needs another limited scan"), "{text}");

    let old = update(&["srv", "var"], Progress::Finished, None).tree;
    let new = update(&["srv"], Progress::Finished, None);
    let since = "2020-12-19T12:00:00Z".parse().unwrap();
    app.show_update(Update {
        comparison: Comparison::Found(Changes::between(&old, &new.tree, since)),
        ..new
    });
    let text = shown_text(&mut app, &ctx);
    let list = "−80.0 GB\nSince the scan from 19 Dec 2020";
    assert!(text.contains(list), "{text}");
    assert!(text.contains("Deleted from"), "{text}");
}

#[test]
fn the_reclaim_tab_says_whether_an_empty_list_is_final() {
    let ctx = Context::default();
    let mut app = App::scanning(&ctx, |_, _| idle_scan());
    app.show_update(update(&["srv"], Progress::Scanning { share: None }, None));
    shown_text(&mut app, &ctx);
    app.show_reclaim(0.0);
    let text = shown_text(&mut app, &ctx);
    assert!(text.contains("Nothing found yet."), "{text}");
    app.show_update(update(&["srv"], Progress::Finished, None));
    let text = shown_text(&mut app, &ctx);
    assert!(text.contains("Nothing to reclaim"), "{text}");
}

#[test]
fn the_nix_tab_says_why_it_is_empty() {
    let ctx = Context::default();
    let mut app = App::scanning(&ctx, |_, _| idle_scan());
    app.show_update(update(&["srv"], Progress::Scanning { share: None }, None));
    shown_text(&mut app, &ctx);
    app.show_nix(0.0);
    assert_eq!(app.open_folder(), "/");
    for (nix, expected) in [
        (Nix::Pending, "Ready when this scan finishes."),
        (Nix::Absent, "This disk has no Nix store."),
        (
            Nix::Unknown("nix-store failed: busy.".into()),
            "nix-store failed: busy.",
        ),
    ] {
        app.show_update(Update {
            nix,
            ..update(&["srv"], Progress::Finished, None)
        });
        let text = shown_text(&mut app, &ctx);
        assert!(text.contains(expected), "{text}");
        assert!(!text.contains("Keep the newest"), "{text}");
    }
}
