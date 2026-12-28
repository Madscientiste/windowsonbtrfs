//! The btrfs superblock: the first block of a btrfs, 64 KiB into its partition.

use anyhow::{Result, bail, ensure};

/// Where the first copy is, from the start of the partition.
pub const AT: u64 = 64 << 10;
pub const SIZE: usize = 4096;
const MAGIC: &[u8] = b"_BHRfS_M";
const CRC32C: u16 = 0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Superblock {
    pub fsid: [u8; 16],
    pub generation: u64,
    /// The size of all the file system's devices together.
    pub total_bytes: u64,
    pub num_devices: u64,
    /// The size of the device this copy is on.
    pub device_bytes: u64,
}

fn crc32c(data: &[u8]) -> u32 {
    !data.iter().fold(!0, |sum, &byte| {
        (0..8).fold(sum ^ u32::from(byte), |sum, _| {
            sum >> 1 ^ if sum & 1 == 1 { 0x82f6_3b78 } else { 0 }
        })
    })
}

fn number(block: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(block[at..at + 8].try_into().expect("eight bytes"))
}

impl Superblock {
    pub fn parse(block: &[u8]) -> Result<Self> {
        ensure!(
            block.len() >= SIZE && &block[64..72] == MAGIC,
            "the partition holds no btrfs"
        );
        let kind = u16::from_le_bytes([block[196], block[197]]);
        if kind != CRC32C {
            bail!(
                "the superblock has checksum type {kind}, and only type {CRC32C} (crc32c) can be checked"
            );
        }
        ensure!(
            block[..4] == crc32c(&block[32..SIZE]).to_le_bytes(),
            "the superblock on the disk has a wrong checksum"
        );
        Ok(Self {
            fsid: block[32..48].try_into().expect("16 bytes"),
            generation: number(block, 72),
            total_bytes: number(block, 112),
            num_devices: number(block, 136),
            // The device item starts at byte 201: its number, then its size.
            device_bytes: number(block, 209),
        })
    }

    /// The id as Windows and Linux print it, such as `1b4e28ba-2fa1-11d2-883f-0016d3cca427`.
    pub fn id(&self) -> String {
        let mut id = String::new();
        for (i, byte) in self.fsid.iter().enumerate() {
            if [4, 6, 8, 10].contains(&i) {
                id.push('-');
            }
            id += &format!("{byte:02x}");
        }
        id
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_sizes() {
        let mut block = vec![0; SIZE];
        block[32..48].copy_from_slice(&[0x1b; 16]);
        block[64..72].copy_from_slice(MAGIC);
        block[72..80].copy_from_slice(&7u64.to_le_bytes());
        block[112..120].copy_from_slice(&(10u64 << 30).to_le_bytes());
        block[136..144].copy_from_slice(&1u64.to_le_bytes());
        block[209..217].copy_from_slice(&(9u64 << 30).to_le_bytes());
        let sum = crc32c(&block[32..]);
        block[..4].copy_from_slice(&sum.to_le_bytes());
        let sb = Superblock::parse(&block).unwrap();
        assert_eq!(sb.generation, 7);
        assert_eq!(sb.total_bytes, 10 << 30);
        assert_eq!(sb.device_bytes, 9 << 30);
        assert_eq!(sb.num_devices, 1);
        assert_eq!(sb.id(), "1b1b1b1b-1b1b-1b1b-1b1b-1b1b1b1b1b1b");
    }

    #[test]
    fn the_checksum_is_the_usual_one() {
        assert_eq!(crc32c(b"123456789"), 0xe306_9283);
    }

    fn good_block() -> Vec<u8> {
        let mut block = vec![0; SIZE];
        block[64..72].copy_from_slice(MAGIC);
        block[112..120].copy_from_slice(&(10u64 << 30).to_le_bytes());
        let sum = crc32c(&block[32..]);
        block[..4].copy_from_slice(&sum.to_le_bytes());
        block
    }

    #[test]
    fn a_wrong_checksum_is_refused() {
        assert!(Superblock::parse(&good_block()).is_ok());
        let mut block = good_block();
        block[112] = 1;
        let error = Superblock::parse(&block).unwrap_err();
        assert!(error.to_string().contains("wrong checksum"), "{error}");
    }

    #[test]
    fn another_checksum_type_is_refused() {
        let mut block = good_block();
        block[196] = 1;
        assert!(Superblock::parse(&block).is_err());
    }

    #[test]
    fn another_file_system_is_refused() {
        assert!(Superblock::parse(&[0; SIZE]).is_err());
    }
}
