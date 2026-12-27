use std::{env, fs, process::Command, time::Instant};

use disktree::{
    changes::Comparison,
    nix::{Installed, Nix, Share},
    reclaim::Reclaimable,
    scan::{Progress, Scan, Store, Update},
    tree::Tree,
};

fn main() {
    let mut arguments = env::args().skip(1);
    let program = arguments
        .next()
        .expect("usage: scan_report SCANNER [ARGUMENT...] [-- PATH...]");
    let mut command = Command::new(program);
    command.args(arguments.by_ref().take_while(|argument| argument != "--"));
    let paths: Vec<_> = arguments.collect();

    let started = Instant::now();
    let scan = Scan::start(command, Store::of_user(), Installed::read, None, || {});
    let mut last = None;
    while last
        .as_ref()
        .is_none_or(|update: &Update| update.progress != Progress::Finished)
    {
        let Some(update) = scan.wait() else { break };
        let placed = update.tree.node(update.tree.root()).bytes;
        println!(
            "{:6.2} s  {:?}  {:.1}% of used space placed",
            started.elapsed().as_secs_f32(),
            update.progress,
            placed as f64 / update.usage.used as f64 * 100.0
        );
        last = Some(update);
    }
    let Some(Update {
        tree,
        usage,
        limits,
        comparison,
        nix,
        ..
    }) = last
    else {
        return;
    };
    if let Some(limits) = limits {
        println!("{limits:?}");
    }
    let total = tree.node(tree.root()).bytes;
    println!("items {}", tree.items().count());
    println!("{usage:?}");
    println!(
        "total {total}, {:+.3}% from used",
        (total as f64 / usage.used as f64 - 1.0) * 100.0
    );
    println!("{}", data_check(&tree));
    for id in tree.node(tree.root()).children().take(12) {
        println!("{:>16}  {}", tree.node(id).bytes, tree.path(id));
    }
    if let Comparison::Found(changes) = comparison {
        println!("{} since {}", changes.total.describe(), changes.since);
        for change in changes.listed.iter().take(12) {
            let (amount, relation) = (change.size.describe(), change.relation());
            println!("{amount:>16}  {} {relation} {}", change.name, change.folder);
        }
        println!("{} smaller changes", changes.unlisted_count);
    }
    let Reclaimable { total, sections } = Reclaimable::in_tree(&tree);
    println!("{total:>16}  reclaimable");
    for section in sections {
        println!("{:>16}  {}", section.bytes, section.group.title());
        for (node, reclaim) in section.entries {
            let bytes = tree.node(node).bytes;
            println!("{bytes:>20}  {}  ({})", tree.path(node), reclaim.cost());
        }
    }
    match nix {
        Nix::Found(store) => {
            println!("{:>16}  Nix store", store.total());
            for share in Share::ALL {
                println!("{:>20}  {}", store.share(share), share.describe());
            }
            for (position, generation) in store.generations.iter().enumerate() {
                let kept = position + 1;
                println!(
                    "{:>20}  alone in {} {:?}{}, keeping {kept} frees {}",
                    generation.alone,
                    generation.number,
                    generation.role,
                    if generation.is_protected {
                        " protected"
                    } else {
                        ""
                    },
                    store.freed(kept)
                );
            }
        }
        Nix::Unknown(reason) => println!("{reason}"),
        Nix::Absent | Nix::Pending => println!("no Nix store"),
    }
    for path in paths {
        println!("{:>16}  {path}", size(&tree, &path));
    }
}

fn size(tree: &Tree, path: &str) -> u64 {
    tree.find(path).map_or(0, |id| tree.node(id).bytes)
}

fn data_check(tree: &Tree) -> String {
    let files = tree.node(tree.root()).bytes - size(tree, "/Other") - size(tree, "/boot");
    let data: u64 = fs::read_dir("/sys/fs/btrfs")
        .unwrap()
        .flatten()
        .filter_map(|entry| fs::read_to_string(entry.path().join("allocation/data/disk_used")).ok())
        .map(|amount| amount.trim().parse::<u64>().unwrap())
        .sum();
    let difference = (files as f64 / data as f64 - 1.0) * 100.0;
    format!(
        "files {files}, {difference:+.3}% from the data btrfs reports, which leaves out inline files"
    )
}
