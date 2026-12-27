use std::{
    ffi::OsString,
    fs, io,
    os::unix::ffi::OsStringExt,
    path::{Path, PathBuf},
};

use rustix::{
    fd::{AsFd, OwnedFd},
    fs::{AtFlags, CWD, Dir, FileType, Mode, OFlags, StatxFlags, openat, statx},
    io::Errno,
    process::{DumpableBehavior, set_dumpable_behavior},
    thread::{
        CapabilitySet, CapabilitySets, clear_ambient_capability_set, set_capabilities,
        set_no_new_privs,
    },
};

use crate::{
    protocol::{Place, ROOT_FOLDER, Record, TOP_LEVEL},
    scan::BootFiles,
};

const BOOT_PATH: &str = "/boot";
const DEEPEST_BOOT_FOLDER: usize = 32;

#[derive(Debug, PartialEq, Eq)]
pub struct Mount {
    pub shown_folder: PathBuf,
    pub point: PathBuf,
    pub kind: String,
    pub source: PathBuf,
}

pub fn mounts() -> io::Result<Vec<Mount>> {
    let table = fs::read("/proc/self/mountinfo")?;
    Ok(table
        .split(|&byte| byte == b'\n')
        .filter_map(parse_mount)
        .collect())
}

fn parse_mount(line: &[u8]) -> Option<Mount> {
    let mut fields = line.split(|&byte| byte == b' ').skip(3);
    let shown_folder = unescape(fields.next()?);
    let point = unescape(fields.next()?);
    let mut fields = fields.skip_while(|field| field != b"-").skip(1);
    Some(Mount {
        shown_folder,
        point,
        kind: String::from_utf8_lossy(fields.next()?).into_owned(),
        source: unescape(fields.next()?),
    })
}

fn unescape(field: &[u8]) -> PathBuf {
    let mut bytes = Vec::with_capacity(field.len());
    let mut rest = field;
    while let Some((&first, after)) = rest.split_first() {
        let escaped = (first == b'\\')
            .then(|| after.get(..3))
            .flatten()
            .and_then(|digits| std::str::from_utf8(digits).ok())
            .and_then(|digits| u8::from_str_radix(digits, 8).ok());
        match escaped {
            Some(byte) => {
                bytes.push(byte);
                rest = &after[3..];
            }
            None => {
                bytes.push(first);
                rest = after;
            }
        }
    }
    OsString::from_vec(bytes).into()
}

pub fn mounted_at<'a>(mounts: &'a [Mount], point: &str) -> Option<&'a Mount> {
    mounts
        .iter()
        .rev()
        .find(|mount| mount.point == Path::new(point))
}

pub fn root_disk(mounts: &[Mount]) -> Result<&Path, &'static str> {
    let root = mounted_at(mounts, "/").ok_or("no root file system is mounted")?;
    if root.kind != "btrfs" {
        return Err("the root file system isn't btrfs");
    }
    if root.shown_folder != Path::new("/") {
        return Err("the root folder isn't the top of its btrfs file system");
    }
    Ok(&root.source)
}

pub fn boot_files(mounts: &[Mount]) -> io::Result<Option<BootFiles>> {
    if mounted_at(mounts, BOOT_PATH).is_none() {
        return Ok(None);
    }
    let mut listing = Listing {
        records: Vec::new(),
        last_inode: ROOT_FOLDER,
    };
    let folder = open_folder(CWD, BOOT_PATH)?;
    let device = device_of(&folder)?;
    listing.add_folder(folder, ROOT_FOLDER, device, 0)?;
    Ok(Some(BootFiles {
        place: Place {
            subvolume: TOP_LEVEL,
            folder: ROOT_FOLDER,
            name: BOOT_PATH[1..].into(),
        },
        records: listing.records,
    }))
}

fn open_folder(parent: impl AsFd, name: impl rustix::path::Arg) -> io::Result<OwnedFd> {
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    Ok(openat(parent, name, flags, Mode::empty())?)
}

fn device_of(folder: &OwnedFd) -> io::Result<(u32, u32)> {
    let found = statx(folder, "", AtFlags::EMPTY_PATH, StatxFlags::TYPE)?;
    Ok((found.stx_dev_major, found.stx_dev_minor))
}

struct Listing {
    records: Vec<u8>,
    last_inode: u64,
}

impl Listing {
    fn add_folder(
        &mut self,
        folder: OwnedFd,
        parent: u64,
        device: (u32, u32),
        depth: usize,
    ) -> io::Result<()> {
        for entry in Dir::read_from(&folder)? {
            let entry = entry?;
            let name = entry.file_name();
            if name == c"." || name == c".." {
                continue;
            }
            let wanted = StatxFlags::TYPE | StatxFlags::BLOCKS | StatxFlags::SIZE;
            let found = match statx(&folder, name, AtFlags::SYMLINK_NOFOLLOW, wanted) {
                Err(Errno::NOENT) => continue,
                found => found?,
            };
            if (found.stx_dev_major, found.stx_dev_minor) != device {
                continue;
            }
            self.last_inode += 1;
            let inode = self.last_inode;
            Record::Name {
                inode,
                parent,
                name: name.to_bytes(),
            }
            .encode(&mut self.records);
            let kind = FileType::from_raw_mode(found.stx_mode.into());
            if kind != FileType::Directory {
                Record::Extent {
                    inode,
                    address: None,
                    bytes: found.stx_blocks * 512,
                }
                .encode(&mut self.records);
                Record::Length {
                    inode,
                    bytes: found.stx_size,
                }
                .encode(&mut self.records);
            } else if depth < DEEPEST_BOOT_FOLDER {
                match open_folder(&folder, name) {
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                    inner => self.add_folder(inner?, inode, device, depth + 1)?,
                }
            }
        }
        Ok(())
    }
}

pub fn forbid_tracing() -> io::Result<()> {
    Ok(set_dumpable_behavior(DumpableBehavior::NotDumpable)?)
}

pub fn drop_extra_access() -> io::Result<()> {
    clear_ambient_capability_set()?;
    set_capabilities(
        None,
        CapabilitySets {
            effective: CapabilitySet::empty(),
            permitted: CapabilitySet::empty(),
            inheritable: CapabilitySet::empty(),
        },
    )?;
    Ok(set_no_new_privs(true)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mount_lines_are_understood() {
        let line = br"51 47 0:35 /nix/store /media/my\040disk ro,nosuid shared:6 master:1 - btrfs /dev/sda2 rw,subvol=/nix";
        assert_eq!(
            parse_mount(line),
            Some(Mount {
                shown_folder: "/nix/store".into(),
                point: "/media/my disk".into(),
                kind: "btrfs".into(),
                source: "/dev/sda2".into(),
            })
        );
        assert_eq!(parse_mount(b""), None);
    }

    #[test]
    fn a_subvolume_mounted_as_root_is_refused() {
        let root = |shown_folder: &str| Mount {
            shown_folder: shown_folder.into(),
            point: "/".into(),
            kind: "btrfs".into(),
            source: "/dev/sda2".into(),
        };
        assert_eq!(root_disk(&[root("/")]), Ok(Path::new("/dev/sda2")));
        assert!(root_disk(&[root("/@")]).is_err());
    }
}
