use std::path::Path;

use crate::{
    reclaim::is_project_marker,
    tree::{Contents, Kind},
};

const IN_HOME: [(&str, Kind); 17] = [
    ("", Kind::Apps),
    (".bun", Kind::Projects),
    (".cargo", Kind::Projects),
    (".local/share/mise", Kind::Projects),
    (".local/share/pnpm", Kind::Projects),
    (".local/share/Trash", Kind::System),
    (".npm", Kind::Projects),
    (".rustup", Kind::Projects),
    ("Books", Kind::Media),
    ("Code", Kind::Projects),
    ("Documents", Kind::Media),
    ("Downloads", Kind::Media),
    ("Music", Kind::Media),
    ("Pictures", Kind::Media),
    ("Projects", Kind::Projects),
    ("Videos", Kind::Media),
    ("go", Kind::Projects),
];

pub fn find(contents: &Contents, home: &Path) -> Vec<(String, Kind)> {
    let in_home = IN_HOME
        .iter()
        .map(|(folder, kind)| (home.join(folder).to_string_lossy().into_owned(), *kind));
    let projects = projects(contents, home)
        .into_iter()
        .map(|project| (contents.path(project), Kind::Projects));
    [("/nix".to_owned(), Kind::Nix)]
        .into_iter()
        .chain(in_home)
        .chain(projects)
        .collect()
}

fn projects(contents: &Contents, home: &Path) -> Vec<u32> {
    let is_listed = |item: &u32| {
        let name = contents.name(*item);
        IN_HOME.iter().any(|(folder, _)| *folder == name)
    };
    let mut unvisited = contents.visible_in(home);
    unvisited.retain(|item| !is_listed(item));
    let mut projects = Vec::new();
    while let Some(folder) = unvisited.pop() {
        let inside = contents.inside(folder);
        if inside
            .iter()
            .any(|&item| is_project_marker(contents.name(item)))
        {
            projects.push(folder);
        } else {
            unvisited.extend(inside);
        }
    }
    projects
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::{Items, ROOT_ITEM, Tree};

    #[test]
    fn unlisted_folders_with_a_project_marker_count_as_projects() {
        let mut items = Items::default();
        let home = items.add(ROOT_ITEM, "home", 0);
        let user = items.add(home, "user", 0);
        for (name, marker) in [
            ("Hermes", ".git"),
            ("Novel", "chapter"),
            ("Documents", ".git"),
            (".editor", "package.json"),
        ] {
            let folder = items.add(user, name, 0);
            items.add(folder, marker, 1);
            items.add(folder, "file", 5);
        }
        let contents = Contents::new(&items);
        let tree = Tree::described(&contents, &find(&contents, Path::new("/home/user")), &[]);
        let kind = |name: &str| {
            let node = tree.find(&format!("/home/user/{name}")).unwrap();
            tree.node(node).kind
        };
        assert_eq!(kind("Hermes"), Kind::Projects);
        assert_eq!(kind("Novel"), Kind::Apps);
        assert_eq!(kind("Documents"), Kind::Media);
        assert_eq!(kind(".editor"), Kind::Apps);
    }
}
