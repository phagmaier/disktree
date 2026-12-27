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
            match rename(&found.parent, &found.name, &self.files, &name) {
                Ok(()) => return self.confirm(found, original, name),
                Err(error) => {
                    self.remove_record(&name)?;
                    match error {
                        Errno::EXIST => {}
                        Errno::NOENT => return Err(Problem::Gone),
                        error => return Err(failed(error)),
                    }
                }
            }
        }
        Err(failed(Errno::EXIST))
    }

    fn confirm(&self, found: &Found, original: &Path, name: OsString) -> Result<Trashed, Problem> {
        if identity_in(&self.files, &name)?.is_same_file(&found.identity) {
            return Ok(Trashed {
                original: original.into(),
                name,
                identity: found.identity,
            });
        }
        rename(&self.files, &name, &found.parent, &found.name).map_err(failed)?;
        self.remove_record(&name)?;
        Err(Problem::Changed)
    }

    pub fn give_back(&self, item: &Trashed, parent: &OwnedFd, name: &OsStr) -> Result<(), Problem> {
        if !identity_in(&self.files, &item.name)?.is_same_file(&item.identity) {
            return Err(Problem::Changed);
        }
        rename(&self.files, &item.name, parent, name).map_err(failed)?;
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
        found.check_mounts()?;
        let owner = fstat(&self.files).map_err(failed)?.st_uid;
        if identity.kind == FileType::Directory {
            check_removable(&self.files, &item.name, identity.device, owner)?;
        }
        let mut removal = Removal {
            device: identity.device,
            has_removed: false,
        };
        match removal.remove(&self.files, &item.name, &identity) {
            Ok(()) => {
                let _ = self.remove_record(&item.name);
                Ok(())
            }
            Err(problem) if removal.has_removed => Err(Problem::PartlyRemoved(Box::new(problem))),
            Err(problem) => Err(problem),
        }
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

fn rename(from: &OwnedFd, name: &OsStr, to: &OwnedFd, new_name: &OsStr) -> Result<(), Errno> {
    renameat_with(from, name, to, new_name, RenameFlags::NOREPLACE)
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
        if identity_of(opened)?.is_same_file(identity) {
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
