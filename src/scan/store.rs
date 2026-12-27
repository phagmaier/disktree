use std::{
    env, fmt,
    fs::{self, DirBuilder, File, OpenOptions},
    io::{self, ErrorKind, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
};

use jiff::{SignedDuration, Timestamp, civil::Date, tz::TimeZone};

use super::{Limits, home};
use crate::tree::Tree;

const SAVED: &str = ".scan";
const LIMITED: &str = ".limited";
const UNFINISHED: &str = "unfinished";
const COMPARABLE_AGE: SignedDuration = SignedDuration::from_hours(24);
const KEPT_FOR: SignedDuration = SignedDuration::from_hours(24 * 30);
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Dated {
    taken: Timestamp,
    is_limited: bool,
}

impl Dated {
    fn named(name: &str) -> Option<Self> {
        let name = name.strip_suffix(SAVED)?;
        let (taken, is_limited) = match name.strip_suffix(LIMITED) {
            Some(taken) => (taken, true),
            None => (name, false),
        };
        Some(Self {
            taken: taken.parse().ok()?,
            is_limited,
        })
    }

    fn file_name(self) -> String {
        let limited = if self.is_limited { LIMITED } else { "" };
        format!("{:.0}{limited}{SAVED}", self.taken)
    }

    fn is_comparable(self, now: Timestamp) -> bool {
        now.duration_since(self.taken) >= COMPARABLE_AGE
    }

    fn day(self, zone: &TimeZone) -> Date {
        zone.to_datetime(self.taken).date()
    }
}

fn newest(scans: &[Dated], now: Timestamp) -> Option<Dated> {
    let past = scans.iter().filter(|scan| scan.taken <= now);
    past.max().copied()
}

fn comparable(scans: &[Dated], now: Timestamp, is_limited: bool) -> Vec<Dated> {
    let mut comparable: Vec<_> = scans
        .iter()
        .filter(|scan| scan.is_limited == is_limited && scan.is_comparable(now))
        .copied()
        .collect();
    comparable.sort_by(|a, b| b.cmp(a));
    comparable
}

fn kept_of_day(scans: &[Dated], day_of: Dated, now: Timestamp, zone: &TimeZone) -> Option<Dated> {
    let day = day_of.day(zone);
    let same_day = scans
        .iter()
        .filter(|scan| scan.is_limited == day_of.is_limited && scan.day(zone) == day);
    let last_comparable = same_day
        .clone()
        .filter(|scan| scan.is_comparable(now))
        .max();
    last_comparable.or(same_day.min()).copied()
}

fn outdated(scans: &[Dated], now: Timestamp, zone: &TimeZone) -> Vec<Dated> {
    let newest = newest(scans, now);
    let is_kept = |scan: Dated| {
        let is_recent = now.duration_since(scan.taken) <= KEPT_FOR;
        Some(scan) == newest
            || comparable(scans, now, scan.is_limited).first() == Some(&scan)
            || is_recent && kept_of_day(scans, scan, now, zone) == Some(scan)
    };
    scans
        .iter()
        .copied()
        .filter(|&scan| !is_kept(scan))
        .collect()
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

    pub fn load(&self, now: Timestamp) -> Result<Option<Saved>, Unusable> {
        let scans = self.scans().map_err(Unusable::Unreadable)?;
        match newest(&scans, now) {
            Some(scan) => self.read(scan).map(Some),
            None => Ok(None),
        }
    }

    pub fn load_comparable(&self, now: Timestamp, is_limited: bool) -> Option<Saved> {
        let scans = self.scans().ok()?;
        comparable(&scans, now, is_limited)
            .into_iter()
            .find_map(|scan| self.read(scan).ok())
    }

    fn read(&self, scan: Dated) -> Result<Saved, Unusable> {
        let bytes = fs::read(self.folder.join(scan.file_name())).map_err(Unusable::Unreadable)?;
        decode(&bytes)
    }

    fn scans(&self) -> io::Result<Vec<Dated>> {
        let entries = match fs::read_dir(&self.folder) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            entries => entries?,
        };
        let mut scans = Vec::new();
        for entry in entries {
            let name = entry?.file_name();
            let dated = name
                .to_str()
                .and_then(|name| Dated::named(name).filter(|scan| scan.file_name() == name));
            scans.extend(dated);
        }
        Ok(scans)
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
        let scan = Dated {
            taken,
            is_limited: limits.is_some(),
        };
        let written = write_new(&unfinished, &bytes)
            .and_then(|()| fs::rename(&unfinished, self.folder.join(scan.file_name())));
        if let Err(error) = written {
            let _ = remove_if_present(&unfinished);
            return Err(error);
        }
        folder.sync_all()
    }

    pub fn remove_outdated(&self, now: Timestamp) -> io::Result<()> {
        let folder = File::open(&self.folder)?;
        folder.lock()?;
        for scan in outdated(&self.scans()?, now, &TimeZone::system()) {
            remove_if_present(&self.folder.join(scan.file_name()))?;
        }
        Ok(())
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

    fn at(text: &str) -> Timestamp {
        format!("{text}Z").parse().unwrap()
    }

    fn full(text: &str) -> Dated {
        Dated {
            taken: at(text),
            is_limited: false,
        }
    }

    fn limited(text: &str) -> Dated {
        Dated {
            is_limited: true,
            ..full(text)
        }
    }

    fn kept_after(scans: &[Dated], now: &str) -> Vec<Dated> {
        let outdated = outdated(scans, at(now), &TimeZone::UTC);
        let is_kept = |scan: &&Dated| !outdated.contains(scan);
        scans.iter().filter(is_kept).copied().collect()
    }

    #[test]
    fn a_saved_scan_keeps_its_date_and_limits_and_is_private() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::in_folder(folder.path().join("state/disktree"));
        assert!(store.load(taken()).unwrap().is_none());
        let limits = Limits {
            reason: "No scanner.".into(),
            unreadable_folders: 3,
            unreadable_bytes: Some(70),
        };
        store.save(&tree(), taken(), Some(&limits)).unwrap();
        let saved = store.load(taken()).unwrap().unwrap();
        assert_eq!(saved.taken, taken());
        assert_eq!(saved.limits, Some(limits));
        assert_eq!(saved.tree.node(saved.tree.root()).bytes, 5000);
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&store.folder), 0o700);
        let [scan] = store.scans().unwrap()[..] else {
            panic!("one scan was saved");
        };
        assert_eq!(mode(&store.folder.join(scan.file_name())), 0o600);
    }

    #[test]
    fn a_save_cut_short_neither_shows_nor_blocks_the_next_one() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::in_folder(folder.path().into());
        fs::write(folder.path().join(UNFINISHED), "half a sc").unwrap();
        assert!(store.load(taken()).unwrap().is_none());
        store.save(&tree(), taken(), None).unwrap();
        assert!(store.load(taken()).unwrap().is_some());
        assert!(!folder.path().join(UNFINISHED).exists());
    }

    #[test]
    fn opening_again_the_same_day_keeps_the_older_comparison() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::in_folder(folder.path().into());
        let last_week = full("2026-12-19T22:00:00").taken;
        for opened in [
            "2026-12-19T22:00:00",
            "2026-12-26T09:00:00",
            "2026-12-26T09:05:00",
            "2026-12-26T21:00:00",
        ] {
            let now = at(opened);
            store.save(&tree(), now, None).unwrap();
            store.remove_outdated(now).unwrap();
            assert_eq!(store.load(now).unwrap().unwrap().taken, now);
        }
        let comparison = store.load_comparable(at("2026-12-26T21:00:00"), false);
        assert_eq!(comparison.unwrap().taken, last_week);
        let next_day = at("2026-12-27T10:00:00");
        let comparison = store.load_comparable(next_day, false).unwrap();
        assert_eq!(comparison.taken, at("2026-12-26T09:00:00"));
    }

    #[test]
    fn a_comparison_is_a_day_old_of_the_same_kind_and_usable() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::in_folder(folder.path().into());
        let limits = Limits {
            reason: String::new(),
            unreadable_folders: 0,
            unreadable_bytes: None,
        };
        store
            .save(&tree(), at("2026-12-10T12:00:00"), None)
            .unwrap();
        store
            .save(&tree(), at("2026-12-11T12:00:00"), None)
            .unwrap();
        let limited = at("2026-12-12T12:00:00");
        store.save(&tree(), limited, Some(&limits)).unwrap();
        let compared = |now, is_limited| {
            let found = store.load_comparable(at(now), is_limited);
            found.map(|saved| saved.taken)
        };
        let tenth = Some(at("2026-12-10T12:00:00"));
        let eleventh = Some(at("2026-12-11T12:00:00"));
        assert_eq!(compared("2026-12-12T11:59:59", false), tenth);
        assert_eq!(compared("2026-12-12T12:00:00", false), eleventh);
        assert_eq!(compared("2026-12-20T12:00:00", false), eleventh);
        assert_eq!(compared("2026-12-12T12:00:01", true), None);
        assert_eq!(compared("2026-12-20T12:00:00", true), Some(limited));
        fs::write(folder.path().join("2026-12-11T12:00:00Z.scan"), "bad").unwrap();
        assert_eq!(compared("2026-12-20T12:00:00", false), tenth);
    }

    #[test]
    fn one_scan_a_day_is_kept_for_thirty_days() {
        let old = full("2026-11-25T08:00:00");
        let within = full("2026-11-26T12:00:00");
        let morning = full("2026-12-20T08:00:00");
        let evening = full("2026-12-20T20:00:00");
        let limited_day = limited("2026-12-20T09:00:00");
        let today = full("2026-12-26T08:00:00");
        let later = full("2026-12-26T10:00:00");
        let now = full("2026-12-26T12:00:00");
        let scans = [
            old,
            within,
            morning,
            evening,
            limited_day,
            today,
            later,
            now,
        ];
        let kept = kept_after(&scans, "2026-12-26T12:00:00");
        assert_eq!(kept, [within, evening, limited_day, today, now]);
    }

    #[test]
    fn the_last_comparison_outlives_thirty_days_until_a_newer_one_is_a_day_old() {
        let before_a_long_break = full("2026-10-01T08:00:00");
        let back = full("2026-12-26T08:00:00");
        let scans = [before_a_long_break, back];
        assert_eq!(kept_after(&scans, "2026-12-26T08:00:00"), scans);
        let next = full("2026-12-27T08:00:00");
        let scans = [before_a_long_break, back, next];
        assert_eq!(kept_after(&scans, "2026-12-27T08:00:00"), [back, next]);
    }

    #[test]
    fn only_files_named_like_saved_scans_are_ever_removed() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::in_folder(folder.path().into());
        let others = ["2020-01-01.scan", "notes.scan", "2020-01-01T00:00:00Z.txt"];
        for other in others {
            fs::write(folder.path().join(other), "mine").unwrap();
        }
        store
            .save(&tree(), at("2020-01-01T00:00:00"), None)
            .unwrap();
        store
            .save(&tree(), at("2020-01-02T00:00:00"), None)
            .unwrap();
        store.save(&tree(), taken(), None).unwrap();
        store.remove_outdated(taken()).unwrap();
        assert_eq!(store.scans().unwrap().len(), 2);
        for other in others {
            assert!(folder.path().join(other).exists(), "{other}");
        }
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
