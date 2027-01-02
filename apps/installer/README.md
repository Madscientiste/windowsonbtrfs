# The installer

A USB stick that installs Windows on btrfs. Microsoft's own installer only accepts NTFS, so this one does
the same work with my driver. The new Windows has never been on NTFS.

## What happens on the stick

The stick starts WinPE, the small Windows that Microsoft's installer also uses. There, `wob-install.exe`
does seven steps:

1. **Partitions:** makes a boot partition of 300 MB and one for Windows, in the free space you chose.
2. **Format:** the boot partition gets FAT32, and the Windows partition gets btrfs.
3. **Windows files:** unpacks Windows from Microsoft's install file, with Microsoft's tool DISM.
4. **Driver:** adds my btrfs driver to the new Windows.
5. **Boot loader:** puts my boot loader on the new boot partition, in front of Microsoft's, with an
   empty [boot log](../../docs/boot-log.md).
6. **Settings:** copies an answer file, if the stick has one. Also puts [WoB Manager](../manager/README.md) in
   `C:\Program Files\Windows on btrfs`, and makes the folders for the snapshots. When a file of WoB Manager can't be
   copied, Windows is installed without it, and the last screen says so.
7. **Boot entry:** adds "Windows on btrfs" to the computer's own boot list, after the systems that are there. So the
   computer keeps starting what it started before. Only the next start goes to the new Windows by itself.

The first account that signs in is linked to the first user of a Linux: see
[permissions.md](../../docs/permissions.md). That first sign-in also adds WoB Manager to the Start menu, and turns the
daily snapshots on. The newest 7 stay, and one of each week for 4 weeks before those.

It has its own boot partition, so it never changes the system files of another Windows or of a Linux. One file may
change: each Windows keeps a copy of the computer's boot entries in `BCD`, and refreshes it when it starts.

The new Windows shows the btrfs disks of a Linux, and needs no setup file for them. Windows may read such a disk,
but not write to it. To allow writes on one disk, set `Readonly` to 0 in
`HKLM\SYSTEM\CurrentControlSet\Services\btrfs\<id of that disk>`, then restart Windows. The id is the one that
`btrfs filesystem show` prints in Linux.

## Make a stick

```sh
tools/wob build driver
tools/wob build bootloader
tools/wob build installer
```

`BUILD=NAME` in front of all three commands uses your own driver and boot loader. The two files below always have the
same names, so a new build replaces the last.

This makes two files of about 9 GB in `.lab/installer`. They hold Microsoft's files, so don't share them.

- **`stick.img`:** for a USB stick of its own. Writing it erases the stick.
- **`windows-on-btrfs.iso`:** for a stick with [Ventoy](https://www.ventoy.net), the program that starts any ISO file
  you copy to it. The other files on that stick stay.

## Use a Ventoy stick

1. Copy `windows-on-btrfs.iso` to the big partition of the stick, like any file.
2. Do you want an answer file, your own signed loader or a driver policy? Put them in a folder `wob` at the top of that
   partition. The installer looks there first, then in the ISO. `wob-install.log` says which files it used.
3. Turn Secure Boot off, start the computer from the stick and pick `windows-on-btrfs.iso`. If Ventoy asks for a mode,
   pick "Boot in normal mode".

An ISO can't be changed, so the installer writes to the Ventoy partition instead. The copy of the partition table goes
into its `wob` folder, and `wob-install.log` goes to the top of the partition. The installer refuses to install on a
Ventoy stick. Plug in only one Ventoy stick, so it knows where to write.

It only works with UEFI, not with an old BIOS. I tested it with Ventoy 1.1.19.

## Secure Boot and the first start

The small Windows runs in test mode, because my driver has a test signature. Secure Boot must be off
while you install.

To use Secure Boot, sign `quibble.efi` and `btrfs.efi` with your own key. The build leaves them in
`.lab/bootloader`, or in `.lab/bootloader-NAME` with `BUILD=NAME`. Put both in the stick's `wob/loader` folder, and
a driver policy in its `wob/policy` folder. [The recipe](../../system/driver/policy/README.md) makes that policy. Windows decides at
its first start whether it accepts it, so turn Secure Boot on right after the installation, before that first
start.

The boot menu gets two entries for the new Windows. The normal one uses Microsoft's loader. "Backup start" uses only
mine, for when the normal one stops on an error screen.

The new Windows comes after the other systems in the computer's boot list, so the computer still starts what it started
before. Only the first start goes to the new Windows by itself. Windows restarts during its setup: pick "Windows on
btrfs" in the computer's boot menu each time, until you see the desktop. The key for that menu is often F12, F11 or
Esc. If the other system starts instead, nothing is lost: restart and pick again.

When there are two Windows, the one that starts removes the other's line "Windows Boot Manager" from the boot list. An
ordinary Windows on NTFS does the same. Limine keeps its place, also after Windows updates its boot manager. The other
Windows still starts from its file `\EFI\Microsoft\Boot\bootmgfw.efi`, which a menu such as Limine can open.

The installer turns off Fast Startup. With it, each shutdown is a hibernation: Linux could change the disk under the
saved session, and a snapshot could come back at the next normal start.

The installer also chooses small crash dumps, of a few MB for each blue screen. Windows' own choice can take over 1 GB. You
can change it later in Windows. [The guide](../../docs/guide.md#find-out-why-it-crashed) says how, and where the dumps are.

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
- **`--image N`:** picks the Windows edition in the install file. The default is 1.

With `--json`, each line is one JSON object, for a program that shows the progress. Its `event` field is
`disk`, `step`, `progress`, `done`, `restored` or `error`.

The log is `wob-install.log`, on the stick and on the new boot partition. When something fails, the installer
removes its new partitions, so you can try again.

## Put the old partition table back

The partition table is the list that says where each partition of a disk starts and ends. The installer saves it on the
stick before it changes a disk. If something went wrong, this puts it back:

1. If the stick has a file `wob\start.cmd`, rename it to `start.off`. The small Windows then stops at a command prompt.
2. Start the computer from the stick. Its letter is often `D:`, and `dir D:\wob` shows whether it is.
3. `D:\wob\wob-install disks` shows the number of each disk. The number can differ from the one in the file's name.
4. Run this with your own numbers:

   ```sh
   D:\wob\wob-install restore-partitions --disk 0 --file D:\wob\partition-table-disk0-1.gpt
   ```

- **On a Ventoy stick:** the program and the copy have two different letters. For example, the program is
  `E:\wob\wob-install` on the ISO, and the copy is in `C:\wob` on the Ventoy partition. `start.cmd` is there too.
- **The file's name:** `disk0` is the number that the disk had that day. The last number counts up, so 1 is the oldest
  copy. `wob-install.log` names the copy of each installation.
- **What it can't do:** it only brings back the list. After `--erase-disk`, the data is gone. The entry "Windows on
  btrfs" stays in the computer's boot list.
- **When it refuses:** a partition was made, moved or resized after the copy, or the disk is not the one from the copy. It
  says which. `--replace` does it anyway. After a finished installation it always refuses at first, because its own two
  partitions are newer. Check that it names only those.
- **Undo:** it first saves the table of that moment as `before-restore-disk0-1.gpt`, beside the copy. It can't when that
  table is damaged.

From a Linux, `sgdisk --load-backup=FILE /dev/DISK` does the same, without these checks.

## The code

- **`plan.rs`:** decides where the partitions go. No Windows calls, so its tests run on Linux.
- **`content.rs`:** reads what is on a partition, and its label. No Windows calls either.
- **`install.rs`:** the seven steps.
- **`windows.rs`:** every call to Windows.
- **`crates/disk/src/gpt.rs`:** checks the partition table that Windows wrote. On a disk made with Linux, Windows writes a
  wrong place in it, and this corrects it.
- **`firmware.rs`:** builds the entry for the computer's boot list.
- **[`screens/`](screens/README.md):** the pages a person sees on the stick.
- **`licences.sh`:** collects the licence texts of what is on the stick, for its folder `wob/licences`.
- **`build.sh`:** makes the stick. **`start.cmd`** is what the small Windows runs first.

Files you can add to the stick's `wob` folder: `start.cmd` starts by itself, `unattend.xml` answers Windows'
questions, and `extra/` is copied to the new `C:`.
