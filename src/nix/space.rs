use std::collections::{BTreeMap, HashMap, HashSet};

use super::{
    LINKS, STORE, Share, Stay,
    holders::{Holder, Holdings},
};
use crate::tree::{Contents, Items, Kind, Link};

const NOT_IN_STORE: u32 = u32::MAX;

#[derive(Default)]
pub struct Space {
    pub sizes: BTreeMap<Stay, u64>,
    pub shares: HashMap<Share, u64>,
    pub alone: Vec<u64>,
    pub layout: Layout,
}

#[derive(Default)]
pub struct Layout {
    pub known: HashSet<String>,
    pub shared: Vec<SharedFiles>,
}

pub struct SharedFiles {
    pub owner: String,
    pub packages: Vec<String>,
    pub bytes: u64,
}

struct Shared<'a> {
    owner: Option<&'a str>,
    packages: Vec<&'a str>,
    holder: Holder,
    longest: Stay,
    moved_to: Option<Link>,
}

struct Places<'a> {
    names: Vec<&'a str>,
    stores: Vec<u32>,
    holders: Vec<Holder>,
    package_of: Vec<u32>,
}

impl<'a> Places<'a> {
    fn new(contents: &Contents<'a>, holdings: &Holdings) -> Self {
        let stores = contents.at(STORE);
        let mut names = Vec::new();
        let mut holders = Vec::new();
        let mut package_of = vec![NOT_IN_STORE; contents.count()];
        for &item in stores.iter().flat_map(|&store| contents.inside(store)) {
            let package = holders.len() as u32;
            names.push(contents.name(item));
            holders.push(holdings.of(contents.name(item)));
            let mut unvisited = vec![item];
            while let Some(item) = unvisited.pop() {
                package_of[item as usize] = package;
                unvisited.extend(contents.inside(item));
            }
        }
        Self {
            names,
            stores,
            holders,
            package_of,
        }
    }

    fn holder_at(&self, item: u32) -> Option<Holder> {
        let package = *self.package_of.get(item as usize)?;
        self.holders.get(package as usize).copied()
    }

    fn package_at(&self, item: u32) -> Option<&'a str> {
        let package = *self.package_of.get(item as usize)?;
        self.names.get(package as usize).copied()
    }
}

pub fn measure(items: &mut Items, holdings: &Holdings) -> Space {
    let contents = Contents::new(items);
    let places = Places::new(&contents, holdings);
    let shared = shared(&contents, &places, holdings);
    let mut space = Space {
        alone: vec![0; holdings.generations.len()],
        layout: layout(&contents, &places, &shared),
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

    let moved = shared
        .into_iter()
        .filter_map(|(item, shared)| Some((item, shared.moved_to?)));
    for (item, link) in moved.collect::<Vec<_>>() {
        items.move_to(item, link);
    }
    mark_reclaimable(items, holdings);
    space
}

fn layout(contents: &Contents, places: &Places, shared: &HashMap<u32, Shared>) -> Layout {
    let mut groups = HashMap::<_, u64>::new();
    for (&item, file) in shared {
        let mut packages = file.packages.clone();
        packages.sort_unstable();
        packages.dedup();
        if let Some(owner) = file.owner
            && packages.iter().any(|&package| package != owner)
        {
            *groups.entry((owner, packages)).or_default() += contents.own_bytes(item);
        }
    }
    let linked_names = contents
        .links()
        .filter(|(_, link)| places.stores.contains(&link.parent))
        .map(|(_, link)| contents.link_name(link));
    let shared = groups.into_iter().map(|((owner, packages), bytes)| {
        let packages = packages.into_iter().map(str::to_owned).collect();
        SharedFiles {
            owner: owner.to_owned(),
            packages,
            bytes,
        }
    });
    Layout {
        known: places
            .names
            .iter()
            .copied()
            .chain(linked_names)
            .map(str::to_owned)
            .collect(),
        shared: shared.collect(),
    }
}

fn shared<'a>(
    contents: &Contents<'a>,
    places: &Places<'a>,
    holdings: &Holdings,
) -> HashMap<u32, Shared<'a>> {
    let mut shared = HashMap::new();
    for (item, link) in contents.links() {
        let (package, there) = if places.stores.contains(&link.parent) {
            let name = contents.link_name(link);
            (Some(name), Some(holdings.of(name)))
        } else {
            (
                places.package_at(link.parent),
                places.holder_at(link.parent),
            )
        };
        let here = places.holder_at(item);
        if here.is_none() && there.is_none() {
            continue;
        }
        let there = there.unwrap_or(Holder::OUTSIDE);
        let known = shared.entry(item).or_insert_with(|| {
            let holder = here.unwrap_or(Holder::OUTSIDE);
            let owner = places.package_at(item);
            Shared {
                owner,
                packages: owner.into_iter().collect(),
                holder,
                longest: holder.stay(),
                moved_to: None,
            }
        });
        known.holder = known.holder.or(there);
        known
            .packages
            .extend(package.filter(|&package| package != LINKS));
        if there.stay() < known.longest {
            known.longest = there.stay();
            known.owner = package;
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
            let reclaim = holdings.of(contents.name(package)).stay().reclaim()?;
            Some((package, reclaim))
        })
        .collect();
    for (package, reclaim) in marks {
        items.describe(package, Kind::Nix, Some(reclaim));
    }
}
