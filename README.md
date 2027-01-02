# Windows on btrfs

This project lets you install Windows 11 on btrfs, the file system that many Linux computers use, instead of
Microsoft's NTFS. When an update breaks Windows, you restart the computer, open the boot menu, pick a
snapshot that you took earlier, and continue from there.

Windows can't start from btrfs by itself, so the project comes with its own installer, boot loader and driver.

[What works](docs/roadmap.md) | [Usage guide](docs/guide.md) | [How it is built](docs/architecture.md) |
[Report a problem](CONTRIBUTING.md#report-a-bug-or-suggest-an-idea)

> [!WARNING]
> **This is experimental, and it may lose files.** Since 29 December 2026, I use it every day on my laptop, a Lenovo
> Yoga Pro 7, beside Arch Linux and another Windows.
>
> **So far, I haven't lost any data in my daily use.** If that happens, I will report it here. I test it heavily, but with
> data you can never be safe enough.
> Before you install it on the computer you use every day, make a solid backup of your important files on another disk.

## Screenshots

| Boot menu | Snapshots | Installer |
| :---: | :---: | :---: |
| <img src="docs/images/boot-menu.png" width="400" alt="The boot menu, with a line for Windows and a line for the snapshots"> | <img src="docs/images/snapshot-list.png" width="400" alt="The list of snapshots, each with its date and its label"> | <img src="docs/images/installer-done.png" width="400" alt="The last page of the installer says that Windows is installed"> |
| Choose Windows or one of its snapshots | Start Windows as it was on that day | Install Windows from a USB stick |

Other screenshots, from my laptop:

| Drive `C:` on btrfs | Windows Update | Windows Security |
| :---: | :---: | :---: |
| <img src="docs/images/laptop-desktop.png" width="400" alt="The properties of drive C: say that its file system is Btrfs, while Intel's Wi-Fi driver installs"> | <img src="docs/images/laptop-updates.png" width="400" alt="The update history says that the update of December 2026 was installed, and counts 50 driver updates"> | <img src="docs/images/laptop-security.png" width="400" alt="The page Device security, with a green check for core isolation and for the security processor"> |
| Windows names the file system, while Intel's Wi-Fi driver installs | The update of December 2026 and 50 driver updates | Core isolation and the security chip (TPM) have a green check |

## Why I made this

I built this to recover faster when Windows breaks, and to share storage better with Linux.

Bad updates happen too often. Last year I lost files twice before they even hit my backups. On btrfs, snapshots save the
disk state with almost no extra space, so rollbacks are basically free... kinda. Still, btrfs can send them to a NAS or
another disk, and after the first full copy it only transfers what changed.

I also still need Windows for Ableton, Traktor, and FL Studio. Putting Windows on btrfs makes that split less annoying.
Linux already reads the Windows drive, and Windows sees Linux's btrfs drives.

[Using the same filesystem on both OSes](docs/features/shared-drive.md) cuts down on duplicate data:

- **Games:** Share the installs and the saves.
- **Music:** Keep heavy sample packs and Traktor/rekordbox playlists in one place.
- **Configs:** Share settings across OSes where the software allows it.
- **Backups:** Split everything into dedicated subvolumes (music, gaming, etc.) for modular restores.

It also makes some weird ideas possible down the line, like a single app with both a Linux and Windows binary reading the
same config, or resuming my Arch session inside WSL instead of rebooting for a quick task maybe? idk.

## What works, and what doesn't

**So far, all the apps I use every day work on my laptop,** such as Chrome, Discord, Voicemeeter and Notepad. Others
may work just as well, but there are many I haven't tried yet. If one doesn't work for you,
[tell me](CONTRIBUTING.md#report-a-bug-or-suggest-an-idea).

| State | What |
| --- | --- |
| **Works** | My everyday apps, Windows Update, updating the driver and boot loader with one click, installing from a USB stick beside Linux and another Windows, starting from btrfs, snapshots, sleep, hibernation, crash dumps, a larger `C:`, one drive that Windows and Linux both write, Secure Boot with my own keys, WSL 2 and Docker Desktop, Vanguard (the anti-cheat program of Riot's games), reading my Linux disks. The [roadmap](docs/roadmap.md#what-works) says what runs on my laptop, and what I only tried in virtual machines |
| **Doesn't work yet** | Installing over an old Windows, Windows' own recovery screen. I skip BitLocker and OneDrive for now |
| **Known bugs** | A few rare cases can lose new files, crash Windows, or make `C:` read-only until a restart. [Here they are](docs/roadmap.md#what-doesnt-work-yet) |
| **Not tested yet** | Most games, a yearly Windows upgrade, a power cut on a real disk, my music programs on the laptop, and many other apps. The [roadmap](docs/roadmap.md#every-day) names the ones I tried |

### Speed

In daily use, I notice no slowdown. In a benchmark, deleting files is faster on btrfs, and most other things are slower.
100 % is the speed of NTFS, and a longer bar is better.

**On my laptop,** in the benchmark:

<img src="docs/images/speed-laptop.svg" width="700" alt="Speed of btrfs on my laptop, in percent of NTFS: delete small files 291, create small files 61, write a big file 55, safe small writes 48, read small files 28, read a big file 25">

**In a virtual machine on a server.** I run this before each release, to compare versions:

<img src="docs/images/speed-virtual.svg" width="700" alt="Speed of btrfs in a virtual machine, in percent of NTFS: delete small files 124, create small files 26, write a big file 43, safe small writes 8, read small files 6, power on to desktop 90">

| | My laptop | Virtual machine |
| --- | --- | --- |
| Windows runs | straight on the computer | in QEMU, on a server with Linux |
| Processor | Intel Core Ultra 7 155H, 16 cores | 4 processors of an Intel Core i5-13500 |
| Memory | 32 GB | 6 GB |
| Disk | Crucial P3 Plus 1 TB, NVMe | Samsung PM9A1 512 GB, NVMe |

- **Don't compare the two charts.** In the virtual machine, writes stay in the memory of the server. They cost almost nothing
  there, so the extra work of btrfs shows more.
- **Only a rough guide:** on my laptop, the Windows on NTFS is older and has more programs.
- **Safe write:** the program waits until the disk really has the data.
- **Next:** I'm building [my own btrfs core](docs/roadmap.md#what-i-plan) and a new driver around it, to make reading and writing faster.

[All the numbers](tests/benchmark/README.md), the disks and how to measure your own computer are on their own page. The
[roadmap](docs/roadmap.md) has the full list of what works, what I plan, and what I skip and why.

## WoB Manager

One window in Windows does the daily work. The installer puts it in the Start menu.

- **Home:** see in one sentence if it found a problem, or what needs your attention.
- **Snapshots:** take one before a risky change, see all of them, and go back. Windows
  also takes one each day, and the newest seven stay.
- **Updates:** get a new driver and boot loader with one click. It takes a snapshot first.
- **Drives:** see how full `C:` is, make it bigger, and share a drive with Linux.
- **Settings:** turn on virtual machines with Secure Boot on.

## How it works

Neither Windows nor Microsoft's boot loader can read btrfs, so I add that ability at each step.

When you turn the computer on, my boot loader starts first and shows the menu. After you choose, it gives
Microsoft's own loader access to btrfs, and that loader starts Windows as usual. If you chose a snapshot,
Microsoft's loader sees that snapshot as if it were the whole disk.

Once Windows runs, my driver handles every file on the drive where Windows is installed. It also adds what Windows
expects from NTFS and btrfs doesn't have. For example, Windows installs its own parts in groups of changes that must
all succeed or all be undone. The driver adds these groups.

The installer runs from a USB stick, on the same small Windows that Microsoft's installer uses. It makes a btrfs
partition in the free space of your disk and unpacks Windows there, so the new Windows never touches NTFS.

The boot loader and the driver are written in C and C++, the installer in Rust, and WoB Manager in Blood. I
test them on a real Windows 11 in virtual machines. Some tests cut the power while Windows writes, then check that no saved file was lost. The
[docs](docs/README.md) explain each part in detail.

## How to use

**You have Windows on btrfs already?** Download `WoB-Manager-Setup.exe` from the
[newest release](https://github.com/Madscientiste/windowsonbtrfs/releases), open it, and install updates from there.

**You want to install it on a real computer?** There is no ready USB stick to download yet. You build it once on a Linux
computer: [the installer's page](apps/installer/README.md) says how.

**You want to try it first?** These steps install Windows in a virtual machine on a Linux computer. The project holds
no copy of Windows: the second command downloads it from Microsoft, and you need your own licence for it.

> [!WARNING]
> I don't recommend converting an existing Windows from NTFS to btrfs. It mostly works, but it may cause unknown
> issues or leave Windows in a bad state. Install a new Windows with my installer instead.

You need [Docker](https://docs.docker.com/get-docker/), [uv](https://docs.astral.sh/uv/) and about 60 GB of free disk
space. You also need `sgdisk`, from the package `gptfdisk` on Arch or `gdisk` on Ubuntu. The first command checks all of
this. It also checks KVM, the part of Linux that runs virtual machines.

```sh
tools/wob setup                      # check your computer
tools/lab/fetch-windows.sh 11        # download Windows 11 from Microsoft
tools/wob build driver
tools/wob build bootloader
tools/wob build installer            # make the USB stick, as a file
mkdir -p .lab/vms
tests/install/test.sh win11-btrfs    # install Windows from that stick
```

The last command ends with "PASS: Windows is installed". You now have a virtual machine named `win11-btrfs`. This stick
works without the screens in the picture above, which are [a separate program](apps/installer/screens/README.md).

The [usage guide](docs/guide.md#open-your-windows) shows how to open it. Then take a snapshot in WoB Manager before each
risky change.

If Windows breaks, restart it, choose **Snapshots** in the boot menu, and pick the one you made. Your own files go
back to that moment too, so keep a backup of the new ones. The menu also has a "backup start" line, for when the normal
start fails.

The guide also explains how to update Windows, resize its drive, use Secure Boot, and repair a Windows that doesn't
start.

## Contributing

Bug reports, ideas and code are welcome. [CONTRIBUTING.md](CONTRIBUTING.md) explains how to send them, and the rules for
using AI.

## Credits

This project builds on three programs by Mark Harmstone.

- [WinBtrfs](https://github.com/maharmstone/btrfs) lets Windows read and write btrfs. My driver is WinBtrfs with
  my fixes.
- [Quibble](https://github.com/maharmstone/quibble) starts Windows from btrfs. My boot loader adds my fixes to it,
  and the [Windows 11 support](https://github.com/maharmstone/quibble/pull/144) by Jorgen Lundman and others.
- [Ntfs2btrfs](https://github.com/maharmstone/ntfs2btrfs) turns an NTFS disk into btrfs. I use it with my fixes.

This repository holds the full source of my driver and boot loader. For the converter, it only holds my changes.

## Licence

This project is under the [GNU Lesser General Public License](LICENSE) (LGPL), version 3 or later. You may use,
change and share it. When you share it, built or changed, you must give its source code too. A changed version
stays under the same licence.

A few parts from other projects keep their own licence. [This list](LICENSES/README.md) names them.

## Names and logos

This is an independent project. Microsoft did not make it, and is not connected with it. Windows and the Windows logo
are trademarks of Microsoft. I only use them to say which system this is for, and which line of the boot menu starts it.
