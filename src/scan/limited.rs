use std::{
    collections::{HashMap, HashSet, VecDeque},
    fs::{self, FileType},
    io::ErrorKind,
    os::unix::{ffi::OsStrExt, fs::MetadataExt},
    path::{Path, PathBuf},
    sync::{
        Condvar, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use disktree_scanner::host::{Mount, mounted_at};

use super::assemble::DUPLICATE_LINKS_FOLDER;
use crate::tree::{Items, ROOT_ITEM};

const WALKERS: usize = 6;
const STAT_BLOCK: u64 = 512;

pub struct Walk {
    start: PathBuf,
    skipped: HashSet<PathBuf>,
}

#[derive(Clone, Default)]
pub struct Listing {
    pub items: Items,
    pub found: u64,
    pub unreadable_folders: usize,
    links: HashMap<(u64, u64), LinkedItem>,
}

#[derive(Default)]
struct Queue {
    waiting: VecDeque<(PathBuf, u32)>,
    busy: usize,
}

#[derive(Clone, Copy)]
struct LinkedItem {
    item: u32,
    is_duplicate_link: bool,
}

struct Contents {
    children: Vec<Child>,
    is_complete: bool,
    has_duplicate_links: bool,
}

struct Child {
    path: PathBuf,
    kind: FileType,
    bytes: u64,
    listed: u64,
    link: Option<(u64, u64)>,
}

impl Walk {
    pub fn of_disk(mounts: &[Mount]) -> Self {
        let disk = mounted_at(mounts, "/").map(|root| &root.source);
        let skipped = mounts
            .iter()
            .filter(|mount| Some(&mount.source) != disk && mount.point != Path::new("/boot"))
            .map(|mount| mount.point.clone())
            .collect();
        Self {
            start: "/".into(),
            skipped,
        }
    }

    #[cfg(test)]
    fn of_folder(start: &Path) -> Self {
        Self {
            start: start.into(),
            skipped: HashSet::new(),
        }
    }

    pub fn run(
        &self,
        stop: &AtomicBool,
        pause: impl Fn(Duration) -> Duration,
        mut report: impl FnMut(&Listing),
    ) -> Listing {
        let listing = Mutex::new(Listing::default());
        let queue = Mutex::new(Queue {
            waiting: VecDeque::from([(self.start.clone(), ROOT_ITEM)]),
            busy: 0,
        });
        let changed = Condvar::new();
        thread::scope(|scope| {
            let walkers: Vec<_> = (0..WALKERS)
                .map(|_| scope.spawn(|| self.work(&queue, &changed, &listing, stop)))
                .collect();
            let mut wait = pause(Duration::ZERO);
            while !walkers.iter().all(|walker| walker.is_finished()) {
                thread::park_timeout(wait.min(Duration::from_millis(50)));
                wait = wait.saturating_sub(Duration::from_millis(50));
                if wait.is_zero() && !stop.load(Ordering::Relaxed) {
                    let started = Instant::now();
                    let so_far = listing.lock().unwrap().clone();
                    report(&so_far);
                    wait = pause(started.elapsed());
                }
            }
        });
        listing.into_inner().unwrap()
    }

    fn work(
        &self,
        queue: &Mutex<Queue>,
        changed: &Condvar,
        listing: &Mutex<Listing>,
        stop: &AtomicBool,
    ) {
        loop {
            let (folder, item) = {
                let mut queue = queue.lock().unwrap();
                loop {
                    if stop.load(Ordering::Relaxed) {
                        changed.notify_all();
                        return;
                    }
                    if let Some(next) = queue.waiting.pop_back() {
                        queue.busy += 1;
                        break next;
                    }
                    if queue.busy == 0 {
                        changed.notify_all();
                        return;
                    }
                    queue = changed.wait(queue).unwrap();
                }
            };
            let contents = self.contents(&folder);
            let folders = listing.lock().unwrap().add(item, contents);
            let mut queue = queue.lock().unwrap();
            queue.waiting.extend(folders);
            queue.busy -= 1;
            changed.notify_all();
        }
    }

    fn contents(&self, folder: &Path) -> Contents {
        let mut contents = Contents {
            children: Vec::new(),
            is_complete: true,
            has_duplicate_links: folder
                .file_name()
                .is_some_and(|name| name.as_bytes() == DUPLICATE_LINKS_FOLDER),
        };
        let Ok(entries) = fs::read_dir(folder) else {
            contents.is_complete = false;
            return contents;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if self.skipped.contains(&path) {
                continue;
            }
            match entry.metadata() {
                Ok(found) => contents.children.push(Child {
                    path,
                    kind: found.file_type(),
                    bytes: found.blocks() * STAT_BLOCK,
                    listed: found.len(),
                    link: (found.nlink() > 1).then(|| (found.dev(), found.ino())),
                }),
                Err(error) => contents.is_complete &= error.kind() == ErrorKind::NotFound,
            }
        }
        contents
    }
}

impl Listing {
    fn add(&mut self, parent: u32, contents: Contents) -> Vec<(PathBuf, u32)> {
        if !contents.is_complete {
            self.unreadable_folders += 1;
        }
        let is_duplicate_link = contents.has_duplicate_links;
        let mut folders = Vec::new();
        for child in contents.children {
            let name = child.path.file_name().unwrap_or_default().to_string_lossy();
            if child.kind.is_dir() {
                let item = self.items.add(parent, &name, 0);
                folders.push((child.path, item));
                continue;
            }
            let known = child.link.and_then(|link| self.links.get(&link).copied());
            let bytes = match known {
                Some(known) if known.is_duplicate_link && !is_duplicate_link => {
                    self.items.take_sizes(known.item)
                }
                Some(known) => {
                    if !is_duplicate_link {
                        self.items.add_link(known.item, parent, &name);
                    }
                    continue;
                }
                None => {
                    self.found += child.bytes;
                    child.bytes
                }
            };
            let item = self.items.add(parent, &name, bytes);
            self.items.set_listed(item, child.listed);
            if let Some(link) = child.link {
                let linked = LinkedItem {
                    item,
                    is_duplicate_link,
                };
                self.links.insert(link, linked);
            }
        }
        folders
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;
    use crate::tree::Tree;

    #[test]
    fn unreadable_folders_are_counted_and_links_count_once() {
        let folder = tempfile::tempdir().unwrap();
        let path = |name: &str| folder.path().join(name);
        for name in ["open", "locked", "listed"] {
            fs::create_dir(path(name)).unwrap();
            fs::write(path(name).join("file"), vec![7; 40_000]).unwrap();
        }
        fs::hard_link(path("open/file"), path("open/again")).unwrap();
        std::os::unix::fs::symlink(path("open"), path("link")).unwrap();
        fs::set_permissions(path("locked"), fs::Permissions::from_mode(0o0)).unwrap();
        fs::set_permissions(path("listed"), fs::Permissions::from_mode(0o400)).unwrap();
        fs::File::open(path("open/file"))
            .unwrap()
            .sync_all()
            .unwrap();

        let listing = Walk::of_folder(folder.path()).run(
            &AtomicBool::new(false),
            |_| Duration::from_secs(1),
            |_| {},
        );
        fs::set_permissions(path("locked"), fs::Permissions::from_mode(0o700)).unwrap();
        fs::set_permissions(path("listed"), fs::Permissions::from_mode(0o700)).unwrap();

        assert_eq!(listing.unreadable_folders, 2);
        let tree = Tree::new(&listing.items, &[]);
        let size = fs::metadata(path("open/file")).unwrap().blocks() * STAT_BLOCK;
        assert!(size >= 40_000);
        assert_eq!(tree.node(tree.find("/open").unwrap()).bytes, size);
        assert_eq!(tree.node(tree.find("/open").unwrap()).listed, 40_000);
        assert_eq!(tree.find("/locked"), None);
    }

    #[test]
    fn deduplicated_store_files_belong_to_their_package() {
        let folder = tempfile::tempdir().unwrap();
        let link = |parent: u32, is_duplicate: bool, name: &str| {
            let path = folder.path().join(name);
            let child = Child {
                kind: fs::metadata(folder.path()).unwrap().file_type(),
                path,
                bytes: 9,
                listed: 5,
                link: Some((1, 1)),
            };
            (parent, is_duplicate, child)
        };
        fs::write(folder.path().join("file"), "x").unwrap();
        let file = fs::metadata(folder.path().join("file"))
            .unwrap()
            .file_type();
        for package_first in [false, true] {
            let mut listing = Listing::default();
            let links = listing.items.add(ROOT_ITEM, ".links", 0);
            let package = listing.items.add(ROOT_ITEM, "package", 0);
            let mut names = [link(links, true, "0abc"), link(package, false, "bin")];
            if package_first {
                names.reverse();
            }
            for (parent, has_duplicate_links, child) in names {
                let contents = Contents {
                    children: vec![Child {
                        kind: file,
                        ..child
                    }],
                    is_complete: true,
                    has_duplicate_links,
                };
                listing.add(parent, contents);
            }
            let tree = Tree::new(&listing.items, &[]);
            assert_eq!(tree.node(tree.find("/package").unwrap()).bytes, 9);
            assert_eq!(tree.node(tree.root()).listed, 5);
            assert_eq!(tree.find("/.links"), None);
            assert_eq!(listing.found, 9);
        }
    }
}
