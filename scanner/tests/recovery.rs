mod image;

use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

use disktree_scanner::{
    disk::Disk,
    protocol::Message,
    scan::{Error, scan},
};
use image::Image;

const SUPERBLOCK: u64 = 64 << 10;
const CONTENT_START: usize = 32;

type Contents = BTreeMap<u64, Vec<Vec<u8>>>;

#[derive(Default)]
struct Received {
    plans: usize,
    leaves_sent: usize,
    contents: Contents,
}

fn run(disk: &dyn Disk) -> Result<Received, Error> {
    let messages = Mutex::new(Vec::new());
    scan(disk, None, |message| {
        messages.lock().unwrap().push(message);
        Ok(())
    })?;
    let mut leaves = BTreeMap::new();
    let mut last_plan = Vec::new();
    let mut plans = 0;
    for message in messages.into_inner().unwrap() {
        match message {
            Message::Plan(plan) => {
                last_plan = plan;
                plans += 1;
            }
            Message::Leaf { id, records } => {
                assert!(
                    leaves.insert(id, records).is_none(),
                    "block {id} sent twice"
                );
            }
            Message::Done | Message::Failed(_) => {}
        }
    }
    let contents = last_plan
        .into_iter()
        .map(|subvolume| {
            let records = subvolume.leaves.iter().map(|id| leaves[id].clone());
            (subvolume.id, records.collect())
        })
        .collect();
    Ok(Received {
        plans,
        leaves_sent: leaves.len(),
        contents,
    })
}

struct ReplacedDuringScan {
    before: Image,
    after: Image,
    reads_before: usize,
    reads: AtomicUsize,
}

impl Disk for ReplacedDuringScan {
    fn read_at(&self, buffer: &mut [u8], position: u64) -> io::Result<()> {
        if self.reads.fetch_add(1, Ordering::SeqCst) < self.reads_before {
            self.before.read_at(buffer, position)
        } else {
            self.after.read_at(buffer, position)
        }
    }
}

#[test]
fn blocks_replaced_at_any_moment_of_the_scan_are_recovered_from() {
    let old = run(&image::before().0).unwrap().contents;
    let new = run(&image::after().0).unwrap().contents;
    assert_ne!(old, new);
    let mut disk = ReplacedDuringScan {
        before: image::before().0,
        after: image::after().0,
        reads_before: 0,
        reads: AtomicUsize::new(0),
    };
    let mut recovered = 0;
    let mut finished_early = false;
    while !finished_early {
        disk.reads_before += 1;
        disk.reads = AtomicUsize::new(0);
        let received = run(&disk).unwrap();
        finished_early = disk.reads.load(Ordering::SeqCst) <= disk.reads_before;
        assert!(
            received.contents == new || received.contents == old,
            "a mixed result after {} reads",
            disk.reads_before
        );
        if received.plans > 1 {
            assert!(received.contents == new);
            recovered += 1;
        }
    }
    assert!(recovered > 0, "no scan met a replaced block");
}

struct FailsOnce {
    image: Image,
    failing_read: usize,
    reads: AtomicUsize,
}

impl Disk for FailsOnce {
    fn read_at(&self, buffer: &mut [u8], position: u64) -> io::Result<()> {
        self.image.read_at(buffer, position)?;
        if self.reads.fetch_add(1, Ordering::SeqCst) == self.failing_read {
            buffer.fill(0);
        }
        Ok(())
    }
}

#[test]
fn a_restart_keeps_the_blocks_already_read() {
    let mut disk = FailsOnce {
        image: image::after().0,
        failing_read: usize::MAX,
        reads: AtomicUsize::new(0),
    };
    let undisturbed = run(&disk).unwrap();
    disk.failing_read = disk.reads.load(Ordering::SeqCst) - 1;
    disk.reads = AtomicUsize::new(0);
    let restarted = run(&disk).unwrap();
    assert_eq!(restarted.plans, 2);
    assert!(restarted.contents == undisturbed.contents);
    let distinct: BTreeSet<_> = restarted.contents.values().flatten().collect();
    assert!(distinct.len() > 10);
    assert!(restarted.leaves_sent < undisturbed.leaves_sent * 3 / 2);
}

struct BadSector {
    image: Image,
    position: u64,
}

impl Disk for BadSector {
    fn read_at(&self, buffer: &mut [u8], position: u64) -> io::Result<()> {
        if (position..position + buffer.len() as u64).contains(&self.position) {
            return Err(io::Error::other("unreadable sector"));
        }
        self.image.read_at(buffer, position)
    }
}

#[test]
fn an_unreadable_sector_only_matters_to_the_block_it_is_in() {
    let (mut image, _) = image::after();
    let whole = run(&image).unwrap().contents;
    let positions: Vec<_> = image.blocks_mut().map(|(position, _)| position).collect();
    let mut unneeded = 0;
    for position in positions.into_iter().filter(|&at| at != SUPERBLOCK) {
        image.block_mut(position)[200] ^= 0xff;
        let damaged = run(&image).unwrap();
        image.block_mut(position)[200] ^= 0xff;
        let disk = BadSector { image, position };
        let unreadable = run(&disk).unwrap();
        image = disk.image;
        assert!(unreadable.contents == whole);
        assert_eq!(unreadable.plans, damaged.plans, "at {position}");
        unneeded += usize::from(damaged.plans == 1);
    }
    assert!(unneeded > 0);
}

fn damage(image: &mut Image, mut chosen: impl FnMut(u64, &[u8]) -> bool) -> usize {
    let mut damaged = 0;
    for (position, block) in image.blocks_mut() {
        if position != SUPERBLOCK && chosen(position, block) {
            block[200] ^= 0xff;
            damaged += 1;
        }
    }
    damaged
}

#[test]
fn a_block_damaged_in_one_copy_is_read_from_the_other() {
    let (mut image, _) = image::after();
    let whole = run(&image).unwrap().contents;
    let mut seen = BTreeSet::new();
    let damaged = damage(&mut image, |_, block| seen.insert(block.to_vec()));
    assert!(damaged > 0);
    assert!(run(&image).unwrap().contents == whole);
}

#[test]
fn a_block_damaged_in_both_copies_is_reported() {
    let (mut image, _) = image::after();
    damage(&mut image, |_, _| true);
    assert!(matches!(run(&image), Err(Error::Damaged)));
}

fn seal(block: &mut [u8]) {
    let checksum = crc32c::crc32c(&block[CONTENT_START..]);
    block[..4].copy_from_slice(&checksum.to_le_bytes());
}

#[test]
fn changing_only_inline_file_contents_does_not_change_the_scanner_output() {
    let (mut image, _) = image::before();
    let before = run(&image).unwrap();
    let mut changed = false;
    for (_, block) in image.blocks_mut() {
        if let Some(start) = block.windows(4).position(|bytes| bytes == b"tiny") {
            block[start..start + 4].copy_from_slice(b"edit");
            seal(block);
            changed = true;
        }
    }
    assert!(changed, "the fixture needs the inline file from make.sh");
    let after = run(&image).unwrap();
    assert!(after.contents == before.contents);
    assert_eq!(after.plans, before.plans);
}

#[test]
fn nonsense_behind_a_valid_checksum_never_panics() {
    let (whole, _) = image::before();
    for (offset, value) in [
        (96, 0xff),
        (97, 0xff),
        (100, 3),
        (118, 0xff),
        (119, 0xff),
        (122, 0xff),
        (123, 0xff),
        (126, 0xff),
        (148, 0x7f),
        (16000, 0xff),
        (16300, 0xff),
    ] {
        let mut image = whole.clone();
        for (position, block) in image.blocks_mut() {
            if position != SUPERBLOCK {
                block[offset] = value;
                seal(block);
            }
        }
        let _ = run(&image);
    }
    let mut image = whole.clone();
    let superblock = image.block_mut(SUPERBLOCK).clone();
    for offset in 48..1100 {
        let block = image.block_mut(SUPERBLOCK);
        block.copy_from_slice(&superblock);
        block[offset] ^= 0xff;
        seal(&mut block[..4096]);
        let _ = run(&image);
    }
}
