//! Tells what a partition is, so a person can recognise it in the list.

/// What is on a partition. A text is empty when we don't know.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Content {
    pub system: &'static str,
    /// The name its owner gave it, such as "DATA".
    pub label: String,
}

impl Content {
    /// `read` returns bytes of the partition, from a place and for a size in whole sectors.
    pub fn find(mut read: impl FnMut(u64, usize) -> Option<Vec<u8>>) -> Self {
        let Some(start) = read(0, 128 << 10) else {
            return Self::default();
        };
        let system = system(&start);
        let label = match system {
            "NTFS" => ntfs_label(&start, read),
            "btrfs" => text(&start, 65536 + 299, 256),
            "ext4" => text(&start, 1024 + 120, 16),
            "FAT32" => text(&start, 71, 11).filter(|label| label != "NO NAME"),
            "FAT16" => text(&start, 43, 11).filter(|label| label != "NO NAME"),
            _ => None,
        };
        Self {
            system,
            label: label.unwrap_or_default(),
        }
    }
}

fn system(start: &[u8]) -> &'static str {
    let at = |offset: usize, magic: &[u8]| start.get(offset..offset + magic.len()) == Some(magic);
    if at(3, b"NTFS    ") {
        "NTFS"
    } else if at(3, b"-FVE-FS-") {
        "BitLocker"
    } else if at(65600, b"_BHRfS_M") {
        "btrfs"
    } else if at(0, b"LUKS\xba\xbe") {
        "LUKS"
    } else if at(1080, b"\x53\xef") {
        "ext4"
    } else if at(82, b"FAT32") {
        "FAT32"
    } else if at(54, b"FAT16") {
        "FAT16"
    } else if at(4086, b"SWAPSPACE2") {
        "swap"
    } else {
        ""
    }
}

/// What the partition table says a partition is for, from its type.
pub fn purpose(kind: u128) -> &'static str {
    match kind {
        0xc12a7328_f81f_11d2_ba4b_00a0c93ec93b => "boot",
        0xe3c9e316_0b5c_4db8_817d_f92df00215ae => "reserved",
        0xde94bba4_06d1_4d40_a16a_bfd50179d6ac => "recovery",
        0x0657fd6d_a4ab_43c4_84e5_0933c84b4f4f => "swap",
        _ => "",
    }
}

fn text(data: &[u8], offset: usize, size: usize) -> Option<String> {
    let field = data.get(offset..offset + size)?;
    let end = field.iter().position(|&b| b == 0).unwrap_or(size);
    Some(String::from_utf8_lossy(&field[..end]).trim().to_owned())
}

fn number(data: &[u8], offset: usize, size: usize) -> Option<u64> {
    let mut all = [0; 8];
    all[..size].copy_from_slice(data.get(offset..offset + size)?);
    Some(u64::from_le_bytes(all))
}

/// The label is an attribute of file 3 in NTFS' table of files.
fn ntfs_label(boot: &[u8], mut read: impl FnMut(u64, usize) -> Option<Vec<u8>>) -> Option<String> {
    const VOLUME_NAME: u64 = 0x60;
    let power = |value: u64| 1u64.checked_shl(256 - value as u32);
    let sector = number(boot, 11, 2)?;
    let cluster = match number(boot, 13, 1)? {
        value if value > 128 => power(value)?,
        value => value,
    }
    .checked_mul(sector)?;
    let record = match number(boot, 64, 1)? {
        value if value > 128 => power(value)?,
        value => value.checked_mul(cluster)?,
    };
    if !(1024..=65536).contains(&record) {
        return None;
    }
    let record = record as usize;
    let table = read(number(boot, 48, 8)?.checked_mul(cluster)?, 4 * record)?;
    let mut file = table.get(3 * record..)?.to_vec();
    if !file.starts_with(b"FILE") {
        return None;
    }
    // NTFS keeps the last two bytes of each sector in a list at the start of the record.
    let list = number(&file, 4, 2)? as usize;
    for index in 1..number(&file, 6, 2)? as usize {
        let kept = file.get(list + 2 * index..list + 2 * index + 2)?.to_vec();
        file.get_mut(512 * index - 2..512 * index)?
            .copy_from_slice(&kept);
    }
    let mut at = number(&file, 20, 2)? as usize;
    loop {
        let (kind, size) = (number(&file, at, 4)?, number(&file, at + 4, 4)? as usize);
        if kind == VOLUME_NAME {
            let start = at + number(&file, at + 20, 2)? as usize;
            let name = file.get(start..start + number(&file, at + 16, 4)? as usize)?;
            let name: Vec<_> = name
                .as_chunks()
                .0
                .iter()
                .map(|&pair| u16::from_le_bytes(pair))
                .collect();
            return Some(String::from_utf16_lossy(&name));
        }
        if kind > VOLUME_NAME || size == 0 {
            return None;
        }
        at += size;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn find(disk: &[u8]) -> Content {
        Content::find(|at, size| Some(disk.get(at as usize..at as usize + size)?.to_vec()))
    }

    fn put(disk: &mut [u8], at: usize, data: &[u8]) {
        disk[at..at + data.len()].copy_from_slice(data);
    }

    fn ntfs(label: &str) -> Vec<u8> {
        let mut disk = vec![0; 1 << 20];
        put(&mut disk, 3, b"NTFS    ");
        put(&mut disk, 11, &512u16.to_le_bytes());
        disk[13] = 8;
        disk[48] = 64; // the table of files starts at cluster 64
        disk[64] = 0xf6; // 1024 bytes for each file
        let file = 64 * 4096 + 3 * 1024;
        put(&mut disk, file, b"FILE");
        disk[file + 4] = 48;
        disk[file + 6] = 3;
        disk[file + 20] = 56;
        put(&mut disk, file + 56, &0x30u32.to_le_bytes());
        put(&mut disk, file + 60, &424u32.to_le_bytes());
        let (name, at) = (label.encode_utf16(), file + 56 + 424);
        put(&mut disk, at, &0x60u32.to_le_bytes());
        put(&mut disk, at + 4, &64u32.to_le_bytes());
        put(
            &mut disk,
            at + 16,
            &(2 * name.clone().count() as u32).to_le_bytes(),
        );
        disk[at + 20] = 24;
        for (index, unit) in name.enumerate() {
            put(&mut disk, at + 24 + 2 * index, &unit.to_le_bytes());
        }
        // The name crosses the end of a sector, where NTFS puts its own mark.
        let kept = [disk[file + 510], disk[file + 511]];
        put(&mut disk, file + 50, &kept);
        put(&mut disk, file + 510, &[0xee, 0xee]);
        disk
    }

    #[test]
    fn an_ntfs_label_is_read_from_the_table_of_files() {
        let found = find(&ntfs("DATA of été"));
        assert_eq!((found.system, &*found.label), ("NTFS", "DATA of été"));
    }

    #[test]
    fn a_damaged_ntfs_has_no_label() {
        let good = ntfs("DATA");
        for at in [11, 13, 48, 55, 64] {
            for value in [0, 0x7f, 0x80, 0x81, 0xc0, 0xff] {
                let mut disk = good.clone();
                disk[at] = value;
                assert_eq!(find(&disk).system, "NTFS");
            }
        }
        let file = 64 * 4096 + 3 * 1024;
        for at in file..file + 1024 {
            let mut disk = good.clone();
            disk[at] = 0xff;
            find(&disk);
        }
    }

    #[test]
    fn a_btrfs_label_is_found() {
        let mut disk = vec![0; 128 << 10];
        put(&mut disk, 65600, b"_BHRfS_M");
        put(&mut disk, 65536 + 299, b"arch\0");
        let found = find(&disk);
        assert_eq!((found.system, &*found.label), ("btrfs", "arch"));
    }

    #[test]
    fn the_label_of_ventoys_second_partition_is_found() {
        let mut disk = vec![0; 128 << 10];
        put(&mut disk, 43, b"VTOYEFI    FAT16   ");
        let found = find(&disk);
        assert_eq!((found.system, &*found.label), ("FAT16", "VTOYEFI"));
    }

    #[test]
    fn unknown_or_unreadable_partitions_stay_empty() {
        assert_eq!(find(&vec![0; 128 << 10]), Content::default());
        assert_eq!(find(&[]), Content::default());
        assert_eq!(purpose(1), "");
    }

    #[test]
    #[ignore = "needs a partition image in WOB_IMAGE"]
    fn show_image() {
        use std::os::unix::fs::FileExt;
        let file = std::fs::File::open(std::env::var("WOB_IMAGE").unwrap()).unwrap();
        println!(
            "{:?}",
            Content::find(|at, size| {
                let mut data = vec![0; size];
                file.read_exact_at(&mut data, at).ok()?;
                Some(data)
            })
        );
    }
}
