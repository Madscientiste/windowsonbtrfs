//! Decides what a resize does, and in which order. Nothing here touches a disk.

use anyhow::{Result, bail, ensure};
use serde::Serialize;

pub const MIB: u64 = 1 << 20;
const GIB: u64 = 1 << 30;
/// Room the driver needs to move data around during a shrink.
const MARGIN: u64 = GIB;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Place {
    pub number: u32,
    pub start: u64,
    pub size: u64,
    #[serde(skip)]
    pub id: [u8; 16],
}

impl Place {
    pub fn end(&self) -> u64 {
        self.start + self.size
    }
}

/// What is known about a btrfs and its partition before a change.
#[derive(Clone, Debug, Serialize)]
pub struct State {
    pub drive: String,
    pub disk: u32,
    pub partition: Place,
    /// The size the file system uses on the partition.
    pub file_system: u64,
    /// The bytes the data takes on the partition, copies included.
    pub used: u64,
    /// The partitions of the disk, ours included.
    #[serde(skip)]
    pub others: Vec<Place>,
    /// The first byte after the part of the disk that partitions may use.
    #[serde(skip)]
    pub usable_end: u64,
    pub devices: u64,
}

/// One change to the disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// The partition gets this size. Its start stays.
    Partition(u64),
    /// The driver gives the file system this size.
    FileSystem(u64),
}

impl State {
    /// The free space right behind the partition, up to the next partition or the end of the disk.
    pub fn free_after(&self) -> u64 {
        let end = self.partition.end();
        let next = self
            .others
            .iter()
            .filter(|p| p.number != self.partition.number && p.start >= end)
            .map(|p| p.start)
            .min()
            .unwrap_or(self.usable_end);
        next.min(self.usable_end).saturating_sub(end)
    }

    /// No shrink below this can work: the data would not fit. A shrink above it can still fail,
    /// when the data is spread out, and then nothing changes.
    pub fn smallest(&self) -> u64 {
        (self.used + MARGIN).next_multiple_of(MIB)
    }

    fn check(&self) -> Result<()> {
        ensure!(
            self.devices == 1,
            "{} is one btrfs on {} partitions. wob-resize only works with a btrfs on one partition",
            self.drive,
            self.devices
        );
        ensure!(
            self.partition.size >= self.file_system,
            "the partition of {} ({} bytes) is smaller than its file system ({} bytes). Check the disk first",
            self.drive,
            self.partition.size,
            self.file_system
        );
        Ok(())
    }

    /// The partition grows first, so the file system always fits.
    pub fn grow(&self, size: Option<u64>) -> Result<Vec<Step>> {
        self.check()?;
        let most = self.partition.size + self.free_after();
        // Without a size, a partition that is not a whole number of MiB never becomes smaller.
        let size = size.map_or(round(most).max(self.file_system), round);
        ensure!(
            size <= most,
            "{} can grow to {most} bytes at most: the free space behind its partition is {} bytes",
            self.drive,
            self.free_after()
        );
        if size < self.file_system {
            bail!(
                "{} is {} bytes already. To make it smaller, use shrink",
                self.drive,
                self.file_system
            );
        }
        let mut steps = vec![];
        if size > self.partition.size {
            steps.push(Step::Partition(size));
        }
        if size > self.file_system {
            steps.push(Step::FileSystem(size));
        }
        Ok(steps)
    }

    /// The file system shrinks first, and the partition only after that. A shrink that stopped
    /// between the two, such as at a power cut, ends with the partition.
    pub fn shrink(&self, size: u64) -> Result<Vec<Step>> {
        self.check()?;
        let size = round(size);
        ensure!(
            size <= self.file_system,
            "{} is {} bytes already. To make it larger, use grow",
            self.drive,
            self.file_system
        );
        let mut steps = vec![];
        if size < self.file_system {
            ensure!(
                size >= self.smallest(),
                "{size} bytes is too small for {}: its data takes {} bytes, and the driver needs room to move it. \
                 The smallest size is {} bytes",
                self.drive,
                self.used,
                self.smallest()
            );
            steps.push(Step::FileSystem(size));
        }
        if size < self.partition.size {
            steps.push(Step::Partition(size));
        }
        Ok(steps)
    }
}

/// Sizes are whole MiB, so the partition still ends on a MiB.
fn round(size: u64) -> u64 {
    size / MIB * MIB
}

/// The partition may only become smaller when the file system on the disk is no larger.
pub fn may_cut(new_size: u64, driver_says: u64, disk_says: u64) -> Result<()> {
    ensure!(
        driver_says <= new_size,
        "the driver still uses {driver_says} bytes, more than {new_size}. The partition stays as it is"
    );
    ensure!(
        disk_says <= new_size,
        "the file system on the disk still says {disk_says} bytes, more than {new_size}. The partition stays as it is"
    );
    Ok(())
}

/// Every other partition must be where it was, with the same size. Ours keeps its start and gets `size`.
pub fn compare(before: &[Place], after: &[Place], ours: &Place, size: u64) -> Result<()> {
    for old in before {
        let expected = if old.id == ours.id {
            Place { size, ..*old }
        } else {
            *old
        };
        let now = after.iter().find(|p| p.id == old.id);
        ensure!(
            now.is_some_and(|now| now.start == expected.start && now.size == expected.size),
            "partition {} has changed: it was at {} with {} bytes, and now it is {}",
            old.number,
            expected.start,
            expected.size,
            now.map_or("gone".into(), |p| format!(
                "at {} with {} bytes",
                p.start, p.size
            ))
        );
    }
    ensure!(
        after.len() == before.len(),
        "the disk had {} partitions, and now it has {}",
        before.len(),
        after.len()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: u64 = 316 * MIB;

    fn place(number: u32, start: u64, size: u64) -> Place {
        Place {
            number,
            start,
            size,
            id: [number as u8; 16],
        }
    }

    /// Like the lab VM: boot, reserved, Windows, then the recovery partition 2 GiB later.
    fn state(file_system: u64, partition: u64) -> State {
        let windows = place(3, START, partition);
        State {
            drive: "C:".into(),
            disk: 0,
            partition: windows,
            file_system,
            used: 20 * GIB,
            others: vec![
                place(1, MIB, 300 * MIB),
                place(2, 301 * MIB, 16 * MIB),
                windows,
                place(4, START + 60 * GIB, 979 * MIB),
            ],
            usable_end: START + 62 * GIB,
            devices: 1,
        }
    }

    #[test]
    fn the_free_space_ends_at_the_next_partition() {
        assert_eq!(state(58 * GIB, 58 * GIB).free_after(), 2 * GIB);
        let mut last = state(58 * GIB, 58 * GIB);
        last.others.pop();
        assert_eq!(last.free_after(), 4 * GIB);
    }

    #[test]
    fn a_partition_before_ours_does_not_count() {
        let mut s = state(58 * GIB, 58 * GIB);
        s.others.retain(|p| p.number != 4);
        s.others.push(place(5, MIB / 2, MIB / 4));
        assert_eq!(s.free_after(), 4 * GIB);
    }

    #[test]
    fn grow_makes_the_partition_larger_first() {
        let steps = state(58 * GIB, 58 * GIB).grow(None).unwrap();
        assert_eq!(
            steps,
            [Step::Partition(60 * GIB), Step::FileSystem(60 * GIB)]
        );
    }

    #[test]
    fn grow_takes_a_size_in_whole_mib() {
        let steps = state(58 * GIB, 58 * GIB).grow(Some(59 * GIB + 5)).unwrap();
        assert_eq!(
            steps,
            [Step::Partition(59 * GIB), Step::FileSystem(59 * GIB)]
        );
    }

    #[test]
    fn grow_stops_at_the_next_partition() {
        let error = state(58 * GIB, 58 * GIB).grow(Some(61 * GIB)).unwrap_err();
        assert!(error.to_string().contains("at most"), "{error}");
    }

    #[test]
    fn grow_fills_a_partition_that_is_larger_already() {
        let steps = state(50 * GIB, 58 * GIB).grow(Some(58 * GIB)).unwrap();
        assert_eq!(steps, [Step::FileSystem(58 * GIB)]);
    }

    #[test]
    fn grow_without_room_does_nothing_on_a_partition_of_odd_size() {
        let odd = 58 * GIB + 4096;
        // The recovery partition starts right behind ours.
        let full = |file_system| {
            let mut s = state(file_system, odd);
            s.others[3].start = START + odd;
            s
        };
        assert_eq!(full(odd).free_after(), 0);
        assert!(full(odd).grow(None).unwrap().is_empty());
        assert!(full(odd - 4096).grow(None).unwrap().is_empty());
        let mut s = state(odd, odd);
        s.others.retain(|p| p.number != 4);
        assert_eq!(
            s.grow(None).unwrap(),
            [Step::Partition(62 * GIB), Step::FileSystem(62 * GIB)]
        );
    }

    #[test]
    fn grow_to_the_same_size_does_nothing() {
        assert!(state(60 * GIB, 60 * GIB).grow(None).unwrap().is_empty());
    }

    #[test]
    fn shrink_makes_the_file_system_smaller_first() {
        let steps = state(58 * GIB, 58 * GIB).shrink(50 * GIB).unwrap();
        assert_eq!(
            steps,
            [Step::FileSystem(50 * GIB), Step::Partition(50 * GIB)]
        );
    }

    #[test]
    fn shrink_refuses_a_size_too_small_for_the_data() {
        let s = state(58 * GIB, 58 * GIB);
        assert_eq!(s.smallest(), 21 * GIB);
        assert!(s.shrink(21 * GIB).is_ok());
        let error = s.shrink(21 * GIB - MIB).unwrap_err();
        assert!(error.to_string().contains("too small"), "{error}");
    }

    #[test]
    fn shrink_refuses_a_larger_size() {
        assert!(state(58 * GIB, 58 * GIB).shrink(59 * GIB).is_err());
        assert!(
            state(58 * GIB, 58 * GIB)
                .shrink(58 * GIB)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn shrink_ends_a_shrink_that_stopped_before_the_partition() {
        let steps = state(50 * GIB, 58 * GIB).shrink(50 * GIB).unwrap();
        assert_eq!(steps, [Step::Partition(50 * GIB)]);
    }

    #[test]
    fn a_btrfs_on_two_partitions_is_refused() {
        let mut s = state(58 * GIB, 58 * GIB);
        s.devices = 2;
        let error = s.shrink(50 * GIB).unwrap_err();
        assert!(error.to_string().contains("2 partitions"), "{error}");
        assert!(s.grow(None).is_err());
    }

    #[test]
    fn a_partition_smaller_than_its_file_system_is_refused() {
        assert!(state(58 * GIB, 57 * GIB).grow(None).is_err());
        assert!(state(58 * GIB, 57 * GIB).shrink(50 * GIB).is_err());
    }

    #[test]
    fn the_partition_is_cut_only_after_the_file_system() {
        assert!(may_cut(50 * GIB, 50 * GIB, 50 * GIB).is_ok());
        assert!(may_cut(50 * GIB, 58 * GIB, 50 * GIB).is_err());
        assert!(may_cut(50 * GIB, 50 * GIB, 58 * GIB).is_err());
    }

    #[test]
    fn other_partitions_must_stay() {
        let s = state(58 * GIB, 58 * GIB);
        let mut after = s.others.clone();
        after[2].size = 50 * GIB;
        assert!(compare(&s.others, &after, &s.partition, 50 * GIB).is_ok());
        assert!(compare(&s.others, &after, &s.partition, 51 * GIB).is_err());
        after[3].start += MIB;
        let error = compare(&s.others, &after, &s.partition, 50 * GIB).unwrap_err();
        assert!(error.to_string().contains("partition 4"), "{error}");
        after[3].start -= MIB;
        after.pop();
        assert!(compare(&s.others, &after, &s.partition, 50 * GIB).is_err());
        after.extend([place(4, START + 60 * GIB, 979 * MIB), place(5, 1, 1)]);
        assert!(compare(&s.others, &after, &s.partition, 50 * GIB).is_err());
    }
}
