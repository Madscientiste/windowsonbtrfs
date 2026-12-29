# Windows on btrfs

Windows 11 that starts from btrfs, the file system that many Linux computers use. When Windows breaks, start
it again from a snapshot, a saved state of the disk.

> [!WARNING]
> **Virtual machines only.** Nothing was tried on a real computer yet. Don't install it on yours.

<p align="center">
  <img src="docs/images/boot-menu.png" width="826" alt="The boot menu of a new installation: Windows on btrfs, and its backup start">
</p>

[Why](#why-i-made-this) | [What works](#what-works) | [Quick start](#quick-start) | [Usage guide](docs/guide.md)

## Why I made this

I have used Linux for a while. When I installed Arch, a Linux system, it offered me btrfs, and I never
left it. An install feels less risky when I can go back if something breaks.

**A file system** is the way a disk stores files. Windows uses one called NTFS. I also dual boot: Linux and
Windows share my computer. I kept hearing "gotta reboot" just to get one file. A separate drive for shared
files helped, but it was never ideal.

With Windows on btrfs too, both systems speak the same language. Linux can already read this Windows disk.
Windows shows the Linux disks too, read-only.

I started this project a while ago and never got through it. I had some free time recently, so I picked it
up again.

### What I like about btrfs

- **Snapshots:** a saved state of the disk, made in a moment. It only takes space for what changes later.
- **Checksums:** btrfs keeps a small fingerprint of your data. It notices when the disk returns wrong bytes.
- **Safe changes:** it writes new data beside the old, not over it. A power cut then does less harm.
- **Compression:** it can make files smaller on the disk, and programs don't notice.
- **Instant copies:** a copied file can share its data with the original until one of them changes.

### Why it has its own installer

Windows expects NTFS in many places, and its installer only accepts NTFS. Patching Microsoft's installer
made less sense than making my own. The same goes for the recovery tools, which are not ready yet.

### What I hope for

I would love to make it more stable, and to try it on many kinds of computers. Maybe one day Microsoft will
support it better.

## How it works

- **The installer:** a USB stick that puts Windows straight on btrfs.
- **The boot loader:** shows the menu when the computer starts. Then Microsoft's own loader starts Windows, and
  ours helps it read btrfs.
- **The driver:** lets Windows read and write btrfs.

## How it looks

### Install from a USB stick

<p align="center">
  <img src="docs/images/installer-done.png" width="760" alt="The last page of the installer: Windows is installed">
</p>

The stick installs Windows 11 into the free space of a disk, beside a Linux. The Linux files stay the
same. In a virtual machine, the copy takes about 8 minutes.

The screens are [a separate program](apps/installer/screens/README.md). The quick start below installs without
them.

### Go back to a snapshot

<p align="center">
  <img src="docs/images/snapshot-list.png" width="826" alt="The list of snapshots, each with its date and its label">
</p>

Take a snapshot before a risky change. If Windows breaks, choose that snapshot in the boot menu. Windows
starts as it was then.

Your files go back in time too. A document made after the snapshot is not in it.

## What works

All of this was tested on Windows 11, in virtual machines. Windows 10 does not start.

- **Install:** the USB stick installs Windows beside a Linux, and the Linux does not change.
- **Snapshots:** a broken Windows starts again from an older state.
- **Windows Update:** the December 2026 update installs.
- **Power cuts:** a test stopped the VM 20 times during writes. No saved file was lost. A second test
  also throws away what a real disk may lose from its own memory: 36 cuts, and no saved write was lost.
- **Hibernation:** Windows goes on where it was.
- **Security:** memory integrity, which protects the core of Windows, and Secure Boot with your own keys.
- **Virtual machines inside Windows:** Hyper-V and WSL 2, which runs a Linux in Windows.
- **Resize:** `wob-resize` shrinks and grows `C:`.
- **Programs:** Chrome, VS Code, VLC and FL Studio.

## What doesn't work yet

- **The installer's screens:** they only install into free space. They can't delete an old Windows or load a
  driver yet.
- **Secure Boot:** this setting of the computer only lets signed programs start. It must be off during the
  installation. Turn it on before Windows starts for the first time. The
  [guide](docs/guide.md#use-secure-boot) explains how.
- **Speed:** Windows starts in 38 seconds, against 33 on NTFS. A program that waits for each small write
  to reach the disk waits about ten times longer.
- **NTFS-only features:** file encryption (EFS), shadow copies, NTFS compression and `chkdsk`.
- **Linux disks on USB:** Windows does not show a Linux btrfs that spans two partitions of a USB disk.
- **Docker Desktop:** it can fail at the second start after its installation. Later starts work.
- **Crash dumps:** when Windows crashes, it can't save its memory for later study.
- **Windows' own recovery screen:** the installer does not set it up.

### Not tested yet

- A real computer.
- A yearly Windows version upgrade.
- A power cut on a real disk.
- The light sleep of recent laptops (Modern Standby).

The full list, with the numbers, is in [docs/status.md](docs/status.md).

## Quick start

These steps install Windows on btrfs in a virtual machine, on your Linux computer.

**You need:** Linux with KVM, [Docker](https://docs.docker.com/get-docker/), [Rust](https://rustup.rs) and
free disk space. Plan for about 60 GB. KVM is the part of Linux that runs virtual machines.

1. **Check your computer.** This says what is missing, and how to fix it.

   ```sh
   cargo wob setup
   ```

2. **Get Windows 11.** This downloads it from Microsoft.

   ```sh
   tools/lab/fetch-windows.sh 11
   ```

3. **Build the three parts.** The last command makes the USB stick, as a file.

   ```sh
   cargo wob build driver
   cargo wob build bootloader
   cargo wob build installer
   ```

4. **Install.** This starts the stick in a virtual machine, and keeps the new Windows as `win11-btrfs`.

   ```sh
   mkdir -p .lab/vms
   tests/install/test.sh win11-btrfs
   ```

5. **Watch it.** While step 4 runs, open a VNC viewer on `127.0.0.1:5901`. It shows the screen of the
   virtual machine.

What comes next:

- **Use it:** the [usage guide](docs/guide.md) shows how to update, go back to a snapshot, resize, and
  what to do when Windows doesn't start.
- **Test it:** `cargo wob test` lists the tests. The [test guide](tests/README.md) explains them.
- **Look inside the lab:** the [lab guide](tools/lab/README.md) explains the virtual machines.

## The folders

- **[`apps/`](apps): programs a person runs**
  - [`wob/`](apps/wob/README.md): `wob`, the command that builds and tests everything
  - [`installer/`](apps/installer/README.md): the USB stick that installs Windows on btrfs
  - [`resize/`](apps/resize/README.md): `wob-resize`, which grows or shrinks `C:`
  - [`recovery/`](apps/recovery/README.md): takes snapshots from inside Windows
- **[`system/`](system): what runs under Windows**
  - [`driver/`](system/driver/README.md): the btrfs driver for Windows
  - [`bootloader/`](system/bootloader/README.md): starts Windows from btrfs, with the menu
- **[`crates/`](crates): Rust code that the apps share**
  - [`disk/`](crates/disk): reads partition tables and btrfs disks
- **[`tools/`](tools): what builds and tests the rest**
  - [`lab/`](tools/lab/README.md): makes and runs the Windows virtual machines
  - [`converter/`](tools/converter/README.md): turns an NTFS disk into btrfs
- **[`tests/`](tests/README.md): one folder per test**
- **[`docs/`](docs/README.md): what to read**
  - [`guide.md`](docs/guide.md): how to use it
  - [`status.md`](docs/status.md): what works, the speed, and each bug we fixed
  - [`plan.md`](docs/plan.md): where the project goes
  - [`decisions/`](docs/decisions): why things are the way they are

## Credits

This project stands on three programs by **Mark Harmstone**:

- **[WinBtrfs](https://github.com/maharmstone/btrfs):** the btrfs driver for Windows. Our driver is
  WinBtrfs with our fixes.
- **[Quibble](https://github.com/maharmstone/quibble):** the boot loader that starts Windows from btrfs.
  Ours is Quibble with [Windows 11 support](https://github.com/maharmstone/quibble/pull/144)
  by Jorgen Lundman and others, and our fixes.
- **[Ntfs2btrfs](https://github.com/maharmstone/ntfs2btrfs):** turns an NTFS disk into btrfs. Our
  converter is Ntfs2btrfs with our fixes.

The full source of our driver and of our boot loader is here. For the converter, this repository only holds our
changes.

Windows is a trademark of Microsoft. Microsoft did not make this project.

## Licence

This project is under the [GNU Lesser General Public License](LICENSE) (LGPL), version 3 or later. You may use,
change and share it. When you share it, built or changed, you must give its source code too. A changed version
stays under the same licence.

A few parts from other projects keep their own licence. [This list](LICENSES/README.md) names them.
