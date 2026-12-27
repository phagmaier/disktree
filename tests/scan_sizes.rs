#[path = "../scanner/tests/image/mod.rs"]
mod image;

use std::sync::Mutex;

use disktree::{
    scan::{Leaves, assemble},
    tree::{Contents, Items, Tree},
};
use disktree_scanner::{
    protocol::{Message, Place, Record, Subvolume, TOP_LEVEL, records},
    scan::{BootFiles, scan},
};
use image::{Expected, Image};

fn received(image: &Image, boot: Option<BootFiles>) -> (Vec<Subvolume>, Leaves) {
    let received = Mutex::new((Vec::new(), Leaves::new()));
    scan(image, boot, |message| {
        let (plan, leaves) = &mut *received.lock().unwrap();
        match message {
            Message::Plan(latest) => *plan = latest,
            Message::Leaf { id, records } => {
                let index = id as usize;
                leaves.resize(leaves.len().max(index + 1), None);
                leaves[index] = Some(records.into());
            }
            Message::Done | Message::Failed(_) => {}
        }
        Ok(())
    })
    .unwrap();
    received.into_inner().unwrap()
}

fn tree(items: &Items) -> Tree {
    Tree::new(items, &[])
}

fn size(tree: &Tree, path: &str) -> u64 {
    tree.find(path).map_or(0, |found| tree.node(found).bytes)
}

fn scanned() -> (Tree, Expected) {
    let (image, expected) = image::before();
    let (plan, leaves) = received(&image, None);
    (tree(&assemble(&plan, &leaves)), expected)
}

#[test]
fn compressed_inline_sparse_and_nested_items_match_compsize() {
    let (tree, expected) = scanned();
    for path in [
        "plain",
        "packed/text",
        "small/inline",
        "small/reserved",
        "small",
        "a folder/ünï/a file",
        "nested",
        "many",
    ] {
        assert_eq!(
            size(&tree, &format!("/{path}")),
            expected.sizes[path],
            "{path}"
        );
    }
    assert!(expected.sizes["packed/text"] < 3 << 20);
    assert_eq!(size(&tree, "/"), expected.sizes["."]);
}

#[test]
fn listed_sizes_are_the_lengths_files_were_written_with() {
    let (tree, _) = scanned();
    let listed = |path: &str| tree.node(tree.find(path).unwrap()).listed;
    assert_eq!(listed("/plain"), 1 << 20);
    assert_eq!(listed("/packed/text"), 3 << 20);
    assert_eq!(listed("/small/inline"), 4);
    assert_eq!(listed("/small"), (40 << 20) + (2 << 20) + 4);
    assert_eq!(listed("/linked"), 300 << 10);
    assert_eq!(listed("/shared"), 2 * (700 << 10));
    assert_eq!(listed("/nested"), 150 << 10);
    assert_eq!(listed("/store"), 200 << 10);
}

#[test]
fn hard_links_count_once() {
    let (tree, expected) = scanned();
    assert_eq!(size(&tree, "/linked"), expected.sizes["linked"]);
    let copies = [
        size(&tree, "/linked/one/original"),
        size(&tree, "/linked/two/again"),
    ];
    assert_eq!(copies.iter().sum::<u64>(), expected.sizes["linked"]);
    assert!(copies.contains(&0));
}

#[test]
fn a_file_with_several_names_remembers_the_ones_not_shown() {
    let (image, _) = image::before();
    let (plan, leaves) = received(&image, None);
    let items = assemble(&plan, &leaves);
    let contents = Contents::new(&items);
    let names: Vec<_> = contents
        .links()
        .map(|(item, link)| {
            let folder = contents.path(link.parent);
            let other = format!("{folder}/{}", contents.link_name(link));
            [contents.path(item), other]
        })
        .collect();
    let [names] = &names[..] else {
        panic!("{names:?}");
    };
    assert!(names.contains(&"/linked/one/original".to_owned()));
    assert!(names.contains(&"/linked/two/again".to_owned()));
}

#[test]
fn shared_extents_count_once() {
    let (tree, expected) = scanned();
    assert_eq!(size(&tree, "/shared"), expected.sizes["shared"]);
    assert_eq!(size(&tree, "/shared/first"), expected.sizes["shared/first"]);
    assert_eq!(size(&tree, "/shared/second"), 64 << 10);
}

#[test]
fn deduplicated_store_files_belong_to_their_package() {
    let (tree, expected) = scanned();
    assert_eq!(size(&tree, "/store/package"), expected.sizes["store"]);
    assert_eq!(size(&tree, "/store/.links"), 0);
}

#[test]
fn deleted_files_still_open_have_no_place() {
    let (image, expected) = image::before();
    let (plan, leaves) = received(&image, None);
    let is_deleted = |record: &Record| matches!(record, Record::Extent { bytes: 512_000, .. });
    let still_stored = leaves
        .iter()
        .flatten()
        .flat_map(|leaf| records(leaf))
        .any(|record| is_deleted(&record.unwrap()));
    assert!(still_stored);
    let placed = assemble(&plan, &leaves).placed_bytes();
    assert_eq!(placed, expected.sizes["."]);
}

#[test]
fn boot_files_appear_in_their_folder() {
    let (image, _) = image::before();
    let mut records = Vec::new();
    for (inode, parent, name) in [(257, 256, "loader"), (258, 257, "kernel")] {
        let name = name.as_bytes();
        Record::Name {
            inode,
            parent,
            name,
        }
        .encode(&mut records);
    }
    Record::Extent {
        inode: 258,
        address: None,
        bytes: 9000,
    }
    .encode(&mut records);
    Record::Length {
        inode: 258,
        bytes: 8700,
    }
    .encode(&mut records);
    let place = Place {
        subvolume: TOP_LEVEL,
        folder: 256,
        name: b"boot".to_vec(),
    };
    let (plan, leaves) = received(&image, Some(BootFiles { place, records }));
    let tree = tree(&assemble(&plan, &leaves));
    let kernel = tree.node(tree.find("/boot/loader/kernel").unwrap());
    assert_eq!((kernel.bytes, kernel.listed), (9000, 8700));
}

#[test]
fn a_partly_read_disk_shows_only_what_has_a_known_place() {
    let (image, expected) = image::before();
    let (plan, leaves) = received(&image, None);
    let whole = tree(&assemble(&plan, &leaves));
    for missing in 0..leaves.len() {
        let mut partial = leaves.clone();
        partial[missing] = None;
        let partial = tree(&assemble(&plan, &partial));
        assert!(size(&partial, "/") <= expected.sizes["."]);
        for path in ["/plain", "/nested", "/many", "/linked"] {
            assert!(size(&partial, path) <= size(&whole, path), "{path}");
        }
    }
}

#[test]
fn a_deleted_original_leaves_its_size_to_the_living_copy() {
    let mut records = Vec::new();
    let extent = |inode| Record::Extent {
        inode,
        address: Some(4096),
        bytes: 700,
    };
    extent(300).encode(&mut records);
    Record::Name {
        inode: 301,
        parent: 256,
        name: b"copy",
    }
    .encode(&mut records);
    extent(301).encode(&mut records);
    let plan = [Subvolume {
        id: TOP_LEVEL,
        place: None,
        leaves: vec![0],
    }];
    let tree = tree(&assemble(&plan, &vec![Some(records.into())]));
    assert_eq!(size(&tree, "/copy"), 700);
}
