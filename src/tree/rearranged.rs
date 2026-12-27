use std::collections::HashMap;

use super::{Contents, Items, NO_PARENT, NodeId, ROOT_ITEM, Tree, starts_with_step};
use crate::reclaim::Reclaim;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Move {
    pub from: String,
    pub name_in_trash: Option<String>,
}

impl Move {
    pub fn takes(&self, path: &str) -> bool {
        starts_with_step(path, &self.from)
    }
}

pub struct Renumbering {
    origins: Vec<Option<NodeId>>,
    places: Vec<Option<NodeId>>,
}

impl Renumbering {
    pub fn origins(&self) -> impl Iterator<Item = (NodeId, Option<NodeId>)> {
        (0..).map(NodeId).zip(self.origins.iter().copied())
    }

    pub fn now(&self, node: NodeId) -> Option<NodeId> {
        self.places[node.index()]
    }
}

impl Tree {
    pub fn after(&self, moves: &[Move], trash: &str) -> (Self, Renumbering) {
        let (mut items, mut nodes) = self.to_items();
        let files = format!("{trash}/files");
        let (moved, mut folder, missing) = {
            let contents = Contents::new(&items);
            let moved = items_at(&contents, moves);
            let mut steps = files.split('/').filter(|step| !step.is_empty()).peekable();
            let mut reached = ROOT_ITEM;
            while let Some(step) = steps.peek() {
                let mut inside = contents.inside(reached).iter().copied();
                match inside.find(|&item| contents.name(item) == *step) {
                    Some(item) => reached = item,
                    None => break,
                }
                steps.next();
            }
            (moved, reached, steps.collect::<Vec<_>>())
        };
        if moves.iter().any(|moved| moved.name_in_trash.is_some()) {
            for step in missing {
                folder = items.add(folder, step, 0);
                nodes.push(None);
            }
            let trash = items.list[folder as usize].parent;
            items.list[trash as usize].reclaim = Some(Reclaim::Trash);
        }
        for (item, moved) in moved.into_iter().zip(moves) {
            let Some(item) = item else { continue };
            match &moved.name_in_trash {
                Some(name) => items.place(item, folder, name),
                None => items.place(item, NO_PARENT, ""),
            }
        }
        let (tree, sources) = Self::with_sources(&Contents::new(&items), &[], &[]);
        let origins: Vec<_> = sources.iter().map(|&item| nodes[item as usize]).collect();
        let mut places = vec![None; self.node_count()];
        for (place, origin) in (0..).map(NodeId).zip(&origins) {
            if let Some(origin) = origin {
                places[origin.index()] = Some(place);
            }
        }
        (tree, Renumbering { origins, places })
    }

    fn to_items(&self) -> (Items, Vec<Option<NodeId>>) {
        let mut items = Items::default();
        let mut nodes = vec![Some(self.root())];
        let mut item_of = vec![ROOT_ITEM; self.node_count()];
        for id in (0..self.node_count() as u32).map(NodeId) {
            let node = self.node(id);
            let mut item = ROOT_ITEM;
            if let Some(parent) = node.parent {
                item = item_of[parent.index()];
                for step in self.name(id).split('/') {
                    item = items.add(item, step, 0);
                    nodes.push(None);
                }
                nodes[item as usize] = Some(id);
                item_of[id.index()] = item;
            }
            let (bytes, listed) = node.children().fold((0, 0), |(bytes, listed), child| {
                let child = self.node(child);
                (
                    child.bytes.saturating_add(bytes),
                    child.listed.saturating_add(listed),
                )
            });
            let entry = &mut items.list[item as usize];
            entry.bytes = node.bytes.saturating_sub(bytes);
            entry.listed = node.listed.saturating_sub(listed);
            entry.kind = (!node.has_children()).then_some(node.kind);
            entry.reclaim = node.reclaim;
        }
        (items, nodes)
    }
}

fn items_at(contents: &Contents, moves: &[Move]) -> Vec<Option<u32>> {
    let mut folders = HashMap::new();
    let find = |moved: &Move| {
        let (folder, name) = moved.from.rsplit_once('/')?;
        let inside = folders.entry(folder.to_owned()).or_insert_with(|| {
            let mut inside = HashMap::new();
            for folder in contents.at(folder) {
                for &item in contents.inside(folder) {
                    inside.entry(contents.name(item)).or_insert(item);
                }
            }
            inside
        });
        inside.get(name).copied()
    };
    moves.iter().map(find).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::Kind;

    const TRASH: &str = "/home/user/.local/share/Trash";

    fn tree() -> Tree {
        let mut items = Items::default();
        let home = items.add(ROOT_ITEM, "home", 0);
        let user = items.add(home, "user", 0);
        let app = items.add(user, "app", 0);
        let target = items.add(app, "target", 0);
        items.describe(target, Kind::Projects, Some(Reclaim::BuildOutput));
        let debug = items.add(target, "debug", 0);
        items.add(debug, "binary", 50);
        items.add(debug, "library", 40);
        items.add(app, "src", 10);
        let film = items.add(user, "film", 30);
        items.describe(film, Kind::Media, None);
        items.set_listed(film, 33);
        items.add(user, "notes", 5);
        Tree::new(&items, &[])
    }

    fn moved(from: &str, name_in_trash: Option<&str>) -> Move {
        Move {
            from: from.into(),
            name_in_trash: name_in_trash.map(Into::into),
        }
    }

    fn sizes(tree: &Tree, path: &str) -> Option<(u64, u64)> {
        let node = tree.node(tree.find(path)?);
        Some((node.bytes, node.listed))
    }

    #[test]
    fn moved_items_show_in_the_trash_and_nothing_else_changes() {
        let before = tree();
        let target = moved("/home/user/app/target", Some("target"));
        let film = moved("/home/user/film", Some("film.2"));
        let (after, renumbering) = before.after(&[target, film], TRASH);
        assert_eq!(sizes(&after, "/"), sizes(&before, "/"));
        assert_eq!(sizes(&after, "/home/user/app/target"), None);
        assert_eq!(sizes(&after, "/home/user/app"), Some((10, 10)));
        assert_eq!(sizes(&after, TRASH), Some((120, 123)));
        let in_trash = |path: &str| after.find(&format!("{TRASH}/files/{path}")).unwrap();
        let film = after.node(in_trash("film.2"));
        assert_eq!(
            (film.kind, film.reclaim),
            (Kind::Media, Some(Reclaim::Trash))
        );
        let binary = after.node(in_trash("target/debug/binary"));
        assert_eq!((binary.bytes, binary.reclaim), (50, Some(Reclaim::Trash)));
        for path in ["/home/user/notes", "/home/user/app"] {
            let node = before.find(path).unwrap();
            assert_eq!(renumbering.now(node), after.find(path));
        }
        let origins: Vec<_> = renumbering.origins().collect();
        let film = (in_trash("film.2"), before.find("/home/user/film"));
        assert!(origins.contains(&film));
        assert_eq!(origins.len(), after.node_count());
    }

    #[test]
    fn removed_items_leave_the_total_and_an_undone_move_leaves_no_trace() {
        let before = tree();
        let (after, _) = before.after(&[moved("/home/user/film", None)], TRASH);
        assert_eq!(sizes(&after, "/"), Some((105, 105)));
        assert_eq!(after.find(TRASH), None);
        let (undone, _) = before.after(&[], TRASH);
        let (mut packed, mut expected) = (Vec::new(), Vec::new());
        undone.pack(&mut packed);
        before.pack(&mut expected);
        assert_eq!(packed, expected);
    }
}
