use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    hash::{BuildHasherDefault, Hasher},
    sync::Arc,
};

use disktree_scanner::protocol::{ROOT_FOLDER, Record, Subvolume, TOP_LEVEL, records};

use crate::tree::{Items, NO_PARENT, ROOT_ITEM};

pub const DUPLICATE_LINKS_FOLDER: &[u8] = b".links";

pub type Leaves = Vec<Option<Arc<[u8]>>>;

struct File<'a> {
    inode: u64,
    bytes: u64,
    listed: u64,
    name: Option<Name<'a>>,
}

#[derive(Clone, Copy)]
struct Name<'a> {
    parent: u64,
    text: &'a [u8],
    is_duplicate_link: bool,
}

struct Volume<'a> {
    subvolume: &'a Subvolume,
    files: Vec<File<'a>>,
    links: Vec<(u32, Name<'a>)>,
    first_item: u32,
}

#[derive(Default)]
struct AddressHasher(u64);

impl Hasher for AddressHasher {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.write_u64(byte.into());
        }
    }

    fn write_u64(&mut self, value: u64) {
        let mixed = (self.0 ^ value).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        self.0 = mixed ^ (mixed >> 32);
    }
}

type AddressSet = HashSet<u64, BuildHasherDefault<AddressHasher>>;

pub fn assemble(plan: &[Subvolume], leaves: &Leaves) -> Items {
    let duplicate_folders = duplicate_link_folders(plan, leaves);
    let mut seen = AddressSet::default();
    let mut next_item = ROOT_ITEM + 1;
    let volumes: Vec<_> = plan
        .iter()
        .map(|subvolume| {
            let (files, links) = files(subvolume, leaves, &duplicate_folders, &mut seen);
            let first_item = next_item;
            next_item += files.len() as u32;
            Volume {
                subvolume,
                files,
                links,
                first_item,
            }
        })
        .collect();
    let positions: HashMap<_, _> = volumes
        .iter()
        .enumerate()
        .map(|(position, volume)| (volume.subvolume.id, position))
        .collect();
    let item_of = |subvolume: u64, inode: u64| {
        if (subvolume, inode) == (TOP_LEVEL, ROOT_FOLDER) {
            return ROOT_ITEM;
        }
        positions
            .get(&subvolume)
            .and_then(|&position| {
                let volume = &volumes[position];
                let index = volume
                    .files
                    .binary_search_by_key(&inode, |file| file.inode)
                    .ok()?;
                Some(volume.first_item + index as u32)
            })
            .unwrap_or(NO_PARENT)
    };

    let mut items = Items::default();
    for volume in &volumes {
        for file in &volume.files {
            let (parent, text) = if file.inode == ROOT_FOLDER {
                match &volume.subvolume.place {
                    Some(place) => (
                        item_of(place.subvolume, place.folder),
                        place.name.as_slice(),
                    ),
                    None => (NO_PARENT, b"".as_slice()),
                }
            } else {
                match file.name {
                    Some(name) => (item_of(volume.subvolume.id, name.parent), name.text),
                    None => (NO_PARENT, b"".as_slice()),
                }
            };
            let item = items.add(parent, &printable(text), file.bytes);
            items.set_listed(item, file.listed);
        }
    }
    for volume in &volumes {
        for (file, name) in &volume.links {
            let parent = item_of(volume.subvolume.id, name.parent);
            items.add_link(volume.first_item + file, parent, &printable(name.text));
        }
    }
    items
}

fn printable(name: &[u8]) -> Cow<'_, str> {
    String::from_utf8_lossy(name)
}

fn read<'a>(
    subvolume: &'a Subvolume,
    leaves: &'a Leaves,
) -> impl Iterator<Item = Record<'a>> + use<'a> {
    subvolume
        .leaves
        .iter()
        .filter_map(|&id| leaves.get(id as usize)?.as_deref())
        .flat_map(|leaf| records(leaf).flatten())
}

fn duplicate_link_folders(plan: &[Subvolume], leaves: &Leaves) -> HashSet<(u64, u64)> {
    let mut folders = HashSet::new();
    for subvolume in plan {
        for record in read(subvolume, leaves) {
            if let Record::Name { inode, name, .. } = record
                && name == DUPLICATE_LINKS_FOLDER
            {
                folders.insert((subvolume.id, inode));
            }
        }
    }
    folders
}

fn files<'a>(
    subvolume: &'a Subvolume,
    leaves: &'a Leaves,
    duplicate_folders: &HashSet<(u64, u64)>,
    seen: &mut AddressSet,
) -> (Vec<File<'a>>, Vec<(u32, Name<'a>)>) {
    let mut links = Vec::new();
    let mut files = vec![File {
        inode: ROOT_FOLDER,
        bytes: 0,
        listed: 0,
        name: None,
    }];
    for record in read(subvolume, leaves) {
        let (Record::Name { inode, .. }
        | Record::Extent { inode, .. }
        | Record::Length { inode, .. }) = record;
        if files.last().is_none_or(|file| file.inode != inode) {
            files.push(File {
                inode,
                bytes: 0,
                listed: 0,
                name: None,
            });
        }
        let index = files.len() as u32 - 1;
        let Some(file) = files.last_mut() else {
            continue;
        };
        match record {
            Record::Name { parent, name, .. } => {
                let is_duplicate_link = duplicate_folders.contains(&(subvolume.id, parent));
                let name = Name {
                    parent,
                    text: name,
                    is_duplicate_link,
                };
                let better = file
                    .name
                    .is_none_or(|chosen| chosen.is_duplicate_link && !is_duplicate_link);
                if better {
                    file.name = Some(name);
                } else if !is_duplicate_link {
                    links.push((index, name));
                }
            }
            Record::Extent { address, bytes, .. } => {
                let has_place = file.name.is_some();
                if has_place && address.is_none_or(|address| seen.insert(address)) {
                    file.bytes = file.bytes.saturating_add(bytes);
                }
            }
            Record::Length { bytes, .. } => file.listed = bytes,
        }
    }
    (files, links)
}
