use std::{
    fs::{self, File},
    path::Path,
    process::Command,
    sync::mpsc::{self, Receiver},
    time::Duration,
};

use disktree::{
    changes::Comparison,
    nix::{Installed, Nix, Packages, Share},
    reclaim::Reclaim,
    scan::{Progress, Scan, Store, Update},
    tree::{Items, ROOT_ITEM, Tree},
};
use disktree_scanner::protocol::{Message, Record, Subvolume, TOP_LEVEL};
use jiff::{SignedDuration, Timestamp};
use tempfile::TempDir;

const FILE_BYTES: u64 = 4_000_000;

fn unread_packages() -> Result<Installed, String> {
    Err("nix-store failed: busy.".into())
}

fn plan(leaves: Vec<u32>) -> Message {
    Message::Plan(vec![Subvolume {
        id: TOP_LEVEL,
        place: None,
        leaves,
    }])
}

fn leaf(id: u32, inode: u64, name: &str) -> Message {
    let mut records = Vec::new();
    Record::Name {
        inode,
        parent: 256,
        name: name.as_bytes(),
    }
    .encode(&mut records);
    Record::Extent {
        inode,
        address: Some(inode * 4096),
        bytes: FILE_BYTES,
    }
    .encode(&mut records);
    Message::Leaf { id, records }
}

fn scanner_sending(folder: &Path, messages: &[Message], then: &str) -> Command {
    let path = folder.join("messages");
    let mut file = File::create(&path).unwrap();
    for message in messages {
        message.write(&mut file).unwrap();
    }
    let mut command = Command::new("sh");
    command
        .arg("-c")
        .arg(format!("cat \"$0\"; {then}"))
        .arg(path);
    command
}

fn complete_scanner(folder: &Path, file: &str) -> Command {
    let messages = [plan(vec![0]), leaf(0, 257, file), Message::Done];
    scanner_sending(folder, &messages, "true")
}

fn stuck_scanner(folder: &Path) -> Command {
    let messages = [plan(vec![0, 1]), leaf(0, 257, "partial")];
    scanner_sending(folder, &messages, "exec sleep 985.5")
}

fn until(scan: &Scan, is_wanted: impl Fn(&Update) -> bool) -> Update {
    std::iter::from_fn(|| scan.wait())
        .find(is_wanted)
        .expect("the scan ended first")
}

fn finish(folder: &TempDir, file: &str) -> Update {
    let store = Store::in_folder(folder.path().join("saved"));
    let scan = Scan::start(
        complete_scanner(folder.path(), file),
        store,
        unread_packages,
        None,
        || {},
    );
    until(&scan, |update| update.progress == Progress::Finished)
}

fn start_stuck(folder: &TempDir) -> (Scan, Receiver<()>) {
    let store = Store::in_folder(folder.path().join("saved"));
    let (alive, worker) = mpsc::channel::<()>();
    let scan = Scan::start(
        stuck_scanner(folder.path()),
        store,
        unread_packages,
        None,
        move || {
            let _ = &alive;
        },
    );
    (scan, worker)
}

fn has_partial_results(update: &Update) -> bool {
    update.progress == Progress::Scanning { share: Some(0.5) }
}

fn saved_file(folder: &TempDir) -> std::path::PathBuf {
    let mut saved = fs::read_dir(folder.path().join("saved")).unwrap();
    saved.next().unwrap().unwrap().path()
}

#[test]
fn the_next_launch_shows_the_saved_scan_until_the_refresh_is_complete() {
    let folder = tempfile::tempdir().unwrap();
    let first = finish(&folder, "first");
    assert_eq!(first.saved_on, None);

    let (scan, _worker) = start_stuck(&folder);
    let saved = until(&scan, |update| update.saved_on.is_some());
    let found = saved.tree.find("/first").unwrap();
    assert_eq!(saved.tree.node(found).bytes, FILE_BYTES);
    let refreshing = until(&scan, has_partial_results);
    assert!(refreshing.saved_on.is_some());
    assert!(refreshing.tree.find("/first").is_some());
    assert_eq!(refreshing.tree.find("/partial"), None);
    drop(scan);

    let second = finish(&folder, "second");
    assert!(second.tree.find("/second").is_some());
    assert_eq!(second.tree.find("/first"), None);
    assert_eq!(second.notice, None);
}

#[test]
fn a_scan_without_a_store_finishes_only_after_its_package_reader_stops() {
    use std::sync::atomic::{AtomicBool, Ordering};

    static DONE: AtomicBool = AtomicBool::new(false);
    let folder = tempfile::tempdir().unwrap();
    let scan = Scan::start(
        complete_scanner(folder.path(), "notes"),
        Store::in_folder(folder.path().join("saved")),
        || {
            std::thread::sleep(Duration::from_millis(100));
            DONE.store(true, Ordering::Release);
            unread_packages()
        },
        None,
        || {},
    );
    let finished = until(&scan, |update| update.progress == Progress::Finished);
    assert!(matches!(finished.nix, Nix::Absent));
    assert!(DONE.load(Ordering::Acquire));
}

#[test]
fn an_interrupted_refresh_keeps_the_saved_scan() {
    let folder = tempfile::tempdir().unwrap();
    finish(&folder, "first");
    let before = fs::read(saved_file(&folder)).unwrap();

    let (scan, worker) = start_stuck(&folder);
    until(&scan, has_partial_results);
    drop(scan);
    let ended = worker.recv_timeout(Duration::from_secs(20));
    assert_eq!(ended, Err(mpsc::RecvTimeoutError::Disconnected));
    assert_eq!(fs::read(saved_file(&folder)).unwrap(), before);
}

#[test]
fn a_damaged_saved_scan_is_reported_and_replaced() {
    let folder = tempfile::tempdir().unwrap();
    finish(&folder, "first");
    let mut bytes = fs::read(saved_file(&folder)).unwrap();
    *bytes.last_mut().unwrap() ^= 1;
    fs::write(saved_file(&folder), bytes).unwrap();

    let (scan, _worker) = start_stuck(&folder);
    let first_scan = until(&scan, has_partial_results);
    assert_eq!(first_scan.saved_on, None);
    assert!(first_scan.tree.find("/partial").is_some());
    let notice = first_scan.notice.unwrap();
    assert!(notice.contains("saved scan was damaged"), "{notice}");
    drop(scan);

    let replacement = finish(&folder, "second");
    let notice = replacement.notice.unwrap();
    assert!(notice.contains("saved scan was damaged"), "{notice}");
    assert_eq!(finish(&folder, "third").notice, None);
}

#[test]
fn a_scan_that_cannot_be_saved_says_so() {
    let folder = tempfile::tempdir().unwrap();
    fs::write(folder.path().join("saved"), "in the way").unwrap();
    let notice = finish(&folder, "first").notice.unwrap();
    assert!(notice.contains("couldn't be saved"), "{notice}");
}

#[test]
fn a_finished_scan_is_compared_with_one_at_least_a_day_old() {
    let folder = tempfile::tempdir().unwrap();
    assert!(matches!(
        finish(&folder, "kept").comparison,
        Comparison::Missing
    ));
    let store = Store::in_folder(folder.path().join("saved"));
    let mut items = Items::default();
    items.add(ROOT_ITEM, "kept", FILE_BYTES);
    items.add(ROOT_ITEM, "gone", 9_000_000);
    let two_days_ago = Timestamp::now() - SignedDuration::from_hours(48);
    let earlier = Tree::new(&items, &[]);
    store.save(&earlier, two_days_ago, None).unwrap();

    let (scan, _worker) = start_stuck(&folder);
    let refreshing = until(&scan, has_partial_results);
    assert!(matches!(refreshing.comparison, Comparison::Pending));
    drop(scan);

    for _ in 0..2 {
        let Comparison::Found(changes) = finish(&folder, "kept").comparison else {
            panic!("the older scan wasn't used");
        };
        assert_eq!(changes.since.as_second(), two_days_ago.as_second());
        let gone = changes.listed.iter().find(|change| change.name == "gone");
        assert_eq!(gone.unwrap().size.describe(), "−9 MB");
        assert!(changes.listed.iter().all(|change| change.name != "kept"));
    }
}

fn store_scanner(folder: &Path) -> Command {
    let mut records = Vec::new();
    for (inode, parent, name) in [
        (257, 256, "nix"),
        (258, 257, "store"),
        (259, 257, "var"),
        (260, 258, "abc-used"),
        (261, 258, "def-unused"),
    ] {
        let name = name.as_bytes();
        Record::Name {
            inode,
            parent,
            name,
        }
        .encode(&mut records);
        if inode > 258 {
            Record::Extent {
                inode,
                address: Some(inode * 4096),
                bytes: FILE_BYTES,
            }
            .encode(&mut records);
        }
    }
    let messages = [
        plan(vec![0]),
        Message::Leaf { id: 0, records },
        Message::Done,
    ];
    scanner_sending(folder, &messages, "true")
}

fn one_used_package() -> Result<Installed, String> {
    Ok(Installed {
        packages: Packages {
            names: vec!["abc-used".into(), "def-unused".into()],
            keeps: vec![vec![], vec![0]],
        },
        generations: Vec::new(),
        current: None,
        running: None,
        booted: None,
        roots: vec!["abc-used".into()],
    })
}

#[test]
fn a_finished_scan_knows_what_nix_no_longer_uses_and_saves_it() {
    let folder = tempfile::tempdir().unwrap();
    let start = |installed| {
        let store = Store::in_folder(folder.path().join("saved"));
        Scan::start(store_scanner(folder.path()), store, installed, None, || {})
    };
    let finished = |scan: &Scan| until(scan, |update| update.progress == Progress::Finished);

    let update = finished(&start(one_used_package));
    let Nix::Found(store) = update.nix else {
        panic!("the store wasn't found");
    };
    assert_eq!(store.share(Share::Elsewhere), FILE_BYTES);
    assert_eq!(store.freed(2), FILE_BYTES);

    let scan = start(unread_packages);
    let saved = until(&scan, |update| update.saved_on.is_some());
    assert!(matches!(saved.nix, Nix::Pending));
    let unused = saved.tree.find("/nix/store/def-unused").unwrap();
    let used = saved.tree.find("/nix/store/abc-used").unwrap();
    let reclaim = |node| saved.tree.node(node).reclaim;
    assert_eq!(reclaim(unused), Some(Reclaim::UnusedPackages));
    assert_eq!(reclaim(used), None);
    let Nix::Unknown(reason) = finished(&scan).nix else {
        panic!("the failure wasn't reported");
    };
    assert_eq!(reason, "nix-store failed: busy.");
}
