use std::path::Path;

use crate::tree::Kind;

const IN_HOME: [(&str, Kind); 13] = [
    ("", Kind::Apps),
    (".cargo", Kind::Projects),
    (".local/share/mise", Kind::Projects),
    (".local/share/pnpm", Kind::Projects),
    (".local/share/Trash", Kind::System),
    (".rustup", Kind::Projects),
    ("Code", Kind::Projects),
    ("Documents", Kind::Media),
    ("Downloads", Kind::Media),
    ("Music", Kind::Media),
    ("Pictures", Kind::Media),
    ("Projects", Kind::Projects),
    ("Videos", Kind::Media),
];

pub fn known_folders(home: &Path) -> Vec<(String, Kind)> {
    let in_home = IN_HOME
        .iter()
        .map(|(folder, kind)| (home.join(folder).to_string_lossy().into_owned(), *kind));
    [("/nix".to_owned(), Kind::Nix)]
        .into_iter()
        .chain(in_home)
        .collect()
}
