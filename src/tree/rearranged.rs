use std::{collections::HashMap, path::Path};

use super::{Children, Contents, Items, NO_PARENT, NodeId, ROOT_ITEM, Tree, starts_with_step};
use crate::{
    cleanup::TRASH,
    kinds,
    reclaim::{self, Reclaim},
};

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
    pub fn after(
        &self,
        moves: &[Move],
        restored: &[(String, String)],
        home: &Path,
    ) -> (Self, Renumbering) {
        let (mut items, mut nodes) = self.to_items();
        if !restored.is_empty() {
            restore(&mut items, &mut nodes, restored);
        }
        let files = home.join(TRASH).join("files");
        let files = files.to_string_lossy();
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
        let contents = Contents::new(&items);
        let (tree, sources) = if restored.is_empty() {
            Self::with_sources(&contents, &[], &[])
        } else {
            Self::with_sources(
                &contents,
                &kinds::find(&contents, home),
                &reclaim::find(&contents, home),
            )
        };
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

fn restore(items: &mut Items, nodes: &mut Vec<Option<NodeId>>, restored: &[(String, String)]) {
    let children = Children::new(&items.list);
    let original_count = items.list.len();
    let child = |items: &Items, parent: u32, step: &str| {
        if parent as usize >= original_count {
            return None;
        }
        children
            .of(parent)
            .iter()
            .copied()
            .find(|&id| items.list[id as usize].parent == parent && items.name(id) == step)
    };
    let mut placed = HashMap::new();
    for (source, destination) in restored {
        let find = |parent, step| child(items, parent, step);
        let Some(item) = source.split('/').skip(1).try_fold(ROOT_ITEM, find) else {
            continue;
        };
        let (folder, name) = destination.rsplit_once('/').unwrap();
        let mut parent = ROOT_ITEM;
        for step in folder.split('/').skip(1) {
            parent = *placed.entry((parent, step)).or_insert_with(|| {
                child(items, parent, step).unwrap_or_else(|| {
                    nodes.push(None);
                    items.add(parent, step, 0)
                })
            });
        }
        items.place(item, parent, name);
        placed.insert((parent, name), item);
        let mut inside = vec![item];
        while let Some(id) = inside.pop() {
            let entry = &mut items.list[id as usize];
            entry.kind = None;
            entry.reclaim = None;
            inside.extend(children.of(id));
        }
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
        let (after, renumbering) = before.after(&[target, film], &[], Path::new("/home/user"));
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
    fn undoing_a_folder_then_its_contents_after_a_scan_restores_one_folder() {
        let mut items = Items::default();
        let home = items.add(ROOT_ITEM, "home", 0);
        let user = items.add(home, "user", 0);
        items.add(user, "notes", 10);
        let local = items.add(user, ".local", 0);
        let share = items.add(local, "share", 0);
        let trash = items.add(share, "Trash", 0);
        let files = items.add(trash, "files", 0);
        let tern = items.add(files, "tern", 0);
        items.add(tern, "source", 20);
        items.add(files, "output", 30);
        let before = Tree::new(&items, &[]);
        let destination = "/home/user/Projects/tern";
        let restored = [
            (format!("{TRASH}/files/tern"), destination.to_owned()),
            (
                format!("{TRASH}/files/output"),
                format!("{destination}/output"),
            ),
        ];
        let (after, _) = before.after(&[], &restored, Path::new("/home/user"));
        assert_eq!(sizes(&after, destination), Some((50, 50)));
        assert_eq!(
            sizes(&after, &format!("{destination}/source")),
            Some((20, 20))
        );
        assert_eq!(
            sizes(&after, &format!("{destination}/output")),
            Some((30, 30))
        );
    }

    #[test]
    fn removed_items_leave_the_total_and_an_undone_move_leaves_no_trace() {
        let before = tree();
        let (after, _) = before.after(
            &[moved("/home/user/film", None)],
            &[],
            Path::new("/home/user"),
        );
        assert_eq!(sizes(&after, "/"), Some((105, 105)));
        assert_eq!(after.find(TRASH), None);
        let (undone, _) = before.after(&[], &[], Path::new("/home/user"));
        let (mut packed, mut expected) = (Vec::new(), Vec::new());
        undone.pack(&mut packed);
        before.pack(&mut expected);
        assert_eq!(packed, expected);
    }
}
