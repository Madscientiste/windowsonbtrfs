//! The four checksums that btrfs can use.

mod blake2b;
mod crc32c;
mod sha256;
mod xxh64;

pub use {blake2b::blake2b, crc32c::crc32c, sha256::sha256, xxh64::xxh64};

/// The kind of checksum of a file system. Its superblock holds the number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Checksum {
    Crc32c,
    Xxh64,
    Sha256,
    Blake2b,
}

impl Checksum {
    pub fn from_number(number: u16) -> Option<Self> {
        match number {
            0 => Some(Self::Crc32c),
            1 => Some(Self::Xxh64),
            2 => Some(Self::Sha256),
            3 => Some(Self::Blake2b),
            _ => None,
        }
    }

    /// A short checksum only fills the start of `stored`. The rest has no meaning.
    pub fn matches(self, data: &[u8], stored: &[u8; 32]) -> bool {
        match self {
            Self::Crc32c => stored.starts_with(&crc32c(data).to_le_bytes()),
            Self::Xxh64 => stored.starts_with(&xxh64(data).to_le_bytes()),
            Self::Sha256 => *stored == sha256(data),
            Self::Blake2b => *stored == blake2b(data),
        }
    }
}
