use jiff::Timestamp;
use serde::Deserialize;

use crate::{
    changes::Changes,
    nix::{FEWEST_KEPT, Generation, Role, STORE, Share, Stay, Store},
    reclaim::Reclaim,
    scan::Usage,
    tree::{Items, Kind, ROOT_ITEM, Tree},
};

const DISK_BYTES: u64 = 918_000_000_000;
const COMPARED_SECOND: i64 = 1_797_681_600;
const GENERATIONS: [(u32, &str, f64); 15] = [
    (212, "2026-12-26", 0.0),
    (211, "2026-12-19", 0.5),
    (210, "2026-12-12", 0.9),
    (209, "2026-12-06", 0.3),
    (208, "2026-12-01", 0.7),
    (207, "2026-11-26", 0.8),
    (206, "2026-11-20", 0.5),
    (205, "2026-11-15", 1.4),
    (204, "2026-11-09", 0.3),
    (203, "2026-11-04", 0.6),
    (202, "2026-10-31", 1.1),
    (201, "2026-10-25", 0.2),
    (200, "2026-10-22", 0.9),
    (199, "2026-10-17", 0.4),
    (198, "2026-10-14", 1.3),
];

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

pub fn nix(tree: &Tree) -> Store {
    let generations =
        GENERATIONS
            .iter()
            .enumerate()
            .map(|(position, &(number, day, gigabytes))| Generation {
                number,
                system: format!("nixos-system-{number}"),
                created: format!("{day}T12:00:00Z")
                    .parse()
                    .expect("the sample dates are valid"),
                role: (position == 0).then_some(Role::Running),
                is_protected: position < FEWEST_KEPT,
                alone: bytes(gigabytes),
            });
    let size = |path: &str| {
        let node = tree.find(&format!("{STORE}{path}"));
        node.map_or(0, |node| tree.node(node).bytes)
    };
    let package = |name: &str, stay| {
        let node = tree.find(&format!("{STORE}/{name}"));
        node.map(|node| (node, stay))
    };
    let [old, unused] = ["Only in old generations", "Not used by anything"];
    let removable = GENERATIONS.iter().enumerate().skip(FEWEST_KEPT);
    let sizes = removable
        .map(|(position, (.., gigabytes))| (Stay::WhileKeeping(position + 1), bytes(*gigabytes)))
        .chain([
            (Stay::Never, size("/Not used by anything")),
            (
                Stay::Always,
                size("") - size("/Only in old generations") - size("/Not used by anything"),
            ),
        ]);
    Store::new(
        generations.collect(),
        sizes,
        [
            (Share::Running, size("/Current system")),
            (Share::Generations, size("/Only in old generations")),
            (Share::Elsewhere, size("/Dev shells")),
            (Share::Unused, size("/Not used by anything")),
        ],
        [
            package(old, Stay::WhileKeeping(GENERATIONS.len())),
            package(unused, Stay::Never),
        ]
        .into_iter()
        .flatten()
        .collect(),
    )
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
