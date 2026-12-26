use std::{fs, io, path::Path};

use disktree_scanner::host::{Mount, mounted_at};
use rustix::fs::statvfs;

const BTRFS_FOLDER: &str = "/sys/fs/btrfs";

#[derive(Clone, Copy, Debug, Default)]
pub struct Usage {
    pub capacity: u64,
    pub used: u64,
    pub data: Option<u64>,
    pub free: u64,
}

impl Usage {
    pub fn of_root(mounts: &[Mount]) -> io::Result<Self> {
        let space = statvfs("/")?;
        let capacity = space.f_blocks * space.f_frsize;
        let boot = match mounted_at(mounts, "/boot") {
            Some(_) => {
                let space = statvfs("/boot")?;
                (space.f_blocks - space.f_bfree) * space.f_frsize
            }
            None => 0,
        };
        let allocated = mounted_at(mounts, "/")
            .filter(|root| root.kind == "btrfs")
            .and_then(|root| Allocated::on(&root.source));
        let used = match allocated {
            Some(Allocated { data, metadata }) => data + metadata,
            None => (space.f_blocks - space.f_bfree) * space.f_frsize,
        };
        Ok(Self {
            capacity,
            used: used + boot,
            data: allocated.map(|allocated| allocated.data),
            free: space.f_bavail * space.f_frsize,
        })
    }

    pub fn least_unread(&self, found: u64) -> Option<u64> {
        self.data?.checked_sub(found).filter(|&bytes| bytes > 0)
    }
}

#[derive(Clone, Copy)]
struct Allocated {
    data: u64,
    metadata: u64,
}

impl Allocated {
    fn on(source: &Path) -> Option<Self> {
        let source = fs::canonicalize(source).ok()?;
        let device = source.file_name()?;
        let file_system = fs::read_dir(BTRFS_FOLDER)
            .ok()?
            .flatten()
            .map(|entry| entry.path())
            .find(|path| path.join("devices").join(device).exists())?;
        let used = |kind: &str| {
            let amount = file_system.join("allocation").join(kind).join("disk_used");
            fs::read_to_string(amount).ok()?.trim().parse::<u64>().ok()
        };
        Some(Self {
            data: used("data")?,
            metadata: used("metadata")? + used("system")?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metadata_is_never_reported_as_unread_files() {
        let usage = Usage {
            used: 125,
            data: Some(120),
            ..Usage::default()
        };
        assert_eq!(usage.least_unread(100), Some(20));
        assert_eq!(usage.least_unread(120), None);
        assert_eq!(usage.least_unread(172), None);
        assert_eq!(Usage::default().least_unread(0), None);
    }
}
