use std::{
    env, fs,
    io::ErrorKind,
    os::unix::fs::{PermissionsExt, symlink},
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, SystemTime},
};

use disktree::cleanup::{Home, Moved, Problem, Refusal, Reviewed, Skipped};
use tempfile::TempDir;

const PRIVATE_FOLDER: &str = "DISKTREE_TEST_FOLDER";
const TRASH: &str = ".local/share/Trash";

struct Place {
    root: PathBuf,
    home: Home,
}

impl Place {
    fn in_folder(root: &Path) -> Self {
        let home = root.join("home");
        fs::create_dir_all(home.join(".local/share")).unwrap();
        fs::create_dir_all(root.join("outside")).unwrap();
        Self {
            root: root.into(),
            home: Home::at(home),
        }
    }

    fn at(&self, path: &str) -> PathBuf {
        self.home.folder.join(path)
    }

    fn outside(&self, path: &str) -> PathBuf {
        self.root.join("outside").join(path)
    }

    fn file(&self, path: &str) -> PathBuf {
        write(self.at(path), path)
    }

    fn folder(&self, path: &str) -> PathBuf {
        let path = self.at(path);
        fs::create_dir_all(&path).unwrap();
        path
    }

    fn subvolume(&self, path: &str) -> PathBuf {
        let path = self.at(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        run(Command::new("btrfs")
            .args(["subvolume", "create"])
            .arg(&path));
        path
    }

    fn mount(&self, source: &Path, path: &str) -> PathBuf {
        let path = self.folder(path);
        run(Command::new("mount").arg("--bind").arg(source).arg(&path));
        path
    }

    fn review(&self, path: impl AsRef<Path>) -> Reviewed {
        let path = path.as_ref();
        self.home
            .review(path)
            .unwrap_or_else(|problem| panic!("{path:?} was refused: {problem:?}"))
    }

    fn refusal(&self, path: impl AsRef<Path>) -> Refusal {
        let path = path.as_ref();
        match self.home.review(path) {
            Err(Problem::Refused(refusal)) => refusal,
            other => panic!("{path:?} wasn't refused: {other:?}"),
        }
    }

    fn trash(&self, path: &Path) {
        let moved = self.home.move_to_trash(&[self.review(path)]);
        assert_trashed(&moved, path);
    }

    fn in_trash(&self) -> Vec<String> {
        names_in(&self.at(TRASH).join("files"))
    }

    fn trash_records(&self) -> Vec<String> {
        names_in(&self.at(TRASH).join("info"))
    }
}

fn temporary() -> (TempDir, Place) {
    let folder = tempfile::tempdir().unwrap();
    let place = Place::in_folder(folder.path());
    (folder, place)
}

fn with_private_mounts(test: &str, check: impl FnOnce(&Place)) {
    if let Some(folder) = env::var_os(PRIVATE_FOLDER) {
        return check(&Place::in_folder(Path::new(&folder)));
    }
    let folder = tempfile::tempdir().unwrap();
    let output = Command::new("unshare")
        .args(["--user", "--map-root-user", "--mount"])
        .arg(env::current_exe().unwrap())
        .args(["--exact", test, "--include-ignored"])
        .env(PRIVATE_FOLDER, folder.path())
        .output()
        .unwrap();
    let report = String::from_utf8_lossy(&output.stdout);
    assert!(report.contains("1 passed"), "{report}");
}

fn run(command: &mut Command) {
    let output = command.output().unwrap();
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{command:?}: {errors}");
}

fn write(path: PathBuf, contents: &str) -> PathBuf {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, contents).unwrap();
    path
}

fn read(path: impl AsRef<Path>) -> String {
    fs::read_to_string(path).unwrap()
}

fn is_present(path: &Path) -> bool {
    path.symlink_metadata().is_ok()
}

fn names_in(folder: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut names: Vec<_> = entries
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

fn set_edited(path: &Path, seconds_ago: u64) {
    let time = SystemTime::now() - Duration::from_secs(seconds_ago);
    fs::File::open(path).unwrap().set_modified(time).unwrap();
}

fn allow_changes(folder: &Path, is_allowed: bool) {
    let mode = if is_allowed { 0o755 } else { 0o555 };
    fs::set_permissions(folder, fs::Permissions::from_mode(mode)).unwrap();
}

fn assert_trashed(moved: &Moved, path: &Path) {
    let is_listed = moved.trashed.iter().any(|item| item.original == path);
    assert!(is_listed, "{path:?} isn't listed as moved: {moved:?}");
    assert!(!is_present(path), "{path:?} is still there");
}

fn problem_with<'a>(skipped: &'a [Skipped], path: &Path) -> &'a Problem {
    let found = skipped.iter().find(|item| item.path == path);
    let found = found.unwrap_or_else(|| panic!("{path:?} wasn't named: {skipped:?}"));
    &found.problem
}

#[test]
fn a_reviewed_item_moves_to_the_trash_with_a_record_of_where_it_was() {
    let (_folder, place) = temporary();
    let letter = place.file("Documents/letter");
    let app_settings = place.file(".config/old-app/settings");
    place.trash(&letter);
    place.trash(app_settings.parent().unwrap());
    assert_eq!(place.in_trash(), ["letter", "old-app"]);
    assert_eq!(
        place.trash_records(),
        ["letter.trashinfo", "old-app.trashinfo"]
    );
    let files = place.at(TRASH).join("files");
    assert_eq!(read(files.join("letter")), "Documents/letter");
    assert_eq!(
        read(files.join("old-app/settings")),
        ".config/old-app/settings"
    );
}

#[test]
fn anything_outside_the_home_folder_is_refused() {
    let (_folder, place) = temporary();
    let outside = write(place.outside("file"), "");
    let similar_name = write(place.root.join("home-backup/file"), "");
    let by_detour = place.at("../outside/file");
    for path in [outside, similar_name, by_detour] {
        let refusal = place.refusal(&path);
        assert!(matches!(refusal, Refusal::OutsideHome), "{refusal:?}");
    }
}

#[test]
fn the_home_folder_itself_is_refused() {
    let (_folder, place) = temporary();
    place.folder("Documents");
    for path in ["", ".", "Documents/.."] {
        let refusal = place.refusal(place.at(path));
        assert!(matches!(refusal, Refusal::Protected), "{refusal:?}");
    }
}

#[test]
fn the_settings_app_data_and_key_folders_are_refused() {
    let (_folder, place) = temporary();
    for path in [".config", ".local", ".local/share", ".ssh", ".gnupg"] {
        let refusal = place.refusal(place.folder(path));
        assert!(matches!(refusal, Refusal::Protected), "{refusal:?}");
    }
}

#[test]
fn everything_inside_the_key_folders_is_refused() {
    let (_folder, place) = temporary();
    for path in [".ssh/id_ed25519", ".gnupg/private-keys-v1.d/key"] {
        let key = place.file(path);
        for path in [key.parent().unwrap(), &key] {
            let refusal = place.refusal(path);
            assert!(matches!(refusal, Refusal::Protected), "{refusal:?}");
        }
    }
}

#[test]
fn the_trash_folder_and_everything_in_it_are_refused() {
    let (_folder, place) = temporary();
    let trashed = place.file(&format!("{TRASH}/files/old"));
    for path in [place.at(TRASH), place.at(TRASH).join("files"), trashed] {
        let refusal = place.refusal(path);
        assert!(matches!(refusal, Refusal::Protected), "{refusal:?}");
    }
}

#[test]
fn a_nested_subvolume_what_is_in_it_and_every_folder_around_it_are_refused() {
    let (_folder, place) = temporary();
    let subvolume = place.subvolume("Projects/deep/subvolume");
    let inside = place.file("Projects/deep/subvolume/file");
    for path in [subvolume, inside, place.at("Projects")] {
        let refusal = place.refusal(path);
        assert!(matches!(refusal, Refusal::AnotherFilesystem), "{refusal:?}");
    }
}

#[test]
fn a_mounted_folder_what_is_in_it_and_every_folder_around_it_are_refused() {
    let test = "a_mounted_folder_what_is_in_it_and_every_folder_around_it_are_refused";
    with_private_mounts(test, |place| {
        write(place.outside("file"), "");
        let mounted = place.mount(&place.outside(""), "Projects/deep/mounted");
        for path in [mounted.clone(), mounted.join("file"), place.at("Projects")] {
            let refusal = place.refusal(path);
            assert!(matches!(refusal, Refusal::AnotherFilesystem), "{refusal:?}");
        }
    });
}

#[test]
fn an_item_reached_through_a_link_is_refused() {
    let (_folder, place) = temporary();
    write(place.outside("file"), "");
    symlink(place.outside(""), place.at("shortcut")).unwrap();
    let refusal = place.refusal(place.at("shortcut/file"));
    assert!(matches!(refusal, Refusal::BehindLink), "{refusal:?}");
}

#[test]
fn a_folder_that_gained_a_nested_subvolume_after_the_review_is_refused() {
    let (_folder, place) = temporary();
    let projects = place.folder("Projects/deep").parent().unwrap().to_owned();
    let letter = place.file("letter");
    let reviewed = [place.review(&projects), place.review(&letter)];
    place.subvolume("Projects/deep/subvolume");
    let moved = place.home.move_to_trash(&reviewed);
    let problem = problem_with(&moved.skipped, &projects);
    assert!(
        matches!(problem, Problem::Refused(Refusal::AnotherFilesystem)),
        "{problem:?}"
    );
    assert!(is_present(&place.at("Projects/deep/subvolume")));
    assert_trashed(&moved, &letter);
}

#[test]
fn trashing_a_link_moves_the_link_and_leaves_what_it_points_to() {
    let (_folder, place) = temporary();
    let target = write(place.outside("file"), "kept");
    let to_file = place.at("to-file");
    let to_folder = place.at("to-folder");
    symlink(&target, &to_file).unwrap();
    symlink(place.outside(""), &to_folder).unwrap();
    place.trash(&to_file);
    place.trash(&to_folder);
    assert_eq!(read(&target), "kept");
    let trashed = place.at(TRASH).join("files/to-folder");
    assert_eq!(fs::read_link(trashed).unwrap(), place.outside(""));
}

#[test]
fn an_item_replaced_since_the_review_is_skipped_and_named_while_the_rest_moves() {
    let (_folder, place) = temporary();
    let same_name = place.file("same-name");
    let now_a_link = place.file("now-a-link");
    let letter = place.file("letter");
    set_edited(&same_name, 60);
    let reviewed = [&same_name, &now_a_link, &letter].map(|path| place.review(path));

    let replacement = write(place.at("replacement"), "new work");
    let edited = same_name.metadata().unwrap().modified().unwrap();
    let file = fs::File::open(&replacement).unwrap();
    file.set_modified(edited).unwrap();
    fs::rename(&replacement, &same_name).unwrap();
    let target = write(place.outside("file"), "kept");
    fs::remove_file(&now_a_link).unwrap();
    symlink(&target, &now_a_link).unwrap();

    let moved = place.home.move_to_trash(&reviewed);
    for path in [&same_name, &now_a_link] {
        let problem = problem_with(&moved.skipped, path);
        assert!(matches!(problem, Problem::Changed), "{problem:?}");
    }
    assert_eq!(read(&same_name), "new work");
    assert_eq!(read(&now_a_link), "kept");
    assert_trashed(&moved, &letter);
}

#[test]
fn an_item_edited_since_the_review_is_skipped_and_named_while_the_rest_moves() {
    let (_folder, place) = temporary();
    let report = place.file("report");
    let download = place.folder("download");
    let letter = place.file("letter");
    set_edited(&report, 60);
    set_edited(&download, 60);
    let reviewed = [&report, &download, &letter].map(|path| place.review(path));
    fs::write(&report, "edited").unwrap();
    let arrived = place.file("download/arrived");

    let moved = place.home.move_to_trash(&reviewed);
    for path in [&report, &download] {
        let problem = problem_with(&moved.skipped, path);
        assert!(matches!(problem, Problem::Changed), "{problem:?}");
    }
    assert_eq!(read(&report), "edited");
    assert!(is_present(&arrived));
    assert_trashed(&moved, &letter);
}

#[test]
fn an_item_gone_since_the_review_is_named_while_the_rest_moves() {
    let (_folder, place) = temporary();
    let report = place.file("report");
    let letter = place.file("letter");
    let reviewed = [&report, &letter].map(|path| place.review(path));
    fs::remove_file(&report).unwrap();
    let moved = place.home.move_to_trash(&reviewed);
    let problem = problem_with(&moved.skipped, &report);
    assert!(matches!(problem, Problem::Gone), "{problem:?}");
    assert_trashed(&moved, &letter);
}

#[test]
fn a_folder_swapped_for_a_link_since_the_review_never_leads_outside_home() {
    let (_folder, place) = temporary();
    let report = place.file("Downloads/report");
    let outside = place.outside("report");
    fs::hard_link(&report, &outside).unwrap();
    let reviewed = [place.review(&report)];
    fs::rename(place.at("Downloads"), place.at("Downloads-moved")).unwrap();
    symlink(place.outside(""), place.at("Downloads")).unwrap();

    let moved = place.home.move_to_trash(&reviewed);
    let problem = problem_with(&moved.skipped, &report);
    assert!(
        matches!(problem, Problem::Refused(Refusal::BehindLink)),
        "{problem:?}"
    );
    assert!(is_present(&outside));
}

#[test]
fn replacing_home_with_a_link_cannot_redirect_cleanup_or_the_trash() {
    let (_folder, place) = temporary();
    let letter = place.file("letter");
    let reviewed = [place.review(&letter)];
    let outside = place.outside("letter");
    fs::hard_link(&letter, &outside).unwrap();
    fs::rename(&place.home.folder, place.root.join("moved")).unwrap();
    symlink(place.outside(""), &place.home.folder).unwrap();
    let moved = place.home.move_to_trash(&reviewed);
    assert!(moved.trashed.is_empty());
    assert_eq!(read(outside), "letter");
    assert!(!place.outside(TRASH).exists());
    assert!(place.home.review_trash().is_err());
}

#[test]
fn undo_does_not_restore_an_item_edited_in_the_trash() {
    let (_folder, place) = temporary();
    let letter = place.file("letter");
    set_edited(&letter, 60);
    let moved = place.home.move_to_trash(&[place.review(&letter)]);
    let trashed = place.at(TRASH).join("files/letter");
    fs::write(&trashed, "edited").unwrap();
    let skipped = place.home.undo(&moved.trashed);
    assert!(matches!(problem_with(&skipped, &letter), Problem::Changed));
    assert!(!letter.exists());
    assert_eq!(read(trashed), "edited");
    assert_eq!(place.trash_records(), ["letter.trashinfo"]);
}
#[test]
fn a_failed_move_leaves_the_item_in_place_and_says_why_while_the_rest_moves() {
    let (_folder, place) = temporary();
    let locked = place.file("locked/file");
    let letter = place.file("letter");
    let reviewed = [&locked, &letter].map(|path| place.review(path));
    allow_changes(&place.at("locked"), false);
    let moved = place.home.move_to_trash(&reviewed);
    allow_changes(&place.at("locked"), true);
    let problem = problem_with(&moved.skipped, &locked);
    assert!(
        matches!(problem, Problem::Failed(error) if error.kind() == ErrorKind::PermissionDenied),
        "{problem:?}"
    );
    assert_eq!(read(&locked), "locked/file");
    assert_trashed(&moved, &letter);
    assert_eq!(place.trash_records(), ["letter.trashinfo"]);
}

#[test]
fn a_trash_on_another_subvolume_is_never_filled_by_copying_and_deleting() {
    let (_folder, place) = temporary();
    let letter = place.file("letter");
    place.subvolume(TRASH);
    let moved = place.home.move_to_trash(&[place.review(&letter)]);
    let problem = problem_with(&moved.skipped, &letter);
    assert!(
        matches!(problem, Problem::Failed(error) if error.kind() == ErrorKind::CrossesDevices),
        "{problem:?}"
    );
    assert_eq!(read(&letter), "letter");
    assert!(place.in_trash().is_empty());
    assert!(place.trash_records().is_empty());
}

#[test]
fn a_trash_folder_that_is_really_a_link_is_neither_filled_nor_emptied() {
    let (_folder, place) = temporary();
    let letter = place.file("letter");
    let kept = write(place.outside("files/kept"), "kept");
    write(place.outside("info/kept.trashinfo"), "");
    symlink(place.outside(""), place.at(TRASH)).unwrap();
    let moved = place.home.move_to_trash(&[place.review(&letter)]);
    let problem = problem_with(&moved.skipped, &letter);
    assert!(matches!(problem, Problem::Failed(_)), "{problem:?}");
    assert!(is_present(&letter));
    assert!(place.home.review_trash().is_err());
    assert_eq!(names_in(&place.outside("files")), ["kept"]);
    assert!(is_present(&kept));
}

#[test]
fn an_item_never_replaces_another_of_the_same_name_in_the_trash() {
    let (_folder, place) = temporary();
    let first = place.file("one/notes");
    let second = place.file("two/notes");
    place.trash(&first);
    place.trash(&second);
    let files = place.at(TRASH).join("files");
    let mut contents: Vec<_> = place
        .in_trash()
        .iter()
        .map(|name| read(files.join(name)))
        .collect();
    contents.sort();
    assert_eq!(contents, ["one/notes", "two/notes"]);
    assert_eq!(place.trash_records().len(), 2);
}

#[test]
fn undo_puts_items_back_but_never_over_something_newer() {
    let (_folder, place) = temporary();
    let letter = place.file("letter");
    let report = place.file("report");
    let reviewed = [&letter, &report].map(|path| place.review(path));
    let moved = place.home.move_to_trash(&reviewed);
    write(report.clone(), "newer");
    let skipped = place.home.undo(&moved.trashed);
    assert_eq!(read(&letter), "letter");
    let problem = problem_with(&skipped, &report);
    assert!(
        matches!(problem, Problem::Failed(error) if error.kind() == ErrorKind::AlreadyExists),
        "{problem:?}"
    );
    assert_eq!(read(&report), "newer");
    assert_eq!(read(place.at(TRASH).join("files/report")), "report");
    assert_eq!(place.trash_records(), ["report.trashinfo"]);
}

#[test]
fn emptying_the_trash_removes_links_but_not_what_they_point_to() {
    let (_folder, place) = temporary();
    let target = write(place.outside("file"), "kept");
    let shortcut = place.at("shortcut");
    symlink(place.outside(""), &shortcut).unwrap();
    let folder = place.folder("folder");
    symlink(place.outside(""), folder.join("shortcut")).unwrap();
    place.trash(&shortcut);
    place.trash(&folder);
    let skipped = place.home.empty_trash(&place.home.review_trash().unwrap());
    assert!(skipped.is_empty(), "{skipped:?}");
    assert!(place.in_trash().is_empty());
    assert!(place.trash_records().is_empty());
    assert_eq!(read(&target), "kept");
}

#[test]
fn emptying_the_trash_only_removes_what_was_reviewed() {
    let (_folder, place) = temporary();
    let letter = place.file("letter");
    let report = place.file("report");
    place.trash(&letter);
    place.trash(&report);
    let reviewed = place.home.review_trash().unwrap();
    let late = place.file("late");
    place.trash(&late);
    let in_trash = place.at(TRASH).join("files/report");
    let replacement = write(place.at("replacement"), "swapped in");
    fs::rename(replacement, &in_trash).unwrap();

    let skipped = place.home.empty_trash(&reviewed);
    let problem = problem_with(&skipped, &in_trash);
    assert!(matches!(problem, Problem::Changed), "{problem:?}");
    assert_eq!(place.in_trash(), ["late", "report"]);
    assert_eq!(
        place.trash_records(),
        ["late.trashinfo", "report.trashinfo"]
    );
    assert_eq!(read(in_trash), "swapped in");
}

#[test]
fn emptying_the_trash_leaves_a_mounted_folder_inside_it_alone() {
    let test = "emptying_the_trash_leaves_a_mounted_folder_inside_it_alone";
    with_private_mounts(test, |place| {
        let kept = write(place.outside("file"), "kept");
        let project = place.folder("project/mounted").parent().unwrap().to_owned();
        let letter = place.file("letter");
        place.trash(&project);
        place.trash(&letter);
        let reviewed = place.home.review_trash().unwrap();
        let in_trash = format!("{TRASH}/files/project");
        place.mount(&place.outside(""), &format!("{in_trash}/mounted"));
        let skipped = place.home.empty_trash(&reviewed);
        let problem = problem_with(&skipped, &place.at(&in_trash));
        assert!(
            matches!(problem, Problem::Refused(Refusal::AnotherFilesystem)),
            "{problem:?}"
        );
        assert_eq!(read(&kept), "kept");
        assert_eq!(place.in_trash(), ["project"]);
    });
}
