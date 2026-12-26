use std::{
    fs,
    process::Command,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use disktree::{
    app::App,
    scan::{Limits, Progress, Scan, Store, Update, Usage},
    tree::{Items, Kind, ROOT_ITEM, Tree},
};
use eframe::egui::{CentralPanel, Context, Frame, RawInput, Rect, Shape, pos2};

fn shown_text(app: &mut App, ctx: &Context) -> String {
    let input = || RawInput {
        screen_rect: Some(Rect::from_min_max(pos2(0.0, 0.0), pos2(1440.0, 900.0))),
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
            Shape::Text(text) => Some(text.galley.text().to_owned()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n");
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
    items.describe(other, Kind::System, false);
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
    }
}

fn nothing_saved() -> Store {
    Store::in_folder("/dev/null/disktree".into())
}

#[test]
fn without_the_scanner_the_window_says_what_it_cannot_see() {
    let ctx = Context::default();
    let mut app = App::scanning(&ctx, |_| idle_scan());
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
    let scan = Scan::start(command, nothing_saved(), || {});
    std::iter::from_fn(|| scan.wait())
        .find_map(|update| update.limits)
        .unwrap()
        .reason
}

#[test]
fn new_results_keep_the_open_folder_or_its_nearest_surviving_parent() {
    let ctx = Context::default();
    let mut app = App::scanning(&ctx, |_| idle_scan());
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
    let scan = Scan::start(command, nothing_saved(), || {});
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
    let scan = Scan::start(command, nothing_saved(), || {});
    let deadline = Instant::now() + Duration::from_secs(5);
    while !is_running("986.75") {
        assert!(Instant::now() < deadline, "the scanner never started");
        thread::sleep(Duration::from_millis(5));
    }
    drop(scan);
    assert!(!is_running("986.75"));
}

#[test]
fn a_refresh_leaves_the_users_place_alone() {
    let ctx = Context::default();
    let mut app = App::scanning(&ctx, |_| idle_scan());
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
