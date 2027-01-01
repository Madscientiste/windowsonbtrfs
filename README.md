# Windows on btrfs

This project lets you install Windows 11 on btrfs, the file system that many Linux computers use, instead of
Microsoft's NTFS. When an update breaks Windows, you restart the computer, open the boot menu, pick a
snapshot that you took earlier, and continue from there.

Windows can't start from btrfs by itself, so the project comes with its own installer, boot loader and driver.

[What works](docs/roadmap.md) | [Usage guide](docs/guide.md) | [How it is built](docs/architecture.md) |
[Report a problem](CONTRIBUTING.md#report-a-bug-or-suggest-an-idea)

> [!WARNING]
> **This is experimental, and it may lose files.** Since 29 December 2026, I use it every day on my laptop, a Lenovo
> Yoga Pro 7, beside Arch Linux and another Windows. I test it heavily, but with data you can never be safe enough.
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

I built this to recover more easily when Windows breaks, and to share storage better with Linux.

Bad updates happen too often, which makes it feel risky. Last year I lost files twice, and some were not in my
backups yet. I still have PTSD from that, lol. On btrfs, a snapshot saves the state of the disk and barely uses
extra space, making rollbacks almost free. It sits on the same disk, though, so it never replaces a real backup.
But btrfs can also send a snapshot to my NAS or another disk, for an easy restore later. After the first full copy,
it only sends what changed.

I also want both systems to work better together. I still use Ableton, Traktor, and FL Studio, and not having them
on Linux is a pain. So I dual boot, and I end up with the same files twice, once per system. When both systems use the
same file system, one copy is enough:

- **Games:** install a game once, and keep the same saves on both sides.
- **Music:** sharing a whole music setup is complicated. But the heaviest part can be shared, such as my sample packs, and
  maybe my Traktor and rekordbox playlists too.
- **Settings:** some programs could read the same configuration on both systems. Not all of them can be set up that way.

It also suits me because I'm crazy about organisation. I like one subvolume per kind of thing: music, gaming, work. A
subvolume is like a folder that has its own snapshots. So each kind can have its own backups, and I can take one back
without touching the rest.

This is where I'm going, and a part of it is there. Linux can already read the Windows disk, and Windows shows Linux's
btrfs disks, read-only by default. [A drive that both systems can read and write](docs/features/shared-drive.md) already
works in virtual machines. I haven't tried sharing games or music programs on it yet.

### Bigger ideas

A shared file system also opens the door to wilder ideas, even if none of them exist yet.

What if a shared partition held one program with both a Linux and a Windows binary, reading the same config? One
piece of software, two OSes. Or what if WSL let me resume my Arch session from Windows, instead of rebooting for a
quick task? When I just need to focus, I stay on Linux.

There are limits, of course. Most companies will not take on the extra work to support Linux, though better gaming
support could change a lot. Still, I believe both can coexist. We need to try crazy things and push what software
can do. Who knows, we might end up with more control over our devices.

## What works, and what doesn't

**So far, all the apps I use every day work on my laptop,** such as Chrome, Discord, Voicemeeter and Notepad. Others
may work just as well, but there are many I haven't tried yet. If one doesn't work for you,
[tell me](CONTRIBUTING.md#report-a-bug-or-suggest-an-idea). One kind doesn't start on my laptop yet: Windows Terminal, and
apps packaged like it.

| State | What |
| --- | --- |
| **Works on my laptop** | My everyday apps, Windows Update, installing from a USB stick beside Linux and another Windows, starting from btrfs, Secure Boot with my own keys (in virtual machines, Windows now also sees that it is on), reading my Linux disks |
| **Works in virtual machines** | Snapshots in the boot menu, WSL 2 and Docker Desktop, hibernation, crash dumps, resizing `C:`, one drive that Windows and Linux both write |
| **Doesn't work yet** | Installing over an old Windows, Windows' own recovery screen, Windows Terminal on my laptop. I skip BitLocker and OneDrive for now |
| **Known bugs** | A few rare cases can lose new files, crash Windows, or make `C:` read-only until a restart. [Here they are](docs/roadmap.md#what-doesnt-work-yet) |
| **Not tested yet** | Games, a yearly Windows upgrade, a power cut on a real disk, my music programs on the laptop, and many other apps. The [roadmap](docs/roadmap.md#every-day) names the ones I tried |

### Speed

Deleting files is faster on btrfs, and most other things are slower. 100 % is the speed of NTFS, and a longer bar is better.

**On my laptop.** This is what you would notice:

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
- **Next:** faster small writes are planned, after [my own btrfs core](docs/roadmap.md#what-i-plan).

[All the numbers](tests/benchmark/README.md), the disks and how to measure your own computer are on their own page. The
[roadmap](docs/roadmap.md) has the full list of what works, what I plan, and what I skip and why.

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

The boot loader and the driver are written in C and C++, and the installer in Rust. I test them on a real Windows 11
in virtual machines. Some tests cut the power while Windows writes, then check that no saved file was lost. The
[docs](docs/README.md) explain each part in detail.

## How to use

These steps install Windows in a virtual machine on a Linux computer. The project holds no copy of Windows: the second
command downloads it from Microsoft, and you need your own licence for it.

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

The [usage guide](docs/guide.md#open-your-windows) shows how to open it and copy my snapshot tool into
it. Then take a snapshot before each risky change, from a terminal opened as administrator.

```bat
C:\wob-snapshot.exe "Before the update"
```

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
