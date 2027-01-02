# A drive that Linux and Windows both write

Windows shows every btrfs of Linux read-only. One drive can be shared for writing, such as one for work and music.

## Switch it on

**Linux comes first.** Otherwise Windows can write while Linux hibernates, and files are lost.

1. **In Linux:** set up the part that closes the drive before Linux hibernates. Download `shared-drive-linux.tar.gz` from
   [the newest release](https://github.com/Madscientiste/windowsonbtrfs/releases), then run:

   ```sh
   tar -xf shared-drive-linux.tar.gz
   sudo ./shared-drive-setup.sh install
   ```

   It shows your btrfs drives, and asks which one you share. It needs systemd and Linux 7.1 or later.
   [Its page](shared-drive-sleep.md) says which drives it takes, and what you see when Linux hibernates.
2. **In Windows:** open WoB Manager, then **Settings**. Below "Linux drives", click **Let Windows write** beside the drive.

**Example:** the card "shared (D:)" says "Windows can only read it. Linux is ready to share it". After "Let Windows write", it says
"Windows and Linux can both write here".

Your new files belong to your Linux user when your account [is linked to it](../permissions.md#linked-accounts). The
installer does that for the first account.

**To undo it,** click **Make it read-only** in Windows first. Then run `sudo ./shared-drive-setup.sh remove` in Linux.

**When a program still uses the drive,** such as a music player, both buttons save the setting, but the drive stays as it
was. WoB Manager then says "restart Windows to finish". You can also close the program and click again.

**In a terminal as administrator,** `wob-update share on UUID` and `wob-update share off UUID` do the same. `lsblk -f` in Linux
shows the UUID. "Make it read-only" always works, also when the drive or its small file is gone.

WoB Manager only shows a btrfs on one partition of an internal disk, with a drive letter. A USB drive never shows there.

`install` leaves a small file at the top of the drive, `.shared-with-windows`. It says that Linux protects the
drive, and WoB Manager refuses to turn writing on without it. It is only there while the protection is. It only knows the
Linux that made it: with a second Linux on this computer that also opens the drive, set that one up too.

## When Windows sleeps or hibernates

Fast Startup is a hibernation too. Before it, the driver saves what it can, but not what programs keep in mapped
files. When Windows wakes up, it compares the drive with what it left. If Linux changed it, Windows reads it again:
open files give an error, nothing old is written, and what Windows had not saved is lost.
The tests check this with a normal hibernation. Fast Startup itself was not tested.

## When Linux hibernates

Linux keeps the drive mounted while it hibernates. If Windows writes to it in between, Linux writes on after waking
up, and Windows' new files are lost. The first step above [closes the drive before Linux
hibernates](shared-drive-sleep.md).

Without systemd, set `/sys/power/freeze_filesystems` to `1` at each start. This needs Linux 6.16 or later. When Linux
wakes up, btrfs then makes a changed drive read-only, with "super block on devid 1 got modified unexpectedly".
Unmount it and mount it again, or restart. Do that before you run `fstrim`: a trim would still follow the old memory, and
wipe what Windows wrote. The same goes for the `discard` option of btrfs, so mount the drive with `nodiscard`.
`tests/linux-hibernate` shows what happens with and without this setting. WoB Manager can't see this protection. So once it
works, make the file `.shared-with-windows` at the top of the drive yourself, with the UUID of the drive in it.

## Limits

- **A Linux crash after a save:** Windows replays Linux's log only when it changes existing files. Otherwise the
  drive is read-only in Windows until Linux starts once.
- **The top folder** belongs to root in Linux, so a normal Windows account can't make files there.
- **Two folders of Windows** appear at the top: `System Volume Information` and `$RECYCLE.BIN`.
