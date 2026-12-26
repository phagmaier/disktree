use std::{collections::BTreeMap, io, io::Read};

use disktree_scanner::disk::Disk;
use flate2::read::GzDecoder;
use serde::Deserialize;

const BLOCK: usize = 16384;

#[derive(Clone)]
pub struct Image {
    blocks: BTreeMap<u64, Vec<u8>>,
}

#[allow(dead_code)]
#[derive(Deserialize)]
pub struct Expected {
    pub sizes: BTreeMap<String, u64>,
    pub paths: usize,
}

pub fn before() -> (Image, Expected) {
    load(
        include_bytes!("before.blocks.gz"),
        include_str!("before.json"),
    )
}

#[allow(dead_code)]
pub fn after() -> (Image, Expected) {
    load(
        include_bytes!("after.blocks.gz"),
        include_str!("after.json"),
    )
}

fn load(packed: &[u8], expected: &str) -> (Image, Expected) {
    let mut unpacked = Vec::new();
    GzDecoder::new(packed).read_to_end(&mut unpacked).unwrap();
    let blocks = unpacked
        .as_chunks::<{ size_of::<u64>() + BLOCK }>()
        .0
        .iter()
        .map(|entry| {
            let (position, block) = entry.split_at(size_of::<u64>());
            (
                u64::from_le_bytes(position.try_into().unwrap()),
                block.to_vec(),
            )
        })
        .collect();
    (Image { blocks }, serde_json::from_str(expected).unwrap())
}

impl Image {
    #[allow(dead_code)]
    pub fn blocks_mut(&mut self) -> impl Iterator<Item = (u64, &mut Vec<u8>)> {
        self.blocks
            .iter_mut()
            .map(|(&position, block)| (position, block))
    }

    #[allow(dead_code)]
    pub fn block_mut(&mut self, position: u64) -> &mut Vec<u8> {
        self.blocks.get_mut(&position).unwrap()
    }
}

impl Disk for Image {
    fn read_at(&self, buffer: &mut [u8], position: u64) -> io::Result<()> {
        buffer.fill(0);
        let end = position + buffer.len() as u64;
        let first = position.saturating_sub(BLOCK as u64);
        for (&start, block) in self.blocks.range(first..end) {
            let from = start.max(position);
            let to = (start + BLOCK as u64).min(end);
            if from < to {
                buffer[(from - position) as usize..(to - position) as usize]
                    .copy_from_slice(&block[(from - start) as usize..(to - start) as usize]);
            }
        }
        Ok(())
    }
}
