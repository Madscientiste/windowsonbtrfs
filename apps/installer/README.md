# The installer

A USB stick that installs Windows on btrfs. Microsoft's own installer only accepts NTFS, so this one does
the same work with our driver. The new Windows has never been on NTFS.

## What happens on the stick

The stick starts WinPE, the small Windows that Microsoft's installer also uses. There, `wob-install.exe`
does seven steps:

1. **Partitions:** makes a boot partition of 300 MB and one for Windows, in the free space you chose.
2. **Format:** the boot partition gets FAT32, and the Windows partition gets btrfs.
3. **Windows files:** unpacks Windows from Microsoft's install file, with Microsoft's tool DISM.
4. **Driver:** adds our btrfs driver to the new Windows.
5. **Boot loader:** puts our boot loader on the new boot partition, in front of Microsoft's.
6. **Settings:** copies an answer file, if the stick has one.
7. **Boot entry:** adds "Windows on btrfs" to the computer's own boot list, after the systems that are there. So the
   computer keeps starting what it started before. Only the next start goes to the new Windows by itself.

The first account that signs in is linked to the first user of a Linux: see
[permissions.md](../../docs/permissions.md).

It has its own boot partition, so it never changes the system files of another Windows or of a Linux. One file may
change: each Windows keeps a copy of the computer's boot entries in `BCD`, and refreshes it when it starts.

The new Windows does not show the btrfs disks of a Linux yet, because the driver's setup file is still missing (see
`btrfs.inf` below). The installer already sets the rule for later: Windows may read such a disk, but not write to it.
To allow one, set `Readonly` to 0 in `HKLM\SYSTEM\CurrentControlSet\Services\btrfs\<id of that disk>`.

## Make a stick

```sh
cargo wob build driver
cargo wob build bootloader
cargo wob build installer
```

The result is `.lab/installer/stick.img`, about 9 GB. It holds Microsoft's files, so don't share it.

The small Windows runs in test mode, because our driver has a test signature. Secure Boot must be off
while you install.

To use Secure Boot, sign `quibble.efi` and `btrfs.efi` in the stick's `wob/loader` folder with your own key. Also
put a driver policy in its `wob/policy` folder. `system/driver/policy/make.sh` makes it. Windows decides at its first start whether it
accepts such a policy, so turn Secure Boot on right after the installation, before that first start.

The boot menu gets two entries for the new Windows. The normal one uses Microsoft's loader. "Backup start" uses only
ours, for when the normal one stops on an error screen.

The new Windows comes after the other systems in the computer's boot list, so the computer still starts what it started
before. Only the first start goes to the new Windows by itself. Windows restarts during its setup: pick "Windows on
btrfs" in the computer's boot menu each time, until you see the desktop.

The installer turns off Fast Startup. With it, each shutdown is a hibernation: Linux could change the disk under the
saved session, and a snapshot could come back at the next normal start.

## The commands

```sh
wob-install disks
wob-install install --disk 0 --free-space 3221225472
```

- **`disks`:** lists the disks, their partitions and their free space. It changes nothing. Each partition has
  its label, such as `DATA`, and what it is for, such as `boot` or `recovery`.
- **`--free-space START`:** installs in the free space that starts at that byte. `disks` prints the number.
- **`--erase-disk`:** erases the whole disk first.
- **`--size BYTES`:** uses only that much for the new partitions, and leaves the rest free.
- **`restore-partitions --disk N --file FILE`:** puts back the partition table from before an installation. The
  installer keeps it on the stick, as `wob\partition-table-disk0-1.gpt`. A Linux can put it back too, with
  `sgdisk --load-backup=FILE /dev/DISK`. It only changes the list of partitions, not what is in them.
- **`--image N`:** picks the Windows edition in the install file. The default is 1.

With `--json`, each line is one JSON object, for a program that shows the progress. Its `event` field is
`disk`, `step`, `progress`, `done` or `error`.

The log is `wob-install.log`, on the stick and on the new boot partition. When something fails, the installer
removes its new partitions, so you can try again.

## The code

- **`plan.rs`:** decides where the partitions go. No Windows calls, so its tests run on Linux.
- **`content.rs`:** reads what is on a partition, and its label. No Windows calls either.
- **`install.rs`:** the seven steps.
- **`windows.rs`:** every call to Windows.
- **`crates/disk/src/gpt.rs`:** checks the partition table that Windows wrote. On a disk made with Linux, Windows writes a
  wrong place in it, and this corrects it.
- **`firmware.rs`:** builds the entry for the computer's boot list.
- **`btrfs.inf`:** the driver's setup file. With it, Windows shows other btrfs disks and USB sticks. The
  installer does not use it yet: DISM can't start its helper process in the small Windows.
- **[`screens/`](screens/README.md):** the pages a person sees on the stick.
- **`build.sh`:** makes the stick. **`start.cmd`** is what the small Windows runs first.

Files you can add to the stick's `wob` folder: `start.cmd` starts by itself, `unattend.xml` answers Windows'
questions, and `extra/` is copied to the new `C:`.
