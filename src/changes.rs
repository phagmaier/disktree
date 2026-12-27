use std::{cmp::Ordering, cmp::Reverse, collections::HashSet};

use jiff::Timestamp;

use crate::{
    format,
    tree::{Kind, Move, NodeId, Renumbering, Tree},
};

const LISTED_CHANGES: usize = 50;

pub enum Comparison {
    Pending,
    Missing,
    Found(Changes),
}

pub struct Changes {
    pub since: Timestamp,
    pub total: Difference,
    pub listed: Vec<Change>,
    pub unlisted_count: usize,
    pub unlisted: Difference,
    earlier_sizes: Vec<u64>,
}

#[derive(Clone)]
pub struct Change {
    pub name: String,
    pub folder: String,
    pub kind: Kind,
    pub size: Difference,
    pub nearest: NodeId,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Difference {
    pub before: u64,
    pub after: u64,
}

impl Difference {
    pub fn amount(self) -> u64 {
        self.before.abs_diff(self.after)
    }

    pub fn describe(self) -> String {
        let sign = match self.after.cmp(&self.before) {
            Ordering::Greater => "+",
            Ordering::Less => "−",
            Ordering::Equal => "",
        };
        format!("{sign}{}", format::size(self.amount()))
    }
}

impl Change {
    fn path(&self) -> String {
        format!("{}/{}", self.folder.trim_end_matches('/'), self.name)
    }

    pub fn is_deleted(&self) -> bool {
        self.size.after == 0
    }

    pub fn relation(&self) -> &'static str {
        match self.size {
            Difference { before: 0, .. } => "New in",
            Difference { after: 0, .. } => "Deleted from",
            Difference { before, after } if after > before => "Grew in",
            _ => "Shrank in",
        }
    }
}

impl Changes {
    pub fn between(old: &Tree, new: &Tree, since: Timestamp) -> Self {
        let mut earlier_sizes = vec![0; new.node_count()];
        let mut found = Vec::new();
        let mut unvisited = vec![(Place::root(old), Place::root(new))];
        while let Some((before, after)) = unvisited.pop() {
            if after.is_whole_name_reached() {
                earlier_sizes[after.node.index()] = before.bytes();
            }
            for (before, after) in paired(before.contents(), after.contents()) {
                match (before, after) {
                    (Some(before), Some(after)) if before.is_folder() && after.is_folder() => {
                        unvisited.push((before, after));
                    }
                    (Some(before), Some(after)) if before.is_folder() != after.is_folder() => {
                        found.push(Found::deleted(before));
                        found.push(Found::new(after));
                    }
                    (Some(before), Some(after)) => {
                        earlier_sizes[after.node.index()] = before.bytes();
                        if before.bytes() != after.bytes() {
                            found.push(Found {
                                before: Some(before),
                                after: Some(after),
                            });
                        }
                    }
                    (Some(before), None) => found.push(Found::deleted(before)),
                    (None, Some(after)) => found.push(Found::new(after)),
                    (None, None) => {}
                }
            }
        }
        found.sort_by_key(|found| Reverse(found.size().amount()));
        let unlisted = found.split_off(found.len().min(LISTED_CHANGES));
        Self {
            since,
            total: Difference {
                before: old.node(old.root()).bytes,
                after: new.node(new.root()).bytes,
            },
            listed: found
                .iter()
                .filter_map(|found| found.describe(new))
                .collect(),
            unlisted_count: unlisted.len(),
            unlisted: unlisted
                .iter()
                .map(Found::size)
                .fold(Difference::default(), |sum, size| Difference {
                    before: sum.before.saturating_add(size.before),
                    after: sum.after.saturating_add(size.after),
                }),
            earlier_sizes,
        }
    }

    pub fn after(&self, moves: &[Move], tree: &Tree, renumbering: &Renumbering) -> Self {
        let earlier_size = |(node, origin): (NodeId, Option<NodeId>)| match origin {
            Some(origin) => self.earlier_sizes[origin.index()],
            None => tree.node(node).bytes,
        };
        let still_there = |change: &&Change| {
            let path = change.path();
            !moves.iter().any(|moved| moved.takes(&path))
        };
        Self {
            since: self.since,
            total: Difference {
                before: self.total.before,
                after: tree.node(tree.root()).bytes,
            },
            listed: self
                .listed
                .iter()
                .filter(still_there)
                .map(|change| Change {
                    nearest: tree.nearest(&change.path()),
                    ..change.clone()
                })
                .collect(),
            unlisted_count: self.unlisted_count,
            unlisted: self.unlisted,
            earlier_sizes: renumbering.origins().map(earlier_size).collect(),
        }
    }

    pub fn of(&self, tree: &Tree, node: NodeId) -> Difference {
        Difference {
            before: self.earlier_sizes[node.index()],
            after: tree.node(node).bytes,
        }
    }

    pub fn highlight(&self, tree: &Tree) -> Highlight {
        let mut highlight = Highlight::default();
        for change in &self.listed {
            if change.is_deleted() {
                highlight.lead_to(tree, change.nearest);
            } else {
                highlight.add(tree, change.nearest);
            }
        }
        highlight
    }
}

#[derive(Default)]
pub struct Highlight {
    whole: HashSet<NodeId>,
    leading_there: HashSet<NodeId>,
}

impl Highlight {
    pub fn of(tree: &Tree, nodes: impl Iterator<Item = NodeId>) -> Self {
        let mut highlight = Self::default();
        nodes.for_each(|node| highlight.add(tree, node));
        highlight
    }

    fn add(&mut self, tree: &Tree, node: NodeId) {
        self.whole.insert(node);
        self.lead_to(tree, node);
    }

    fn lead_to(&mut self, tree: &Tree, node: NodeId) {
        self.leading_there.extend(tree.ancestry(node));
    }

    pub fn covers(&self, tree: &Tree, node: NodeId) -> bool {
        self.leading_there.contains(&node)
            || std::iter::successors(Some(node), |&node| tree.node(node).parent)
                .any(|node| self.whole.contains(&node))
    }
}

#[derive(Clone, Copy)]
struct Place<'a> {
    tree: &'a Tree,
    node: NodeId,
    name: &'a str,
}

impl<'a> Place<'a> {
    fn root(tree: &'a Tree) -> Self {
        Self {
            tree,
            node: tree.root(),
            name: "",
        }
    }

    fn bytes(self) -> u64 {
        self.tree.node(self.node).bytes
    }

    fn step(self) -> &'a str {
        self.name
            .split_once('/')
            .map_or(self.name, |(step, _)| step)
    }

    fn is_whole_name_reached(self) -> bool {
        !self.name.contains('/')
    }

    fn is_folder(self) -> bool {
        !self.is_whole_name_reached() || self.tree.node(self.node).has_children()
    }

    fn contents(self) -> Vec<Self> {
        if let Some((_, name)) = self.name.split_once('/') {
            return vec![Self { name, ..self }];
        }
        let mut contents: Vec<_> = self
            .tree
            .node(self.node)
            .children()
            .map(|node| Self {
                tree: self.tree,
                node,
                name: self.tree.name(node),
            })
            .collect();
        contents.sort_by_key(|place| place.step());
        contents
    }
}

fn paired<'a>(
    before: Vec<Place<'a>>,
    after: Vec<Place<'a>>,
) -> impl Iterator<Item = (Option<Place<'a>>, Option<Place<'a>>)> {
    let mut before = before.into_iter().peekable();
    let mut after = after.into_iter().peekable();
    std::iter::from_fn(move || {
        let order = match (before.peek(), after.peek()) {
            (Some(before), Some(after)) => before.step().cmp(after.step()),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => return None,
        };
        Some((
            before.next_if(|_| order.is_le()),
            after.next_if(|_| order.is_ge()),
        ))
    })
}

struct Found<'a> {
    before: Option<Place<'a>>,
    after: Option<Place<'a>>,
}

impl<'a> Found<'a> {
    fn new(after: Place<'a>) -> Self {
        Self {
            before: None,
            after: Some(after),
        }
    }

    fn deleted(before: Place<'a>) -> Self {
        Self {
            before: Some(before),
            after: None,
        }
    }

    fn size(&self) -> Difference {
        Difference {
            before: self.before.map_or(0, Place::bytes),
            after: self.after.map_or(0, Place::bytes),
        }
    }

    fn describe(&self, new: &Tree) -> Option<Change> {
        let place = self.after.or(self.before)?;
        let path = place.tree.path(place.node);
        let folder = path
            .strip_suffix(place.name)
            .map_or("", |folder| folder.trim_end_matches('/'));
        Some(Change {
            name: place.name.to_owned(),
            folder: if folder.is_empty() { "/" } else { folder }.to_owned(),
            kind: place.tree.node(place.node).kind,
            size: self.size(),
            nearest: self
                .after
                .map_or_else(|| new.nearest(&path), |after| after.node),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::{Items, ROOT_ITEM};

    fn tree(files: &[(&str, u64)]) -> Tree {
        let mut items = Items::default();
        let mut folders = std::collections::HashMap::new();
        for &(path, bytes) in files {
            let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
            let mut parent = ROOT_ITEM;
            let mut so_far = String::new();
            for step in folder.split('/').filter(|step| !step.is_empty()) {
                so_far = format!("{so_far}/{step}");
                parent = *folders
                    .entry(so_far.clone())
                    .or_insert_with(|| items.add(parent, step, 0));
            }
            items.add(parent, name, bytes);
        }
        Tree::new(&items, &[])
    }

    fn compare(old: &[(&str, u64)], new: &[(&str, u64)]) -> (Tree, Changes) {
        let new = tree(new);
        let changes = Changes::between(&tree(old), &new, Timestamp::UNIX_EPOCH);
        (new, changes)
    }

    fn listed(changes: &Changes) -> Vec<(&str, &str, &str, String)> {
        changes
            .listed
            .iter()
            .map(|change| {
                (
                    change.relation(),
                    change.folder.as_str(),
                    change.name.as_str(),
                    change.size.describe(),
                )
            })
            .collect()
    }

    const MB: u64 = 1_000_000;

    #[test]
    fn added_grown_shrunk_and_deleted_items_list_their_amounts_largest_first() {
        let (tree, changes) = compare(
            &[
                ("home/films/old", 700 * MB),
                ("home/films/kept", 50 * MB),
                ("home/log", 100 * MB),
                ("home/cache", 90 * MB),
            ],
            &[
                ("home/films/kept", 50 * MB),
                ("home/films/new", 400 * MB),
                ("home/log", 130 * MB),
                ("home/cache", 70 * MB),
            ],
        );
        let expected = [
            ("Deleted from", "/home/films", "old", "−700 MB".to_owned()),
            ("New in", "/home/films", "new", "+400 MB".to_owned()),
            ("Grew in", "/home", "log", "+30 MB".to_owned()),
            ("Shrank in", "/home", "cache", "−20 MB".to_owned()),
        ];
        assert_eq!(listed(&changes), expected);
        assert_eq!(changes.total.describe(), "−290 MB");
        assert_eq!(tree.path(changes.listed[0].nearest), "/home/films");
        let size_of = |path| changes.of(&tree, tree.find(path).unwrap()).describe();
        assert_eq!(size_of("/home/films"), "−300 MB");
        assert_eq!(size_of("/home/films/new"), "+400 MB");
        assert_eq!(size_of("/home/films/kept"), "0 MB");
    }

    #[test]
    fn whole_new_and_deleted_folders_are_one_item_each() {
        let (_, changes) = compare(
            &[("keep", 5 * MB), ("gone/a/x", 3 * MB), ("gone/b", 4 * MB)],
            &[("keep", 5 * MB), ("made/in/x", 9 * MB), ("made/in/y", MB)],
        );
        let expected = [
            ("New in", "/", "made/in", "+10 MB".to_owned()),
            ("Deleted from", "/", "gone", "−7 MB".to_owned()),
        ];
        assert_eq!(listed(&changes), expected);
    }

    #[test]
    fn folders_joined_into_one_block_in_only_one_scan_still_match() {
        let apart = [
            ("local/share/x", 10 * MB),
            ("local/share/y", 10 * MB),
            ("local/state", 2 * MB),
        ];
        let joined = &apart[..2];
        let (tree, changes) = compare(&apart, joined);
        let deleted = ("Deleted from", "/local", "state", "−2 MB".to_owned());
        assert_eq!(listed(&changes), [deleted]);
        let folder = tree.find("/local/share").unwrap();
        assert_eq!(changes.of(&tree, folder).amount(), 0);

        let (tree, changes) = compare(joined, &apart);
        let added = ("New in", "/local", "state", "+2 MB".to_owned());
        assert_eq!(listed(&changes), [added]);
        let folder = tree.find("/local").unwrap();
        assert_eq!(changes.of(&tree, folder).describe(), "+2 MB");

        let (_, changes) = compare(&[("a/b/x", MB), ("z", MB)], &[("a/c/x", MB), ("z", MB)]);
        let mut names: Vec<_> = listed(&changes).into_iter().map(|row| row.2).collect();
        names.sort();
        assert_eq!(names, ["b", "c"]);
    }

    #[test]
    fn a_file_replaced_by_a_folder_is_deleted_and_new() {
        let (tree, changes) = compare(&[("a", 3 * MB)], &[("a/x", MB), ("a/y", MB)]);
        let expected = [
            ("Deleted from", "/", "a", "−3 MB".to_owned()),
            ("New in", "/", "a", "+2 MB".to_owned()),
        ];
        assert_eq!(listed(&changes), expected);
        assert_eq!(tree.path(changes.listed[1].nearest), "/a");
    }

    #[test]
    fn smaller_changes_past_the_list_are_counted_and_added_up() {
        let names: Vec<_> = (0..60).map(|index| format!("file {index}")).collect();
        let files: Vec<_> = names.iter().map(String::as_str).zip(1..).collect();
        let (_, changes) = compare(&[], &files);
        assert_eq!(changes.listed.len(), 50);
        assert_eq!(changes.listed[0].size.after, 60);
        assert_eq!(changes.unlisted_count, 10);
        assert_eq!(changes.unlisted.after, (1..=10).sum::<u64>());
        let everything: u64 = changes.listed.iter().map(|change| change.size.after).sum();
        assert_eq!(everything + changes.unlisted.after, changes.total.after);
    }

    #[test]
    fn only_blocks_with_or_inside_a_listed_change_are_highlighted() {
        let (tree, changes) = compare(
            &[
                ("a/gone", MB),
                ("a/kept", MB),
                ("a/other", MB),
                ("b/kept", MB),
            ],
            &[
                ("a/kept", MB),
                ("a/other", MB),
                ("b/kept", MB),
                ("b/made/x", MB),
                ("b/made/y", MB),
                ("c", MB),
            ]
            .map(|(path, bytes)| (path, if path == "c" { 2 * bytes } else { bytes })),
        );
        let highlight = changes.highlight(&tree);
        let covers = |path| highlight.covers(&tree, tree.find(path).unwrap());
        assert!(
            ["/a", "/b", "/b/made", "/b/made/x", "/c"]
                .into_iter()
                .all(covers)
        );
        assert!(!["/a/kept", "/b/kept"].into_iter().any(covers));
    }
}
