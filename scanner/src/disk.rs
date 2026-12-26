use std::{fs::File, io, os::unix::fs::FileExt, path::Path};

use rustix::fs::{FileType, Mode, OFlags, fstat, open};

pub trait Disk: Sync {
    fn read_at(&self, buffer: &mut [u8], position: u64) -> io::Result<()>;
}

pub struct BlockDevice(File);

impl BlockDevice {
    pub fn open(path: &Path) -> io::Result<Self> {
        let flags = OFlags::RDONLY | OFlags::DIRECT | OFlags::CLOEXEC | OFlags::NOFOLLOW;
        let device = open(path, flags, Mode::empty())?;
        if FileType::from_raw_mode(fstat(&device)?.st_mode) != FileType::BlockDevice {
            return Err(io::Error::other("the root file system isn't on a disk"));
        }
        Ok(Self(device.into()))
    }
}

impl Disk for BlockDevice {
    fn read_at(&self, buffer: &mut [u8], position: u64) -> io::Result<()> {
        self.0.read_exact_at(buffer, position)
    }
}

const ALIGNMENT: usize = 4096;

#[derive(Default)]
pub struct AlignedBuffer(Vec<u8>);

impl AlignedBuffer {
    pub fn sized(&mut self, length: usize) -> &mut [u8] {
        if self.0.len() < length + ALIGNMENT {
            self.0 = vec![0; length + ALIGNMENT];
        }
        let start = self.0.as_ptr().align_offset(ALIGNMENT);
        &mut self.0[start..start + length]
    }
}
