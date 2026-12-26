mod packed;

use std::{cmp::Reverse, ops::Range};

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

pub const ROOT_ITEM: u32 = 0;
pub const NO_PARENT: u32 = u32::MAX;

#[derive(Clone)]
struct Item {
    parent: u32,
    name_start: u32,
    name_length: u32,
    bytes: u64,
    kind: Option<Kind>,
    reclaimable: bool,
}

#[derive(Clone)]
pub struct Items {
    names: String,
    list: Vec<Item>,
}

impl Default for Items {
    fn default() -> Self {
        let mut items = Self {
            names: String::new(),
            list: Vec::new(),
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
            kind: None,
            reclaimable: false,
        });
        self.list.len() as u32 - 1
    }

    pub fn take_bytes(&mut self, item: u32) -> u64 {
        std::mem::take(&mut self.list[item as usize].bytes)
    }

    pub fn describe(&mut self, item: u32, kind: Kind, reclaimable: bool) {
        let item = &mut self.list[item as usize];
        item.kind = Some(kind);
        item.reclaimable = reclaimable;
    }

    pub fn placed_bytes(&self) -> u64 {
        sizes(&self.list, &Children::new(&self.list))[ROOT_ITEM as usize]
    }

    fn name(&self, item: u32) -> &str {
        let item = &self.list[item as usize];
        &self.names[item.name_start as usize..][..item.name_length as usize]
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

pub struct Node {
    name: Range<u32>,
    first_child: u32,
    child_count: u32,
    pub parent: Option<NodeId>,
    pub bytes: u64,
    pub kind: Kind,
    pub reclaimable: bool,
}

impl Node {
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
        let children = Children::new(&items.list);
        let sizes = sizes(&items.list, &children);
        let mut tree = Self {
            names: String::new(),
            nodes: vec![Node {
                name: 0..0,
                first_child: 0,
                child_count: 0,
                parent: None,
                bytes: sizes[ROOT_ITEM as usize],
                kind: Kind::System,
                reclaimable: false,
            }],
        };
        let mut sources = vec![ROOT_ITEM];
        let mut own_kinds = vec![items.list[ROOT_ITEM as usize].kind];
        let mut position = 0;
        while position < tree.nodes.len() {
            let mut visible = visible(&children, &sizes, sources[position]);
            visible.sort_by_key(|&item| Reverse(sizes[item as usize]));
            tree.nodes[position].first_child = tree.nodes.len() as u32;
            tree.nodes[position].child_count = visible.len() as u32;
            for first in visible {
                let start = tree.names.len() as u32;
                tree.names.push_str(items.name(first));
                let mut last = first;
                while let Some(only) = single_folder_inside(&children, &sizes, last) {
                    tree.names.push('/');
                    tree.names.push_str(items.name(only));
                    last = only;
                }
                let item = &items.list[last as usize];
                tree.nodes.push(Node {
                    name: start..tree.names.len() as u32,
                    first_child: 0,
                    child_count: 0,
                    parent: Some(NodeId(position as u32)),
                    bytes: sizes[last as usize],
                    kind: Kind::System,
                    reclaimable: item.reclaimable,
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
        tree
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
        &self.nodes[id.0 as usize]
    }

    pub fn name(&self, id: NodeId) -> &str {
        let name = &self.node(id).name;
        &self.names[name.start as usize..name.end as usize]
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

    pub fn items(&self) -> impl Iterator<Item = &Node> {
        self.nodes.iter().filter(|node| !node.has_children())
    }
}

fn starts_with_step(longer: &str, shorter: &str) -> bool {
    longer
        .strip_prefix(shorter)
        .is_some_and(|after| after.is_empty() || after.starts_with('/'))
}

fn sizes(items: &[Item], children: &Children) -> Vec<u64> {
    let mut reached = vec![ROOT_ITEM];
    let mut position = 0;
    while position < reached.len() {
        reached.extend(children.of(reached[position]));
        position += 1;
    }
    let mut sizes = vec![0u64; items.len()];
    for &item in reached.iter().rev() {
        let index = item as usize;
        sizes[index] = sizes[index].saturating_add(items[index].bytes);
        if item != ROOT_ITEM {
            let parent = items[index].parent as usize;
            sizes[parent] = sizes[parent].saturating_add(sizes[index]);
        }
    }
    sizes
}

fn visible(children: &Children, sizes: &[u64], item: u32) -> Vec<u32> {
    let has_size = |&&child: &&u32| sizes[child as usize] > 0;
    children.of(item).iter().filter(has_size).copied().collect()
}

fn single_folder_inside(children: &Children, sizes: &[u64], item: u32) -> Option<u32> {
    let mut visible = children
        .of(item)
        .iter()
        .filter(|&&child| sizes[child as usize] > 0);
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
