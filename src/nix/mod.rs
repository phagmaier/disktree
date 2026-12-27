mod holders;
mod installed;
mod pages;
mod readahead;
mod removal;
mod space;

use std::{
    cmp::Reverse,
    collections::{BTreeMap, HashMap, HashSet},
    sync::Arc,
};

use jiff::Timestamp;

use self::{
    holders::Holder,
    installed::PROFILES,
    space::{Layout, Space},
};
pub use self::{
    holders::Holdings,
    installed::{Installed, InstalledGeneration, Packages},
    removal::{Machine, Removal, ThisMachine, remove},
};
use crate::{
    changes::Highlight,
    reclaim::Reclaim,
    tree::{Contents, Items, NodeId, Renumbering, Tree},
};

pub const STORE: &str = "/nix/store";
pub const FEWEST_KEPT: usize = 2;
pub const LINKS: &str = ".links";
const NAMED_PACKAGES: usize = 12;

pub enum Nix {
    Pending,
    Absent,
    Unknown(String),
    Found(Store),
}

pub struct Store {
    pub generations: Vec<Generation>,
    shares: HashMap<Share, u64>,
    sizes: BTreeMap<Stay, u64>,
    packages: Vec<(NodeId, Stay)>,
    layout: Arc<Layout>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Generation {
    pub number: u32,
    pub created: Timestamp,
    pub(crate) system: String,
    pub role: Option<Role>,
    pub is_protected: bool,
    pub alone: u64,
}

#[derive(Default)]
pub struct Plan {
    pub generations: Vec<Generation>,
    pub packages: usize,
    pub unmeasured: usize,
    pub named: Vec<(String, Option<u64>)>,
    pub bytes: u64,
}

impl Plan {
    pub fn is_empty(&self) -> bool {
        self.generations.is_empty() && self.packages == 0 && self.bytes == 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Running,
    Booted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stay {
    Always,
    WhileKeeping(usize),
    Never,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Share {
    Running,
    Generations,
    Elsewhere,
    Unused,
}

impl Stay {
    pub fn reclaim(self) -> Option<Reclaim> {
        match self {
            Self::Never => Some(Reclaim::UnusedPackages),
            stay if stay.is_freed(FEWEST_KEPT) => Some(Reclaim::OldPackages),
            _ => None,
        }
    }

    pub fn is_freed(self, kept: usize) -> bool {
        match self {
            Self::Always => false,
            Self::WhileKeeping(least) => kept < least,
            Self::Never => true,
        }
    }
}

impl Share {
    pub const ALL: [Self; 4] = [
        Self::Running,
        Self::Generations,
        Self::Elsewhere,
        Self::Unused,
    ];

    pub fn describe(self) -> &'static str {
        match self {
            Self::Running => "Used by the running system",
            Self::Generations => "Only in other generations",
            Self::Elsewhere => "Dev shells, profiles and open apps",
            Self::Unused => "Not used by anything",
        }
    }
}

impl Generation {
    pub fn is_kept(&self, position: usize, kept: usize) -> bool {
        self.is_protected || position < kept
    }
}

impl Store {
    pub fn new(
        generations: Vec<Generation>,
        sizes: impl IntoIterator<Item = (Stay, u64)>,
        shares: impl IntoIterator<Item = (Share, u64)>,
        packages: Vec<(NodeId, Stay)>,
    ) -> Self {
        Self {
            generations,
            sizes: sizes.into_iter().collect(),
            shares: shares.into_iter().collect(),
            packages,
            layout: Arc::default(),
        }
    }

    pub fn renumbered(&self, renumbering: &Renumbering) -> Self {
        let packages = self.packages.iter();
        Self {
            generations: self.generations.clone(),
            shares: self.shares.clone(),
            sizes: self.sizes.clone(),
            layout: self.layout.clone(),
            packages: packages
                .filter_map(|&(package, stay)| Some((renumbering.now(package)?, stay)))
                .collect(),
        }
    }

    pub fn now(&self, holdings: &Holdings, tree: &Tree, is_there: impl Fn(&str) -> bool) -> Self {
        let mut generations = holdings.generations.clone();
        let mut sizes = BTreeMap::new();
        let mut shares = HashMap::new();
        let mut packages = Vec::new();
        let mut count = |holder: Holder, bytes| {
            *sizes.entry(holder.stay()).or_default() += bytes;
            *shares.entry(holder.share()).or_default() += bytes;
            if let Some(generation) = holder.only_generation() {
                generations[generation].alone += bytes;
            }
        };
        let mut own = HashMap::<_, u64>::new();
        for node in packages_in(tree) {
            let name = package_name(tree, node);
            if is_there(name) {
                *own.entry(name).or_default() += tree.node(node).bytes;
                packages.push((node, holdings.of(name).stay()));
            }
        }
        for file in &self.layout.shared {
            if let Some(own) = own.get_mut(file.owner.as_str()) {
                *own = own.saturating_sub(file.bytes);
                let holders = file.packages.iter().map(|name| holdings.of(name));
                count(
                    holders.fold(holdings.of(&file.owner), Holder::or),
                    file.bytes,
                );
            }
        }
        for (name, bytes) in own {
            count(holdings.of(name), bytes);
        }
        Self {
            layout: self.layout.clone(),
            ..Self::new(generations, sizes, shares, packages)
        }
    }

    pub fn plan_now(
        &self,
        holdings: &Holdings,
        on_disk: &HashSet<String>,
        tree: &Tree,
        kept: usize,
    ) -> Plan {
        let now = self.now(holdings, tree, |name| on_disk.contains(name));
        let limit = now.limit(kept);
        let is_freed = |name: &&String| *name != LINKS && holdings.of(name).stay().is_freed(limit);
        let freed: Vec<_> = on_disk.iter().filter(is_freed).collect();
        let mut unmeasured: Vec<_> = freed
            .iter()
            .filter(|name| !self.layout.known.contains(**name))
            .map(|name| (format!("{STORE}/{name}"), None))
            .collect();
        unmeasured.sort();
        let mut plan = now.plan(tree, kept);
        plan.packages = freed.len();
        plan.unmeasured = unmeasured.len();
        plan.named
            .extend(unmeasured.into_iter().take(NAMED_PACKAGES));
        plan
    }

    pub fn plan(&self, tree: &Tree, kept: usize) -> Plan {
        let limit = self.limit(kept);
        let mut freed: Vec<_> = self
            .packages
            .iter()
            .filter(|(node, stay)| stay.is_freed(limit) && package_name(tree, *node) != LINKS)
            .map(|&(node, _)| (node, tree.node(node).bytes))
            .collect();
        freed.sort_by_key(|&(_, bytes)| Reverse(bytes));
        let path = |node| format!("{STORE}/{}", package_name(tree, node));
        Plan {
            generations: self.removed(kept).cloned().collect(),
            packages: freed.len(),
            unmeasured: 0,
            named: freed
                .iter()
                .take(NAMED_PACKAGES)
                .map(|&(node, bytes)| (path(node), Some(bytes)))
                .collect(),
            bytes: self.freed(kept),
        }
    }

    pub fn reclaimable(&self) -> impl Iterator<Item = (NodeId, Option<Reclaim>)> {
        let packages = self.packages.iter();
        packages.map(|&(package, stay)| (package, stay.reclaim()))
    }

    pub fn has_removable(&self, kept: usize) -> bool {
        self.freed(kept) > 0 || self.removed(kept).next().is_some()
    }

    pub fn total(&self) -> u64 {
        self.sizes.values().sum()
    }

    pub fn share(&self, share: Share) -> u64 {
        self.shares.get(&share).copied().unwrap_or(0)
    }

    pub fn limit(&self, kept: usize) -> usize {
        kept.clamp(FEWEST_KEPT, self.generations.len().max(FEWEST_KEPT))
    }

    pub fn freed(&self, kept: usize) -> u64 {
        let kept = self.limit(kept);
        let freed = self.sizes.iter().filter(|(stay, _)| stay.is_freed(kept));
        freed.map(|(_, bytes)| bytes).sum()
    }

    pub fn removed(&self, kept: usize) -> impl Iterator<Item = &Generation> {
        let kept = self.limit(kept);
        self.generations
            .iter()
            .enumerate()
            .filter(move |(position, generation)| !generation.is_kept(*position, kept))
            .map(|(_, generation)| generation)
    }

    pub fn highlight(&self, tree: &Tree, kept: usize) -> Highlight {
        let kept = self.limit(kept);
        let freed = self.packages.iter().filter(|(_, stay)| stay.is_freed(kept));
        Highlight::of(tree, freed.map(|(node, _)| *node))
    }
}

pub fn has_store(items: &Items) -> bool {
    !Contents::new(items).at(STORE).is_empty()
}

pub fn packages_in(tree: &Tree) -> impl Iterator<Item = NodeId> {
    let store = tree.find(STORE);
    store
        .into_iter()
        .flat_map(|store| tree.node(store).children())
}

pub fn package_name(tree: &Tree, package: NodeId) -> &str {
    let name = tree.name(package);
    name.split_once('/').map_or(name, |(name, _)| name)
}

pub struct Measured {
    holdings: Holdings,
    space: Space,
}

impl Measured {
    pub fn of(items: &mut Items, installed: Installed) -> Self {
        let holdings = Holdings::new(installed);
        let space = space::measure(items, &holdings);
        Self { holdings, space }
    }

    pub fn on(self, tree: &Tree) -> Store {
        let Self { holdings, space } = self;
        let stay = |package| holdings.of(package_name(tree, package)).stay();
        let packages = packages_in(tree)
            .map(|package| (package, stay(package)))
            .collect();
        let mut generations = holdings.generations;
        for (generation, alone) in generations.iter_mut().zip(space.alone) {
            generation.alone = alone;
        }
        Store {
            layout: Arc::new(space.layout),
            ..Store::new(generations, space.sizes, space.shares, packages)
        }
    }
}

#[cfg(test)]
mod tests;
