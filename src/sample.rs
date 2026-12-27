use jiff::Timestamp;
use serde::Deserialize;

use crate::{
    changes::Changes,
    reclaim::Reclaim,
    scan::Usage,
    tree::{Items, Kind, ROOT_ITEM, Tree},
};

const DISK_BYTES: u64 = 918_000_000_000;
const COMPARED_SECOND: i64 = 1_797_681_600;

#[derive(Deserialize)]
struct SampleEntry {
    name: String,
    children: Option<Vec<SampleEntry>>,
    #[serde(default)]
    gigabytes: f64,
    listed_gigabytes: Option<f64>,
    #[serde(default)]
    changed_gigabytes: f64,
    kind: Option<String>,
    note: Option<String>,
}

pub fn usage(tree: &Tree) -> Usage {
    let used = tree.node(tree.root()).bytes;
    Usage {
        capacity: DISK_BYTES,
        used,
        data: None,
        free: DISK_BYTES - used,
    }
}

pub fn tree() -> Tree {
    tree_sized(|entry| entry.gigabytes)
}

pub fn changes(tree: &Tree) -> Changes {
    let earlier = tree_sized(|entry| entry.gigabytes - entry.changed_gigabytes);
    let taken = Timestamp::from_second(COMPARED_SECOND).expect("the date is in range");
    Changes::between(&earlier, tree, taken)
}

fn tree_sized(gigabytes: fn(&SampleEntry) -> f64) -> Tree {
    let root: SampleEntry = serde_json::from_str(include_str!("../fixtures/sample.json"))
        .expect("the embedded sample is valid");
    let mut items = Items::default();
    add_children(&mut items, ROOT_ITEM, root, gigabytes);
    Tree::new(&items, &[])
}

fn add_children(
    items: &mut Items,
    parent: u32,
    folder: SampleEntry,
    gigabytes: fn(&SampleEntry) -> f64,
) {
    for entry in folder.children.into_iter().flatten() {
        let item = items.add(parent, &entry.name, bytes(gigabytes(&entry)));
        if let Some(listed) = entry.listed_gigabytes {
            items.set_listed(item, bytes(listed));
        }
        if entry.children.is_some() {
            add_children(items, item, entry, gigabytes);
        } else {
            let reclaim = entry.note.as_deref().map(reclaim_costing);
            items.describe(item, kind_named(entry.kind.as_deref()), reclaim);
        }
    }
}

fn reclaim_costing(cost: &str) -> Reclaim {
    let mut all = Reclaim::ALL.into_iter();
    all.find(|reclaim| reclaim.cost() == cost)
        .expect("the sample states a known cost")
}

fn bytes(gigabytes: f64) -> u64 {
    (gigabytes * 1e9).round() as u64
}

fn kind_named(name: Option<&str>) -> Kind {
    match name {
        Some("nix") => Kind::Nix,
        Some("apps") => Kind::Apps,
        Some("code") => Kind::Projects,
        Some("media") => Kind::Media,
        _ => Kind::System,
    }
}
