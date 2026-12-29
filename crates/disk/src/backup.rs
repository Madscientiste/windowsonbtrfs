//! A copy of the partition table, in the format of Linux' `sgdisk --backup`: the first sector, the header, the backup
//! header and the list of partitions. So `sgdisk --load-backup=FILE /dev/DISK` can put it back too.

use std::io::{Read, Seek, SeekFrom, Write};

use anyhow::{Context, Result, ensure};

use crate::gpt::{self, Header};

const PART: usize = 512;

fn read_at(disk: &mut (impl Read + Seek), start: u64, size: usize) -> Result<Vec<u8>> {
    let mut data = vec![0; size];
    disk.seek(SeekFrom::Start(start))?;
    disk.read_exact(&mut data)?;
    Ok(data)
}

/// Reads the table of a disk. `sector` is its sector size.
pub fn save(disk: &mut (impl Read + Seek), sector: u64) -> Result<Vec<u8>> {
    let first = read_at(disk, 0, sector as usize)?;
    let mut header = read_at(disk, sector, sector as usize)?;
    if let Some(corrected) = gpt::correction(&header, |at, size| read_at(disk, at * sector, size))? {
        header = corrected;
    }
    let main = Header::parse(&header)?;
    let list = read_at(disk, main.list_at() * sector, main.list_size()?)?;
    let backup = read_at(disk, main.other_at() * sector, sector as usize)
        .context("read the backup table at the end of the disk")?;
    let copy = [&first[..PART], &header[..PART], &backup[..PART], &list].concat();
    Table::parse(&copy)?;
    Ok(copy)
}

struct Table<'a> {
    first: &'a [u8],
    header: &'a [u8],
    backup: &'a [u8],
    list: &'a [u8],
}

impl<'a> Table<'a> {
    fn parse(copy: &'a [u8]) -> Result<Self> {
        ensure!(copy.len() > 3 * PART, "the copy is too short");
        let (first, rest) = copy.split_at(PART);
        let (header, rest) = rest.split_at(PART);
        let (backup, list) = rest.split_at(PART);
        for (name, part, at) in [("first", header, 1), ("backup", backup, 0)] {
            let part = Header::parse(part).with_context(|| format!("the {name} table"))?;
            ensure!(
                part.is_whole() && part.matches(list) && (at == 0 || part.own_at() == at),
                "the {name} partition table is damaged"
            );
        }
        Ok(Self {
            first,
            header,
            backup,
            list,
        })
    }
}

/// The unique number of the disk in a header or a copy, if there is a good one.
pub fn disk_id(header: &[u8]) -> Option<[u8; 16]> {
    let header = Header::parse(header).ok().filter(Header::is_whole)?;
    Some(header.disk_id())
}

/// Puts a copy back. `size` is the size of the disk in bytes. `replace` allows it on a disk that has another table now,
/// as after an installation that erased the disk.
pub fn restore(
    disk: &mut (impl Read + Write + Seek),
    sector: u64,
    size: u64,
    copy: &[u8],
    replace: bool,
) -> Result<()> {
    let table = Table::parse(copy)?;
    let (main, backup) = (Header::parse(table.header)?, Header::parse(table.backup)?);
    ensure!(
        (main.other_at() + 1).checked_mul(sector) == Some(size) && backup.own_at() == main.other_at(),
        "the copy comes from a disk with another size"
    );
    let now = disk_id(&read_at(disk, sector, sector as usize)?);
    ensure!(
        replace || now.is_none_or(|id| id == main.disk_id()),
        "the copy comes from another disk, or this disk was erased since. Add --replace if you are sure"
    );
    // The backup first: after a power cut, one of the two tables is always whole.
    let parts = [
        (backup.list_at(), table.list),
        (backup.own_at(), table.backup),
        (main.list_at(), table.list),
        (1, table.header),
        (0, table.first),
    ];
    for (at, data) in parts {
        let mut whole = data.to_vec();
        whole.resize(data.len().next_multiple_of(sector as usize), 0);
        disk.seek(SeekFrom::Start(at * sector))?;
        disk.write_all(&whole).context("write the partition table")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    fn disk(sector: usize) -> Vec<u8> {
        let sectors = 4096;
        let mut disk = vec![0; sectors * sector];
        disk[510..512].copy_from_slice(&[0x55, 0xaa]);
        let list = [b"list".as_slice(), &[0; 16380]].concat();
        let list_sectors = list.len() / sector;
        let last = sectors - 1;
        for (own, other, at) in [(1, last, 2), (last, 1, last - list_sectors)] {
            let header = Header::made(own as u64, other as u64, at as u64, &list, sector);
            disk[own * sector..(own + 1) * sector].copy_from_slice(&header);
            disk[at * sector..at * sector + list.len()].copy_from_slice(&list);
        }
        disk
    }

    #[test]
    fn a_table_comes_back_as_it_was() {
        for sector in [512, 4096] {
            let before = disk(sector);
            let copy = save(&mut Cursor::new(before.clone()), sector as u64).unwrap();
            assert_eq!(copy.len(), 3 * 512 + 16384);
            let mut broken = before.clone();
            broken[..40 * sector].fill(0);
            let end = broken.len() - 40 * sector;
            broken[end..].fill(0);
            let size = broken.len() as u64;
            restore(&mut Cursor::new(&mut broken[..]), sector as u64, size, &copy, false).unwrap();
            assert!(before == broken);
        }
    }

    #[test]
    fn a_copy_of_another_disk_is_refused() {
        let mut other = disk(512);
        let copy = save(&mut Cursor::new(other.clone()), 512).unwrap();
        let size = other.len() as u64;
        let mut cursor = Cursor::new(&mut other[..]);
        assert!(restore(&mut cursor, 512, size + 512, &copy, true).is_err());
        let mut damaged = copy.clone();
        damaged[1600] ^= 1;
        assert!(restore(&mut cursor, 512, size, &damaged, true).is_err());
        assert!(restore(&mut cursor, 512, size, &copy[..1000], true).is_err());
        let changed = Header::parse(&other[512..1024]).unwrap().with_disk_id([9; 16]);
        other[512..1024].copy_from_slice(&changed);
        let mut cursor = Cursor::new(&mut other[..]);
        assert!(restore(&mut cursor, 512, size, &copy, false).is_err());
        assert!(restore(&mut cursor, 512, size, &copy, true).is_ok());
    }

    #[test]
    fn a_damaged_backup_table_is_not_saved() {
        let mut disk = disk(512);
        let last = disk.len() - 512;
        disk[last + 20] ^= 1;
        assert!(save(&mut Cursor::new(disk), 512).is_err());
    }
}
