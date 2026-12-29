//! Decides where the new partitions go. It never proposes to move, shrink or replace a partition.

use std::path::PathBuf;

use anyhow::{Context, Result, bail, ensure};
use serde::Serialize;

const MIB: u64 = 1 << 20;
pub const GIB: u64 = 1 << 30;
const BOOT_SIZE: u64 = 300 * MIB;
/// Windows' own reserved partition. Only a disk that we erase gets one.
const RESERVED_SIZE: u64 = 16 * MIB;
/// Windows takes about 20 GB, and its first updates need room too.
pub const SMALLEST: u64 = 32 * GIB;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Boot,
    Reserved,
    Windows,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Partition {
    pub number: u32,
    pub start: u64,
    pub size: u64,
    /// What is on it, such as "NTFS" or "LUKS". Empty when we don't know.
    pub content: String,
    /// The name its owner gave it, such as "DATA" or "arch".
    pub label: String,
    /// Its name in the partition table, such as "Basic data partition".
    pub name: String,
    /// "boot", "reserved", "recovery", "swap", or empty for a place that holds files.
    pub purpose: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct Disk {
    pub number: u32,
    pub model: String,
    pub size: u64,
    pub gpt: bool,
    /// The part of the disk that partitions may use.
    pub usable: (u64, u64),
    pub is_stick: bool,
    pub partitions: Vec<Partition>,
}

/// The label of the small second partition that Ventoy makes. Ventoy starts ISO files from its first partition.
pub const VENTOY: &str = "VTOYEFI";

/// The top folder of the Ventoy stick, from each folder's disk and partition. Ventoy keeps its files on partition 1.
pub fn ventoy_files(
    disks: &[Disk],
    roots: impl IntoIterator<Item = ((u32, u32), PathBuf)>,
) -> Result<PathBuf> {
    let ventoy = |place: (u32, u32)| {
        let on = |disk: &Disk| disk.number == place.0 && disk.partitions.iter().any(|p| p.label == VENTOY);
        place.1 == 1 && disks.iter().any(on)
    };
    let mut found = roots.into_iter().filter(|(place, _)| ventoy(*place));
    let (place, root) = found
        .next()
        .context("there is no Ventoy stick to keep the copy of the partition table on")?;
    ensure!(
        found.all(|(other, _)| other == place),
        "there are two Ventoy sticks, so unplug the other one"
    );
    Ok(root)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Space {
    pub start: u64,
    pub size: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct New {
    pub role: Role,
    pub start: u64,
    pub size: u64,
}

#[derive(Clone, Copy, Debug)]
pub enum Target {
    /// The free space that starts at this byte.
    FreeSpace(u64),
    WholeDisk,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Plan {
    pub erase: bool,
    pub new: Vec<New>,
}

impl Disk {
    /// The unused parts of the disk, in whole megabytes.
    pub fn free(&self) -> Vec<Space> {
        if !self.gpt {
            return vec![];
        }
        let mut used: Vec<_> = self
            .partitions
            .iter()
            .map(|p| (p.start, p.start.saturating_add(p.size)))
            .collect();
        used.sort_unstable();
        used.push((self.usable.1, self.usable.1));

        let mut free = vec![];
        let mut at = self.usable.0;
        for (start, end) in used {
            let (from, to) = (at.next_multiple_of(MIB), start / MIB * MIB);
            if to > from {
                free.push(Space {
                    start: from,
                    size: to - from,
                });
            }
            at = at.max(end);
        }
        free
    }

    /// `size` is for all the new partitions together. Without it, they fill the space.
    pub fn plan(&self, target: Target, size: Option<u64>) -> Result<Plan> {
        ensure!(
            !self.is_stick,
            "disk {} is the USB stick itself",
            self.number
        );
        let (space, erase) = match target {
            Target::WholeDisk => {
                let end = self.size.saturating_sub(MIB) / MIB * MIB;
                let space = Space {
                    start: MIB,
                    size: end.saturating_sub(MIB),
                };
                (space, true)
            }
            Target::FreeSpace(start) => {
                ensure!(
                    self.gpt,
                    "disk {} has an old partition table (MBR)",
                    self.number
                );
                match self.free().into_iter().find(|space| space.start == start) {
                    Some(space) => (space, false),
                    None => bail!(
                        "disk {} has no free space that starts at {start}",
                        self.number
                    ),
                }
            }
        };
        let space = match size {
            Some(size) => {
                ensure!(
                    size <= space.size,
                    "{} GB do not fit in {} GB",
                    size.div_ceil(GIB),
                    space.size / GIB
                );
                Space {
                    size: size / MIB * MIB,
                    ..space
                }
            }
            None => space,
        };
        ensure!(
            space.size >= SMALLEST,
            "Windows needs {} GB, and there are {} GB",
            SMALLEST / GIB,
            space.size / GIB
        );

        let mut new = vec![];
        let mut at = space.start;
        let mut add = |role, size| {
            new.push(New {
                role,
                start: at,
                size,
            });
            at += size;
        };
        // Always a boot partition of our own: another system may use the one that is already there.
        add(Role::Boot, BOOT_SIZE);
        let mut left = space.size - BOOT_SIZE;
        if erase {
            add(Role::Reserved, RESERVED_SIZE);
            left -= RESERVED_SIZE;
        }
        add(Role::Windows, left);
        Ok(Plan { erase, new })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn disk(partitions: &[(u64, u64)]) -> Disk {
        Disk {
            number: 0,
            model: "test".into(),
            size: 1000 * GIB,
            gpt: true,
            usable: (17408, 1000 * GIB - 16896),
            is_stick: false,
            partitions: partitions
                .iter()
                .zip(1..)
                .map(|(&(start, size), number)| Partition {
                    number,
                    start,
                    size,
                    ..Default::default()
                })
                .collect(),
        }
    }

    fn overlaps(disk: &Disk, plan: &Plan) -> bool {
        let new = plan.new.iter().map(|n| (n.start, n.start + n.size));
        let mut all: Vec<_> = disk
            .partitions
            .iter()
            .map(|p| (p.start, p.start + p.size))
            .chain(new)
            .collect();
        all.sort_unstable();
        all.windows(2).any(|pair| pair[0].1 > pair[1].0)
    }

    fn ventoy(number: u32) -> Disk {
        let mut disk = disk(&[(MIB, 8 * GIB), (9 * GIB, 32 * MIB), (10 * GIB, GIB)]);
        disk.number = number;
        disk.partitions[1].label = VENTOY.into();
        disk
    }

    fn files_on(disks: &[Disk], roots: &[((u32, u32), &str)]) -> Option<String> {
        let roots = roots.iter().map(|&(place, root)| (place, root.into()));
        let root = ventoy_files(disks, roots).ok()?;
        Some(root.to_str()?.into())
    }

    #[test]
    fn a_ventoy_stick_gets_its_files_on_the_first_partition() {
        let disks = [disk(&[(MIB, GIB)]), ventoy(1)];
        let roots = [((0, 1), "C:"), ((1, 3), "D:"), ((1, 2), "E:"), ((1, 1), "F:")];
        assert_eq!(files_on(&disks, &roots).as_deref(), Some("F:"));
        assert_eq!(files_on(&disks, &roots[..3]), None);
        assert_eq!(files_on(&disks[..1], &roots), None);
    }

    #[test]
    fn two_ventoy_sticks_are_refused_but_two_letters_are_not() {
        let disks = [ventoy(1), ventoy(2)];
        assert_eq!(files_on(&disks, &[((1, 1), "D:"), ((2, 1), "E:")]), None);
        let twice = files_on(&disks, &[((1, 1), "D:"), ((1, 1), "E:")]);
        assert_eq!(twice.as_deref(), Some("D:"));
    }

    #[test]
    fn free_space_is_found_around_partitions_in_any_order() {
        let disk = disk(&[(500 * GIB, 100 * GIB), (MIB, 200 * GIB - MIB)]);
        assert_eq!(
            disk.free(),
            [
                Space {
                    start: 200 * GIB,
                    size: 300 * GIB
                },
                Space {
                    start: 600 * GIB,
                    size: 400 * GIB - MIB
                },
            ]
        );
    }

    #[test]
    fn partitions_inside_each_other_hide_no_data() {
        let disk = disk(&[(MIB, 900 * GIB), (100 * GIB, 10 * GIB)]);
        assert!(disk.free().iter().all(|space| space.start >= 900 * GIB));
    }

    #[test]
    fn a_plan_stays_inside_the_free_space() {
        let disk = disk(&[(MIB, 200 * GIB), (400 * GIB, 100 * GIB)]);
        for space in disk.free() {
            let plan = disk.plan(Target::FreeSpace(space.start), None).unwrap();
            assert!(!plan.erase && !overlaps(&disk, &plan));
            let last = plan.new.last().unwrap();
            assert_eq!(
                (last.role, last.start + last.size),
                (Role::Windows, space.start + space.size)
            );
        }
    }

    #[test]
    fn a_chosen_size_leaves_the_rest_free() {
        let disk = disk(&[(MIB, 200 * GIB)]);
        let space = disk.free()[0];
        for target in [Target::FreeSpace(space.start), Target::WholeDisk] {
            let plan = disk.plan(target, Some(100 * GIB + 5)).unwrap();
            let last = plan.new.last().unwrap();
            assert_eq!(last.start + last.size - plan.new[0].start, 100 * GIB);
        }
        let target = Target::FreeSpace(space.start);
        assert!(disk.plan(target, Some(space.size)).is_ok());
        assert!(disk.plan(target, Some(space.size + 1)).is_err());
        assert!(disk.plan(target, Some(SMALLEST - 1)).is_err());
    }

    #[test]
    fn a_place_that_is_not_free_is_refused() {
        let disk = disk(&[(MIB, 200 * GIB)]);
        assert!(disk.plan(Target::FreeSpace(100 * GIB), None).is_err());
        assert!(disk.plan(Target::FreeSpace(MIB), None).is_err());
    }

    #[test]
    fn a_small_space_is_refused() {
        let disk = disk(&[(MIB, 990 * GIB)]);
        let space = disk.free()[0];
        assert!(disk.plan(Target::FreeSpace(space.start), None).is_err());
    }

    #[test]
    fn the_stick_is_never_a_target() {
        let mut disk = disk(&[]);
        disk.is_stick = true;
        assert!(disk.plan(Target::WholeDisk, None).is_err());
    }

    #[test]
    fn an_old_partition_table_has_no_free_space() {
        let mut disk = disk(&[(MIB, 10 * GIB)]);
        disk.gpt = false;
        assert!(disk.free().is_empty());
        assert!(disk.plan(Target::FreeSpace(20 * GIB), None).is_err());
    }
}
