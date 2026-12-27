use std::collections::{BTreeMap, HashMap};

use super::{
    FEWEST_KEPT, STORE, Share, Stay,
    holders::{Holder, Holdings},
};
use crate::{
    reclaim::Reclaim,
    tree::{Contents, Items, Kind, Link},
};

const NOT_IN_STORE: u32 = u32::MAX;

#[derive(Default)]
pub struct Space {
    pub sizes: BTreeMap<Stay, u64>,
    pub shares: HashMap<Share, u64>,
    pub alone: Vec<u64>,
}

struct Shared {
    holder: Holder,
    longest: Stay,
    moved_to: Option<Link>,
}

struct Places {
    stores: Vec<u32>,
    holders: Vec<Holder>,
    package_of: Vec<u32>,
}

impl Places {
    fn new(contents: &Contents, holdings: &Holdings) -> Self {
        let stores = contents.at(STORE);
        let mut holders = Vec::new();
        let mut package_of = vec![NOT_IN_STORE; contents.count()];
        for &item in stores.iter().flat_map(|&store| contents.inside(store)) {
            let package = holders.len() as u32;
            holders.push(holdings.of(contents.name(item)));
            let mut unvisited = vec![item];
            while let Some(item) = unvisited.pop() {
                package_of[item as usize] = package;
                unvisited.extend(contents.inside(item));
            }
        }
        Self {
            stores,
            holders,
            package_of,
        }
    }

    fn holder_at(&self, item: u32) -> Option<Holder> {
        let package = *self.package_of.get(item as usize)?;
        self.holders.get(package as usize).copied()
    }
}

pub fn measure(items: &mut Items, holdings: &Holdings) -> Space {
    let contents = Contents::new(items);
    let places = Places::new(&contents, holdings);
    let shared = shared(&contents, &places, holdings);
    let mut space = Space {
        alone: vec![0; holdings.generations.len()],
        ..Space::default()
    };
    for item in 0..contents.count() as u32 {
        let Some(own) = places.holder_at(item) else {
            continue;
        };
        let holder = shared.get(&item).map_or(own, |shared| shared.holder);
        let bytes = contents.own_bytes(item);
        *space.sizes.entry(holder.stay()).or_default() += bytes;
        *space.shares.entry(holder.share()).or_default() += bytes;
        if let Some(generation) = holder.only_generation() {
            space.alone[generation] += bytes;
        }
    }

    for (item, shared) in shared {
        if let Some(link) = shared.moved_to {
            items.move_to(item, link);
        }
    }
    mark_reclaimable(items, holdings);
    space
}

fn shared(contents: &Contents, places: &Places, holdings: &Holdings) -> HashMap<u32, Shared> {
    let mut shared = HashMap::new();
    for (item, link) in contents.links() {
        let there = if places.stores.contains(&link.parent) {
            Some(holdings.of(contents.link_name(link)))
        } else {
            places.holder_at(link.parent)
        };
        let here = places.holder_at(item);
        if here.is_none() && there.is_none() {
            continue;
        }
        let there = there.unwrap_or(Holder::OUTSIDE);
        let known = shared.entry(item).or_insert_with(|| {
            let holder = here.unwrap_or(Holder::OUTSIDE);
            Shared {
                holder,
                longest: holder.stay(),
                moved_to: None,
            }
        });
        known.holder = known.holder.or(there);
        if there.stay() < known.longest {
            known.longest = there.stay();
            known.moved_to = Some(link);
        }
    }
    shared
}

fn mark_reclaimable(items: &mut Items, holdings: &Holdings) {
    let contents = Contents::new(items);
    let marks: Vec<_> = contents
        .at(STORE)
        .into_iter()
        .flat_map(|store| contents.inside(store))
        .filter_map(|&package| {
            let reclaim = match holdings.of(contents.name(package)).stay() {
                Stay::Never => Reclaim::UnusedPackages,
                stay if stay.is_freed(FEWEST_KEPT) => Reclaim::OldPackages,
                _ => return None,
            };
            Some((package, reclaim))
        })
        .collect();
    for (package, reclaim) in marks {
        items.describe(package, Kind::Nix, Some(reclaim));
    }
}
