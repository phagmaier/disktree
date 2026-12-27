mod holders;
mod installed;
mod pages;
mod readahead;
mod space;

use std::collections::{BTreeMap, HashMap};

use jiff::Timestamp;

use self::space::Space;
pub use self::{
    holders::Holdings,
    installed::{Installed, InstalledGeneration, Packages},
};
use crate::{
    changes::Highlight,
    tree::{Contents, Items, NodeId, Renumbering, Tree},
};

pub const STORE: &str = "/nix/store";
pub const FEWEST_KEPT: usize = 2;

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
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Generation {
    pub number: u32,
    pub created: Timestamp,
    pub role: Option<Role>,
    pub is_protected: bool,
    pub alone: u64,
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
        }
    }

    pub fn renumbered(&self, renumbering: &Renumbering) -> Self {
        let packages = self.packages.iter();
        Self {
            generations: self.generations.clone(),
            shares: self.shares.clone(),
            sizes: self.sizes.clone(),
            packages: packages
                .filter_map(|&(package, stay)| Some((renumbering.now(package)?, stay)))
                .collect(),
        }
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
        let packages = tree.find(STORE).map_or_else(Vec::new, |store| {
            let children = tree.node(store).children();
            let stay = |package| {
                let name = tree.name(package);
                let name = name.split_once('/').map_or(name, |(name, _)| name);
                holdings.of(name).stay()
            };
            children.map(|package| (package, stay(package))).collect()
        });
        let mut generations = holdings.generations;
        for (generation, alone) in generations.iter_mut().zip(space.alone) {
            generation.alone = alone;
        }
        Store::new(generations, space.sizes, space.shares, packages)
    }
}

#[cfg(test)]
mod tests;
