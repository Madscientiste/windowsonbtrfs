//! The requests of the WinBtrfs driver, and how to read its answers. See btrfsioctl.h in WinBtrfs.

const fn code(function: u32, method: u32) -> u32 {
    const FILE_DEVICE_UNKNOWN: u32 = 0x22;
    FILE_DEVICE_UNKNOWN << 16 | function << 2 | method
}

const IN_DIRECT: u32 = 1;
const OUT_DIRECT: u32 = 2;
pub const GET_DEVICES: u32 = code(0x82e, OUT_DIRECT);
pub const GET_USAGE: u32 = code(0x82f, OUT_DIRECT);
pub const QUERY_BALANCE: u32 = code(0x831, OUT_DIRECT);
pub const GET_UUID: u32 = code(0x838, OUT_DIRECT);
pub const RESIZE: u32 = code(0x848, IN_DIRECT);

pub const STATUS_SUCCESS: i32 = 0;
pub const STATUS_MORE_PROCESSING_REQUIRED: i32 = 0xC000_0016_u32 as i32;
pub const STATUS_DEVICE_NOT_READY: i32 = 0xC000_00A3_u32 as i32;
pub const STATUS_DISK_FULL: i32 = 0xC000_007F_u32 as i32;
pub const STATUS_BUFFER_OVERFLOW: i32 = 0x8000_0005_u32 as i32;

const BALANCE_RUNNING: u32 = 1;
const BALANCE_PAUSED: u32 = 2;
const BALANCE_ERROR: u32 = 8;

fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

fn u64_at(data: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(data.get(at..at + 8)?.try_into().ok()?))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Device {
    pub id: u64,
    /// The size the file system uses.
    pub size: u64,
    /// The size of the partition, as Windows says it now.
    pub max_size: u64,
    pub readonly: bool,
    pub missing: bool,
    pub disk: u32,
    pub partition: u32,
}

/// The answer to `GET_DEVICES`: a chain of `btrfs_device`.
pub fn devices(data: &[u8]) -> Option<Vec<Device>> {
    let mut found = vec![];
    let mut at = 0;
    loop {
        let entry = data.get(at..)?;
        found.push(Device {
            id: u64_at(entry, 8)?,
            size: u64_at(entry, 16)?,
            max_size: u64_at(entry, 24)?,
            readonly: u32_at(entry, 32)? != 0,
            missing: u32_at(entry, 36)? != 0,
            disk: u32_at(entry, 40)?,
            partition: u32_at(entry, 44)?,
        });
        match u32_at(entry, 0)? {
            0 => return Some(found),
            next => at += next as usize,
        }
    }
}

/// The answer to `GET_USAGE`: the bytes in use on device `id`, copies included.
pub fn used_on(data: &[u8], id: u64) -> Option<u64> {
    let mut used = 0;
    let mut at = 0;
    loop {
        let entry = data.get(at..)?;
        let (size, in_use, count) = (u64_at(entry, 16)?, u64_at(entry, 24)?, u64_at(entry, 32)?);
        for i in 0..count as usize {
            if u64_at(entry, 40 + i * 16)? == id && size > 0 {
                // What this kind of data takes on the device, in the share it is used.
                let allocated = u64_at(entry, 48 + i * 16)?;
                used +=
                    (u128::from(in_use) * u128::from(allocated)).div_ceil(u128::from(size)) as u64;
            }
        }
        match u32_at(entry, 0)? {
            0 => return Some(used),
            next => at += next as usize,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Balance {
    Running { left: u64, total: u64 },
    Stopped,
    Failed(i32),
}

/// The answer to `QUERY_BALANCE`. The driver moves data in a balance during a shrink.
pub fn balance(data: &[u8]) -> Option<Balance> {
    let status = u32_at(data, 0)?;
    let error = u32_at(data, 24)? as i32;
    Some(if status & (BALANCE_RUNNING | BALANCE_PAUSED) != 0 {
        Balance::Running {
            left: u64_at(data, 8)?,
            total: u64_at(data, 16)?,
        }
    } else if status & BALANCE_ERROR != 0 {
        Balance::Failed(error)
    } else {
        Balance::Stopped
    })
}

/// The input of `RESIZE`.
pub fn resize(device: u64, size: u64) -> [u8; 16] {
    let mut input = [0; 16];
    input[..8].copy_from_slice(&device.to_le_bytes());
    input[8..].copy_from_slice(&size.to_le_bytes());
    input
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_codes_match_btrfsioctl_h() {
        assert_eq!(GET_DEVICES, 0x0022_20ba);
        assert_eq!(RESIZE, 0x0022_2121);
        assert_eq!(QUERY_BALANCE, 0x0022_20c6);
    }

    fn device(next: u32, id: u64, partition: u32) -> Vec<u8> {
        let mut entry = vec![0; 96];
        entry[..4].copy_from_slice(&next.to_le_bytes());
        entry[8..16].copy_from_slice(&id.to_le_bytes());
        entry[16..24].copy_from_slice(&(50u64 << 30).to_le_bytes());
        entry[24..32].copy_from_slice(&(52u64 << 30).to_le_bytes());
        entry[44..48].copy_from_slice(&partition.to_le_bytes());
        entry
    }

    #[test]
    fn reads_each_device() {
        let mut data = device(94 + 2, 1, 3);
        data.truncate(96);
        data.extend(device(0, 2, 5));
        let found = devices(&data).unwrap();
        assert_eq!(found.len(), 2);
        assert_eq!(
            (found[0].id, found[0].size, found[0].max_size),
            (1, 50 << 30, 52 << 30)
        );
        assert_eq!((found[1].id, found[1].partition), (2, 5));
    }

    #[test]
    fn a_short_answer_is_no_answer() {
        assert!(devices(&device(0, 1, 3)[..40]).is_none());
    }

    fn usage(next: u32, size: u64, used: u64, devices: &[(u64, u64)]) -> Vec<u8> {
        let mut entry = vec![0; 40];
        entry[..4].copy_from_slice(&next.to_le_bytes());
        entry[16..24].copy_from_slice(&size.to_le_bytes());
        entry[24..32].copy_from_slice(&used.to_le_bytes());
        entry[32..40].copy_from_slice(&(devices.len() as u64).to_le_bytes());
        for (id, alloc) in devices {
            entry.extend(id.to_le_bytes());
            entry.extend(alloc.to_le_bytes());
        }
        entry
    }

    #[test]
    fn copies_count_twice() {
        // Data: 8 GiB of 10 used. Metadata kept twice: 1 GiB of 2 used, so 2 GiB on the disk.
        let mut data = usage(56, 10 << 30, 8 << 30, &[(1, 10 << 30)]);
        data.extend(usage(0, 2 << 30, 1 << 30, &[(1, 4 << 30)]));
        assert_eq!(used_on(&data, 1), Some(10 << 30));
        assert_eq!(used_on(&data, 2), Some(0));
    }

    #[test]
    fn reads_the_balance() {
        let mut data = vec![0; 296];
        assert_eq!(balance(&data), Some(Balance::Stopped));
        data[0] = 1 | 16;
        data[8] = 3;
        data[16] = 9;
        assert_eq!(balance(&data), Some(Balance::Running { left: 3, total: 9 }));
        data[0] = 8;
        data[24..28].copy_from_slice(&STATUS_DISK_FULL.to_le_bytes());
        assert_eq!(balance(&data), Some(Balance::Failed(STATUS_DISK_FULL)));
    }
}
