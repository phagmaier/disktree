mod packed;
mod rearranged;

use std::{cmp::Reverse, collections::BinaryHeap, ops::Range, path::Path};

pub use self::rearranged::{Move, Renumbering};
use crate::reclaim::Reclaim;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Nix,
    Apps,
    Projects,
    Media,
    System,
    Mixed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NodeId(u32);

impl NodeId {
    pub fn index(self) -> usize {
        self.0 as usize
    }
}

const STORE_HASH_LENGTH: usize = 32;
const STORE_HASH_DIGITS: &[u8] = b"0123456789abcdfghijklmnpqrsvwxyz";

pub const ROOT_ITEM: u32 = 0;
pub const NO_PARENT: u32 = u32::MAX;
pub(crate) const OTHER: &str = "Other";

#[derive(Clone)]
struct Item {
    parent: u32,
    name_start: u32,
    name_length: u32,
    bytes: u64,
    listed: u64,
    kind: Option<Kind>,
    reclaim: Option<Reclaim>,
}

#[derive(Clone, Copy)]
pub struct Link {
    pub parent: u32,
    name_start: u32,
    name_length: u32,
}

#[derive(Clone)]
pub struct Items {
    names: String,
    list: Vec<Item>,
    links: Vec<(u32, Link)>,
}

impl Default for Items {
    fn default() -> Self {
        let mut items = Self {
            names: String::new(),
            list: Vec::new(),
            links: Vec::new(),
        };
        items.add(NO_PARENT, "", 0);
        items
    }
}

impl Items {
    pub fn add(&mut self, parent: u32, name: &str, bytes: u64) -> u32 {
        let name_start = self.names.len() as u32;
        self.names.push_str(name);
        self.list.push(Item {
            parent,
            name_start,
            name_length: name.len() as u32,
            bytes,
            listed: bytes,
            kind: None,
            reclaim: None,
        });
        self.list.len() as u32 - 1
    }

    pub fn add_link(&mut self, item: u32, parent: u32, name: &str) {
        let link = Link {
            parent,
            name_start: self.names.len() as u32,
            name_length: name.len() as u32,
        };
        self.names.push_str(name);
        self.links.push((item, link));
    }

    pub fn move_to(&mut self, item: u32, link: Link) {
        let item = &mut self.list[item as usize];
        item.parent = link.parent;
        item.name_start = link.name_start;
        item.name_length = link.name_length;
    }

    pub fn set_listed(&mut self, item: u32, listed: u64) {
        self.list[item as usize].listed = listed;
    }

    pub fn take_sizes(&mut self, item: u32) -> u64 {
        let item = &mut self.list[item as usize];
        item.listed = 0;
        std::mem::take(&mut item.bytes)
    }

    pub fn describe(&mut self, item: u32, kind: Kind, reclaim: Option<Reclaim>) {
        let item = &mut self.list[item as usize];
        item.kind = Some(kind);
        item.reclaim = reclaim;
    }

    fn place(&mut self, item: u32, parent: u32, name: &str) {
        let name_start = self.names.len() as u32;
        self.names.push_str(name);
        let link = Link {
            parent,
            name_start,
            name_length: name.len() as u32,
        };
        self.move_to(item, link);
    }

    pub fn placed_bytes(&self) -> u64 {
        sizes(&self.list, &Children::new(&self.list))[ROOT_ITEM as usize].bytes
    }

    fn name(&self, item: u32) -> &str {
        let item = &self.list[item as usize];
        self.name_at(item.name_start, item.name_length)
    }

    fn name_at(&self, start: u32, length: u32) -> &str {
        &self.names[start as usize..][..length as usize]
    }
}

struct Children {
    starts: Vec<u32>,
    list: Vec<u32>,
}

impl Children {
    fn new(items: &[Item]) -> Self {
        let mut starts = vec![0u32; items.len() + 1];
        let has_parent = |item: &&Item| (item.parent as usize) < items.len();
        for item in items.iter().filter(has_parent) {
            starts[item.parent as usize + 1] += 1;
        }
        for index in 1..starts.len() {
            starts[index] += starts[index - 1];
        }
        let mut next = starts.clone();
        let mut list = vec![0; starts[items.len()] as usize];
        for (index, item) in items.iter().enumerate() {
            if has_parent(&item) {
                let slot = &mut next[item.parent as usize];
                list[*slot as usize] = index as u32;
                *slot += 1;
            }
        }
        Self { starts, list }
    }

    fn of(&self, item: u32) -> &[u32] {
        let item = item as usize;
        &self.list[self.starts[item] as usize..self.starts[item + 1] as usize]
    }
}

pub struct Contents<'a> {
    items: &'a Items,
    children: Children,
}

impl<'a> Contents<'a> {
    pub fn new(items: &'a Items) -> Self {
        Self {
            items,
            children: Children::new(&items.list),
        }
    }

    pub fn name(&self, item: u32) -> &'a str {
        self.items.name(item)
    }

    pub fn count(&self) -> usize {
        self.items.list.len()
    }

    pub fn own_bytes(&self, item: u32) -> u64 {
        self.items.list[item as usize].bytes
    }

    pub fn links(&self) -> impl Iterator<Item = (u32, Link)> {
        self.items.links.iter().copied()
    }

    pub fn link_name(&self, link: Link) -> &'a str {
        self.items.name_at(link.name_start, link.name_length)
    }

    pub fn inside(&self, folder: u32) -> &[u32] {
        self.children.of(folder)
    }

    pub fn at(&self, path: &str) -> Vec<u32> {
        let steps = path.split('/').filter(|step| !step.is_empty());
        steps.fold(vec![ROOT_ITEM], |folders, step| {
            folders
                .into_iter()
                .flat_map(|folder| self.inside(folder))
                .filter(|&&item| self.name(item) == step)
                .copied()
                .collect()
        })
    }

    pub fn visible_in(&self, folder: &Path) -> Vec<u32> {
        self.at(&folder.to_string_lossy())
            .into_iter()
            .flat_map(|folder| self.inside(folder))
            .filter(|&&item| !self.name(item).starts_with('.'))
            .copied()
            .collect()
    }

    pub fn path(&self, item: u32) -> String {
        let parent = |&item: &u32| Some(self.items.list[item as usize].parent);
        let mut steps: Vec<_> = std::iter::successors(Some(item), parent)
            .take_while(|&item| item != ROOT_ITEM)
            .collect();
        steps.reverse();
        steps
            .into_iter()
            .flat_map(|item| ["/", self.name(item)])
            .collect()
    }
}

pub struct Node {
    name: Range<u32>,
    first_child: u32,
    child_count: u32,
    pub parent: Option<NodeId>,
    pub bytes: u64,
    pub listed: u64,
    pub kind: Kind,
    pub reclaim: Option<Reclaim>,
}

impl Node {
    pub fn is_offered(&self) -> bool {
        self.reclaim.is_some_and(Reclaim::is_offered)
    }

    pub fn has_children(&self) -> bool {
        self.child_count > 0
    }

    pub fn children(&self) -> impl ExactSizeIterator<Item = NodeId> + use<> {
        (self.first_child..self.first_child + self.child_count).map(NodeId)
    }
}

pub struct Tree {
    names: String,
    nodes: Vec<Node>,
}

impl Tree {
    pub fn new(items: &Items, kinds: &[(String, Kind)]) -> Self {
        Self::described(&Contents::new(items), kinds, &[])
    }

    pub fn described(
        contents: &Contents,
        kinds: &[(String, Kind)],
        reclaimable: &[(String, Reclaim)],
    ) -> Self {
        Self::with_sources(contents, kinds, reclaimable).0
    }

    fn with_sources(
        contents: &Contents,
        kinds: &[(String, Kind)],
        reclaimable: &[(String, Reclaim)],
    ) -> (Self, Vec<u32>) {
        let Contents { items, children } = contents;
        let sizes = sizes(&items.list, children);
        let mut tree = Self {
            names: String::new(),
            nodes: vec![Node {
                name: 0..0,
                first_child: 0,
                child_count: 0,
                parent: None,
                bytes: sizes[ROOT_ITEM as usize].bytes,
                listed: sizes[ROOT_ITEM as usize].listed,
                kind: Kind::System,
                reclaim: None,
            }],
        };
        let mut sources = vec![ROOT_ITEM];
        let mut own_kinds = vec![items.list[ROOT_ITEM as usize].kind];
        let mut position = 0;
        while position < tree.nodes.len() {
            let mut visible = visible(children, &sizes, sources[position]);
            visible.sort_by_key(|&item| Reverse(sizes[item as usize].bytes));
            tree.nodes[position].first_child = tree.nodes.len() as u32;
            tree.nodes[position].child_count = visible.len() as u32;
            for first in visible {
                let start = tree.names.len() as u32;
                tree.names.push_str(items.name(first));
                let mut last = first;
                let mut reclaim = items.list[first as usize].reclaim;
                while let Some(only) = single_folder_inside(children, &sizes, last) {
                    tree.names.push('/');
                    tree.names.push_str(items.name(only));
                    last = only;
                    reclaim = reclaim.or(items.list[only as usize].reclaim);
                }
                let item = &items.list[last as usize];
                tree.nodes.push(Node {
                    name: start..tree.names.len() as u32,
                    first_child: 0,
                    child_count: 0,
                    parent: Some(NodeId(position as u32)),
                    bytes: sizes[last as usize].bytes,
                    listed: sizes[last as usize].listed,
                    kind: Kind::System,
                    reclaim,
                });
                sources.push(last);
                own_kinds.push(item.kind);
            }
            position += 1;
        }
        for (path, kind) in kinds {
            if let Some(NodeId(index)) = tree.find(path) {
                own_kinds[index as usize] = Some(*kind);
            }
        }
        tree.spread_kinds(&own_kinds);
        for (path, reclaim) in reclaimable {
            if let Some(NodeId(index)) = tree.find(path) {
                tree.nodes[index as usize].reclaim = Some(*reclaim);
            }
        }
        tree.spread_reclaim();
        (tree, sources)
    }

    pub fn mark_reclaimable(&mut self, marks: impl Iterator<Item = (NodeId, Option<Reclaim>)>) {
        for (marked, reclaim) in marks {
            let mut unvisited = vec![marked];
            while let Some(node) = unvisited.pop() {
                self.nodes[node.index()].reclaim = reclaim;
                unvisited.extend(self.node(node).children());
            }
        }
    }

    fn spread_reclaim(&mut self) {
        for index in 0..self.nodes.len() {
            let outer = self.nodes[index].parent.map(|parent| self.node(parent));
            if let Some(reclaim) = outer.and_then(|outer| outer.reclaim) {
                self.nodes[index].reclaim = Some(reclaim);
            }
        }
    }

    pub fn reclaim_entries(&self) -> Vec<(NodeId, Reclaim)> {
        let is_outermost = |node: &Node| {
            node.parent
                .is_none_or(|parent| self.node(parent).reclaim.is_none())
        };
        (0..)
            .map(NodeId)
            .zip(&self.nodes)
            .filter(|(_, node)| is_outermost(node))
            .filter_map(|(id, node)| Some((id, node.reclaim?)))
            .collect()
    }

    pub fn total(&self, nodes: impl Iterator<Item = NodeId>) -> u64 {
        nodes
            .map(|id| self.node(id).bytes)
            .fold(0, u64::saturating_add)
    }

    fn spread_kinds(&mut self, own: &[Option<Kind>]) {
        for index in 0..self.nodes.len() {
            let inherited = self.nodes[index]
                .parent
                .map_or(Kind::System, |parent| self.node(parent).kind);
            self.nodes[index].kind = own[index].unwrap_or(inherited);
        }
        for index in (0..self.nodes.len()).rev() {
            let mut kinds = self.nodes[index]
                .children()
                .map(|child| self.node(child).kind);
            let shared = match kinds.next() {
                Some(first) if kinds.all(|kind| kind == first) => first,
                Some(_) => Kind::Mixed,
                None => continue,
            };
            self.nodes[index].kind = shared;
        }
    }

    pub fn root(&self) -> NodeId {
        NodeId(0)
    }

    pub fn node(&self, id: NodeId) -> &Node {
        &self.nodes[id.index()]
    }

    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    pub(crate) fn nodes_from(&self, first: usize) -> impl Iterator<Item = NodeId> {
        (first as u32..self.nodes.len() as u32).map(NodeId)
    }

    pub(crate) fn is_accounting(&self, id: NodeId) -> bool {
        self.node(id).parent == Some(self.root()) && self.name(id) == OTHER
    }

    pub fn name(&self, id: NodeId) -> &str {
        let name = &self.node(id).name;
        &self.names[name.start as usize..name.end as usize]
    }

    pub fn title(&self, id: NodeId) -> &str {
        if id == self.root() {
            "Whole disk"
        } else {
            without_store_hash(self.name(id))
        }
    }

    pub fn path(&self, id: NodeId) -> String {
        if id == self.root() {
            return "/".to_owned();
        }
        self.ancestry(id)[1..]
            .iter()
            .flat_map(|&step| ["/", self.name(step)])
            .collect()
    }

    pub fn find(&self, path: &str) -> Option<NodeId> {
        let (node, rest) = self.descend(path);
        rest.is_empty().then_some(node)
    }

    pub fn nearest(&self, path: &str) -> NodeId {
        self.descend(path).0
    }

    fn descend<'a>(&self, path: &'a str) -> (NodeId, &'a str) {
        let mut node = self.root();
        let mut rest = path.trim_matches('/');
        while !rest.is_empty() {
            let step = self.node(node).children().find_map(|child| {
                let name = self.name(child);
                if starts_with_step(name, rest) {
                    return Some((child, ""));
                }
                starts_with_step(rest, name)
                    .then(|| (child, rest[name.len()..].trim_start_matches('/')))
            });
            match step {
                Some((child, after)) => (node, rest) = (child, after),
                None => break,
            }
        }
        (node, rest)
    }

    pub fn ancestry(&self, id: NodeId) -> Vec<NodeId> {
        let mut chain: Vec<_> =
            std::iter::successors(Some(id), |&current| self.node(current).parent).collect();
        chain.reverse();
        chain
    }

    pub fn is_inside(&self, id: NodeId, folder: NodeId) -> bool {
        self.ancestry(id).contains(&folder)
    }

    pub fn largest_items(&self, folder: NodeId, count: usize) -> Vec<NodeId> {
        let mut waiting = BinaryHeap::new();
        let wait = |waiting: &mut BinaryHeap<_>, siblings: Range<u32>| {
            if !siblings.is_empty() {
                let bytes = self.node(NodeId(siblings.start)).bytes;
                waiting.push((bytes, Reverse(siblings.start), siblings.end));
            }
        };
        wait(&mut waiting, folder.0..folder.0 + 1);
        let mut largest = Vec::with_capacity(count);
        while largest.len() < count
            && let Some((_, Reverse(index), end)) = waiting.pop()
        {
            wait(&mut waiting, index + 1..end);
            let node = self.node(NodeId(index));
            if node.has_children() {
                wait(
                    &mut waiting,
                    node.first_child..node.first_child + node.child_count,
                );
            } else {
                largest.push(NodeId(index));
            }
        }
        largest
    }

    pub fn items(&self) -> impl Iterator<Item = &Node> {
        self.nodes.iter().filter(|node| !node.has_children())
    }
}

pub fn without_store_hash(name: &str) -> &str {
    let is_hash = |hash: &str| hash.bytes().all(|byte| STORE_HASH_DIGITS.contains(&byte));
    match name.split_at_checked(STORE_HASH_LENGTH) {
        Some((hash, rest)) if is_hash(hash) => rest
            .strip_prefix('-')
            .filter(|package| !package.is_empty())
            .unwrap_or(name),
        _ => name,
    }
}

fn starts_with_step(longer: &str, shorter: &str) -> bool {
    longer
        .strip_prefix(shorter)
        .is_some_and(|after| after.is_empty() || after.starts_with('/'))
}

#[derive(Clone, Copy, Default)]
struct Sizes {
    bytes: u64,
    listed: u64,
}

impl Sizes {
    fn add(&mut self, bytes: u64, listed: u64) {
        self.bytes = self.bytes.saturating_add(bytes);
        self.listed = self.listed.saturating_add(listed);
    }
}

fn sizes(items: &[Item], children: &Children) -> Vec<Sizes> {
    let mut reached = vec![ROOT_ITEM];
    let mut position = 0;
    while position < reached.len() {
        reached.extend(children.of(reached[position]));
        position += 1;
    }
    let mut sizes = vec![Sizes::default(); items.len()];
    for &item in reached.iter().rev() {
        let index = item as usize;
        sizes[index].add(items[index].bytes, items[index].listed);
        if item != ROOT_ITEM {
            let parent = items[index].parent as usize;
            let Sizes { bytes, listed } = sizes[index];
            sizes[parent].add(bytes, listed);
        }
    }
    sizes
}

fn visible(children: &Children, sizes: &[Sizes], item: u32) -> Vec<u32> {
    let has_size = |&&child: &&u32| sizes[child as usize].bytes > 0;
    children.of(item).iter().filter(has_size).copied().collect()
}

fn single_folder_inside(children: &Children, sizes: &[Sizes], item: u32) -> Option<u32> {
    let mut visible = children
        .of(item)
        .iter()
        .filter(|&&child| sizes[child as usize].bytes > 0);
    let only = *visible.next()?;
    let is_folder = !children.of(only).is_empty();
    (visible.next().is_none() && is_folder).then_some(only)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nested() -> Tree {
        let mut items = Items::default();
        let home = items.add(ROOT_ITEM, "home", 0);
        let user = items.add(home, "user", 0);
        let local = items.add(user, ".local", 0);
        let share = items.add(local, "share", 0);
        items.add(share, "large", 50);
        items.add(share, "small", 10);
        items.add(user, "empty", 0);
        items.add(user, "file", 30);
        items.add(NO_PARENT, "nowhere", 1000);
        Tree::new(&items, &[("/home/user/.local".into(), Kind::Apps)])
    }

    #[test]
    fn folders_add_up_and_leave_out_what_has_no_place() {
        let tree = nested();
        assert_eq!(tree.node(tree.root()).bytes, 90);
        let chain = tree.find("/home/user/.local/share").unwrap();
        assert_eq!(tree.name(chain), ".local/share");
        assert_eq!(tree.node(chain).bytes, 60);
        assert_eq!(tree.node(chain).kind, Kind::Apps);
        assert_eq!(tree.node(tree.root()).kind, Kind::Mixed);
        assert_eq!(tree.find("/home/user/empty"), None);
    }

    #[test]
    fn store_packages_are_titled_without_their_hash() {
        let hash = "00103bvbja0pw6mjm3hpawsk5355kk57";
        assert_eq!(
            without_store_hash(&format!("{hash}-libgudev-238/lib")),
            "libgudev-238/lib"
        );
        let checksum = "0123456789abcdef0123456789abcdef-x";
        for unchanged in [hash, "short-name", checksum, &format!("{hash}-")] {
            assert_eq!(without_store_hash(unchanged), unchanged);
        }
    }

    #[test]
    fn a_chain_lists_only_what_is_inside_the_folder_it_names() {
        let mut items = Items::default();
        let outer = items.add(ROOT_ITEM, "outer", 0);
        let inner = items.add(outer, "inner", 0);
        items.add(inner, "original", 70);
        let copy = items.add(outer, "copy sharing its data", 0);
        items.set_listed(copy, 70);
        let tree = Tree::new(&items, &[]);
        let chain = tree.node(tree.find("/outer/inner").unwrap());
        assert_eq!((chain.bytes, chain.listed), (70, 70));
        assert_eq!(tree.node(tree.root()).listed, 140);
    }

    #[test]
    fn the_largest_items_are_found_at_any_depth_in_order() {
        let mut items = Items::default();
        let mut sizes = Vec::new();
        for folder in 0..12u64 {
            let mut parent = ROOT_ITEM;
            for depth in 0..=folder % 4 {
                parent = items.add(parent, &format!("folder {folder} {depth}"), 0);
                for file in 0..5 {
                    let bytes = 1 + (folder * 7919 + depth * 104_729 + file * 1_299_709) % 5003;
                    items.add(parent, &format!("file {file}"), bytes);
                    sizes.push(bytes);
                }
            }
        }
        sizes.sort_by_key(|&bytes| Reverse(bytes));
        let tree = Tree::new(&items, &[]);
        let largest = |count| -> Vec<_> {
            let found = tree.largest_items(tree.root(), count);
            assert!(found.iter().all(|&id| !tree.node(id).has_children()));
            found.iter().map(|&id| tree.node(id).bytes).collect()
        };
        assert_eq!(largest(14), sizes[..14]);
        assert_eq!(largest(sizes.len() + 1), sizes);
    }

    #[test]
    fn a_missing_folder_gives_its_nearest_surviving_parent() {
        let tree = nested();
        let nearest = |path| tree.path(tree.nearest(path));
        assert_eq!(
            nearest("/home/user/.local/share/gone/deep"),
            "/home/user/.local/share"
        );
        assert_eq!(nearest("/home"), "/home/user");
        assert_eq!(nearest("/home/user/.loc"), "/home/user");
        assert_eq!(nearest("/elsewhere"), "/");
    }

    #[test]
    fn folders_that_contain_each_other_are_ignored() {
        let mut items = Items::default();
        items.add(2, "a", 1);
        items.add(1, "b", 1);
        items.add(ROOT_ITEM, "file", 5);
        let tree = Tree::new(&items, &[]);
        assert_eq!(tree.node(tree.root()).bytes, 5);
    }
}
