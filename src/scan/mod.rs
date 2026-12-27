mod assemble;
mod latest;
mod limited;
mod store;
mod usage;

use std::{
    collections::HashSet,
    env,
    io::{self, BufReader},
    path::PathBuf,
    process::{Child, ChildStdout, Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use disktree_scanner::{
    host::{self, Mount},
    protocol::{Message, Subvolume},
};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

pub use self::{
    assemble::{Leaves, assemble},
    store::Store,
    usage::Usage,
};
use self::{
    latest::{Reader, Writer, latest},
    limited::{Listing, Walk},
    store::{Saved, Unusable},
};
use crate::{
    changes::{Changes, Comparison},
    kinds,
    nix::{Installed, Measured, Nix, has_store},
    reclaim,
    tree::{Contents, Items, Kind, ROOT_ITEM, Tree},
};

const SCANNER: &str = "/run/wrappers/bin/disktree-scan";
const FIRST_LOOK: Duration = Duration::from_millis(700);
const LEAST_PAUSE: Duration = Duration::from_secs(1);
const PAUSE_PER_WORK: u32 = 3;
const OTHER: &str = "Other";

#[derive(Clone, Debug, PartialEq)]
pub enum Progress {
    Scanning { share: Option<f32> },
    Finished,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Limits {
    pub reason: String,
    pub unreadable_folders: usize,
    pub unreadable_bytes: Option<u64>,
}

pub struct Update {
    pub tree: Arc<Tree>,
    pub saved_on: Option<Timestamp>,
    pub usage: Usage,
    pub progress: Progress,
    pub limits: Option<Limits>,
    pub notice: Option<String>,
    pub comparison: Comparison,
    pub nix: Nix,
}

type InstalledPackages = Result<Installed, String>;

pub struct Scan {
    updates: Reader<Update>,
    stop: Arc<AtomicBool>,
    scanner: Arc<Mutex<Option<Child>>>,
}

impl Scan {
    pub fn installed(
        previous: Option<Arc<Tree>>,
        notify: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        let store = Store::of_user();
        Self::start(
            Command::new(SCANNER),
            store,
            Installed::read,
            previous,
            notify,
        )
    }

    pub fn start(
        command: Command,
        store: Store,
        installed: fn() -> InstalledPackages,
        previous: Option<Arc<Tree>>,
        notify: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        let (writer, updates) = latest();
        let stop = Arc::new(AtomicBool::new(false));
        let scanner = Arc::new(Mutex::new(None));
        let worker = Worker {
            writer,
            notify: Box::new(notify),
            stop: stop.clone(),
            scanner: scanner.clone(),
            home: home(),
            mounts: host::mounts().unwrap_or_default(),
            store,
            started: to_the_second(Timestamp::now()),
            shown: previous.map(|tree| Shown {
                tree,
                taken: None,
                limits: None,
            }),
            unusable: None,
        };
        thread::spawn(move || worker.run(command, installed));
        Self {
            updates,
            stop,
            scanner,
        }
    }

    pub fn latest(&self) -> Option<Update> {
        self.updates.take()
    }

    pub fn wait(&self) -> Option<Update> {
        self.updates.wait()
    }
}

impl Drop for Scan {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        stop_scanner(&self.scanner);
    }
}

fn stop_scanner(scanner: &Mutex<Option<Child>>) {
    let running = scanner.lock().unwrap().take();
    if let Some(mut scanner) = running
        && scanner.kill().is_ok()
    {
        let _ = scanner.wait();
    }
}

pub fn home() -> PathBuf {
    env::home_dir().unwrap_or_else(|| "/".into())
}

pub fn current_usage() -> Usage {
    let mounts = host::mounts().unwrap_or_default();
    Usage::of_root(&mounts).unwrap_or_default()
}

fn to_the_second(time: Timestamp) -> Timestamp {
    Timestamp::from_second(time.as_second()).unwrap_or(time)
}

struct Worker {
    writer: Writer<Update>,
    notify: Box<dyn Fn() + Send + Sync>,
    stop: Arc<AtomicBool>,
    scanner: Arc<Mutex<Option<Child>>>,
    home: PathBuf,
    mounts: Vec<Mount>,
    store: Store,
    started: Timestamp,
    shown: Option<Shown>,
    unusable: Option<Unusable>,
}

struct Shown {
    tree: Arc<Tree>,
    taken: Option<Timestamp>,
    limits: Option<Limits>,
}

struct Found {
    items: Items,
    usage: Usage,
    limits: Option<Limits>,
}

#[derive(Default)]
struct Received {
    plan: Vec<Subvolume>,
    leaves: Leaves,
}

impl Received {
    fn accept(&mut self, id: u32, records: Vec<u8>) {
        let index = id as usize;
        if self.leaves.len() <= index {
            self.leaves.resize(index + 1, None);
        }
        self.leaves[index] = Some(records.into());
    }

    fn share(&self) -> Option<f32> {
        let planned: HashSet<_> = self
            .plan
            .iter()
            .flat_map(|subvolume| &subvolume.leaves)
            .collect();
        let has_arrived = |id: &&&u32| self.leaves.get(***id as usize).is_some_and(Option::is_some);
        let arrived = planned.iter().filter(has_arrived).count();
        (!planned.is_empty()).then(|| arrived as f32 / planned.len() as f32)
    }
}

impl Worker {
    fn run(mut self, command: Command, installed: fn() -> InstalledPackages) {
        if self.shown.is_none() {
            self.send_partial(&Items::default(), None, None);
            match self.store.load(self.started) {
                Ok(Some(Saved {
                    tree,
                    taken,
                    limits,
                })) => {
                    self.shown = Some(Shown {
                        tree: Arc::new(tree),
                        taken: Some(taken),
                        limits,
                    });
                }
                Ok(None) => {}
                Err(unusable) => self.unusable = Some(unusable),
            }
        }
        if let Some(shown) = &self.shown {
            self.send(self.refreshing(shown, None, None));
        }
        let installed = thread::spawn(installed);
        let found = match self.full_scan(command) {
            Ok(found) => Some(found),
            Err(_) if self.stop.load(Ordering::Relaxed) => None,
            Err(reason) => self.limited_scan(reason),
        };
        let installed = installed
            .join()
            .unwrap_or_else(|_| Err("Nix's records couldn't be read.".to_owned()));
        if let Some(found) = found
            && !self.stop.load(Ordering::Relaxed)
        {
            self.finish(found, installed);
        }
    }

    fn refreshing(&self, shown: &Shown, share: Option<f32>, notice: Option<String>) -> Update {
        Update {
            tree: shown.tree.clone(),
            saved_on: shown.taken,
            usage: self.usage(),
            progress: Progress::Scanning { share },
            limits: shown.limits.clone(),
            notice,
            comparison: Comparison::Pending,
            nix: Nix::Pending,
        }
    }

    fn send_partial(&self, items: &Items, share: Option<f32>, limits: Option<Limits>) {
        self.send(Update {
            tree: Arc::new(self.tree(items)),
            saved_on: None,
            usage: self.usage(),
            progress: Progress::Scanning { share },
            limits,
            notice: self
                .unusable
                .as_ref()
                .map(|unusable| format!("{unusable} This scan will replace it.")),
            comparison: Comparison::Pending,
            nix: Nix::Pending,
        });
    }

    fn finish(&self, found: Found, installed: InstalledPackages) {
        let Found {
            mut items,
            usage,
            limits,
        } = found;
        let measured = has_store(&items)
            .then(|| installed.map(|installed| Measured::of(&mut items, installed)));
        let tree = self.tree(&items);
        drop(items);
        let nix = match measured {
            Some(Ok(measured)) => Nix::Found(measured.on(&tree)),
            Some(Err(reason)) => Nix::Unknown(reason),
            None => Nix::Absent,
        };
        let notice = match self.store.save(&tree, self.started, limits.as_ref()) {
            Err(error) => Some(format!("This scan couldn't be saved: {error}.")),
            Ok(()) => match (&self.unusable, self.store.remove_outdated(self.started)) {
                (Some(unusable), _) => Some(format!("{unusable} This scan replaced it.")),
                (None, Err(error)) => {
                    Some(format!("Old saved scans couldn't be removed: {error}."))
                }
                (None, Ok(())) => None,
            },
        };
        let comparison = self
            .store
            .load_comparable(self.started, limits.is_some())
            .map_or(Comparison::Missing, |saved| {
                Comparison::Found(Changes::between(&saved.tree, &tree, saved.taken))
            });
        self.send(Update {
            tree: Arc::new(tree),
            saved_on: None,
            usage,
            progress: Progress::Finished,
            limits,
            notice,
            comparison,
            nix,
        });
    }

    fn launch(&self, mut command: Command) -> Result<ChildStdout, String> {
        let mut running = self.scanner.lock().unwrap();
        if self.stop.load(Ordering::Relaxed) {
            return Err("The scan was stopped.".to_owned());
        }
        let mut scanner = command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|error| match error.kind() {
                io::ErrorKind::NotFound => "The disk scanner isn't installed.".to_owned(),
                io::ErrorKind::PermissionDenied => {
                    "Your account isn't allowed to use the disk scanner.".to_owned()
                }
                _ => format!("The disk scanner couldn't start: {error}."),
            })?;
        let output = scanner.stdout.take();
        *running = Some(scanner);
        output.ok_or_else(|| "The disk scanner has no output.".to_owned())
    }

    fn full_scan(&self, command: Command) -> Result<Found, String> {
        let mut output = BufReader::with_capacity(1 << 20, self.launch(command)?);
        let received = Mutex::new(Received::default());
        let finished = AtomicBool::new(false);
        let result = thread::scope(|scope| {
            let preview = scope.spawn(|| self.show_progress(&received, &finished));
            let result = receive(&mut output, &received);
            finished.store(true, Ordering::Relaxed);
            preview.thread().unpark();
            result
        });
        drop(output);
        stop_scanner(&self.scanner);
        result?;
        let received = received.into_inner().unwrap();
        let mut items = assemble(&received.plan, &received.leaves);
        drop(received);
        let usage = self.usage();
        let other = usage.used.saturating_sub(items.placed_bytes());
        let other = items.add(ROOT_ITEM, OTHER, other);
        items.describe(other, Kind::System, None);
        Ok(Found {
            items,
            usage,
            limits: None,
        })
    }

    fn show_progress(&self, received: &Mutex<Received>, finished: &AtomicBool) {
        let mut pause = FIRST_LOOK;
        loop {
            let woken = Instant::now() + pause;
            while let Some(left) = woken.checked_duration_since(Instant::now()) {
                if finished.load(Ordering::Relaxed) {
                    return;
                }
                thread::park_timeout(left);
            }
            let started = Instant::now();
            if received.lock().unwrap().plan.is_empty() {
                pause = FIRST_LOOK;
                continue;
            }
            if let Some(shown) = &self.shown {
                let share = received.lock().unwrap().share();
                self.send(self.refreshing(shown, share, None));
            } else {
                let (plan, leaves, share) = {
                    let received = received.lock().unwrap();
                    (
                        received.plan.clone(),
                        received.leaves.clone(),
                        received.share(),
                    )
                };
                let items = assemble(&plan, &leaves);
                if finished.load(Ordering::Relaxed) {
                    return;
                }
                self.send_partial(&items, share, None);
            }
            pause = next_pause(started.elapsed());
        }
    }

    fn limited_scan(&self, reason: String) -> Option<Found> {
        if let Some(shown) = &self.shown {
            let notice = format!("This refresh is limited. {reason}");
            self.send(self.refreshing(shown, None, Some(notice)));
        }
        let limits = |listing: &Listing, unreadable_bytes| Limits {
            reason: reason.clone(),
            unreadable_folders: listing.unreadable_folders,
            unreadable_bytes,
        };
        let pause = |work| match self.shown {
            Some(_) => Duration::MAX,
            None => next_pause(work),
        };
        let listing = Walk::of_disk(&self.mounts).run(&self.stop, pause, |listing| {
            self.send_partial(&listing.items, None, Some(limits(listing, None)));
        });
        (!self.stop.load(Ordering::Relaxed)).then(|| {
            let usage = self.usage();
            let unreadable_bytes = (listing.unreadable_folders > 0)
                .then(|| usage.least_unread(listing.found))
                .flatten();
            let limits = limits(&listing, unreadable_bytes);
            Found {
                items: listing.items,
                usage,
                limits: Some(limits),
            }
        })
    }

    fn tree(&self, items: &Items) -> Tree {
        let contents = Contents::new(items);
        let kinds = kinds::find(&contents, &self.home);
        let reclaimable = reclaim::find(&contents, &self.home);
        Tree::described(&contents, &kinds, &reclaimable)
    }

    fn usage(&self) -> Usage {
        Usage::of_root(&self.mounts).unwrap_or_default()
    }

    fn send(&self, update: Update) {
        self.writer.replace(update);
        (self.notify)();
    }
}

fn next_pause(work: Duration) -> Duration {
    if work.is_zero() {
        FIRST_LOOK
    } else {
        LEAST_PAUSE.max(work * PAUSE_PER_WORK)
    }
}

fn receive(output: &mut BufReader<ChildStdout>, received: &Mutex<Received>) -> Result<(), String> {
    loop {
        match Message::read(output) {
            Ok(Message::Plan(plan)) => received.lock().unwrap().plan = plan,
            Ok(Message::Leaf { id, records }) => received.lock().unwrap().accept(id, records),
            Ok(Message::Done) => return Ok(()),
            Ok(Message::Failed(reason)) => {
                return Err(format!("The disk scanner stopped: {reason}."));
            }
            Err(_) => return Err("The disk scanner stopped before it finished.".to_owned()),
        }
    }
}
