mod trash;

use std::{
    ffi::OsString,
    fs, io,
    os::fd::{AsFd, AsRawFd, OwnedFd},
    os::unix::ffi::OsStringExt,
    path::{Component, Path, PathBuf},
};

use disktree_scanner::host;
use rustix::{
    fs::{AtFlags, CWD, Dir, FileType, Mode, OFlags, ResolveFlags, StatxFlags, openat2, statx},
    io::Errno,
    path::Arg,
};

use self::trash::Trash;
pub use self::trash::{InTrash, Trashed};

pub const TRASH: &str = ".local/share/Trash";
const PROTECTED: [&str; 3] = [".config", ".local", ".local/share"];
const PROTECTED_WITH_CONTENTS: [&str; 3] = [".ssh", ".gnupg", TRASH];
const FOLDER: OFlags = OFlags::RDONLY
    .union(OFlags::DIRECTORY)
    .union(OFlags::CLOEXEC);
const STAYING_WITHIN: ResolveFlags = ResolveFlags::BENEATH
    .union(ResolveFlags::NO_SYMLINKS)
    .union(ResolveFlags::NO_MAGICLINKS)
    .union(ResolveFlags::NO_XDEV);

#[derive(Debug)]
pub enum Refusal {
    OutsideHome,
    Protected,
    AnotherFilesystem,
    BehindLink,
}

#[derive(Debug)]
pub enum Problem {
    Refused(Refusal),
    Changed,
    Gone,
    FolderGone,
    UnclearName,
    LeftAt(PathBuf),
    PartlyRemoved(Box<Problem>),
    Failed(io::Error),
}

impl Problem {
    pub fn explain(&self) -> String {
        let fixed = match self {
            Self::Refused(Refusal::OutsideHome) => "It is outside your home folder.",
            Self::Refused(Refusal::Protected) => "This app never deletes it.",
            Self::Refused(Refusal::AnotherFilesystem) => {
                "It is on, or holds, a mounted folder or nested subvolume."
            }
            Self::Refused(Refusal::BehindLink) => "It is reached through a link.",
            Self::Changed => {
                "It changed after you reviewed it. Reopen the review to check it again."
            }
            Self::Gone => "It no longer exists.",
            Self::FolderGone => "The folder it was in no longer exists.",
            Self::UnclearName => "Its name can't be read exactly.",
            Self::LeftAt(path) => {
                return format!(
                    "It couldn't be put back. Look for it at {}.",
                    path.display()
                );
            }
            Self::PartlyRemoved(rest) => {
                return format!(
                    "Only part of it was removed, and that part can't come back. The rest: {}",
                    rest.explain()
                );
            }
            Self::Failed(error) => match error.kind() {
                io::ErrorKind::AlreadyExists => "Something else is in its place now.",
                io::ErrorKind::PermissionDenied => "Your account isn't allowed to change it.",
                io::ErrorKind::CrossesDevices => "The trash is on another subvolume.",
                _ => return format!("It failed: {error}."),
            },
        };
        fixed.to_owned()
    }
}

#[derive(Debug)]
pub struct Skipped {
    pub path: PathBuf,
    pub problem: Problem,
}

#[derive(Clone, Debug)]
pub struct Reviewed {
    pub path: PathBuf,
    identity: Identity,
}

#[derive(Debug, Default)]
pub struct Moved {
    pub trashed: Vec<Trashed>,
    pub skipped: Vec<Skipped>,
}

pub struct Home {
    pub folder: PathBuf,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Identity {
    device: (u32, u32),
    inode: u64,
    kind: FileType,
    modified: (i64, u32),
}

struct Found {
    parent: OwnedFd,
    name: OsString,
    identity: Identity,
}

impl Home {
    pub fn at(folder: PathBuf) -> Self {
        Self { folder }
    }

    pub fn refusal(&self, item: &Path) -> Option<Refusal> {
        self.place_inside(item).err()
    }

    pub fn locate(&self, shown: &str) -> Result<PathBuf, Problem> {
        let mut path = PathBuf::from("/");
        for step in shown.split('/').filter(|step| !step.is_empty()) {
            if step.contains(char::REPLACEMENT_CHARACTER) {
                path.push(only_name_shown_as(&path, step)?);
            } else {
                path.push(step);
            }
        }
        Ok(path)
    }

    pub fn review(&self, item: &Path) -> Result<Reviewed, Problem> {
        let found = self.find(item)?;
        found.check_contents(item)?;
        Ok(Reviewed {
            path: without_detours(item),
            identity: found.identity,
        })
    }

    pub fn move_to_trash(&self, items: &[Reviewed]) -> Moved {
        let mut moved = Moved::default();
        let trash = self.open().and_then(|home| Trash::create(&home));
        for item in items {
            let result = match &trash {
                Ok(trash) => self.trash(item, trash),
                Err(error) => Err(failed(*error)),
            };
            match result {
                Ok(trashed) => moved.trashed.push(trashed),
                Err(problem) => moved.skipped.push(Skipped {
                    path: item.path.clone(),
                    problem,
                }),
            }
        }
        moved
    }

    fn trash(&self, item: &Reviewed, trash: &Trash) -> Result<Trashed, Problem> {
        let found = self.find(&item.path)?;
        if found.identity != item.identity {
            return Err(Problem::Changed);
        }
        found.check_contents(&item.path)?;
        trash.take(&found, &item.path)
    }

    pub fn undo(&self, items: &[Trashed]) -> Vec<Skipped> {
        let trash = self.open().and_then(|home| Trash::open(&home));
        let restore = |item: &Trashed| match &trash {
            Ok(trash) => {
                let (parent, name) = self.open_parent(&item.original).map_err(|problem| {
                    if matches!(problem, Problem::Gone) {
                        Problem::FolderGone
                    } else {
                        problem
                    }
                })?;
                trash.give_back(item, &parent, &name)
            }
            Err(error) => Err(failed(*error)),
        };
        let newest_first = items.iter().rev();
        skipped(newest_first.map(|item| (item.original.as_path(), restore(item))))
    }

    pub fn review_trash(&self) -> io::Result<Vec<InTrash>> {
        match self.open().and_then(|home| Trash::open(&home)) {
            Ok(trash) => Ok(trash.contents(&self.folder.join(TRASH))?),
            Err(Errno::NOENT) => Ok(Vec::new()),
            Err(error) => Err(error.into()),
        }
    }

    pub fn unremovable_trash(&self, items: &[InTrash]) -> Vec<Skipped> {
        self.each_in_trash(items, Trash::check)
    }

    pub fn empty_trash(&self, items: &[InTrash]) -> Vec<Skipped> {
        self.each_in_trash(items, Trash::remove)
    }

    fn each_in_trash(
        &self,
        items: &[InTrash],
        act: impl Fn(&Trash, &InTrash) -> Result<(), Problem>,
    ) -> Vec<Skipped> {
        let trash = self.open().and_then(|home| Trash::open(&home));
        let attempt = |item: &InTrash| match &trash {
            Ok(trash) => act(trash, item),
            Err(error) => Err(failed(*error)),
        };
        skipped(
            items
                .iter()
                .map(|item| (item.path.as_path(), attempt(item))),
        )
    }

    fn open(&self) -> Result<OwnedFd, Errno> {
        openat2(
            CWD,
            &self.folder,
            FOLDER,
            Mode::empty(),
            ResolveFlags::NO_SYMLINKS,
        )
    }

    fn place_inside(&self, item: &Path) -> Result<PathBuf, Refusal> {
        let item = without_detours(item);
        let place = item
            .strip_prefix(&self.folder)
            .map_err(|_| Refusal::OutsideHome)?;
        let is_protected = place.as_os_str().is_empty()
            || PROTECTED.iter().any(|folder| place == Path::new(folder))
            || PROTECTED_WITH_CONTENTS
                .iter()
                .any(|folder| place.starts_with(folder));
        if is_protected {
            Err(Refusal::Protected)
        } else {
            Ok(place.to_owned())
        }
    }

    fn open_parent(&self, item: &Path) -> Result<(OwnedFd, OsString), Problem> {
        let place = self.place_inside(item).map_err(Problem::Refused)?;
        let name = place.file_name().ok_or(Problem::Gone)?.to_owned();
        let folder = match place.parent() {
            Some(folder) if !folder.as_os_str().is_empty() => folder,
            _ => Path::new("."),
        };
        let home = self.open().map_err(failed)?;
        let parent = open_within(&home, folder, identity_of(&home)?.device)?;
        Ok((parent, name))
    }

    fn find(&self, item: &Path) -> Result<Found, Problem> {
        let (parent, name) = self.open_parent(item)?;
        let identity = identity_in(&parent, &name)?;
        if identity.device != identity_of(&parent)?.device {
            return Err(Problem::Refused(Refusal::AnotherFilesystem));
        }
        Ok(Found {
            parent,
            name,
            identity,
        })
    }
}

impl Found {
    fn check_mounts(&self, expected: &Path) -> Result<(), Problem> {
        let real_parent = fs::read_link(format!("/proc/self/fd/{}", self.parent.as_raw_fd()));
        let real_path = real_parent.map_err(Problem::Failed)?.join(&self.name);
        if real_path != expected {
            return Err(Problem::Changed);
        }
        let mounts = host::mounts().map_err(Problem::Failed)?;
        if mounts
            .iter()
            .any(|mount| mount.point.starts_with(&real_path))
        {
            return Err(Problem::Refused(Refusal::AnotherFilesystem));
        }
        Ok(())
    }

    fn check_contents(&self, expected: &Path) -> Result<(), Problem> {
        if self.identity.kind == FileType::Directory {
            let folder = open_within(&self.parent, self.name.as_os_str(), self.identity.device)?;
            if identity_of(&folder)? != self.identity {
                return Err(Problem::Changed);
            }
            check_folders_inside(&folder, self.identity.device)?;
        }
        self.check_mounts(expected)
    }
}

fn check_folders_inside(folder: &OwnedFd, device: (u32, u32)) -> Result<(), Problem> {
    for (name, kind) in entries(folder).map_err(failed)? {
        if !matches!(kind, FileType::Directory | FileType::Unknown) {
            continue;
        }
        match open_within(folder, name.as_os_str(), device) {
            Ok(inside) => check_folders_inside(&inside, device)?,
            Err(Problem::Gone | Problem::Refused(Refusal::BehindLink)) => {}
            Err(problem) => return Err(problem),
        }
    }
    Ok(())
}

fn open_within(folder: &OwnedFd, place: impl Arg, device: (u32, u32)) -> Result<OwnedFd, Problem> {
    let opened =
        openat2(folder, place, FOLDER, Mode::empty(), STAYING_WITHIN).map_err(unreachable)?;
    if identity_of(&opened)?.device == device {
        Ok(opened)
    } else {
        Err(Problem::Refused(Refusal::AnotherFilesystem))
    }
}

fn entries(folder: &OwnedFd) -> Result<Vec<(OsString, FileType)>, Errno> {
    let mut entries = Vec::new();
    for entry in Dir::read_from(folder)? {
        let entry = entry?;
        let name = entry.file_name().to_bytes();
        if name != b"." && name != b".." {
            entries.push((OsString::from_vec(name.to_vec()), entry.file_type()));
        }
    }
    Ok(entries)
}

fn identity_in(folder: impl AsFd, name: impl Arg) -> Result<Identity, Problem> {
    identify(folder, name, AtFlags::SYMLINK_NOFOLLOW)
}

fn identity_of(opened: impl AsFd) -> Result<Identity, Problem> {
    identify(opened, "", AtFlags::EMPTY_PATH)
}

fn identify(folder: impl AsFd, name: impl Arg, flags: AtFlags) -> Result<Identity, Problem> {
    let found = statx(folder, name, flags, StatxFlags::BASIC_STATS).map_err(unreachable)?;
    Ok(Identity {
        device: (found.stx_dev_major, found.stx_dev_minor),
        inode: found.stx_ino,
        kind: FileType::from_raw_mode(found.stx_mode.into()),
        modified: (found.stx_mtime.tv_sec, found.stx_mtime.tv_nsec),
    })
}

fn unreachable(error: Errno) -> Problem {
    match error {
        Errno::NOENT | Errno::NOTDIR => Problem::Gone,
        Errno::LOOP => Problem::Refused(Refusal::BehindLink),
        Errno::XDEV => Problem::Refused(Refusal::AnotherFilesystem),
        error => failed(error),
    }
}

fn failed(error: Errno) -> Problem {
    Problem::Failed(error.into())
}

fn skipped<'a>(results: impl Iterator<Item = (&'a Path, Result<(), Problem>)>) -> Vec<Skipped> {
    results
        .filter_map(|(path, result)| {
            Some(Skipped {
                path: path.into(),
                problem: result.err()?,
            })
        })
        .collect()
}

fn without_detours(path: &Path) -> PathBuf {
    let mut direct = PathBuf::new();
    for step in path.components() {
        match step {
            Component::ParentDir => {
                direct.pop();
            }
            Component::CurDir => {}
            step => direct.push(step),
        }
    }
    direct
}

fn only_name_shown_as(folder: &Path, shown: &str) -> Result<OsString, Problem> {
    let names = fs::read_dir(folder).map_err(Problem::Failed)?;
    let mut matching = names
        .flatten()
        .map(|entry| entry.file_name())
        .filter(|name| name.to_string_lossy() == shown);
    match (matching.next(), matching.next()) {
        (Some(name), None) => Ok(name),
        (None, _) => Err(Problem::Gone),
        (Some(_), Some(_)) => Err(Problem::UnclearName),
    }
}
