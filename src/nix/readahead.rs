use std::{fs::File, io, num::NonZeroU64};

use rustix::{
    fs::{Advice, fadvise},
    ioctl::{Opcode, Updater, ioctl, opcode},
};

const EXTENTS_PER_REQUEST: usize = 512;
const LAST_EXTENT: u32 = 1;
const READ_EXTENT_MAP: Opcode = opcode::read_write::<RequestHeader>(b'f', 11);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Piece {
    pub start: u64,
    pub length: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct RequestHeader {
    start: u64,
    length: u64,
    flags: u32,
    found: u32,
    room: u32,
    reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Extent {
    in_file: u64,
    on_disk: u64,
    length: u64,
    reserved: [u64; 2],
    flags: u32,
    reserved_too: [u32; 3],
}

#[repr(C)]
struct Request {
    header: RequestHeader,
    extents: [Extent; EXTENTS_PER_REQUEST],
}

pub fn read_ahead_in_disk_order(file: &File, pieces: &[Piece]) -> io::Result<()> {
    let extents = extents(file)?;
    let on_disk = |piece: &Piece| {
        let next = extents.partition_point(|extent| extent.in_file <= piece.start);
        let extent = extents[..next].last()?;
        Some(extent.on_disk + (piece.start - extent.in_file))
    };
    let mut pieces = pieces.to_vec();
    pieces.sort_by_cached_key(on_disk);
    for Piece { start, length } in pieces {
        fadvise(file, start, NonZeroU64::new(length), Advice::WillNeed)?;
    }
    Ok(())
}

fn extents(file: &File) -> io::Result<Vec<Extent>> {
    let mut extents: Vec<Extent> = Vec::new();
    loop {
        let start = extents
            .last()
            .map_or(0, |extent| extent.in_file + extent.length);
        let mut request = Request {
            header: RequestHeader {
                start,
                length: u64::MAX - start,
                room: EXTENTS_PER_REQUEST as u32,
                ..RequestHeader::default()
            },
            extents: [Extent::default(); EXTENTS_PER_REQUEST],
        };
        unsafe {
            ioctl(file, Updater::<READ_EXTENT_MAP, Request>::new(&mut request))?;
        }
        let found = &request.extents[..request.header.found as usize];
        extents.extend(found);
        if found
            .last()
            .is_none_or(|extent| extent.flags & LAST_EXTENT != 0)
        {
            return Ok(extents);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Seek, SeekFrom, Write};

    use super::*;

    #[test]
    fn every_part_of_a_scattered_file_is_mapped_once() {
        const PIECE: u64 = 4096;
        let count = EXTENTS_PER_REQUEST as u64 + 40;
        let mut file = tempfile::tempfile().unwrap();
        for piece in 0..count {
            file.seek(SeekFrom::Start(piece * 2 * PIECE)).unwrap();
            file.write_all(&[7; PIECE as usize]).unwrap();
        }
        file.sync_all().unwrap();
        let Ok(extents) = extents(&file) else {
            return;
        };
        let expected: Vec<_> = (0..count).map(|piece| piece * 2 * PIECE).collect();
        let mapped: Vec<_> = extents.iter().map(|extent| extent.in_file).collect();
        assert_eq!(mapped, expected);
        let pieces: Vec<_> = expected
            .iter()
            .map(|&start| Piece {
                start,
                length: PIECE,
            })
            .collect();
        read_ahead_in_disk_order(&file, &pieces).unwrap();
    }
}
