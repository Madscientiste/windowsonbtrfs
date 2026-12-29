//! A copy of the partition table, in the format of Linux' `sgdisk --backup`: the first sector, the header, the backup
//! header and the list of partitions. So `sgdisk --load-backup=FILE /dev/DISK` can put it back too.

use std::io::{Read, Seek, SeekFrom, Write};

use anyhow::{Context, Result, ensure};

use crate::gpt::{self, Header, Partition};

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
        ensure!(is_protective(first), "the first sector is not the one of a GPT disk");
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

/// Whether the first sector says that the disk has a GPT. An old MBR table has other partitions there.
fn is_protective(first: &[u8]) -> bool {
    first[510..512] == [0x55, 0xaa] && (0..4).any(|n| first[446 + n * 16 + 4] == 0xee)
}

/// The table that the disk has now, from its start or from its end. None when both are damaged, or without a GPT.
fn current(disk: &mut (impl Read + Seek), sector: u64, size: u64) -> Result<Option<(Header, Vec<u8>)>> {
    if !is_protective(&read_at(disk, 0, sector as usize)?) {
        return Ok(None);
    }
    for at in [sector, size - sector] {
        let Ok(header) = Header::parse(&read_at(disk, at, sector as usize)?) else {
            continue;
        };
        if !header.is_whole() {
            continue;
        }
        let list = header
            .list_size()
            .and_then(|size| read_at(disk, header.list_at() * sector, size));
        if let Ok(list) = list.map_err(drop)
            && header.matches(&list)
        {
            return Ok(Some((header, list)));
        }
    }
    Ok(None)
}

/// Puts a copy back. `size` is the size of the disk in bytes. Without `replace`, it refuses to lose or move a partition,
/// and a disk that it can't recognise. `sync` makes the disk keep what was written so far.
pub fn restore<D: Read + Write + Seek>(
    disk: &mut D,
    sector: u64,
    size: u64,
    copy: &[u8],
    replace: bool,
    sync: impl Fn(&mut D) -> std::io::Result<()>,
) -> Result<()> {
    let table = Table::parse(copy)?;
    let (main, backup) = (Header::parse(table.header)?, Header::parse(table.backup)?);
    ensure!(
        (main.other_at() + 1).checked_mul(sector) == Some(size) && backup.own_at() == main.other_at(),
        "the copy comes from a disk with another size"
    );
    if !replace {
        let (now, list) = current(disk, sector, size)?
            .context("this disk has no good partition table to compare the copy with. Add --replace if you are sure")?;
        ensure!(
            now.disk_id() == main.disk_id(),
            "the copy comes from another disk, or this disk was erased since. Add --replace if you are sure"
        );
        let kept = main.partitions(table.list);
        let lost: Vec<_> = now
            .partitions(&list)
            .into_iter()
            .filter(|now| {
                let same = |old: &Partition| (old.id, old.first, old.last) == (now.id, now.first, now.last);
                !kept.iter().any(same)
            })
            .map(|now| {
                let size = now.last.saturating_sub(now.first).saturating_add(1).saturating_mul(sector) >> 20;
                format!("\"{}\" ({size} MiB)", now.name)
            })
            .collect();
        ensure!(
            lost.is_empty(),
            "these partitions were made, moved or resized after the copy, and it would undo that: {}. \
             Add --replace if you are sure",
            lost.join(", ")
        );
    }
    // The backup first: after a power cut, one of the two tables is always whole.
    let tables = [
        vec![(backup.list_at(), table.list), (backup.own_at(), table.backup)],
        vec![(main.list_at(), table.list), (1, table.header), (0, table.first)],
    ];
    for parts in tables {
        for (at, data) in parts {
            let mut whole = data.to_vec();
            whole.resize(data.len().next_multiple_of(sector as usize), 0);
            disk.seek(SeekFrom::Start(at * sector))?;
            disk.write_all(&whole).context("write the partition table")?;
        }
        sync(disk).context("write the partition table")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    fn list(partitions: &[(u8, &str)]) -> Vec<u8> {
        let mut list = vec![0; 16384];
        for (entry, (id, name)) in list.chunks_mut(128).zip(partitions) {
            entry[..16].fill(7);
            entry[16..32].fill(*id);
            for (to, c) in entry[56..].chunks_mut(2).zip(name.encode_utf16()) {
                to.copy_from_slice(&c.to_le_bytes());
            }
        }
        list
    }

    fn disk(sector: usize) -> Vec<u8> {
        disk_with(sector, &list(&[(1, "Windows"), (2, "arch")]))
    }

    fn put_back(disk: &mut [u8], sector: u64, copy: &[u8], replace: bool) -> Result<()> {
        let size = disk.len() as u64;
        restore(&mut Cursor::new(disk), sector, size, copy, replace, |_| Ok(()))
    }

    fn disk_with(sector: usize, list: &[u8]) -> Vec<u8> {
        let sectors = 4096;
        let mut disk = vec![0; sectors * sector];
        disk[510..512].copy_from_slice(&[0x55, 0xaa]);
        disk[450] = 0xee;
        let list_sectors = list.len() / sector;
        let last = sectors - 1;
        for (own, other, at) in [(1, last, 2), (last, 1, last - list_sectors)] {
            let header = Header::made(own as u64, other as u64, at as u64, list, sector);
            disk[own * sector..(own + 1) * sector].copy_from_slice(&header);
            disk[at * sector..at * sector + list.len()].copy_from_slice(list);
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
            // Nothing says which disk this is any more.
            assert!(put_back(&mut broken, sector as u64, &copy, false).is_err());
            put_back(&mut broken, sector as u64, &copy, true).unwrap();
            assert!(before == broken);
        }
    }

    #[test]
    fn a_damaged_start_is_repaired_from_the_end() {
        let before = disk(512);
        let copy = save(&mut Cursor::new(before.clone()), 512).unwrap();
        let mut broken = before.clone();
        broken[512 + 20] ^= 1;
        put_back(&mut broken, 512, &copy, false).unwrap();
        assert!(before == broken);
    }

    #[test]
    fn a_copy_of_another_disk_is_refused() {
        let before = disk(512);
        let copy = save(&mut Cursor::new(before.clone()), 512).unwrap();
        let mut larger = [before.clone(), vec![0; 512]].concat();
        assert!(put_back(&mut larger, 512, &copy, true).is_err());
        for (at, broken) in [(1600, 1), (450, 0xee ^ 7)] {
            let mut damaged = copy.clone();
            damaged[at] ^= broken;
            assert!(put_back(&mut before.clone(), 512, &damaged, true).is_err());
        }
        assert!(put_back(&mut before.clone(), 512, &copy[..1000], true).is_err());

        let mut other = before.clone();
        let last = other.len() - 512;
        for at in [512, last] {
            let changed = Header::parse(&other[at..at + 512]).unwrap().with_disk_id([9; 16]);
            other[at..at + 512].copy_from_slice(&changed);
        }
        assert!(put_back(&mut other, 512, &copy, false).is_err());
        other[512 + 20] ^= 1;
        assert!(put_back(&mut other, 512, &copy, false).is_err());
        let mut old = before.clone();
        old[450] = 7;
        assert!(put_back(&mut old, 512, &copy, false).is_err());
        assert!(put_back(&mut other, 512, &copy, true).is_ok());
    }

    #[test]
    fn a_newer_partition_is_not_lost_silently() {
        let copy = save(&mut Cursor::new(disk(512)), 512).unwrap();
        let mut newer = disk_with(512, &list(&[(1, "Windows"), (2, "arch"), (3, "music")]));
        let error = put_back(&mut newer, 512, &copy, false).unwrap_err();
        assert!(error.to_string().contains("\"music\""));
        put_back(&mut newer, 512, &copy, true).unwrap();
        assert!(newer == disk(512));
    }

    #[test]
    fn a_resized_partition_is_not_put_back_silently() {
        let copy = save(&mut Cursor::new(disk(512)), 512).unwrap();
        let mut entries = list(&[(1, "Windows"), (2, "arch")]);
        entries[128 + 40] = 9;
        let mut resized = disk_with(512, &entries);
        let error = put_back(&mut resized, 512, &copy, false).unwrap_err();
        assert!(error.to_string().contains("\"arch\"") && !error.to_string().contains("\"Windows\""));
        put_back(&mut resized, 512, &copy, true).unwrap();
        assert!(resized == disk(512));
    }

    #[test]
    fn a_damaged_backup_table_is_not_saved() {
        let mut disk = disk(512);
        let last = disk.len() - 512;
        disk[last + 20] ^= 1;
        assert!(save(&mut Cursor::new(disk), 512).is_err());
    }
}
