#[derive(Debug, PartialEq, Eq)]
pub struct OutOfBounds;

pub struct Reader<'a> {
    rest: &'a [u8],
}

impl<'a> Reader<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { rest: bytes }
    }

    pub fn is_empty(&self) -> bool {
        self.rest.is_empty()
    }

    pub fn take(&mut self, length: usize) -> Result<&'a [u8], OutOfBounds> {
        let (taken, rest) = self.rest.split_at_checked(length).ok_or(OutOfBounds)?;
        self.rest = rest;
        Ok(taken)
    }

    pub fn skip(&mut self, length: usize) -> Result<(), OutOfBounds> {
        self.take(length).map(|_| ())
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], OutOfBounds> {
        self.take(N)?.try_into().map_err(|_| OutOfBounds)
    }

    pub fn u8(&mut self) -> Result<u8, OutOfBounds> {
        self.array().map(u8::from_le_bytes)
    }

    pub fn u16(&mut self) -> Result<u16, OutOfBounds> {
        self.array().map(u16::from_le_bytes)
    }

    pub fn u32(&mut self) -> Result<u32, OutOfBounds> {
        self.array().map(u32::from_le_bytes)
    }

    pub fn u64(&mut self) -> Result<u64, OutOfBounds> {
        self.array().map(u64::from_le_bytes)
    }

    pub fn uuid(&mut self) -> Result<[u8; 16], OutOfBounds> {
        self.array()
    }
}
