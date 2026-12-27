use std::{
    env, fmt,
    fs::{self, DirBuilder, File, OpenOptions},
    io::{self, ErrorKind, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
};

use jiff::Timestamp;

use super::{Limits, home};
use crate::tree::Tree;

const SAVED: &str = "latest.scan";
const UNFINISHED: &str = "latest.scan.new";
const MARK: &[u8; 8] = b"disktree";
const VERSION: u32 = 2;

pub struct Store {
    folder: PathBuf,
}

pub struct Saved {
    pub tree: Tree,
    pub taken: Timestamp,
    pub limits: Option<Limits>,
}

#[derive(Debug)]
pub enum Unusable {
    Damaged,
    OtherVersion,
    Unreadable(io::Error),
}

impl fmt::Display for Unusable {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Unusable::Damaged => out.write_str("The saved scan was damaged."),
            Unusable::OtherVersion => {
                out.write_str("The saved scan came from another version of disktree.")
            }
            Unusable::Unreadable(error) => {
                write!(out, "The saved scan couldn't be read: {error}.")
            }
        }
    }
}

impl Store {
    pub fn of_user() -> Self {
        let state = env::var_os("XDG_STATE_HOME")
            .map(PathBuf::from)
            .filter(|folder| folder.is_absolute())
            .unwrap_or_else(|| home().join(".local/state"));
        Self::in_folder(state.join("disktree"))
    }

    pub fn in_folder(folder: PathBuf) -> Self {
        Self { folder }
    }

    pub fn load(&self) -> Result<Option<Saved>, Unusable> {
        match fs::read(self.folder.join(SAVED)) {
            Ok(bytes) => decode(&bytes).map(Some),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            Err(error) => Err(Unusable::Unreadable(error)),
        }
    }

    pub fn save(&self, tree: &Tree, taken: Timestamp, limits: Option<&Limits>) -> io::Result<()> {
        let bytes = encode(tree, taken, limits)?;
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&self.folder)?;
        let folder = File::open(&self.folder)?;
        folder.lock()?;
        let unfinished = self.folder.join(UNFINISHED);
        remove_if_present(&unfinished)?;
        let written = write_new(&unfinished, &bytes)
            .and_then(|()| fs::rename(&unfinished, self.folder.join(SAVED)));
        if let Err(error) = written {
            let _ = remove_if_present(&unfinished);
            return Err(error);
        }
        folder.sync_all()
    }
}

fn write_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

fn remove_if_present(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

fn encode(tree: &Tree, taken: Timestamp, limits: Option<&Limits>) -> io::Result<Vec<u8>> {
    let limits = serde_json::to_vec(&limits)?;
    let mut contents = Vec::new();
    contents.extend(taken.as_second().to_le_bytes());
    contents.extend((limits.len() as u32).to_le_bytes());
    contents.extend(limits);
    tree.pack(&mut contents);

    let mut bytes = Vec::with_capacity(contents.len() + 16);
    bytes.extend(MARK);
    bytes.extend(VERSION.to_le_bytes());
    bytes.extend(crc32c::crc32c(&contents).to_le_bytes());
    bytes.extend(contents);
    Ok(bytes)
}

fn decode(bytes: &[u8]) -> Result<Saved, Unusable> {
    let (version, checked) = bytes
        .strip_prefix(MARK)
        .and_then(<[u8]>::split_first_chunk)
        .ok_or(Unusable::Damaged)?;
    if u32::from_le_bytes(*version) != VERSION {
        return Err(Unusable::OtherVersion);
    }
    let (checksum, contents) = checked.split_first_chunk().ok_or(Unusable::Damaged)?;
    if u32::from_le_bytes(*checksum) != crc32c::crc32c(contents) {
        return Err(Unusable::Damaged);
    }
    decode_contents(contents).ok_or(Unusable::Damaged)
}

fn decode_contents(contents: &[u8]) -> Option<Saved> {
    let (taken, rest) = contents.split_first_chunk()?;
    let (limits_length, rest) = rest.split_first_chunk()?;
    let (limits, tree) = rest.split_at_checked(u32::from_le_bytes(*limits_length) as usize)?;
    Some(Saved {
        tree: Tree::unpack(tree)?,
        taken: Timestamp::from_second(i64::from_le_bytes(*taken)).ok()?,
        limits: serde_json::from_slice(limits).ok()?,
    })
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;
    use crate::tree::{Items, ROOT_ITEM};

    fn tree() -> Tree {
        let mut items = Items::default();
        items.add(ROOT_ITEM, "file", 5000);
        Tree::new(&items, &[])
    }

    fn taken() -> Timestamp {
        Timestamp::from_second(1_797_000_000).unwrap()
    }

    #[test]
    fn a_saved_scan_keeps_its_date_and_limits_and_is_private() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::in_folder(folder.path().join("state/disktree"));
        assert!(store.load().unwrap().is_none());
        let limits = Limits {
            reason: "No scanner.".into(),
            unreadable_folders: 3,
            unreadable_bytes: Some(70),
        };
        store.save(&tree(), taken(), Some(&limits)).unwrap();
        let saved = store.load().unwrap().unwrap();
        assert_eq!(saved.taken, taken());
        assert_eq!(saved.limits, Some(limits));
        assert_eq!(saved.tree.node(saved.tree.root()).bytes, 5000);
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&store.folder), 0o700);
        assert_eq!(mode(&store.folder.join(SAVED)), 0o600);
    }

    #[test]
    fn a_save_cut_short_neither_shows_nor_blocks_the_next_one() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::in_folder(folder.path().into());
        fs::write(folder.path().join(UNFINISHED), "half a sc").unwrap();
        assert!(store.load().unwrap().is_none());
        store.save(&tree(), taken(), None).unwrap();
        assert!(store.load().unwrap().is_some());
        assert!(!folder.path().join(UNFINISHED).exists());
    }

    #[test]
    fn every_cut_or_flipped_byte_is_noticed() {
        let bytes = encode(&tree(), taken(), None).unwrap();
        assert!(decode(&bytes).is_ok());
        for length in 0..bytes.len() {
            assert!(decode(&bytes[..length]).is_err());
        }
        for position in 0..bytes.len() {
            let mut altered = bytes.clone();
            altered[position] ^= 0x10;
            assert!(decode(&altered).is_err(), "byte {position}");
        }
    }
}
