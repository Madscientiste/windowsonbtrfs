# Hibernate Linux, then use the shared drive in Windows

[A drive that Linux and Windows both write](shared-drive.md) needs care when Linux hibernates. Linux keeps the drive's
list of files in memory. If Windows changes the drive meanwhile, that memory is old after waking up.

`tools/shared-drive-sleep.sh` solves this for Linux with systemd. It closes the drive before Linux hibernates. After
waking up, it opens the drive again, so Linux reads it fresh.

## What you see

- **Nothing uses the drive:** nothing. The drive is there after waking up, with the files from Windows.
- **A program uses it, and Windows changed the drive:** that program is closed. It gets five seconds to end by itself,
  and what it had not saved is lost. The drive then opens again, with the files from Windows.
- **A program uses it, and nothing changed:** nothing. The program goes on.
- **The drive was not open before:** it stays closed.

**Example:** you play music from the drive in Arch, hibernate, and save a song in Windows. Back in Arch, the music
player is closed, and the new song is in the folder. Your other windows are as you left them.

## Switch it on

It needs Linux 6.16 or later, and udisks 2.11 or later for a drive that you open in a file manager.

1. Find the UUID of the drive: `lsblk -f`.
2. Install it: `sudo tools/shared-drive-sleep.sh install 0b1c...`
3. Check it: `systemctl is-enabled shared-drive-sleep@0b1c....service` prints `enabled`.

To undo it, run `sudo tools/shared-drive-sleep.sh remove 0b1c...`. This removes the two files that `install` made:
`/usr/local/lib/shared-drive-sleep.sh` and `/etc/systemd/system/shared-drive-sleep@.service`.

`journalctl -u 'shared-drive-*'` shows what it did, with the name of each program that it closed.

## How it stays safe

```mermaid
flowchart TD
    A[Linux is about to hibernate] --> B{Can the drive close?}
    B -- yes --> C[It is closed during hibernation]
    B -- no --> D{Can the kernel protect it?}
    D -- no --> E[Linux does not hibernate]
    D -- yes --> F[Hibernation, then waking up]
    F --> G{Did the drive change?}
    G -- no --> H[Nothing happens]
    G -- yes --> I[btrfs makes it read-only]
    I --> J[The programs that use it are closed]
    J --> K[It opens again]
    C --> K
```

- **The kernel's protection:** the script writes `1` to `/sys/power/freeze_filesystems` before each hibernation, and
  leaves it on. The kernel then saves every file system before it sleeps. After waking up, btrfs compares the drive with
  its memory, and refuses to write when they differ.
- **Did it change?** btrfs counts its saves in the drive's superblock. The script compares that number with the one in
  memory before it closes any program.
- **Your session is safe:** the script never closes the desktop, the login shell, or a system service. If one of them uses
  the drive, it closes nothing. The drive stays read-only until the last program lets go of it, then opens again.

Suspend alone changes nothing, because Windows can't start in between. `suspend-then-hibernate` and `hybrid-sleep` count
as hibernation.

## Limits

- **Other ways to hibernate:** only `systemctl hibernate` and what uses systemd, such as the menu of a desktop, call the script.
- **A drive inside a container, or a disk mounted inside the drive:** the script can't always see what holds it. The
  drive then stays read-only, and the journal says so.
- **A drive that you mounted read-only:** the kernel doesn't check it. If a program held it during hibernation, don't make it
  writable by hand before it was unmounted.
- **A window manager with its own rules:** the script knows the desktop by its place in systemd (`session.slice`), its
  Wayland or X11 socket, and `xinit`. A panel or a tool started by hand counts as a normal program.

`tests/shared-drive-sleep` shows each case with Arch's kernel 7.3.11 and a real systemd, in a virtual machine.
