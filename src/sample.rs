use serde::Deserialize;

use crate::tree::{Content, Entry, Kind, Tree};

pub const DISK_BYTES: u64 = 918_000_000_000;

#[derive(Deserialize)]
struct SampleEntry {
    name: String,
    children: Option<Vec<SampleEntry>>,
    #[serde(default)]
    gigabytes: f64,
    kind: Option<String>,
    reclaim: Option<String>,
}

pub fn tree() -> Tree {
    let root: SampleEntry = serde_json::from_str(include_str!("../fixtures/sample.json"))
        .expect("the embedded sample is valid");
    Tree::new(root.into())
}

impl From<SampleEntry> for Entry {
    fn from(sample: SampleEntry) -> Self {
        let content = match sample.children {
            Some(children) => Content::Folder(children.into_iter().map(Entry::from).collect()),
            None => Content::Item {
                bytes: (sample.gigabytes * 1e9).round() as u64,
                kind: kind_named(sample.kind.as_deref()),
                reclaimable: sample.reclaim.is_some_and(|group| group != "docker"),
            },
        };
        Entry {
            name: sample.name,
            content,
        }
    }
}

fn kind_named(name: Option<&str>) -> Kind {
    match name {
        Some("nix") => Kind::Nix,
        Some("apps") => Kind::Apps,
        Some("code") => Kind::Projects,
        Some("media") => Kind::Media,
        _ => Kind::System,
    }
}
