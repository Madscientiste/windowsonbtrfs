//! An index block: a header, then the items of a leaf or the pointers of a node.

use crate::{checksum::Checksum, fields::Fields};

/// A leaf has level 0, and the highest node has level 7.
const LEVELS: u8 = 8;

pub struct Header {
    pub checksum: [u8; 32],
    pub fsid: [u8; 16],
    pub address: u64,
    pub flags: u64,
    pub chunk_tree: [u8; 16],
    pub generation: u64,
    pub owner: u64,
    pub count: u32,
    pub level: u8,
}

/// Keys are sorted by these three numbers, in this order.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Key {
    pub object: u64,
    pub kind: u8,
    pub offset: u64,
}

/// An item of a leaf. Its data starts `offset` bytes after the header.
pub struct Item {
    pub key: Key,
    pub offset: u32,
    pub size: u32,
}

/// An item of a node: where the block below is.
pub struct Pointer {
    pub key: Key,
    pub address: u64,
    pub generation: u64,
}

/// What the reader already knows about a block.
pub struct Expected<'a> {
    pub checksum: Checksum,
    pub address: u64,
    pub fsid: &'a [u8; 16],
}

/// The first thing that is wrong with a block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Damage {
    Size,
    Checksum,
    Address,
    FileSystem,
    Level,
    Count,
    Item,
    Order,
}

impl Header {
    pub const SIZE: usize = 101;

    fn read(from: &mut Fields) -> Option<Self> {
        Some(Self {
            checksum: from.bytes()?,
            fsid: from.bytes()?,
            address: from.u64()?,
            flags: from.u64()?,
            chunk_tree: from.bytes()?,
            generation: from.u64()?,
            owner: from.u64()?,
            count: from.u32()?,
            level: from.u8()?,
        })
    }
}

impl Key {
    fn read(from: &mut Fields) -> Option<Self> {
        Some(Self {
            object: from.u64()?,
            kind: from.u8()?,
            offset: from.u64()?,
        })
    }
}

impl Item {
    pub const SIZE: usize = 25;

    fn read(from: &mut Fields) -> Option<Self> {
        Some(Self {
            key: Key::read(from)?,
            offset: from.u32()?,
            size: from.u32()?,
        })
    }

    /// The data must start after the `table` of items, and end inside the block.
    fn fits(&self, table: usize, body: usize) -> bool {
        let (start, size) = (self.offset as usize, self.size as usize);
        start >= table && start.checked_add(size).is_some_and(|end| end <= body)
    }
}

impl Pointer {
    pub const SIZE: usize = 33;

    fn read(from: &mut Fields) -> Option<Self> {
        Some(Self {
            key: Key::read(from)?,
            address: from.u64()?,
            generation: from.u64()?,
        })
    }
}

/// Checks a whole block, and gives its header when all of it is right.
pub fn check(block: &[u8], expected: &Expected) -> Result<Header, Damage> {
    let mut fields = Fields(block);
    let header = Header::read(&mut fields).ok_or(Damage::Size)?;
    let body = fields.0;

    let (_, summed) = block.split_at_checked(32).ok_or(Damage::Size)?;
    if !expected.checksum.matches(summed, &header.checksum) {
        return Err(Damage::Checksum);
    }
    if header.address != expected.address {
        return Err(Damage::Address);
    }
    if header.fsid != *expected.fsid {
        return Err(Damage::FileSystem);
    }
    if header.level >= LEVELS {
        return Err(Damage::Level);
    }

    let leaf = header.level == 0;
    // Only a leaf can be empty: a tree without items is one empty leaf.
    if !leaf && header.count == 0 {
        return Err(Damage::Count);
    }
    let size = if leaf { Item::SIZE } else { Pointer::SIZE };
    let table = (header.count as usize)
        .checked_mul(size)
        .and_then(|table| body.get(..table))
        .ok_or(Damage::Count)?;
    let mut fields = Fields(table);
    let mut last = None;
    for _ in 0..header.count {
        let key = if leaf {
            let item = Item::read(&mut fields).ok_or(Damage::Count)?;
            if !item.fits(table.len(), body.len()) {
                return Err(Damage::Item);
            }
            item.key
        } else {
            Pointer::read(&mut fields).ok_or(Damage::Count)?.key
        };
        if last.is_some_and(|last| last >= key) {
            return Err(Damage::Order);
        }
        last = Some(key);
    }
    Ok(header)
}
