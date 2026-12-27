use std::{
    ffi::{OsStr, OsString},
    fmt::Write as _,
    fs::File,
    io::Write as _,
    os::fd::{AsRawFd, OwnedFd},
    os::unix::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
};

use jiff::ZonedDateTime;
use rustix::{
    fs::{
        Access, AtFlags, FileType, Mode, OFlags, RenameFlags, accessat, chmodat, fchmod, fstat,
        mkdirat, openat, openat2, renameat_with, statat, unlinkat,
    },
    io::Errno,
    rand::{GetRandomFlags, getrandom},
};

use super::{
    CWD, FOLDER, Found, Identity, Problem, Refusal, STAYING_WITHIN, TRASH, entries, failed,
    identity_in, identity_of, open_within, unreachable,
};

const FILES: &str = "files";
const RECORDS: &str = "info";
const RECORD_ENDING: &str = ".trashinfo";
const LONGEST_NAME: usize = 255;
const MOST_NAMES_TRIED: usize = 10_000;

#[derive(Clone, Debug)]
pub struct Trashed {
    pub original: PathBuf,
    pub name: OsString,
    identity: Identity,
}

#[derive(Clone, Debug)]
pub struct InTrash {
    pub path: PathBuf,
    name: OsString,
    identity: Identity,
}

impl Trashed {
    pub(crate) fn path_in_trash(&self, home: &Path) -> PathBuf {
        home.join(TRASH).join(FILES).join(&self.name)
    }

    pub(crate) fn in_trash(&self, home: &Path) -> InTrash {
        InTrash {
            path: self.path_in_trash(home),
            name: self.name.clone(),
            identity: self.identity,
        }
    }
}

impl Identity {
    fn is_same_file(&self, other: &Self) -> bool {
        (self.device, self.inode, self.kind) == (other.device, other.inode, other.kind)
    }
}

pub struct Trash {
    files: OwnedFd,
    records: OwnedFd,
}

impl Trash {
    pub fn create(home: &OwnedFd) -> Result<Self, Errno> {
        Self::reach(home, make_folder)
    }

    pub fn open(home: &OwnedFd) -> Result<Self, Errno> {
        Self::reach(home, |_, _| Ok(()))
    }

    fn reach(
        home: &OwnedFd,
        prepare: impl Fn(&OwnedFd, &str) -> Result<(), Errno>,
    ) -> Result<Self, Errno> {
        let device = fstat(home)?.st_dev;
        let enter = |folder: &OwnedFd, step: &str| {
            let opened = openat2(folder, step, FOLDER, Mode::empty(), STAYING_WITHIN)?;
            if fstat(&opened)?.st_dev == device {
                Ok(opened)
            } else {
                Err(Errno::XDEV)
            }
        };
        let mut folder = home.try_clone().map_err(|_| Errno::MFILE)?;
        for step in TRASH.split('/') {
            prepare(&folder, step)?;
            folder = enter(&folder, step)?;
        }
        prepare(&folder, FILES)?;
        let files = enter(&folder, FILES)?;
        make_folder(&folder, RECORDS)?;
        let records = enter(&folder, RECORDS)?;
        Ok(Self { files, records })
    }

    pub fn take(&self, found: &Found, original: &Path) -> Result<Trashed, Problem> {
        let record = record_of(original);
        for attempt in 1..=MOST_NAMES_TRIED {
            let name = name_in_trash(&found.name, attempt);
            match self.write_record(&name, &record) {
                Ok(()) => {}
                Err(Problem::Failed(error)) if is_taken(&error) => continue,
                Err(problem) => return Err(problem),
            }
            match move_checked(
                &found.parent,
                &found.name,
                &self.files,
                &name,
                found.identity,
            ) {
                Ok(()) => {
                    return Ok(Trashed {
                        original: original.into(),
                        name,
                        identity: found.identity,
                    });
                }
                Err(problem @ Problem::LeftAt(_)) => return Err(problem),
                Err(problem) => {
                    self.remove_record(&name)?;
                    if !matches!(&problem, Problem::Failed(error) if is_taken(error)) {
                        return Err(problem);
                    }
                }
            }
        }
        Err(failed(Errno::EXIST))
    }

    pub fn give_back(&self, item: &Trashed, parent: &OwnedFd, name: &OsStr) -> Result<(), Problem> {
        move_checked(&self.files, &item.name, parent, name, item.identity)?;
        let _ = self.remove_record(&item.name);
        Ok(())
    }

    pub fn contents(&self, trash: &Path) -> Result<Vec<InTrash>, Errno> {
        let files = trash.join(FILES);
        let names = entries(&self.files)?.into_iter();
        Ok(names
            .filter_map(|(name, _)| {
                Some(InTrash {
                    path: files.join(&name),
                    identity: identity_in(&self.files, &name).ok()?,
                    name,
                })
            })
            .collect())
    }

    pub fn remove(&self, item: &InTrash) -> Result<(), Problem> {
        self.check(item)?;
        self.remove_checked(&item.name, item.identity)
    }

    pub fn check(&self, item: &InTrash) -> Result<(), Problem> {
        let identity = identity_in(&self.files, &item.name)?;
        if identity != item.identity {
            return Err(Problem::Changed);
        }
        if identity.device != identity_of(&self.files)?.device {
            return Err(Problem::Refused(Refusal::AnotherFilesystem));
        }
        let found = Found {
            parent: self.files.try_clone().map_err(Problem::Failed)?,
            name: item.name.clone(),
            identity,
        };
        if identity.kind == FileType::Directory {
            let owner = fstat(&self.files).map_err(failed)?.st_uid;
            check_removable(&self.files, &item.name, identity.device, owner)?;
        }
        found.check_mounts(&item.path)
    }

    fn remove_checked(&self, name: &OsStr, identity: Identity) -> Result<(), Problem> {
        let mut nonce = [0; 16];
        let read = getrandom(&mut nonce[..], GetRandomFlags::empty()).map_err(failed)?;
        if read != nonce.len() {
            return Err(failed(Errno::IO));
        }
        let staged = OsString::from(format!(".disktree-{:032x}", u128::from_ne_bytes(nonce)));
        move_checked(&self.files, name, &self.files, &staged, identity)?;
        let move_record = |from: &OsStr, to: &OsStr| {
            renameat_with(
                &self.records,
                record_name(from),
                &self.records,
                record_name(to),
                RenameFlags::NOREPLACE,
            )
        };
        let has_record = match move_record(name, &staged) {
            Ok(()) => true,
            Err(Errno::NOENT) => false,
            Err(error) => {
                put_back(&self.files, &staged, &self.files, name)?;
                return Err(failed(error));
            }
        };
        let mut removal = Removal {
            device: identity.device,
            has_removed: false,
        };
        if let Err(problem) = removal.remove(&self.files, &staged, &identity) {
            let restored = put_back(&self.files, &staged, &self.files, name);
            if restored.is_ok() && has_record {
                let _ = move_record(&staged, name);
            }
            let problem = restored.err().unwrap_or(problem);
            return Err(if removal.has_removed {
                Problem::PartlyRemoved(Box::new(problem))
            } else {
                problem
            });
        }
        if has_record {
            let _ = self.remove_record(&staged);
        }
        Ok(())
    }

    fn write_record(&self, name: &OsStr, record: &str) -> Result<(), Problem> {
        let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::CLOEXEC;
        let file = openat(
            &self.records,
            record_name(name),
            flags,
            Mode::RUSR | Mode::WUSR,
        );
        let mut file = File::from(file.map_err(failed)?);
        file.write_all(record.as_bytes()).map_err(|error| {
            let _ = self.remove_record(name);
            Problem::Failed(error)
        })
    }

    fn remove_record(&self, name: &OsStr) -> Result<(), Problem> {
        match unlinkat(&self.records, record_name(name), AtFlags::empty()) {
            Ok(()) | Err(Errno::NOENT) => Ok(()),
            Err(error) => Err(failed(error)),
        }
    }
}

fn make_folder(folder: &OwnedFd, name: &str) -> Result<(), Errno> {
    match mkdirat(folder, name, Mode::RWXU) {
        Ok(()) | Err(Errno::EXIST) => Ok(()),
        Err(error) => Err(error),
    }
}

fn is_taken(error: &std::io::Error) -> bool {
    error.kind() == std::io::ErrorKind::AlreadyExists
}

fn is_denied(error: &std::io::Error) -> bool {
    error.kind() == std::io::ErrorKind::PermissionDenied
}

fn move_checked(
    from: &OwnedFd,
    name: &OsStr,
    to: &OwnedFd,
    new_name: &OsStr,
    expected: Identity,
) -> Result<(), Problem> {
    if identity_in(from, name)? != expected {
        return Err(Problem::Changed);
    }
    renameat_with(from, name, to, new_name, RenameFlags::NOREPLACE).map_err(unreachable)?;
    confirm_move(from, name, to, new_name, expected)
}

fn confirm_move(
    from: &OwnedFd,
    name: &OsStr,
    to: &OwnedFd,
    new_name: &OsStr,
    expected: Identity,
) -> Result<(), Problem> {
    match identity_in(to, new_name) {
        Ok(found) if found == expected => Ok(()),
        result => {
            put_back(to, new_name, from, name)?;
            Err(result.err().unwrap_or(Problem::Changed))
        }
    }
}

fn put_back(from: &OwnedFd, name: &OsStr, to: &OwnedFd, original: &OsStr) -> Result<(), Problem> {
    renameat_with(from, name, to, original, RenameFlags::NOREPLACE).map_err(|_| {
        let parent = std::fs::read_link(format!("/proc/self/fd/{}", from.as_raw_fd()));
        Problem::LeftAt(parent.unwrap_or_default().join(name))
    })
}

fn check_removable(
    parent: &OwnedFd,
    name: &OsStr,
    device: (u32, u32),
    owner: u32,
) -> Result<(), Problem> {
    let status = match statat(parent, name, AtFlags::SYMLINK_NOFOLLOW) {
        Ok(status) => status,
        Err(Errno::NOENT) => return Ok(()),
        Err(error) => return Err(failed(error)),
    };
    let is_own = status.st_uid == owner;
    let folder = match open_within(parent, name, device) {
        Ok(folder) => folder,
        Err(Problem::Failed(error)) if is_own && is_denied(&error) => return Ok(()),
        Err(Problem::Gone | Problem::Refused(Refusal::BehindLink)) => return Ok(()),
        Err(problem) => return Err(problem),
    };
    if is_own && !Mode::from_raw_mode(status.st_mode).contains(Mode::XUSR) {
        return Ok(());
    }
    let inside = entries(&folder).map_err(failed)?;
    if !is_own && !inside.is_empty() {
        let access = Access::WRITE_OK | Access::EXEC_OK;
        accessat(&folder, ".", access, AtFlags::empty()).map_err(failed)?;
    }
    for (name, kind) in inside {
        if matches!(kind, FileType::Directory | FileType::Unknown) {
            check_removable(&folder, &name, device, owner)?;
        }
    }
    Ok(())
}

struct Removal {
    device: (u32, u32),
    has_removed: bool,
}

impl Removal {
    fn remove(
        &mut self,
        folder: &OwnedFd,
        name: &OsStr,
        identity: &Identity,
    ) -> Result<(), Problem> {
        if identity.device != self.device {
            return Err(Problem::Refused(Refusal::AnotherFilesystem));
        }
        let kind = if identity.kind == FileType::Directory {
            self.remove_contents(folder, name, identity)?;
            if !identity_in(folder, name)?.is_same_file(identity) {
                return Err(Problem::Changed);
            }
            AtFlags::REMOVEDIR
        } else {
            AtFlags::empty()
        };
        match unlinkat(folder, name, kind) {
            Ok(()) => {
                self.has_removed = true;
                Ok(())
            }
            Err(Errno::NOENT) => Ok(()),
            Err(error) => Err(failed(error)),
        }
    }

    fn remove_contents(
        &mut self,
        folder: &OwnedFd,
        name: &OsStr,
        identity: &Identity,
    ) -> Result<(), Problem> {
        let inside = open_to_remove(folder, name, identity)?;
        let mut first_problem = None;
        for (name, _) in entries(&inside).map_err(failed)? {
            let result = identity_in(&inside, &name)
                .and_then(|identity| self.remove(&inside, &name, &identity));
            match result {
                Ok(()) | Err(Problem::Gone) => {}
                Err(problem) => {
                    first_problem.get_or_insert(problem);
                }
            }
        }
        first_problem.map_or(Ok(()), Err)
    }
}

fn open_to_remove(folder: &OwnedFd, name: &OsStr, identity: &Identity) -> Result<OwnedFd, Problem> {
    let check = |opened: &OwnedFd| {
        if identity_of(opened)? == *identity {
            Ok(())
        } else {
            Err(Problem::Changed)
        }
    };
    let opened = match open_within(folder, name, identity.device) {
        Err(Problem::Failed(error)) if is_denied(&error) => {
            let flags = OFlags::PATH | OFlags::DIRECTORY | OFlags::CLOEXEC;
            let closed =
                openat2(folder, name, flags, Mode::empty(), STAYING_WITHIN).map_err(unreachable)?;
            check(&closed)?;
            let itself = format!("/proc/self/fd/{}", closed.as_raw_fd());
            chmodat(CWD, itself, Mode::RWXU, AtFlags::empty()).map_err(failed)?;
            open_within(folder, name, identity.device)?
        }
        opened => opened?,
    };
    check(&opened)?;
    let mode = Mode::from_raw_mode(fstat(&opened).map_err(failed)?.st_mode);
    if !mode.contains(Mode::RWXU) {
        fchmod(&opened, mode | Mode::RWXU).map_err(failed)?;
    }
    Ok(opened)
}

fn name_in_trash(name: &OsStr, attempt: usize) -> OsString {
    let ending = match attempt {
        1 => String::new(),
        attempt => format!(".{attempt}"),
    };
    let room = LONGEST_NAME - RECORD_ENDING.len() - ending.len();
    let mut bytes = name.as_bytes().to_vec();
    if bytes.len() > room {
        let is_inside_character = |byte: u8| byte & 0xc0 == 0x80;
        let cut = (1..=room)
            .rev()
            .find(|&end| !is_inside_character(bytes[end]));
        bytes.truncate(cut.unwrap_or(room));
    }
    bytes.extend(ending.as_bytes());
    OsString::from_vec(bytes)
}

fn record_name(name: &OsStr) -> OsString {
    let mut record = name.to_owned();
    record.push(RECORD_ENDING);
    record
}

fn record_of(original: &Path) -> String {
    let mut path = String::new();
    for &byte in original.as_os_str().as_bytes() {
        if byte.is_ascii_alphanumeric() || b"/-._~".contains(&byte) {
            path.push(byte.into());
        } else {
            let _ = write!(path, "%{byte:02X}");
        }
    }
    let now = ZonedDateTime::now().strftime("%Y-%m-%dT%H:%M:%S");
    format!("[Trash Info]\nPath={path}\nDeletionDate={now}\n")
}

#[cfg(test)]
mod tests {
    use std::{fs, time::SystemTime};

    use super::*;
    use crate::cleanup::Home;

    #[test]
    fn a_folder_changed_during_the_final_walk_is_left_in_place() {
        let folder = tempfile::tempdir().unwrap();
        let home = Home::at(folder.path().into());
        let trash = Trash::create(&home.open().unwrap()).unwrap();
        let path = home.folder.join("downloads");
        fs::create_dir(&path).unwrap();
        File::open(&path)
            .unwrap()
            .set_modified(SystemTime::UNIX_EPOCH)
            .unwrap();
        let found = home.find(&path).unwrap();
        fs::write(path.join("new"), "new work").unwrap();
        found.check_mounts(&path).unwrap();
        assert!(matches!(trash.take(&found, &path), Err(Problem::Changed)));
        assert_eq!(fs::read_to_string(path.join("new")).unwrap(), "new work");
        assert!(entries(&trash.files).unwrap().is_empty());
        assert!(entries(&trash.records).unwrap().is_empty());
    }

    #[test]
    fn a_swap_at_the_last_rename_is_reversed_without_deleting_the_replacement() {
        let folder = tempfile::tempdir().unwrap();
        let home = Home::at(folder.path().into());
        let trash = Trash::create(&home.open().unwrap()).unwrap();
        let files = home.folder.join(TRASH).join(FILES);
        let name = OsStr::new("report");
        fs::write(files.join(name), "old").unwrap();
        let identity = identity_in(&trash.files, name).unwrap();
        fs::rename(files.join(name), files.join("saved")).unwrap();
        fs::write(files.join(name), "replacement").unwrap();
        let staged = OsStr::new("pending-removal");
        fs::rename(files.join(name), files.join(staged)).unwrap();
        let result = confirm_move(&trash.files, name, &trash.files, staged, identity);
        assert!(matches!(result, Err(Problem::Changed)));
        assert!(!files.join(staged).exists());
        assert_eq!(fs::read_to_string(files.join(name)).unwrap(), "replacement");
        assert_eq!(fs::read_to_string(files.join("saved")).unwrap(), "old");
    }
}
