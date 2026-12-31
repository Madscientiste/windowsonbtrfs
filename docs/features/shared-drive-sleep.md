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
- **The drive is gone after waking up:** nothing is closed. The journal says that the drive is missing.

**Example:** you play music from the drive in Arch, hibernate, and save a song in Windows. Back in Arch, the music
player is closed, and the new song is in the folder. Your other windows are as you left them.

## Switch it on

It needs Linux 7.1 or later, and `perl`. For a drive that you open in a file manager, it needs udisks 2.11 or later.
It works for one internal drive, on one partition. `install` refuses a USB or removable drive, and says why.

1. Find the UUID of the drive: `lsblk -f`.
2. Install it: `sudo tools/shared-drive-sleep.sh install 0b1c...`
3. Check it: `systemctl is-enabled shared-drive-sleep@0b1c....service` prints `enabled`.

To undo it, run `sudo tools/shared-drive-sleep.sh remove 0b1c...`. This removes the three files that `install` made:

- `/usr/local/lib/shared-drive-sleep.sh`
- `/etc/systemd/system/shared-drive-sleep@.service`
- `/usr/lib/systemd/system-sleep/shared-drive-sleep-0b1c...`

`journalctl -u 'shared-drive-*' -u 'systemd-*hib*'` shows what it did, with the name of each program that it closed.

## How it stays safe

```mermaid
flowchart TD
    A[Linux is about to hibernate] --> B{Can the drive close?}
    B -- yes --> C[It is closed during hibernation]
    B -- no --> D{Can Linux protect it?}
    D -- no --> E[Linux does not hibernate]
    D -- yes --> F[Hibernation, then waking up]
    F --> G{Did the drive change?}
    G -- no --> H[Nothing happens]
    G -- yes --> I[Nothing can write to it or trim it]
    I --> J[The programs that use it are closed]
    J --> K[It opens again]
    C --> K
```

- **The kernel's protection:** the script writes `1` to `/sys/power/freeze_filesystems` before each hibernation, and
  leaves it on. The kernel then saves every file system before it sleeps. After waking up, btrfs compares the number of
  saves on the drive with its memory, and refuses to write when they differ.
- **Did it change?** The script freezes the drive before the computer sleeps. After waking up, it compares the drive with
  the memory of Linux while the drive is still frozen, so no program can write first. If that is cut short, for example
  because the disk is slow, the script does it before it opens the drive.
- **Trims:** a trim tells the disk which places are empty. With old memory, it would wipe the new files of Windows, also on
  a read-only drive. So the script turns `discard` off for this drive before the sleep, and nothing can start `fstrim`,
  for any drive. Both come back when the drive did not change, or right before it opens again. A restart also brings them back.
- **Another Linux lost power:** a file that it had just saved can be in the drive's log only. The number of saves is then the
  same, so the kernel sees no change. The script does, and cuts the old memory off: programs get an error until the
  drive opens again. This needs Linux 7.1. Our Windows driver always raises that number with its first save.
- **Which programs?** Those with an open file or their working folder on the drive. A path that looks the same is not enough.
- **No protection, no hibernation:** if a program uses the drive and one of these steps fails, the computer stays on. The
  journal says why.
- **Your session is safe:** the script never closes the desktop, the login shell, or a system service. If one of them uses
  the drive, it closes nothing. The drive stays visible and read-only until they let go of it. The script looks again every
  two seconds, and names in the journal what it waits for. Then it closes the other programs, and opens the drive.
  A root shell that you opened in a terminal, as with `sudo -s`, counts as a normal program and is closed.

Suspend alone changes nothing, because Windows can't start in between. `suspend-then-hibernate` and `hybrid-sleep` count
as hibernation.

## Limits

- **Other ways to hibernate:** only `systemctl hibernate` and what uses systemd, such as the menu of a desktop, call the
  script. After any other way, the drive is not protected.
- **A drive inside a container, or a disk mounted inside the drive:** the script does not close them. The drive stays
  read-only until the container stops or the disk is unmounted. That can include an app from Flatpak.
- **Only a container shows the drive, or another mount covers it:** the script can't reach it, so Linux does not hibernate.
- **A bind mount that you made by hand:** it does not come back. Those in `/etc/fstab` do.
- **A trim without `fstrim`:** a root program that asks btrfs for a trim by itself is not stopped. We know of none.
- **If even the check fails:** the drive stays frozen until a restart. A program that waits to write on it can slow that
  restart down.
- **A window manager with its own rules:** the script knows the desktop by its place in systemd (`session.slice`), its
  Wayland or X11 socket, and `xinit`. A panel or a tool started by hand counts as a normal program.

`tests/shared-drive-sleep` shows each case with Arch's kernel 7.3.11 and a real systemd, in a virtual machine.
