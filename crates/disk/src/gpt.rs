//! Checks the partition table that Windows has written.
//!
//! On a disk made by Linux' fdisk, the first usable sector is often 2048 instead of 34. Windows then writes
//! the list of partitions at sector 2, but its header says 32 sectors before the first usable one. The first
//! copy of the table is broken, and only the backup at the end of the disk is left.

use anyhow::{Context, Result, bail, ensure};

/// Where Windows writes the list.
pub const LIST: u64 = 2;

pub struct Partition {
    pub id: [u8; 16],
    pub first: u64,
    pub last: u64,
    pub name: String,
}

pub struct Header {
    bytes: Vec<u8>,
    size: usize,
}

impl Header {
    pub fn parse(sector: &[u8]) -> Result<Self> {
        ensure!(
            sector.get(..8) == Some(b"EFI PART"),
            "the disk has no partition table"
        );
        let header = Self {
            bytes: sector.to_vec(),
            size: 92,
        };
        let size = header.number(12) as usize;
        ensure!(
            (92..=sector.len()).contains(&size),
            "the partition table has a strange size"
        );
        Ok(Self { size, ..header })
    }

    fn number(&self, at: usize) -> u32 {
        u32::from_le_bytes(self.bytes[at..at + 4].try_into().expect("four bytes"))
    }

    fn long(&self, at: usize) -> u64 {
        u64::from(self.number(at)) | u64::from(self.number(at + 4)) << 32
    }

    pub fn list_at(&self) -> u64 {
        self.long(72)
    }

    /// The sector of this header, and of the other one.
    pub fn own_at(&self) -> u64 {
        self.long(24)
    }

    pub fn other_at(&self) -> u64 {
        self.long(32)
    }

    pub fn disk_id(&self) -> [u8; 16] {
        self.bytes[56..72].try_into().expect("sixteen bytes")
    }

    /// Whether the header's own checksum is right.
    pub fn is_whole(&self) -> bool {
        let mut bytes = self.bytes[..self.size].to_vec();
        bytes[16..20].fill(0);
        crc32(&bytes) == self.number(16)
    }

    pub fn list_size(&self) -> Result<usize> {
        (self.number(80) as usize)
            .checked_mul(self.number(84) as usize)
            .filter(|size| (1..=1 << 20).contains(size))
            .context("the list of partitions has a strange size")
    }

    pub fn partitions(&self, list: &[u8]) -> Vec<Partition> {
        let size = (self.number(84) as usize).max(128);
        list.chunks_exact(size)
            .filter(|entry| entry[..16] != [0; 16])
            .map(|entry| {
                let name = entry[56..128].as_chunks::<2>().0.iter();
                let name: Vec<u16> = name.map(|&c| u16::from_le_bytes(c)).take_while(|&c| c != 0).collect();
                let sector = |at: usize| u64::from_le_bytes(entry[at..at + 8].try_into().expect("eight bytes"));
                Partition {
                    id: entry[16..32].try_into().expect("sixteen bytes"),
                    first: sector(32),
                    last: sector(40),
                    name: String::from_utf16_lossy(&name),
                }
            })
            .collect()
    }

    pub fn matches(&self, list: &[u8]) -> bool {
        crc32(list) == self.number(88)
    }

    /// The header, with the place where the list really is.
    pub fn point_to(mut self, list_at: u64) -> Vec<u8> {
        self.bytes[72..80].copy_from_slice(&list_at.to_le_bytes());
        self.sealed()
    }

    #[cfg(test)]
    pub fn with_disk_id(mut self, id: [u8; 16]) -> Vec<u8> {
        self.bytes[56..72].copy_from_slice(&id);
        self.sealed()
    }

    #[cfg(test)]
    pub fn made(own: u64, other: u64, list_at: u64, list: &[u8], sector: usize) -> Vec<u8> {
        let mut bytes = vec![0; sector];
        bytes[..8].copy_from_slice(b"EFI PART");
        bytes[12..16].copy_from_slice(&92u32.to_le_bytes());
        bytes[24..32].copy_from_slice(&own.to_le_bytes());
        bytes[32..40].copy_from_slice(&other.to_le_bytes());
        bytes[80..84].copy_from_slice(&128u32.to_le_bytes());
        bytes[84..88].copy_from_slice(&128u32.to_le_bytes());
        bytes[88..92].copy_from_slice(&crc32(list).to_le_bytes());
        Self { bytes, size: 92 }.point_to(list_at)
    }

    fn sealed(mut self) -> Vec<u8> {
        self.bytes[16..20].fill(0);
        let sum = crc32(&self.bytes[..self.size]);
        self.bytes[16..20].copy_from_slice(&sum.to_le_bytes());
        self.bytes
    }
}

/// Returns the sector to write when the header points to the wrong place. `read` gets a sector and a size.
pub fn correction(
    sector: &[u8],
    mut read: impl FnMut(u64, usize) -> Result<Vec<u8>>,
) -> Result<Option<Vec<u8>>> {
    let header = Header::parse(sector)?;
    let size = header.list_size()?;
    if header.matches(&read(header.list_at(), size)?) {
        return Ok(None);
    }
    if header.matches(&read(LIST, size)?) {
        return Ok(Some(header.point_to(LIST)));
    }
    bail!("Windows wrote a broken partition table");
}

fn crc32(data: &[u8]) -> u32 {
    !data.iter().fold(!0, |sum, &byte| {
        (0..8).fold(sum ^ u32::from(byte), |sum, _| {
            sum >> 1 ^ if sum & 1 == 1 { 0xedb8_8320 } else { 0 }
        })
    })
}

/// `ours` are the numbers of the boot partitions with our loader. Windows names one, and can be wrong.
pub fn choose_boot(ours: &[u32], named: Option<u32>) -> Result<u32> {
    match (ours, named) {
        ([one], _) => Ok(*one),
        ([], _) => bail!("our boot loader is not on the boot partition of this PC"),
        (_, Some(named)) if ours.contains(&named) => Ok(named),
        _ => bail!(
            "{} boot partitions of this PC have our boot loader, and Windows doesn't say which one it uses. \
             On the one that you don't use, rename the folder EFI\\WindowsOnBtrfs. Then try again",
            ours.len()
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECTOR: usize = 512;

    /// A disk with the list at sector 2, and a header that points to `list_at`.
    fn disk(list_at: u64) -> Vec<u8> {
        let mut disk = vec![0; 2048 * SECTOR];
        disk[2 * SECTOR..2 * SECTOR + 4].copy_from_slice(b"list");
        let sum = crc32(&disk[2 * SECTOR..34 * SECTOR]);
        let header = &mut disk[SECTOR..2 * SECTOR];
        header[..8].copy_from_slice(b"EFI PART");
        header[12..16].copy_from_slice(&92u32.to_le_bytes());
        header[80..84].copy_from_slice(&128u32.to_le_bytes());
        header[84..88].copy_from_slice(&128u32.to_le_bytes());
        header[88..92].copy_from_slice(&sum.to_le_bytes());
        let header = Header::parse(header).unwrap().point_to(list_at);
        disk[SECTOR..2 * SECTOR].copy_from_slice(&header);
        disk
    }

    fn correct(disk: &[u8]) -> Result<Option<Vec<u8>>> {
        correction(&disk[SECTOR..2 * SECTOR], |sector, size| {
            let start = sector as usize * SECTOR;
            Ok(disk[start..start + size].to_vec())
        })
    }

    #[test]
    fn the_checksum_is_the_usual_one() {
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
    }

    #[test]
    fn a_good_table_stays_as_it_is() {
        assert!(correct(&disk(2)).unwrap().is_none());
    }

    #[test]
    fn a_header_that_points_to_the_wrong_place_is_corrected() {
        assert_eq!(
            correct(&disk(2016)).unwrap().unwrap(),
            disk(2)[SECTOR..2 * SECTOR]
        );
    }

    #[test]
    fn a_damaged_list_is_an_error() {
        let mut disk = disk(2);
        disk[2 * SECTOR] = 0;
        assert!(correct(&disk).is_err());
    }

    #[test]
    fn windows_only_decides_between_partitions_with_our_loader() {
        assert_eq!(choose_boot(&[4], Some(5)).unwrap(), 4);
        assert_eq!(choose_boot(&[1, 4], Some(4)).unwrap(), 4);
        for named in [Some(5), None] {
            let refused = choose_boot(&[1, 4], named).unwrap_err().to_string();
            assert!(refused.contains("rename the folder"), "{refused}");
        }
        assert!(choose_boot(&[], Some(4)).is_err());
    }
}
