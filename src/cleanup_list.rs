use std::{cmp::Reverse, path::Path};

use crate::{
    cleanup::{Home, Refusal, TRASH},
    nix::STORE,
    tree::{NodeId, Tree},
};

#[derive(Default)]
pub struct CleanupList {
    entries: Vec<Entry>,
}

#[derive(Clone)]
pub struct Entry {
    pub node: NodeId,
    pub path: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    Never(&'static str),
    Listed,
    InsideListed,
    Free,
}

impl CleanupList {
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn total(&self, tree: &Tree, is_counted: impl Fn(&str) -> bool) -> u64 {
        let counted = self.entries.iter().filter(|entry| is_counted(&entry.path));
        tree.total(counted.map(|entry| entry.node))
    }

    pub fn standing(&self, tree: &Tree, home: &Home, node: NodeId) -> Standing {
        if self.has(node) {
            Standing::Listed
        } else if let Some(reason) = objection(tree, home, node) {
            Standing::Never(reason)
        } else if self.covers(tree, node) {
            Standing::InsideListed
        } else {
            Standing::Free
        }
    }

    pub fn covers(&self, tree: &Tree, node: NodeId) -> bool {
        !self.is_empty()
            && std::iter::successors(Some(node), |&node| tree.node(node).parent)
                .any(|node| self.has(node))
    }

    fn has(&self, node: NodeId) -> bool {
        self.entries.iter().any(|entry| entry.node == node)
    }

    pub fn add(&mut self, tree: &Tree, home: &Home, node: NodeId) {
        if self.standing(tree, home, node) == Standing::Free {
            self.entries
                .retain(|entry| !tree.is_inside(entry.node, node));
            let path = tree.path(node);
            self.entries.push(Entry { node, path });
            self.sort(tree);
        }
    }

    pub fn remove(&mut self, node: NodeId) {
        self.entries.retain(|entry| entry.node != node);
    }

    pub fn remove_path(&mut self, path: &str) {
        self.entries.retain(|entry| entry.path != path);
    }

    pub fn toggle(&mut self, tree: &Tree, home: &Home, node: NodeId) {
        if self.has(node) {
            self.remove(node);
        } else {
            self.add(tree, home, node);
        }
    }

    pub fn follow(&mut self, tree: &Tree) {
        self.entries.retain_mut(|entry| {
            let found = tree.find(&entry.path);
            entry.node = found.unwrap_or(entry.node);
            found.is_some()
        });
        self.sort(tree);
    }

    fn sort(&mut self, tree: &Tree) {
        self.entries
            .sort_by_key(|entry| Reverse(tree.node(entry.node).bytes));
    }
}

fn objection(tree: &Tree, home: &Home, node: NodeId) -> Option<&'static str> {
    if node == tree.root() {
        return Some("This is the whole disk. This app never deletes it.");
    }
    let path = tree.path(node);
    let path = Path::new(&path);
    let nix = Path::new(STORE).parent();
    let is_only = |place: &str| path == home.folder.join(place);
    Some(match home.refusal(path)? {
        Refusal::OutsideHome if nix.is_some_and(|nix| path.starts_with(nix)) => {
            "Managed by Nix. Use the Nix tab to free this space."
        }
        Refusal::OutsideHome if home.folder.starts_with(path) => {
            "Holds your home folder. This app never deletes it."
        }
        Refusal::OutsideHome => "Outside your home folder. This app never deletes it.",
        _ if path == home.folder => "Your home folder. This app never deletes it.",
        _ if path.starts_with(home.folder.join(TRASH)) => {
            "Empty the trash from the cleanup screen."
        }
        _ if is_only(".config") => "Holds your settings. This app never deletes it.",
        _ if is_only(".local") || is_only(".local/share") => {
            "Holds app data. This app never deletes it."
        }
        _ => "Holds your keys. This app never deletes it.",
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sample;

    const HOME: &str = "/home/phagmaier";

    fn open() -> (Tree, Home, CleanupList) {
        let home = Home::at(HOME.into());
        (sample::tree(), home, CleanupList::default())
    }

    #[test]
    fn a_folder_takes_the_place_of_what_is_listed_inside_it() {
        let (tree, home, mut list) = open();
        let at = |path: &str| tree.find(&format!("{HOME}/{path}")).unwrap();
        list.toggle(&tree, &home, at("Projects/tern/target"));
        list.toggle(&tree, &home, at("Music"));
        list.toggle(&tree, &home, at("Projects/tern"));
        let paths: Vec<_> = list.entries().iter().map(|entry| &entry.path).collect();
        assert_eq!(
            paths,
            [&format!("{HOME}/Projects/tern"), &format!("{HOME}/Music")]
        );
        let inside = at("Projects/tern/src");
        assert_eq!(list.standing(&tree, &home, inside), Standing::InsideListed);
        list.toggle(&tree, &home, inside);
        assert_eq!(list.entries().len(), 2);
        let both = tree.node(at("Projects/tern")).bytes + tree.node(at("Music")).bytes;
        assert_eq!(list.total(&tree, |_| true), both);
        list.toggle(&tree, &home, at("Projects/tern"));
        assert_eq!(list.standing(&tree, &home, inside), Standing::Free);
    }

    #[test]
    fn what_must_stay_says_why_and_is_never_listed() {
        let (tree, home, mut list) = open();
        for (path, expected) in [
            ("/", "whole disk"),
            ("/nix/store", "Managed by Nix"),
            ("/var", "Outside your home folder"),
            (HOME, "Your home folder"),
            ("/home/phagmaier/.config", "your settings"),
            ("/home/phagmaier/.local/share", "app data"),
            ("/home/phagmaier/.local/share/Trash", "Empty the trash"),
        ] {
            let node = tree.find(path).unwrap();
            let standing = list.standing(&tree, &home, node);
            assert!(
                matches!(standing, Standing::Never(reason) if reason.contains(expected)),
                "{path}: {standing:?}"
            );
            list.toggle(&tree, &home, node);
        }
        assert!(list.is_empty());
    }
}
