use super::*;
use crate::{reclaim::Reclaim, tree::ROOT_ITEM};

const MB: u64 = 1_000_000;

struct Fixture {
    items: Items,
    store: u32,
    installed: Installed,
}

impl Fixture {
    fn new(newest: u32, packages: &[(&str, u64, &[&str])]) -> Self {
        let mut items = Items::default();
        let nix = items.add(ROOT_ITEM, "nix", 0);
        items.add(nix, "var", 1);
        let store = items.add(nix, "store", 0);
        let names: Vec<_> = packages
            .iter()
            .map(|(name, ..)| (*name).to_owned())
            .collect();
        let position = |name: &&str| names.iter().position(|other| other == name).unwrap() as u32;
        let keeps = packages
            .iter()
            .map(|(.., keeps)| keeps.iter().map(position).collect())
            .collect();
        for (name, megabytes, _) in packages {
            let folder = items.add(store, name, 0);
            items.add(folder, "file", megabytes * MB);
        }
        let generations = (1..=newest).map(|number| InstalledGeneration {
            number,
            created: Timestamp::UNIX_EPOCH,
            system: format!("s{number}"),
        });
        Self {
            items,
            store,
            installed: Installed {
                packages: Packages { names, keeps },
                generations: generations.collect(),
                current: Some(newest),
                running: Some(format!("s{newest}")),
                booted: Some(format!("s{newest}")),
                roots: Vec::new(),
            },
        }
    }

    fn package(&self, name: &str) -> u32 {
        let contents = Contents::new(&self.items);
        let found = contents.at(&format!("{STORE}/{name}"));
        found[0]
    }

    fn measure(mut self) -> (Store, Tree) {
        let measured = Measured::of(&mut self.items, self.installed);
        let tree = Tree::new(&self.items, &[]);
        (measured.on(&tree), tree)
    }
}

fn numbers<'a>(generations: impl Iterator<Item = &'a Generation>) -> Vec<u32> {
    generations.map(|generation| generation.number).collect()
}

fn alone(store: &Store) -> Vec<(u32, u64)> {
    store
        .generations
        .iter()
        .map(|generation| (generation.number, generation.alone / MB))
        .collect()
}

#[test]
fn a_package_shared_by_two_old_generations_is_freed_only_with_both() {
    let (store, tree) = Fixture::new(
        5,
        &[
            ("s1", 1, &["both", "one", "base"]),
            ("s2", 1, &["both", "base"]),
            ("s3", 1, &["base"]),
            ("s4", 1, &["base"]),
            ("s5", 1, &["base"]),
            ("both", 100, &[]),
            ("one", 30, &[]),
            ("base", 500, &[]),
        ],
    )
    .measure();
    let freed = |kept| store.freed(kept) / MB;
    assert_eq!(alone(&store), [(5, 1), (4, 1), (3, 1), (2, 1), (1, 31)]);
    assert_eq!([5, 4, 3, 2].map(freed), [0, 31, 132, 133]);
    let in_rows: u64 = store.removed(3).map(|generation| generation.alone).sum();
    assert!(in_rows < store.freed(3));

    let highlight = store.highlight(&tree, 4);
    let covers = |name: &str| {
        let package = tree.find(&format!("{STORE}/{name}")).unwrap();
        highlight.covers(&tree, package)
    };
    assert!(covers("one") && covers("s1"));
    assert!(!covers("both") && !covers("base"));
}

#[test]
fn protected_generations_are_never_removed() {
    let mut fixture = Fixture::new(
        6,
        &[
            ("s1", 1, &[]),
            ("s2", 10, &["library"]),
            ("s3", 100, &[]),
            ("s4", 1000, &["library"]),
            ("s5", 1, &[]),
            ("s6", 1, &[]),
            ("library", 7, &[]),
        ],
    );
    fixture.installed.running = Some("s2".into());
    fixture.installed.booted = Some("s3".into());
    fixture.installed.current = Some(2);
    let (store, _) = fixture.measure();
    for kept in 0..10 {
        let removed = numbers(store.removed(kept));
        assert!(![2, 3, 5, 6].iter().any(|number| removed.contains(number)));
    }
    assert_eq!(numbers(store.removed(0)), [4, 1]);
    assert_eq!(store.freed(0), 1001 * MB);
    assert_eq!(store.freed(4), MB);
    assert!(numbers(store.removed(9)).is_empty());
    let roles: Vec<_> = store
        .generations
        .iter()
        .filter_map(|generation| Some((generation.number, generation.role?)))
        .collect();
    assert_eq!(roles, [(3, Role::Booted), (2, Role::Running)]);
}

#[test]
fn the_generation_nix_calls_current_is_protected_even_when_another_runs() {
    let mut fixture = Fixture::new(5, &[("s1", 1, &[]), ("s2", 1, &[]), ("s5", 1, &[])]);
    fixture.installed.current = Some(1);
    let (store, _) = fixture.measure();
    assert_eq!(numbers(store.removed(2)), [3, 2]);
}

#[test]
fn the_store_is_split_by_what_holds_each_package() {
    let mut fixture = Fixture::new(
        4,
        &[
            ("s1", 1, &["shell", "old"]),
            ("s4", 2, &["library"]),
            ("library", 4, &[]),
            ("shell", 8, &["library"]),
            ("old", 16, &[]),
            ("unused", 32, &["library", "unused too"]),
            ("unused too", 64, &[]),
        ],
    );
    fixture.installed.roots = vec!["shell".into(), "no longer there".into()];
    let stray = fixture.items.add(fixture.store, "never finished", 0);
    fixture.items.add(stray, "file", 128 * MB);
    let (store, tree) = fixture.measure();
    let shares = Share::ALL.map(|share| store.share(share) / MB);
    assert_eq!(shares, [6, 17, 8, 224]);
    assert_eq!(store.total(), 255 * MB);
    assert_eq!(store.freed(4), 224 * MB);
    assert_eq!(store.freed(2), 241 * MB);

    let marked: Vec<_> = tree
        .reclaim_entries()
        .into_iter()
        .map(|(node, reclaim)| (tree.name(node), reclaim))
        .collect();
    let expected = [
        ("never finished", Reclaim::UnusedPackages),
        ("unused too", Reclaim::UnusedPackages),
        ("unused", Reclaim::UnusedPackages),
        ("old", Reclaim::OldPackages),
        ("s1", Reclaim::OldPackages),
    ];
    assert_eq!(marked, expected);
}

#[test]
fn a_file_linked_into_several_packages_is_freed_with_the_last_of_them() {
    let new = || {
        Fixture::new(
            5,
            &[
                ("s1", 1, &["first"]),
                ("s2", 1, &["second"]),
                ("s5", 1, &["kept"]),
                ("first", 10, &[]),
                ("second", 20, &[]),
                ("kept", 40, &[]),
            ],
        )
    };
    let installed = || new().installed;
    let mut fixture = new();
    let [first, second, kept] = ["first", "second", "kept"].map(|name| fixture.package(name));
    let items = &mut fixture.items;
    let in_old = items.add(first, "in both old ones", 100 * MB);
    items.add_link(in_old, second, "in both old ones");
    let in_kept = items.add(first, "also kept", 1000 * MB);
    items.add_link(in_kept, second, "also kept");
    items.add_link(in_kept, kept, "also kept");
    let twin = items.add(fixture.store, "one name", 0);
    items.add_link(twin, fixture.store, "another name");
    let whole = items.add(fixture.store, "unlisted.patch", 5000 * MB);
    items.add_link(whole, fixture.store, "s5");
    let leftovers = items.add(fixture.store, ".links", 0);
    items.add(leftovers, "0abc", 3 * MB);
    let (store, tree) = fixture.measure();
    let freed = |kept| store.freed(kept) / MB;
    assert_eq!([5, 4, 3].map(freed), [3, 14, 135]);
    assert_eq!(alone(&store)[3..], [(2, 21), (1, 11)]);
    let again = store.now(&Holdings::new(installed()), &tree, |_| true);
    assert_eq!([5, 4, 3].map(|kept| again.freed(kept) / MB), [3, 14, 135]);
    assert_eq!(alone(&again), alone(&store));
    assert_eq!(
        Share::ALL.map(|share| again.share(share)),
        Share::ALL.map(|share| store.share(share))
    );
    let on_disk = [
        "s1",
        "first",
        "unlisted.patch",
        "s5",
        "another name",
        "new",
        LINKS,
    ];
    let on_disk = on_disk.map(str::to_owned).into();
    let plan = store.plan_now(&Holdings::new(installed()), &on_disk, &tree, 3);
    let unmeasured = plan.named.iter().filter(|(_, bytes)| bytes.is_none());
    let unmeasured: Vec<_> = unmeasured.map(|(path, _)| path.as_str()).collect();
    assert_eq!(unmeasured, ["/nix/store/new"]);
    let size = |name: &str| {
        let package = tree.find(&format!("{STORE}/{name}"));
        package.map_or(0, |package| tree.node(package).bytes / MB)
    };
    assert_eq!(
        [size("first"), size("second"), size("kept")],
        [10, 120, 1040]
    );
    assert_eq!(size("unlisted.patch"), 0);
    let marked = tree.reclaim_entries();
    let marked = tree.total(marked.into_iter().map(|(node, _)| node));
    assert_eq!(marked, store.freed(FEWEST_KEPT));
}

#[test]
fn a_package_holding_a_single_folder_is_still_marked() {
    let mut fixture = Fixture::new(4, &[("s1", 1, &["only"]), ("s4", 1, &[]), ("only", 0, &[])]);
    let package = fixture.package("only");
    let folder = fixture.items.add(package, "share", 0);
    fixture.items.add(folder, "a", 5 * MB);
    fixture.items.add(folder, "b", 5 * MB);
    let (_, tree) = fixture.measure();
    let joined = tree.find("/nix/store/only").unwrap();
    assert_eq!(tree.name(joined), "only/share");
    assert_eq!(tree.node(joined).reclaim, Some(Reclaim::OldPackages));
}
