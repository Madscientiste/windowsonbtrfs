# Status

What works today, and what doesn't. What comes later is in the [roadmap](roadmap.md).

All of this was tested on Windows 11, in [virtual machines](#test-machines). Nothing was tried on a real computer yet.

## What works

**Install and start**

- **Installer:** a USB stick installs Windows 11 in the free space of a disk, beside a Linux or another Windows. Both
  still start. The copy takes about 8 minutes.
- **Boot menu:** it starts Windows or one of its snapshots. A "backup start" uses only our boot loader, for when the
  normal start fails.
- **Secure Boot:** Windows starts with it on, with your own keys. The [guide](guide.md#use-secure-boot) says how.
- **Memory integrity and Hyper-V:** both run in the normal start.
- **NVMe and SATA disks:** Windows starts from both.

**Keep your files safe**

- **Snapshots:** a broken Windows starts again from an older state.
- **Power cuts:** no write that Windows had called safe was lost in 20 cuts of the VM. The same holds for 36 harder
  cuts, which also lose what the disk still had in its own memory.
- **A disk that stops answering:** programs wait for up to a minute, then `C:` becomes read-only. When the disk can't
  confirm that it kept what it was sent, that happens at once.
- **A damaged index:** btrfs keeps two copies of its index, and Windows starts when the first one is damaged. On a SATA
  SSD, there is only one copy. A file's own data always has only one.
- **A full disk:** Windows says so when about 1.3 GB is left, keeps the older files, and works again after a delete.
- **Hibernation:** Windows goes on where it was. If Linux changed the Windows disk in between, Windows starts fresh.
- **File transactions:** these are groups of file changes that all happen, or none does. A cancelled one is undone, also
  after a power cut.

**Daily use**

- **Windows Update:** the December 2026 update (KB5143899) installs.
- **Programs:** Chrome, VS Code, VLC and FL Studio.
- **WSL 2 and Docker Desktop:** Ubuntu and Docker run, and their files are whole after two restarts.
- **Windows' own parts:** built-in apps such as Notepad, Windows Search, and optional features such as Telnet.
- **Low memory:** Windows works through a long shortage, with its page file on btrfs.
- **Resizing `C:`:** [`wob-resize`](../apps/resize/README.md) shrinks and grows it.

**Share with Linux**

- **Linux disks in Windows:** they show as a drive, read-only. A btrfs on two partitions works too.
- **One drive that both write:** also while one of them hibernates. [This page](shared-drive.md) says how.
- **Permissions:** a private file of Linux stays private in Windows. [This page](permissions.md) has the rules.
- **The Windows disk in Linux:** Linux reads and writes it, and finds the last safe writes after a power cut.

## What doesn't work

**Install and start**

- **Windows 10:** it doesn't start.
- **The installer's screens:** they only install into free space. They can't delete an old Windows or load a driver.
- **Secure Boot during the installation:** it must be off. Turn it on before Windows starts for the first time.
- **Windows' own recovery screen:** the installer doesn't set it up.

**Windows features**

- **NTFS-only features:** the change journal, shadow copies, NTFS compression, file encryption (EFS) and `chkdsk`.
  [This page](alternatives.md) says what to use instead.
- **Resizing with Windows' own tools:** use `wob-resize`.
- **Crash dumps:** when Windows crashes, it can't save its memory for later study.
- **Hiding a file transaction:** other programs see the changes before the whole group is confirmed.
- **Tasks from before Windows Vista:** the part that reads their old format doesn't start. Normal scheduled tasks work.
- **Long names:** a name can have 255 bytes. That is about 85 Japanese characters, against 255 on NTFS.
- **A warning when `C:` becomes read-only:** programs get an error, but Windows shows no message. A restart ends it.

**Programs**

- **Docker Desktop, right after its installation:** when the network doesn't answer, its service can be too late at the
  second start. Later starts work.
- **Windows Defender:** it used three times more processor time than on NTFS in one measured start. We don't know why.

**Linux disks in Windows**

- **USB and hot-plug disks:** Windows shows no drive for a btrfs on two partitions there.
- **After a crash of Linux:** Windows doesn't show the last files that Linux saved, until Linux has started once.
- **Names that Windows refuses:** a file named `a:b` or `what?` shows in its folder, but doesn't open. When a
  folder holds both `README` and `Readme`, Windows opens only the first.
- **Files open during hibernation:** if Linux changed one, open it again. A program that maps such a file into its
  memory after waking up can still see old parts of it.

## Not tested yet

- A real computer.
- A yearly Windows version upgrade.
- Installing an app from the Microsoft Store.
- A power cut on a real disk.
- The light sleep of recent laptops (Modern Standby).
- A Linux btrfs on a single partition of a USB disk.

## Speed

The same Windows 11 on NTFS and on btrfs, on the [server](#test-machines). Each number is the median of three rounds
of `tests/benchmark/test.sh`. The server was also doing other work, so they are only a rough guide.

| Test | NTFS | btrfs |
| --- | --- | --- |
| Power on to desktop | 32.9 s | 38.0 s |
| Write a big file | 1978 MB/s | 763 MB/s |
| Random 4 KB writes, one at a time | 10,099 per s | 4,008 per s |
| Random 4 KB writes, 32 at a time | 14,628 per s | 4,427 per s |
| Safe 4 KB writes, one at a time | 9,752 per s | 957 per s |
| Safe 4 KB writes, 32 at a time | 12,593 per s | 2,958 per s |
| Create 10,000 small files | 3.2 s | 25.7 s |
| Read 10,000 small files | 0.4 s | 5.5 s |
| Delete 10,000 small files | 0.8 s | 0.6 s |
| Copy the `Fonts` folder | 1.7 s | 0.2 s |
| List `System32` | 0.6 s | 0.3 s |

- **Safe small writes are the weak point.** A program that asks "is it on the disk?" after each small write waits
  about ten times longer.
- **Small files vary a lot.** On an older installation, the same driver created the 10,000 files in 10.6 seconds.

## Test machines

Windows always ran in a virtual machine on one of these two computers. Each virtual machine has 4 processors and 3 to
8 GB of memory.

| | Server | Laptop |
| --- | --- | --- |
| Used for | all the results on this page | the first experiments |
| Processor | Intel Core i5-13500, 14 cores | Intel Core Ultra 7 155H, 16 cores |
| Memory | 64 GB | 32 GB |
| Disk | Samsung PM9A1 NVMe, 512 GB | Samsung 990 EVO Plus NVMe, 2 TB |
| System | Ubuntu 22.04, Linux 5.15 | Arch Linux |
| Virtual machines | QEMU 6.2 | QEMU |
