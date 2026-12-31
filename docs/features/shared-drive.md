# A drive that Linux and Windows both write

Windows shows every btrfs of Linux read-only. One drive can be shared for writing, such as one for work and music.

## Switch it on

1. **In Linux:** note the label and the UUID of the partition, with `lsblk -f`.
2. **In Windows:** link your account to your Linux user, as [this page](../permissions.md#linked-accounts) says.
3. **In Windows, as administrator:** run `tools\share-drive.ps1 -Label shared -Uuid 0b1c...`.

The script refuses a drive whose label and UUID don't both match. It also refuses the drive of Windows, a btrfs on
several partitions, and a drive with a Linux system. `tests/shared-drive` checks the refusal of a Linux system and of a
wrong label, but not the other refusals.

`tools\share-drive.ps1 -Uuid 0b1c... -Off` makes the drive read-only again. It checks the UUID and two more things:
the drive is not the Windows drive, and the script shared it before.

## When Windows sleeps or hibernates

Fast Startup is a hibernation too. Before it, the driver saves what it can, but not what programs keep in mapped
files. When Windows wakes up, it compares the drive with what it left. If Linux changed it, Windows reads it again:
open files give an error, nothing old is written, and what Windows had not saved is lost.
The tests check this with a normal hibernation. Fast Startup itself was not tested.

## When Linux hibernates

Linux keeps the drive mounted while it hibernates. If Windows writes to it in between, Linux writes on after waking
up, and Windows' new files are lost. So protect Linux first, with
[the script that closes the drive before Linux hibernates](shared-drive-sleep.md).

Without systemd, set `/sys/power/freeze_filesystems` to `1` at each start. This needs Linux 6.16 or later. When Linux
wakes up, btrfs then makes a changed drive read-only, with "super block on devid 1 got modified unexpectedly".
Unmount it and mount it again, or restart. Do that before you run `fstrim`: a trim would still follow the old memory, and
wipe what Windows wrote. The same goes for the `discard` option of btrfs, so mount the drive with `nodiscard`.
`tests/linux-hibernate` shows what happens with and without this setting.

## Limits

- **A Linux crash after a save:** Windows replays Linux's log only when it changes existing files. Otherwise the
  drive is read-only in Windows until Linux starts once.
- **The top folder** belongs to root in Linux, so a normal Windows account can't make files there.
- **Two folders of Windows** appear at the top: `System Volume Information` and `$RECYCLE.BIN`.
