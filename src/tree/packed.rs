use super::{Kind, Node, NodeId, Tree};
use crate::reclaim::Reclaim;

const KINDS: [Kind; 6] = [
    Kind::Nix,
    Kind::Apps,
    Kind::Projects,
    Kind::Media,
    Kind::System,
    Kind::Mixed,
];
const KIND_BITS: u32 = 3;
const KIND_MASK: u8 = (1 << KIND_BITS) - 1;
const LEAST_NODE_BYTES: usize = 5;

impl Tree {
    pub fn pack(&self, out: &mut Vec<u8>) {
        put_number(out, self.nodes.len() as u64);
        for node in &self.nodes {
            put_number(out, node.child_count.into());
            put_number(out, node.name.len() as u64);
            put_number(out, node.bytes);
            put_number(out, node.listed);
            let kind = KINDS.iter().position(|&kind| kind == node.kind);
            let kind = kind.expect("every kind is listed") as u8;
            let reclaim = node.reclaim.map_or(0, |reclaim| {
                let position = Reclaim::ALL.iter().position(|&other| other == reclaim);
                position.expect("every way to reclaim is listed") as u8 + 1
            });
            out.push(kind | reclaim << KIND_BITS);
        }
        out.extend(self.names.as_bytes());
    }

    pub fn unpack(mut packed: &[u8]) -> Option<Self> {
        let count = u32::try_from(take_number(&mut packed)?).ok()?;
        if count == 0 || count as usize > packed.len() / LEAST_NODE_BYTES {
            return None;
        }
        let mut nodes = Vec::with_capacity(count as usize);
        let mut next_child = 1u32;
        let mut name_start = 0u32;
        for index in 0..count {
            let child_count = u32::try_from(take_number(&mut packed)?).ok()?;
            let name_length = u32::try_from(take_number(&mut packed)?).ok()?;
            let bytes = take_number(&mut packed)?;
            let listed = take_number(&mut packed)?;
            let flags = take_byte(&mut packed)?;
            let reclaim = match flags >> KIND_BITS {
                0 => None,
                position => Some(*Reclaim::ALL.get(usize::from(position) - 1)?),
            };
            let name_end = name_start.checked_add(name_length)?;
            let first_child = next_child;
            next_child = next_child.checked_add(child_count)?;
            if first_child <= index || next_child > count {
                return None;
            }
            nodes.push(Node {
                name: name_start..name_end,
                first_child,
                child_count,
                parent: None,
                bytes,
                listed,
                kind: *KINDS.get(usize::from(flags & KIND_MASK))?,
                reclaim,
            });
            name_start = name_end;
        }
        if next_child != count {
            return None;
        }
        for index in 0..count {
            for NodeId(child) in nodes[index as usize].children() {
                nodes[child as usize].parent = Some(NodeId(index));
            }
        }
        let names = str::from_utf8(packed).ok()?;
        let has_every_name = names.len() == name_start as usize
            && nodes
                .iter()
                .all(|node| names.is_char_boundary(node.name.end as usize));
        has_every_name.then(|| Self {
            names: names.to_owned(),
            nodes,
        })
    }
}

fn put_number(out: &mut Vec<u8>, mut number: u64) {
    while number >= 0x80 {
        out.push(number as u8 | 0x80);
        number >>= 7;
    }
    out.push(number as u8);
}

fn take_byte(packed: &mut &[u8]) -> Option<u8> {
    let (&byte, rest) = packed.split_first()?;
    *packed = rest;
    Some(byte)
}

fn take_number(packed: &mut &[u8]) -> Option<u64> {
    let mut number = 0;
    for shift in (0..u64::BITS).step_by(7) {
        let byte = take_byte(packed)?;
        number |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Some(number);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::{Items, ROOT_ITEM};

    fn sample() -> Tree {
        let mut items = Items::default();
        let home = items.add(ROOT_ITEM, "home", 0);
        let user = items.add(home, "üser", 0);
        items.add(user, "largest", u64::MAX / 2);
        let build = items.add(user, "target", 300);
        items.describe(build, Kind::Projects, Some(Reclaim::Trash));
        items.set_listed(build, 900);
        let pictures = items.add(ROOT_ITEM, "pictures", 0);
        items.add(pictures, "a", 127);
        items.add(pictures, "b", 128);
        Tree::new(&items, &[("/pictures".into(), Kind::Media)])
    }

    type Described = (String, [u64; 2], Kind, Option<Reclaim>, Option<NodeId>);

    fn describe(tree: &Tree) -> Vec<Described> {
        (0..tree.nodes.len() as u32)
            .map(|index| {
                let node = tree.node(NodeId(index));
                let path = tree.path(NodeId(index));
                let sizes = [node.bytes, node.listed];
                (path, sizes, node.kind, node.reclaim, node.parent)
            })
            .collect()
    }

    #[test]
    fn a_tree_survives_packing() {
        let tree = sample();
        let mut packed = Vec::new();
        tree.pack(&mut packed);
        let unpacked = Tree::unpack(&packed).unwrap();
        assert_eq!(describe(&unpacked), describe(&tree));
        let build = unpacked.find("/home/üser/target").unwrap();
        assert_eq!(unpacked.node(build).bytes, 300);
        assert_eq!(unpacked.node(build).listed, 900);
        assert_eq!(unpacked.node(build).reclaim, Some(Reclaim::Trash));
    }

    #[test]
    fn cut_or_altered_trees_never_panic() {
        let mut packed = Vec::new();
        sample().pack(&mut packed);
        for length in 0..packed.len() {
            assert!(Tree::unpack(&packed[..length]).is_none());
        }
        for position in 0..packed.len() {
            for value in 0..=u8::MAX {
                let mut altered = packed.clone();
                altered[position] = value;
                if let Some(tree) = Tree::unpack(&altered) {
                    describe(&tree);
                }
            }
        }
    }
}
