use std::{
    ffi::OsStr,
    fs,
    os::unix::{
        ffi::OsStrExt,
        fs::{PermissionsExt, symlink},
    },
    path::{Path, PathBuf},
    process::Command,
};

use disktree::cleanup::{Home, Moved, Problem, Refusal};
use tempfile::TempDir;

const TRASH: &str = ".local/share/Trash";

fn home() -> (TempDir, Home) {
    let folder = tempfile::tempdir().unwrap();
    let home = Home::at(folder.path().into());
    (folder, home)
}

fn file(home: &Home, path: impl AsRef<Path>) -> PathBuf {
    let path = home.folder.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, "contents").unwrap();
    path
}

fn trash(home: &Home, path: &Path) -> Moved {
    let moved = home.move_to_trash(&[home.review(path).unwrap()]);
    assert!(moved.skipped.is_empty(), "{moved:?}");
    moved
}

fn set_mode(path: &Path, mode: u32) {
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

#[test]
fn emptying_the_trash_removes_read_only_folders_without_touching_what_they_link_to() {
    let (_folder, home) = home();
    let module = file(&home, "go/pkg/mod/example@v1/deep/source.go");
    let kept = file(&home, "kept/file");
    let deep = module.parent().unwrap();
    symlink(kept.parent().unwrap(), deep.join("link")).unwrap();
    set_mode(kept.parent().unwrap(), 0o555);
    set_mode(&module, 0o444);
    set_mode(deep, 0o555);
    set_mode(deep.parent().unwrap(), 0o555);
    trash(&home, &home.folder.join("go/pkg/mod"));
    let skipped = home.empty_trash(&home.review_trash().unwrap());
    assert!(skipped.is_empty(), "{skipped:?}");
    assert!(home.review_trash().unwrap().is_empty());
    assert!(kept.exists());
    let mode = kept.parent().unwrap().metadata().unwrap().permissions();
    assert_eq!(mode.mode() & 0o777, 0o555);
    set_mode(kept.parent().unwrap(), 0o755);
}

#[test]
fn emptying_the_trash_removes_folders_their_owner_closed() {
    let (_folder, home) = home();
    for (name, mode) in [("closed", 0o000), ("listable", 0o400)] {
        let path = file(
            &home,
            Path::new(TRASH).join("files").join(name).join("in/file"),
        );
        set_mode(path.parent().unwrap(), mode);
        set_mode(path.parent().unwrap().parent().unwrap(), mode);
    }
    let skipped = home.empty_trash(&home.review_trash().unwrap());
    assert!(skipped.is_empty(), "{skipped:?}");
    assert!(home.review_trash().unwrap().is_empty());
}

#[test]
fn a_record_holds_the_escaped_path_and_the_local_time() {
    let (_folder, home) = home();
    let name = OsStr::from_bytes(b"50% \xff \xc3\xa9\n.txt");
    let odd = file(&home, Path::new("Some folder").join(name));
    let moved = trash(&home, &odd);
    let mut record_name = moved.trashed[0].name.clone();
    record_name.push(".trashinfo");
    let record = home.folder.join(TRASH).join("info").join(record_name);
    let record = fs::read_to_string(record).unwrap();
    let lines: Vec<_> = record.lines().collect();
    let folder = home.folder.to_str().unwrap();
    let path = format!("Path={folder}/Some%20folder/50%25%20%FF%20%C3%A9%0A.txt");
    assert_eq!(lines[..2], ["[Trash Info]", &path]);
    let date = lines[2].strip_prefix("DeletionDate=").unwrap();
    assert!(date.parse::<jiff::civil::DateTime>().is_ok(), "{date}");
    assert_eq!(date.len(), "2026-12-26T12:00:00".len());
}

#[test]
fn names_as_long_as_the_file_system_allows_are_trashed_and_come_back() {
    let (_folder, home) = home();
    let name = "é".repeat(127);
    let first = file(&home, Path::new("one").join(&name));
    let second = file(&home, Path::new("two").join(&name));
    let mut trashed = trash(&home, &first).trashed;
    trashed.extend(trash(&home, &second).trashed);
    assert_ne!(trashed[0].name, trashed[1].name);
    assert!(trashed.iter().all(|item| item.name.to_str().is_some()));
    let skipped = home.undo(&trashed);
    assert!(skipped.is_empty(), "{skipped:?}");
    assert!(first.exists() && second.exists());
}

#[test]
fn a_name_that_is_not_valid_text_is_found_unless_two_look_the_same() {
    let (_folder, home) = home();
    let first = file(&home, OsStr::from_bytes(b"photos \xff/image"));
    let shown = first.to_string_lossy().into_owned();
    assert_eq!(home.locate(&shown).unwrap(), first);
    let plain = file(&home, "plain");
    assert_eq!(home.locate(plain.to_str().unwrap()).unwrap(), plain);
    file(&home, OsStr::from_bytes(b"photos \xfe/image"));
    let problem = home.locate(&shown).unwrap_err();
    assert!(matches!(problem, Problem::UnclearName), "{problem:?}");
}

#[test]
fn undo_says_when_the_folder_an_item_was_in_is_gone() {
    let (_folder, home) = home();
    let letter = file(&home, "folder/letter");
    let moved = trash(&home, &letter);
    fs::remove_dir(letter.parent().unwrap()).unwrap();
    let skipped = home.undo(&moved.trashed);
    assert!(matches!(skipped[0].problem, Problem::FolderGone));
    assert!(home.folder.join(TRASH).join("files/letter").exists());
}

#[test]
fn a_subvolume_lying_in_the_trash_is_left_alone() {
    let (_folder, home) = home();
    file(&home, Path::new(TRASH).join("files/old"));
    let subvolume = home.folder.join(TRASH).join("files/subvolume");
    let created = Command::new("btrfs")
        .args(["subvolume", "create"])
        .arg(&subvolume)
        .output()
        .unwrap();
    assert!(created.status.success(), "{created:?}");
    fs::write(subvolume.join("file"), "contents").unwrap();
    let skipped = home.empty_trash(&home.review_trash().unwrap());
    assert_eq!(skipped.len(), 1);
    assert!(matches!(
        skipped[0].problem,
        Problem::Refused(Refusal::AnotherFilesystem)
    ));
    assert!(subvolume.join("file").exists());
    assert!(!subvolume.with_file_name("old").exists());
}
