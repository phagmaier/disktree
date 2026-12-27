use std::{
    cmp::Reverse,
    collections::HashSet,
    path::{Path, PathBuf},
};

use crate::tree::{Contents, NodeId, Tree};

const CACHE_FOLDER: &str = ".cache";
const CACHES_BY_NAME: [(&str, Reclaim); 8] = [
    ("cliphist", Reclaim::ClipboardHistory),
    ("electron", Reclaim::Downloads),
    ("mesa_shader_cache", Reclaim::Shaders),
    ("mesa_shader_cache_db", Reclaim::Shaders),
    ("node", Reclaim::Downloads),
    ("pip", Reclaim::Downloads),
    ("pnpm", Reclaim::Downloads),
    ("uv", Reclaim::Downloads),
];
const IN_HOME: [(&str, Reclaim); 9] = [
    (".bun/install/cache", Reclaim::Downloads),
    (".cargo/git", Reclaim::BuildDownloads),
    (".cargo/registry", Reclaim::BuildDownloads),
    (".local/share/Steam/steamapps/shadercache", Reclaim::Shaders),
    (".local/share/Trash", Reclaim::Trash),
    (".local/share/pnpm/store", Reclaim::Downloads),
    (".npm/_cacache", Reclaim::Downloads),
    (".npm/_npx", Reclaim::Downloads),
    ("go/pkg/mod", Reclaim::BuildDownloads),
];
const DOCKER_FOLDER: &str = "/var/lib/docker";

struct BuildFolder {
    name: &'static str,
    marker: &'static str,
    reclaim: Reclaim,
}

const BUILD_FOLDERS: [BuildFolder; 5] = [
    BuildFolder {
        name: "target",
        marker: "Cargo.toml",
        reclaim: Reclaim::BuildOutput,
    },
    BuildFolder {
        name: "node_modules",
        marker: "package.json",
        reclaim: Reclaim::NodePackages,
    },
    BuildFolder {
        name: ".venv",
        marker: "pyproject.toml",
        reclaim: Reclaim::PythonPackages,
    },
    BuildFolder {
        name: ".zig-cache",
        marker: "build.zig",
        reclaim: Reclaim::BuildOutput,
    },
    BuildFolder {
        name: "zig-out",
        marker: "build.zig",
        reclaim: Reclaim::BuildOutput,
    },
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reclaim {
    BuildOutput,
    NodePackages,
    PythonPackages,
    Cache,
    Downloads,
    BuildDownloads,
    Shaders,
    ClipboardHistory,
    OldPackages,
    UnusedPackages,
    Docker,
    Trash,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    BuildFolders,
    Caches,
    NixPackages,
    Docker,
    Trash,
}

impl Reclaim {
    pub const ALL: [Self; 12] = [
        Self::BuildOutput,
        Self::NodePackages,
        Self::PythonPackages,
        Self::Cache,
        Self::Downloads,
        Self::BuildDownloads,
        Self::Shaders,
        Self::ClipboardHistory,
        Self::OldPackages,
        Self::UnusedPackages,
        Self::Docker,
        Self::Trash,
    ];

    pub fn group(self) -> Group {
        match self {
            Self::BuildOutput | Self::NodePackages | Self::PythonPackages => Group::BuildFolders,
            Self::Cache
            | Self::Downloads
            | Self::BuildDownloads
            | Self::Shaders
            | Self::ClipboardHistory => Group::Caches,
            Self::OldPackages | Self::UnusedPackages => Group::NixPackages,
            Self::Docker => Group::Docker,
            Self::Trash => Group::Trash,
        }
    }

    pub fn cost(self) -> &'static str {
        match self {
            Self::BuildOutput => "Next build takes a few minutes",
            Self::NodePackages => "Reinstalled with pnpm install",
            Self::PythonPackages => "Reinstalled with uv sync",
            Self::Cache => "Most apps rebuild it. Offline data can be lost",
            Self::Downloads => "Downloaded again when next needed",
            Self::BuildDownloads => "Downloaded again on the next build",
            Self::Shaders => "Games stutter briefly while it rebuilds",
            Self::ClipboardHistory => "Your clipboard history is lost",
            Self::OldPackages => "You can no longer roll back to them",
            Self::UnusedPackages => "Downloaded again if needed",
            Self::Docker => "Shown only. Use docker image prune",
            Self::Trash => "Can't be restored once the trash is emptied",
        }
    }

    pub fn is_offered(self) -> bool {
        self.group() != Group::Docker
    }
}

impl Group {
    const ALL: [Self; 5] = [
        Self::BuildFolders,
        Self::Caches,
        Self::NixPackages,
        Self::Docker,
        Self::Trash,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::BuildFolders => "Build folders",
            Self::Caches => "Caches",
            Self::NixPackages => "Old Nix packages",
            Self::Docker => "Docker",
            Self::Trash => "Trash",
        }
    }

    pub fn note(self) -> &'static str {
        match self {
            Self::BuildFolders => "Rebuilding takes time and may download files",
            Self::Caches => "Some data, like clipboard history, is lost",
            Self::NixPackages => "Removed through Nix, cannot be undone",
            Self::Docker => "Not counted. Some images may be in use",
            Self::Trash => "Emptying the trash can't be undone",
        }
    }
}

pub fn find(contents: &Contents, home: &Path) -> Vec<(String, Reclaim)> {
    let mut found: Vec<_> = contents
        .at(DOCKER_FOLDER)
        .into_iter()
        .map(|item| (item, Reclaim::Docker))
        .collect();
    for (place, reclaim) in IN_HOME {
        let items = contents.at(&home.join(place).to_string_lossy());
        found.extend(items.into_iter().map(|item| (item, reclaim)));
    }
    for folder in contents.at(&home.join(CACHE_FOLDER).to_string_lossy()) {
        for &item in contents.inside(folder) {
            let name = contents.name(item);
            let known = CACHES_BY_NAME.iter().find(|(known, _)| *known == name);
            found.push((item, known.map_or(Reclaim::Cache, |(_, reclaim)| *reclaim)));
        }
    }
    let elsewhere: HashSet<_> = found.iter().map(|(item, _)| *item).collect();
    found.extend(build_folders(contents, home, &elsewhere));
    found
        .into_iter()
        .map(|(item, reclaim)| (contents.path(item), reclaim))
        .collect()
}

fn build_folders(contents: &Contents, home: &Path, skipped: &HashSet<u32>) -> Vec<(u32, Reclaim)> {
    let mut found = Vec::new();
    let mut unvisited = contents.visible_in(home);
    while let Some(folder) = unvisited.pop() {
        if skipped.contains(&folder) {
            continue;
        }
        let siblings = contents.inside(folder);
        for &item in siblings {
            match build_folder(contents, item, siblings) {
                Some(reclaim) => found.push((item, reclaim)),
                None => unvisited.push(item),
            }
        }
    }
    found
}

fn build_folder(contents: &Contents, item: u32, siblings: &[u32]) -> Option<Reclaim> {
    let name = contents.name(item);
    let rule = BUILD_FOLDERS.iter().find(|rule| rule.name == name)?;
    let is_folder = !contents.inside(item).is_empty();
    let has_marker = || {
        siblings
            .iter()
            .any(|&sibling| contents.name(sibling) == rule.marker)
    };
    (is_folder && has_marker()).then_some(rule.reclaim)
}

pub fn folder_named_in(steps_before: usize, shown: &Path, home: &Path) -> PathBuf {
    let mut folders: Vec<_> = shown.ancestors().collect();
    folders.reverse();
    let named = folders.into_iter().skip(steps_before + 1);
    let mut known = named.filter(|folder| is_known_cache(folder, home) || is_build_folder(folder));
    known.next().unwrap_or(shown).to_owned()
}

fn is_known_cache(folder: &Path, home: &Path) -> bool {
    folder.parent() == Some(&home.join(CACHE_FOLDER))
        || IN_HOME.iter().any(|(place, _)| folder == home.join(place))
}

fn is_build_folder(folder: &Path) -> bool {
    BUILD_FOLDERS.iter().any(|rule| {
        folder.file_name().is_some_and(|name| name == rule.name)
            && folder.with_file_name(rule.marker).is_file()
    })
}

pub fn is_project_marker(name: &str) -> bool {
    name == ".git" || BUILD_FOLDERS.iter().any(|rule| rule.marker == name)
}

#[derive(Default)]
pub struct Reclaimable {
    pub total: u64,
    pub sections: Vec<Section>,
}

pub struct Section {
    pub group: Group,
    pub bytes: u64,
    pub entries: Vec<(NodeId, Reclaim)>,
}

impl Reclaimable {
    pub fn in_tree(tree: &Tree) -> Self {
        let mut found = tree.reclaim_entries();
        found.sort_by_key(|&(node, _)| Reverse(tree.node(node).bytes));
        let sections: Vec<_> = Group::ALL
            .into_iter()
            .map(|group| {
                let entries: Vec<_> = found
                    .iter()
                    .filter(|(_, reclaim)| reclaim.group() == group)
                    .copied()
                    .collect();
                Section {
                    group,
                    bytes: tree.total(entries.iter().map(|(node, _)| *node)),
                    entries,
                }
            })
            .filter(|section| !section.entries.is_empty())
            .collect();
        let offered = found.iter().filter(|(_, reclaim)| reclaim.is_offered());
        Self {
            total: tree.total(offered.map(|(node, _)| *node)),
            sections,
        }
    }

    pub fn group_bytes(&self, group: Group) -> u64 {
        let mut sections = self.sections.iter();
        let section = sections.find(|section| section.group == group);
        section.map_or(0, |section| section.bytes)
    }

    pub fn entries(&self) -> impl Iterator<Item = NodeId> {
        let entries = self.sections.iter().flat_map(|section| &section.entries);
        entries.map(|(node, _)| *node)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::{Items, NO_PARENT, ROOT_ITEM};

    const HOME: &str = "/home/user";

    fn items(files: &[(&str, u64)]) -> Items {
        let mut items = Items::default();
        let mut folders = std::collections::HashMap::new();
        for &(path, bytes) in files {
            let (folder, name) = path.rsplit_once('/').unwrap();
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
        items.add(NO_PARENT, "target", 1);
        items
    }

    fn tree(files: &[(&str, u64)]) -> Tree {
        let items = items(files);
        let contents = Contents::new(&items);
        let found = find(&contents, Path::new(HOME));
        Tree::described(&contents, &[], &found)
    }

    fn offered(files: &[(&str, u64)]) -> Vec<(String, Reclaim)> {
        let tree = tree(files);
        let mut entries: Vec<_> = tree
            .reclaim_entries()
            .into_iter()
            .map(|(node, reclaim)| (tree.path(node), reclaim))
            .collect();
        entries.sort_by(|a, b| a.0.cmp(&b.0));
        entries
    }

    #[test]
    fn build_folders_need_their_project_marker_beside_them() {
        let found = offered(&[
            ("/home/user/Code/app/Cargo.toml", 1),
            ("/home/user/Code/app/target/debug/app", 50),
            ("/home/user/Code/app/target/release/app", 40),
            ("/home/user/Code/app/src/target/notes", 7),
            ("/home/user/Code/site/package.json", 1),
            ("/home/user/Code/site/node_modules/a/package.json", 1),
            ("/home/user/Code/site/node_modules/a/node_modules/b/x", 5),
            ("/home/user/Code/site/target/plan", 9),
            ("/home/user/Archery/target/photo", 30),
            ("/home/user/Archery/target/score", 30),
            ("/home/user/Archery/notes", 3),
        ]);
        let expected = [
            ("/home/user/Code/app/target", Reclaim::BuildOutput),
            ("/home/user/Code/site/node_modules/a", Reclaim::NodePackages),
        ]
        .map(|(path, reclaim)| (path.to_owned(), reclaim));
        assert_eq!(found, expected);
    }

    #[test]
    fn a_joined_block_leads_to_the_whole_build_folder_or_cache() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path();
        let app = home.join("Code/app");
        std::fs::create_dir_all(app.join("target/debug")).unwrap();
        let steps_before = |folder: &Path| folder.components().count() - 1;
        let named =
            |before: &Path, shown: &Path| folder_named_in(steps_before(before), shown, home);
        let shown = app.join("target/debug");
        assert_eq!(named(&app, &shown), shown);
        std::fs::write(app.join("Cargo.toml"), "").unwrap();
        assert_eq!(named(&app, &shown), app.join("target"));
        assert_eq!(named(home, &shown), app.join("target"));
        assert_eq!(named(&app.join("target"), &shown), shown);
        let wheels = home.join(".cache/uv/wheels");
        assert_eq!(named(home, &wheels), home.join(".cache/uv"));
        let registry = home.join(".cargo/registry/src");
        assert_eq!(named(home, &registry), home.join(".cargo/registry"));
    }

    #[test]
    fn a_marker_whose_data_is_counted_elsewhere_still_counts() {
        let found = offered(&[
            ("/home/user/Code/copy/Cargo.toml", 0),
            ("/home/user/Code/copy/target/a", 5),
            ("/home/user/Code/copy/target/b", 5),
            ("/home/user/Code/copy/src", 5),
        ]);
        assert_eq!(found.len(), 1, "{found:?}");
    }

    #[test]
    fn build_folders_belonging_to_apps_or_other_users_are_left_alone() {
        let found = offered(&[
            ("/home/user/.vscode/extensions/x/package.json", 1),
            ("/home/user/.vscode/extensions/x/node_modules/a", 5),
            ("/home/other/app/package.json", 1),
            ("/home/other/app/node_modules/a", 5),
            ("/nix/store/x/package.json", 1),
            ("/nix/store/x/node_modules/a", 5),
            ("/home/user/Code/file/Cargo.toml", 1),
            ("/home/user/Code/file/target", 5),
        ]);
        assert_eq!(found, []);
    }

    #[test]
    fn caches_and_trash_are_offered_while_docker_is_only_shown() {
        let tree = tree(&[
            ("/home/user/.cache/uv/wheel", 40),
            ("/home/user/.cache/some app/x", 10),
            ("/home/user/.cargo/registry/crate", 30),
            ("/home/user/.cargo/bin/tool", 100),
            ("/home/user/.local/share/Trash/files/old", 20),
            ("/home/user/.local/share/app/data", 100),
            ("/var/lib/docker/image", 1000),
            ("/var/lib/other", 100),
        ]);
        let reclaimable = Reclaimable::in_tree(&tree);
        assert_eq!(reclaimable.total, 100);
        let sections: Vec<_> = reclaimable
            .sections
            .iter()
            .map(|section| (section.group, section.bytes, section.entries.len()))
            .collect();
        let expected = [
            (Group::Caches, 80, 3),
            (Group::Docker, 1000, 1),
            (Group::Trash, 20, 1),
        ];
        assert_eq!(sections, expected);
        let docker = tree.node(tree.find("/var/lib/docker/image").unwrap());
        assert!(!docker.is_offered());
        assert!(
            tree.node(tree.find("/home/user/.cache/uv/wheel").unwrap())
                .is_offered()
        );
    }

    #[test]
    fn every_kind_of_entry_states_a_different_cost() {
        let costs: HashSet<_> = Reclaim::ALL.map(Reclaim::cost).into();
        assert_eq!(costs.len(), Reclaim::ALL.len());
        assert!(costs.iter().all(|cost| !cost.is_empty()));
    }
}
