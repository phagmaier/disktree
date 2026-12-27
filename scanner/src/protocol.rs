use std::io::{self, Read, Write};

use crate::bytes::{OutOfBounds, Reader};

pub const TOP_LEVEL: u64 = 5;
pub const BOOT: u64 = u64::MAX;
pub const ROOT_FOLDER: u64 = 256;

const PLAN: u8 = 1;
const LEAF: u8 = 2;
const DONE: u8 = 3;
const FAILED: u8 = 4;

const NAME: u8 = 1;
const EXTENT: u8 = 2;
const LENGTH: u8 = 3;

const LARGEST_MESSAGE: u32 = 256 << 20;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub subvolume: u64,
    pub folder: u64,
    pub name: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Subvolume {
    pub id: u64,
    pub place: Option<Place>,
    pub leaves: Vec<u32>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Message {
    Plan(Vec<Subvolume>),
    Leaf { id: u32, records: Vec<u8> },
    Done,
    Failed(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Record<'a> {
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

impl Record<'_> {
    pub fn encode(self, out: &mut Vec<u8>) {
        match self {
            Record::Name {
                inode,
                parent,
                name,
            } => {
                out.push(NAME);
                out.extend(inode.to_le_bytes());
                out.extend(parent.to_le_bytes());
                put_name(out, name);
            }
            Record::Extent {
                inode,
                address,
                bytes,
            } => {
                out.push(EXTENT);
                out.extend(inode.to_le_bytes());
                out.extend(address.unwrap_or(0).to_le_bytes());
                out.extend(bytes.to_le_bytes());
            }
            Record::Length { inode, bytes } => {
                out.push(LENGTH);
                out.extend(inode.to_le_bytes());
                out.extend(bytes.to_le_bytes());
            }
        }
    }
}

pub fn records(bytes: &[u8]) -> impl Iterator<Item = Result<Record<'_>, OutOfBounds>> {
    let mut reader = Reader::new(bytes);
    std::iter::from_fn(move || (!reader.is_empty()).then(|| next_record(&mut reader)))
}

fn next_record<'a>(reader: &mut Reader<'a>) -> Result<Record<'a>, OutOfBounds> {
    match reader.u8()? {
        NAME => Ok(Record::Name {
            inode: reader.u64()?,
            parent: reader.u64()?,
            name: take_name(reader)?,
        }),
        EXTENT => Ok(Record::Extent {
            inode: reader.u64()?,
            address: Some(reader.u64()?).filter(|&address| address != 0),
            bytes: reader.u64()?,
        }),
        LENGTH => Ok(Record::Length {
            inode: reader.u64()?,
            bytes: reader.u64()?,
        }),
        _ => Err(OutOfBounds),
    }
}

fn put_name(out: &mut Vec<u8>, name: &[u8]) {
    let length = u16::try_from(name.len()).expect("names are at most 65,535 bytes");
    out.extend(length.to_le_bytes());
    out.extend(name);
}

fn take_name<'a>(reader: &mut Reader<'a>) -> Result<&'a [u8], OutOfBounds> {
    let length = reader.u16()?;
    reader.take(length.into())
}

impl Message {
    pub fn write(&self, out: &mut impl Write) -> io::Result<()> {
        match self {
            Message::Plan(subvolumes) => write_frame(out, PLAN, &[&encode_plan(subvolumes)]),
            Message::Leaf { id, records } => {
                write_frame(out, LEAF, &[id.to_le_bytes().as_slice(), records])
            }
            Message::Done => write_frame(out, DONE, &[]),
            Message::Failed(reason) => write_frame(out, FAILED, &[reason.as_bytes()]),
        }
    }

    pub fn read(from: &mut impl Read) -> io::Result<Self> {
        let mut header = [0; 5];
        from.read_exact(&mut header)?;
        let [tag, length @ ..] = header;
        let length = u32::from_le_bytes(length);
        if length > LARGEST_MESSAGE {
            return Err(malformed());
        }
        let mut payload = Vec::new();
        from.take(length.into()).read_to_end(&mut payload)?;
        if payload.len() != length as usize {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        match tag {
            PLAN => decode_plan(&payload)
                .map(Message::Plan)
                .map_err(|OutOfBounds| malformed()),
            LEAF => {
                let id = Reader::new(&payload)
                    .u32()
                    .map_err(|OutOfBounds| malformed())?;
                let records = payload.split_off(size_of::<u32>());
                if self::records(&records).any(|record| record.is_err()) {
                    return Err(malformed());
                }
                Ok(Message::Leaf { id, records })
            }
            DONE => Ok(Message::Done),
            FAILED => Ok(Message::Failed(
                String::from_utf8_lossy(&payload).into_owned(),
            )),
            _ => Err(malformed()),
        }
    }
}

fn malformed() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "the scanner sent a malformed message",
    )
}

fn write_frame(out: &mut impl Write, tag: u8, parts: &[&[u8]]) -> io::Result<()> {
    let length: usize = parts.iter().map(|part| part.len()).sum();
    let length = u32::try_from(length)
        .ok()
        .filter(|&length| length <= LARGEST_MESSAGE)
        .ok_or_else(|| io::Error::other("the scan result is too large to send"))?;
    let mut frame = Vec::with_capacity(5 + length as usize);
    frame.push(tag);
    frame.extend(length.to_le_bytes());
    for part in parts {
        frame.extend(*part);
    }
    out.write_all(&frame)
}

fn encode_plan(subvolumes: &[Subvolume]) -> Vec<u8> {
    let mut out = Vec::new();
    for Subvolume { id, place, leaves } in subvolumes {
        out.extend(id.to_le_bytes());
        out.push(place.is_some().into());
        if let Some(place) = place {
            out.extend(place.subvolume.to_le_bytes());
            out.extend(place.folder.to_le_bytes());
            put_name(&mut out, &place.name);
        }
        out.extend((leaves.len() as u32).to_le_bytes());
        for leaf in leaves {
            out.extend(leaf.to_le_bytes());
        }
    }
    out
}

fn decode_plan(payload: &[u8]) -> Result<Vec<Subvolume>, OutOfBounds> {
    let mut reader = Reader::new(payload);
    let mut subvolumes = Vec::new();
    while !reader.is_empty() {
        let id = reader.u64()?;
        let place = if reader.u8()? == 0 {
            None
        } else {
            Some(Place {
                subvolume: reader.u64()?,
                folder: reader.u64()?,
                name: take_name(&mut reader)?.to_vec(),
            })
        };
        let count = reader.u32()?;
        let leaves = (0..count).map(|_| reader.u32()).collect::<Result<_, _>>()?;
        subvolumes.push(Subvolume { id, place, leaves });
    }
    Ok(subvolumes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Vec<Message> {
        let mut records = Vec::new();
        Record::Name {
            inode: 257,
            parent: 256,
            name: b"a file",
        }
        .encode(&mut records);
        Record::Extent {
            inode: 257,
            address: Some(4096),
            bytes: 8192,
        }
        .encode(&mut records);
        Record::Length {
            inode: 257,
            bytes: 20_000,
        }
        .encode(&mut records);
        vec![
            Message::Plan(vec![Subvolume {
                id: 300,
                place: Some(Place {
                    subvolume: TOP_LEVEL,
                    folder: 256,
                    name: b"home".to_vec(),
                }),
                leaves: vec![0, 7],
            }]),
            Message::Leaf { id: 7, records },
            Message::Failed("no".into()),
            Message::Done,
        ]
    }

    #[test]
    fn messages_survive_the_trip() {
        let mut wire = Vec::new();
        for message in sample() {
            message.write(&mut wire).unwrap();
        }
        let mut from = wire.as_slice();
        for message in sample() {
            assert_eq!(Message::read(&mut from).unwrap(), message);
        }
    }

    #[test]
    fn cut_or_altered_messages_never_panic() {
        for message in sample() {
            let mut wire = Vec::new();
            message.write(&mut wire).unwrap();
            for length in 0..wire.len() {
                assert!(Message::read(&mut &wire[..length]).is_err());
            }
            for position in 0..wire.len() {
                for value in [0, 1, 0x7f, 0xff] {
                    let mut altered = wire.clone();
                    altered[position] = value;
                    let _ = Message::read(&mut altered.as_slice());
                }
            }
        }
    }
}
