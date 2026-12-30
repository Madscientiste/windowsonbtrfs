# The Rust engine replaces the C one in one piece

Approved by Shaade on 30 December 2026.

## The problem

About 44,000 lines of btrfs code in C must go, in a driver that holds a real `C:`. The index, the free space and the
saves share the same structures in memory. Half of them in Rust would mean two owners for the same data.

## The options

- **One C file at a time:** it works for checksums, but not for the parts that share structures.
- **A whole new driver beside the old one:** clean, but every fix in the Windows part is made twice.
- **Both engines in one driver, with a setting for each disk:** an easy way back. It needs a setting, a second note
  from the boot loader, and a new line in the boot menu.
- **One engine in each driver:** the build picks the old or the new one.

## The choice

One engine in each driver. Shaade decided against the setting, because there is one laptop and one tester. So the way
back is [a snapshot or the old driver file](../architecture.md#the-way-back).

- **The clean-up of the C code touches only what stays.** The btrfs code in C moves once, unchanged, behind one door.
- **All that we keep moves before the switch,** also the scrub and the shrink of `C:`.
- **On a computer, all btrfs disks switch at the same moment.** So the virtual machines run the new driver first. The
  laptop follows only with Shaade's go.
