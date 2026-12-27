use crate::bytes::{OutOfBounds, Reader};

pub const SUPERBLOCK_ADDRESS: u64 = 64 << 10;
pub const SUPERBLOCK_SIZE: usize = 4096;
pub const SECTOR: u64 = 4096;

const MAGIC: &[u8] = b"_BHRfS_M";
const CHECKSUM_SIZE: usize = 32;
const NODE_HEADER_SIZE: usize = 101;
const ITEM_SIZE: usize = 25;
const SYSTEM_CHUNKS_OFFSET: usize = 811;
const SYSTEM_CHUNKS_CAPACITY: usize = 2048;
const CRC32C: u16 = 0;

const METADATA_UUID: u64 = 0x400;
const UNDERSTOOD_FEATURES: u64 = 0x1_077f;

const FIRST_CHUNK_TREE: u64 = 256;
const INODE_REF: u8 = 12;
const INODE_EXTREF: u8 = 13;
const DIR_INDEX: u8 = 96;
const EXTENT_DATA: u8 = 108;
const ROOT_ITEM: u8 = 132;
const ROOT_REF: u8 = 156;
const CHUNK_ITEM: u8 = 228;

const FOLDER_ENTRY: u8 = 2;
const INODE_ITEM: u8 = 1;

const FILE_TYPE_MASK: u32 = 0o170_000;
const FOLDER_TYPE: u32 = 0o040_000;

const INLINE_EXTENT: u8 = 0;
const INLINE_HEADER_SIZE: usize = 21;

const TOP_LEVEL_TREE: u64 = 5;
const FIRST_FREE_OBJECT: u64 = 256;
const LAST_FREE_OBJECT: u64 = u64::MAX - 255;

const CHUNK_SYSTEM: u64 = 1 << 1;
const CHUNK_METADATA: u64 = 1 << 2;
const CHUNK_PROFILES: u64 = 0x7f8;
const CHUNK_DUP: u64 = 1 << 5;

#[derive(Debug, PartialEq, Eq)]
pub enum Fault {
    Stale,
    Unsupported(String),
    Malformed,
}

impl From<OutOfBounds> for Fault {
    fn from(OutOfBounds: OutOfBounds) -> Self {
        Fault::Malformed
    }
}

fn unsupported<T>(reason: impl Into<String>) -> Result<T, Fault> {
    Err(Fault::Unsupported(reason.into()))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BlockId {
    pub address: u64,
    pub generation: u64,
}

#[derive(Clone, Copy, Debug)]
pub struct Child {
    pub first_object: u64,
    pub block: BlockId,
}

#[derive(Clone, Copy, Debug)]
pub struct TreeRoot {
    pub block: BlockId,
    pub level: u8,
}

#[derive(Debug)]
pub struct Superblock {
    pub node_size: usize,
    pub chunk_tree: TreeRoot,
    pub root_tree: TreeRoot,
    pub system_chunks: ChunkMap,
    metadata_uuid: [u8; 16],
}

fn checksum_matches(block: &[u8]) -> bool {
    let (stored, content) = block.split_at(CHECKSUM_SIZE);
    stored[..4] == crc32c::crc32c(content).to_le_bytes()
}

impl Superblock {
    pub fn parse(block: &[u8; SUPERBLOCK_SIZE]) -> Result<Self, Fault> {
        let mut reader = Reader::new(block);
        reader.skip(CHECKSUM_SIZE)?;
        let uuid = reader.uuid()?;
        let address = reader.u64()?;
        reader.skip(8)?;
        if reader.take(MAGIC.len())? != MAGIC {
            return unsupported("the disk isn't formatted with btrfs");
        }
        let generation = reader.u64()?;
        let root = reader.u64()?;
        let chunk_root = reader.u64()?;
        reader.skip(8 + 8 + 8 + 8 + 8)?;
        let devices = reader.u64()?;
        let sector_size = reader.u32()?;
        let node_size = reader.u32()?;
        reader.skip(4 + 4)?;
        let system_chunks_size = reader.u32()? as usize;
        let chunk_root_generation = reader.u64()?;
        reader.skip(8 + 8)?;
        let features = reader.u64()?;
        let checksum_type = reader.u16()?;
        let root_level = reader.u8()?;
        let chunk_root_level = reader.u8()?;

        if checksum_type != CRC32C {
            return unsupported("the disk uses a checksum type other than crc32c");
        }
        if !checksum_matches(block) || address != SUPERBLOCK_ADDRESS {
            return Err(Fault::Stale);
        }
        if devices != 1 {
            return unsupported(format!("the file system spans {devices} disks"));
        }
        if features & !UNDERSTOOD_FEATURES != 0 {
            return unsupported(format!("unknown btrfs features {features:#x}"));
        }
        if u64::from(sector_size) != SECTOR {
            return unsupported(format!("sectors of {sector_size} bytes"));
        }
        if !node_size.is_power_of_two() || !(4096..=65536).contains(&node_size) {
            return Err(Fault::Malformed);
        }
        let metadata_uuid = if features & METADATA_UUID != 0 {
            Reader::new(&block[571..]).uuid()?
        } else {
            uuid
        };
        if system_chunks_size > SYSTEM_CHUNKS_CAPACITY {
            return Err(Fault::Malformed);
        }
        let mut system_chunks = ChunkMap::default();
        let mut chunks =
            Reader::new(&block[SYSTEM_CHUNKS_OFFSET..SYSTEM_CHUNKS_OFFSET + system_chunks_size]);
        while !chunks.is_empty() {
            let key = Key::read(&mut chunks)?;
            system_chunks.add(key.offset, &mut chunks)?;
        }
        Ok(Self {
            node_size: node_size as usize,
            chunk_tree: TreeRoot {
                block: BlockId {
                    address: chunk_root,
                    generation: chunk_root_generation,
                },
                level: chunk_root_level,
            },
            root_tree: TreeRoot {
                block: BlockId {
                    address: root,
                    generation,
                },
                level: root_level,
            },
            system_chunks,
            metadata_uuid,
        })
    }

    pub fn open_node<'a>(
        &self,
        block: &'a [u8],
        expected: BlockId,
        level: u8,
    ) -> Result<Node<'a>, Fault> {
        if !checksum_matches(block) {
            return Err(Fault::Stale);
        }
        let mut reader = Reader::new(block);
        reader.skip(CHECKSUM_SIZE)?;
        let uuid = reader.uuid()?;
        let address = reader.u64()?;
        reader.skip(8 + 16)?;
        let generation = reader.u64()?;
        reader.skip(8)?;
        let count = reader.u32()? as usize;
        let actual_level = reader.u8()?;
        let found = BlockId {
            address,
            generation,
        };
        if uuid != self.metadata_uuid || found != expected || actual_level != level {
            return Err(Fault::Stale);
        }
        Ok(Node { block, count })
    }
}

#[derive(Clone, Copy)]
struct Key {
    object: u64,
    kind: u8,
    offset: u64,
}

impl Key {
    fn read(reader: &mut Reader) -> Result<Self, OutOfBounds> {
        Ok(Self {
            object: reader.u64()?,
            kind: reader.u8()?,
            offset: reader.u64()?,
        })
    }
}

#[derive(Clone, Debug)]
struct Chunk {
    start: u64,
    length: u64,
    copies: Vec<u64>,
}

#[derive(Clone, Debug, Default)]
pub struct ChunkMap {
    chunks: Vec<Chunk>,
}

impl ChunkMap {
    fn add(&mut self, start: u64, reader: &mut Reader) -> Result<(), Fault> {
        let length = reader.u64()?;
        reader.skip(8 + 8)?;
        let kind = reader.u64()?;
        reader.skip(4 + 4 + 4)?;
        let stripes = reader.u16()?;
        reader.skip(2)?;
        let mut copies = Vec::new();
        for _ in 0..stripes {
            reader.skip(8)?;
            copies.push(reader.u64()?);
            reader.skip(16)?;
        }
        if kind & (CHUNK_SYSTEM | CHUNK_METADATA) == 0 {
            return Ok(());
        }
        let profile = kind & CHUNK_PROFILES;
        if profile != 0 && profile != CHUNK_DUP {
            return unsupported("the file system's metadata is spread over several disks");
        }
        if copies.is_empty() {
            return Err(Fault::Malformed);
        }
        self.chunks.push(Chunk {
            start,
            length,
            copies,
        });
        Ok(())
    }

    pub fn locate(&self, address: u64, node_size: usize, copy: usize) -> Result<u64, Fault> {
        let end = address
            .checked_add(node_size as u64)
            .ok_or(Fault::Malformed)?;
        let chunk = self
            .chunks
            .iter()
            .find(|chunk| address >= chunk.start && end <= chunk.start.saturating_add(chunk.length))
            .ok_or(Fault::Malformed)?;
        chunk.copies[copy % chunk.copies.len()]
            .checked_add(address - chunk.start)
            .filter(|position| position % SECTOR == 0)
            .ok_or(Fault::Malformed)
    }
}

pub struct Node<'a> {
    block: &'a [u8],
    count: usize,
}

pub struct SubvolumeRoot {
    pub id: u64,
    pub root: TreeRoot,
}

pub struct SubvolumeRef<'a> {
    pub parent: u64,
    pub child: u64,
    pub folder: u64,
    pub name: &'a [u8],
}

pub enum RootEntry<'a> {
    Subvolume(SubvolumeRoot),
    Reference(SubvolumeRef<'a>),
}

pub enum FolderLocation {
    Inode(u64),
    Subvolume(u64),
}

pub enum FileEntry<'a> {
    Name {
        inode: u64,
        parent: u64,
        name: &'a [u8],
    },
    Extent {
        inode: u64,
        address: Option<u64>,
        bytes: u64,
    },
    Length {
        inode: u64,
        bytes: u64,
    },
}

impl<'a> Node<'a> {
    pub fn children(&self) -> Result<Vec<Child>, Fault> {
        let mut reader = Reader::new(&self.block[NODE_HEADER_SIZE..]);
        (0..self.count)
            .map(|_| {
                let key = Key::read(&mut reader)?;
                Ok(Child {
                    first_object: key.object,
                    block: BlockId {
                        address: reader.u64()?,
                        generation: reader.u64()?,
                    },
                })
            })
            .collect()
    }

    fn items(&self) -> impl Iterator<Item = Result<(Key, &'a [u8]), Fault>> {
        let content = &self.block[NODE_HEADER_SIZE..];
        (0..self.count).map(move |position| {
            let header = content
                .get(position * ITEM_SIZE..)
                .ok_or(Fault::Malformed)?;
            let mut reader = Reader::new(header);
            let key = Key::read(&mut reader)?;
            let offset = reader.u32()? as usize;
            let size = reader.u32()? as usize;
            let end = offset.checked_add(size).ok_or(Fault::Malformed)?;
            let data = content.get(offset..end).ok_or(Fault::Malformed)?;
            Ok((key, data))
        })
    }

    pub fn add_chunks(&self, chunks: &mut ChunkMap) -> Result<(), Fault> {
        for item in self.items() {
            let (key, data) = item?;
            if key.object == FIRST_CHUNK_TREE && key.kind == CHUNK_ITEM {
                chunks.add(key.offset, &mut Reader::new(data))?;
            }
        }
        Ok(())
    }

    pub fn root_entries(
        &self,
        mut visit: impl FnMut(RootEntry<'a>) -> Result<(), Fault>,
    ) -> Result<(), Fault> {
        for item in self.items() {
            let (key, data) = item?;
            let is_subvolume = key.object == TOP_LEVEL_TREE
                || (FIRST_FREE_OBJECT..=LAST_FREE_OBJECT).contains(&key.object);
            if !is_subvolume {
                continue;
            }
            let mut reader = Reader::new(data);
            match key.kind {
                ROOT_ITEM => {
                    reader.skip(160)?;
                    let generation = reader.u64()?;
                    reader.skip(8)?;
                    let address = reader.u64()?;
                    reader.skip(8 + 8 + 8 + 8)?;
                    let references = reader.u32()?;
                    reader.skip(17 + 1)?;
                    let level = reader.u8()?;
                    if references > 0 {
                        visit(RootEntry::Subvolume(SubvolumeRoot {
                            id: key.object,
                            root: TreeRoot {
                                block: BlockId {
                                    address,
                                    generation,
                                },
                                level,
                            },
                        }))?;
                    }
                }
                ROOT_REF => {
                    let folder = reader.u64()?;
                    reader.skip(8)?;
                    let length = reader.u16()?;
                    visit(RootEntry::Reference(SubvolumeRef {
                        parent: key.object,
                        child: key.offset,
                        folder,
                        name: reader.take(length.into())?,
                    }))?;
                }
                _ => {}
            }
        }
        Ok(())
    }

    pub fn folders_inside(&self, mut visit: impl FnMut(u64, FolderLocation)) -> Result<(), Fault> {
        for item in self.items() {
            let (key, data) = item?;
            if key.kind != DIR_INDEX {
                continue;
            }
            let mut reader = Reader::new(data);
            let target = Key::read(&mut reader)?;
            reader.skip(8 + 2 + 2)?;
            if reader.u8()? != FOLDER_ENTRY {
                continue;
            }
            match target.kind {
                INODE_ITEM => visit(key.object, FolderLocation::Inode(target.object)),
                ROOT_ITEM => visit(key.object, FolderLocation::Subvolume(target.object)),
                _ => {}
            }
        }
        Ok(())
    }

    pub fn file_entries(&self, mut visit: impl FnMut(FileEntry<'a>)) -> Result<(), Fault> {
        for item in self.items() {
            let (key, data) = item?;
            let inode = key.object;
            if !(FIRST_FREE_OBJECT..=LAST_FREE_OBJECT).contains(&inode) {
                continue;
            }
            let mut reader = Reader::new(data);
            match key.kind {
                INODE_ITEM => {
                    reader.skip(8 + 8)?;
                    let bytes = reader.u64()?;
                    reader.skip(8 + 8 + 4 + 4 + 4)?;
                    let is_folder = reader.u32()? & FILE_TYPE_MASK == FOLDER_TYPE;
                    if bytes > 0 && !is_folder {
                        visit(FileEntry::Length { inode, bytes });
                    }
                }
                INODE_REF => {
                    while !reader.is_empty() {
                        reader.skip(8)?;
                        let length = reader.u16()?;
                        visit(FileEntry::Name {
                            inode,
                            parent: key.offset,
                            name: reader.take(length.into())?,
                        });
                    }
                }
                INODE_EXTREF => {
                    while !reader.is_empty() {
                        let parent = reader.u64()?;
                        reader.skip(8)?;
                        let length = reader.u16()?;
                        visit(FileEntry::Name {
                            inode,
                            parent,
                            name: reader.take(length.into())?,
                        });
                    }
                }
                EXTENT_DATA => {
                    reader.skip(8 + 8 + 1 + 1 + 2)?;
                    if reader.u8()? == INLINE_EXTENT {
                        visit(FileEntry::Extent {
                            inode,
                            address: None,
                            bytes: (data.len() - INLINE_HEADER_SIZE) as u64,
                        });
                        continue;
                    }
                    let address = reader.u64()?;
                    let bytes = reader.u64()?;
                    if address != 0 {
                        visit(FileEntry::Extent {
                            inode,
                            address: Some(address),
                            bytes,
                        });
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }
}
