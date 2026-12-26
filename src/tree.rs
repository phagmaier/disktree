use std::cmp::Reverse;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Nix,
    Apps,
    Projects,
    Media,
    System,
    Mixed,
}

pub struct Entry {
    pub name: String,
    pub content: Content,
}

pub enum Content {
    Folder(Vec<Entry>),
    Item {
        bytes: u64,
        kind: Kind,
        reclaimable: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NodeId(usize);

pub struct Node {
    pub path: String,
    pub name: String,
    pub parent: Option<NodeId>,
    pub children: Vec<NodeId>,
    pub bytes: u64,
    pub kind: Kind,
    pub reclaimable: bool,
}

pub struct Tree {
    nodes: Vec<Node>,
}

impl Tree {
    pub fn new(root: Entry) -> Self {
        let mut tree = Self { nodes: Vec::new() };
        tree.insert(root, None);
        tree
    }

    pub fn root(&self) -> NodeId {
        NodeId(0)
    }

    pub fn node(&self, id: NodeId) -> &Node {
        &self.nodes[id.0]
    }

    pub fn find(&self, path: &str) -> Option<NodeId> {
        self.nodes
            .iter()
            .position(|node| node.path == path)
            .map(NodeId)
    }

    pub fn ancestry(&self, id: NodeId) -> Vec<NodeId> {
        let mut chain: Vec<_> =
            std::iter::successors(Some(id), |&current| self.node(current).parent).collect();
        chain.reverse();
        chain
    }

    pub fn items(&self) -> impl Iterator<Item = &Node> {
        self.nodes.iter().filter(|node| node.children.is_empty())
    }

    fn insert(&mut self, entry: Entry, parent: Option<NodeId>) -> NodeId {
        let Entry {
            mut name,
            mut content,
        } = entry;
        if parent.is_some() {
            (name, content) = join_single_folder_chain(name, content);
        }
        let path = match parent.map(|id| self.node(id).path.as_str()) {
            None => "/".to_owned(),
            Some("/") => format!("/{name}"),
            Some(parent_path) => format!("{parent_path}/{name}"),
        };
        let id = NodeId(self.nodes.len());
        let (bytes, kind, reclaimable, entries) = match content {
            Content::Folder(entries) => (0, Kind::Mixed, false, entries),
            Content::Item {
                bytes,
                kind,
                reclaimable,
            } => (bytes, kind, reclaimable, Vec::new()),
        };
        self.nodes.push(Node {
            path,
            name,
            parent,
            children: Vec::new(),
            bytes,
            kind,
            reclaimable,
        });
        if !entries.is_empty() {
            self.insert_children(id, entries);
        }
        id
    }

    fn insert_children(&mut self, id: NodeId, entries: Vec<Entry>) {
        let mut children: Vec<_> = entries
            .into_iter()
            .map(|entry| self.insert(entry, Some(id)))
            .collect();
        children.retain(|&child| self.node(child).bytes > 0);
        children.sort_by_key(|&child| Reverse(self.node(child).bytes));
        let bytes = children.iter().map(|&child| self.node(child).bytes).sum();
        let kind = self.shared_kind(&children);
        let node = &mut self.nodes[id.0];
        node.bytes = bytes;
        node.kind = kind;
        node.children = children;
    }

    fn shared_kind(&self, children: &[NodeId]) -> Kind {
        let mut kinds = children.iter().map(|&child| self.node(child).kind);
        match kinds.next() {
            Some(first) if kinds.all(|kind| kind == first) => first,
            _ => Kind::Mixed,
        }
    }
}

fn join_single_folder_chain(mut name: String, mut content: Content) -> (String, Content) {
    loop {
        match content {
            Content::Folder(mut entries)
                if matches!(
                    entries.as_slice(),
                    [Entry {
                        content: Content::Folder(_),
                        ..
                    }]
                ) =>
            {
                let only = entries.remove(0);
                name = format!("{name}/{}", only.name);
                content = only.content;
            }
            settled => return (name, settled),
        }
    }
}
