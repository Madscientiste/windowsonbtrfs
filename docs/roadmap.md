# Roadmap

What works, what is broken, what I plan, and what I skip for now, with the reasons. This is an early project: I run it
on one real laptop, and everything else was tested in virtual machines.

- **[What works](#what-works)**
- **[What doesn't work yet](#what-doesnt-work-yet)**
- **[What I plan](#what-i-plan)**
- **[What I skip for now](#what-i-skip-for-now)**
- **[Not tested yet](#not-tested-yet)**

## What works

"VM" means that it worked in a virtual machine, mostly in a [test](../tests/README.md) that anyone can repeat.
"Laptop" means that I saw it on my own laptop, which starts Windows 11 from btrfs since 29 December 2026. "Not yet"
means that I have not seen it there.

### Install and start

| Feature | VM | Laptop | Good to know |
| --- | --- | --- | --- |
| Install from a USB stick, beside a Linux or another Windows | yes | yes | Only into free space. All systems still start. The copy takes about 8 minutes. The [guide](guide.md#install) has the steps |
| Boot menu, with Windows and its snapshots | yes | yes | |
| "Backup start", when the normal start fails | yes | yes | It uses only my boot loader. My laptop started this way with Secure Boot on, before version 0.4.0 |
| Secure Boot, with your own keys | yes | yes | Off during the installation. [How to switch it on](guide.md#use-secure-boot) |
| Memory integrity and Hyper-V | yes | yes, memory integrity | With Secure Boot on, `wob-update hypervisor on` [turns them on](guide.md#use-secure-boot). [Small files are 10 to 25 percent slower](../tests/benchmark/README.md#on-a-real-laptop) with memory integrity |
| NVMe and SATA disks | yes | NVMe | |

### Keep your files safe

| Feature | VM | Laptop | Good to know |
| --- | --- | --- | --- |
| Go back to a snapshot | yes | yes | A broken Windows starts again from an older state |
| Take, delete and keep snapshots in a window | yes | taking them, also each day | [WoB Manager](../apps/manager/README.md). It can also keep one of each week and month. The installer puts it on `C:` |
| Keep saved files after a power cut | yes | not yet | Nothing that Windows had called safe was lost in 20 cuts, and in 36 harder ones |
| Survive a disk that stops answering | yes | not yet | Programs wait for up to a minute, then `C:` becomes read-only. That happens at once when the disk can't confirm what it kept |
| Start with a damaged index | yes | not yet | btrfs keeps two copies of its index, but only one on a SATA SSD. Your files have one copy |
| Survive a full disk | yes | not yet | Windows says so when about 1.3 GB is left, keeps the older files, and works again after a delete |
| Sleep (Modern Standby) | not tested | yes | |
| Hibernation | yes | yes | If Linux changed the disk in between, Windows starts fresh. Sometimes Windows freezes when it wakes up |
| Crash dumps | yes | not yet | After a blue screen, Windows keeps a part of its memory in a file for later study |
| [File transactions](../system/driver/transactions.md) | yes | not yet | Groups of file changes that all happen, or none does, also after a power cut. Windows installs its parts with them |

### Every day

| Feature | VM | Laptop | Good to know |
| --- | --- | --- | --- |
| Programs | Chrome, VS Code, VLC, FL Studio | Edge, Chrome, Discord, Voicemeeter, T3 Code | All the apps I use every day work so far. Many others are not tested |
| Search in the taskbar | yes | yes | |
| Notepad, Calculator and the Store | yes | Notepad | |
| Packaged desktop apps, such as Windows Terminal | yes | yes, after a repair | They work in a new installation. On an older one, they may not start until you repair it by hand |
| Optional features of Windows, such as Telnet | yes | yes, Hyper-V and WSL | |
| Windows Defender finds a virus | yes | not yet | It is slower than on NTFS, see below |
| Windows Update | yes | yes | The update of December 2026, KB5143899. My laptop also got 50 driver updates |
| WSL 2 and Docker Desktop | yes | yes, they start | In a virtual machine, their files are whole after two restarts |
| Work with too little memory | yes | not yet | Windows works through a long shortage, with its page file on btrfs |
| Resize `C:` | yes | yes, from Linux | In Windows, with [`wob-resize`](../apps/resize/README.md), which comes with WoB Manager, not with Windows' own tools. My laptop's `C:` grew to 511 GiB |
| Find out why a start failed | yes | not yet | [`wob-logs`](../apps/logs/README.md) says it in one sentence, in Windows or from Linux. WoB Manager shows it on its page Help |

### Share with Linux

| Feature | VM | Laptop | Good to know |
| --- | --- | --- | --- |
| Linux disks show in Windows, read-only | yes | yes | A btrfs on two partitions works too |
| [One drive that both systems write](features/shared-drive.md) | yes | not yet | I wanted this one for my work and my music |
| [Permissions](permissions.md) | yes | not yet | A private file of Linux stays private in Windows |
| Linux reads and writes the Windows disk | yes | not yet | After a power cut, it also finds the last safe writes |

## What doesn't work yet

**Bugs that can hurt**

- **No warning when `C:` becomes read-only:** programs get an error, but Windows shows no message.
  Only WoB Manager says it, when you open it.

**Install and start**

- **The installer only uses free space.** It can't delete an old Windows or load a driver.
- **Windows' own recovery screen:** the installer doesn't set it up.
- **Programs that ask if Secure Boot is on:** some anti-cheat programs of games ask this. When my own loader starts a
  Windows older than 26100.8521, they hear "unsupported". Riot's Vanguard runs on my laptop, where Microsoft's
  boot loader starts Windows. It shows a green check for Secure Boot, the security chip and memory integrity.

**Windows features**

- **Resizing with Windows' own tools:** use `wob-resize`.
- **Finding the partition of `C:`:** `Get-Partition -DriveLetter C` finds nothing, so a tool that asks Windows this way
  can't work with that partition. I don't know the cause yet.
- **Old scheduled tasks:** the part that reads the format from before Windows Vista doesn't start. Normal tasks work.
- **Long names:** a name can have 255 bytes. That is about 85 Japanese characters, against 255 on NTFS.
- **The Recycle Bin of a new account:** Windows says that it is corrupted. The files in it are fine.
- **Docker Desktop, right after its installation:** without an answer from the network, its service can be too late at
  the second start. Later starts work.
- **Windows Defender:** it used three times more processor time than on NTFS in one measured start. I don't know why.

**Linux disks in Windows**

- **USB and hot-plug disks:** Windows shows no drive for a btrfs on two partitions there.
- **After a crash of Linux:** Windows doesn't show the last files that Linux saved, until Linux has started once.
- **Names that Windows refuses:** a file named `a:b` or `what?` shows in its folder, but doesn't open. When a folder
  holds both `README` and `Readme`, Windows opens only the first.
- **Moving between two subvolumes:** Windows copies the files and deletes the old ones, as between two drives. So it takes
  longer than a move inside one subvolume.
- **Files that were open during hibernation:** if Linux changed one, open it again. A program that maps such a file
  into its memory after waking up can still see old parts of it.

**Speed:** on my laptop, small safe writes are 2 times slower than on NTFS, big files 2 to 4 times, and small files 1.6 to 4
times. Deleting files is faster. In a virtual machine on a server, small safe writes are 12 times slower. [The numbers](../tests/benchmark/README.md).

## What I plan

The [requirements](requirements.md) say what must work before I call this ready, and in which order.

- **My own btrfs core in Rust:** one piece of code for the driver, the boot loader and the tools. Today btrfs is
  written four times. The [architecture](architecture.md) has the plan.
- **A small background program:** it warns you when `C:` becomes read-only or when a drive gets worse. The driver
  already counts the errors of each drive, but [a driver can't show a message](architecture.md#what-i-chose-and-why).
- **A snapshot before a new driver:** by itself. The [daily one](guide.md#take-a-snapshot) is there already.
- **Faster small writes:** after the core, because every speed trick in the old code would be written twice.
- **Snapshots on another disk or in the cloud:** snapshots on the same disk are lost with it. This needs its own
  design first.
- **Notice a hibernated Linux:** Windows should then keep a shared drive read-only. Until then,
  [Linux protects itself](features/shared-drive.md#when-linux-hibernates).
- **More real computers:** one laptop is not enough to know what breaks.
- **Faster tests:** [the tools I have in mind](../tests/planned-tools.md).
- **One command that checks the code,** `wob check`. It will also [keep each job in its
  home](homes.md#how-it-stays-that-way).

## What I skip for now

My rule: it stays a btrfs. I add an NTFS feature only when Windows or a program doesn't work without it, and then in its
smallest honest form. For example, Store apps ask the change journal three questions about each file. The driver answers
those, and keeps no records.

| Skipped | Why |
| --- | --- |
| Full change journal, a record of each change | Search tools such as Everything and Windows Search read it. Without it, they scan the disk. I may reconsider |
| Hidden file transactions | On NTFS, other programs see the changes only at the end. That needs a second view of every folder, which is [a much bigger design](../system/driver/transactions.md#what-stage-4-would-add) |
| System Restore and shadow copies | A snapshot in the boot menu [does this job](alternatives.md) |
| `chkdsk`, NTFS compression, file encryption (EFS) | They work on NTFS' own structures. [What to use instead](alternatives.md) |
| BitLocker | Disk encryption comes last, when the rest is stable |
| OneDrive | It only accepts file systems that it knows, and [claiming to be one of them is dangerous](ntfs-checks.md#the-danger-of-claiming-it) |
| Windows 10 | It doesn't start, and this project is for Windows 11 |
| A signature from Microsoft | Your own Secure Boot keys work today |
| Some btrfs features, once my own core is in: RAID5 and RAID6 writes, sending a snapshot, a full balance, adding and removing disks | Linux can do all of these, and [btrfs itself](https://btrfs.readthedocs.io/en/latest/Status.html) calls RAID5 and RAID6 unstable. Today's driver still has them |

## Not tested yet

- Most games. I played one that uses Riot's Vanguard.
- A yearly Windows version upgrade.
- Installing a new app from the Microsoft Store. Its updates of the built-in apps work.
- A power cut on a real disk.
- A Linux btrfs on a single partition of a USB disk.
