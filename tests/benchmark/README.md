# Speed

How fast Windows is on btrfs, against the same Windows on NTFS. [The test page](../README.md) says how to run the two
scripts in this folder.

## In a virtual machine

The same Windows 11 on NTFS and on btrfs, on the [server](#the-test-computers). Each number is the median of three
rounds of `test.sh`. The server was also doing other work, so they are only a rough guide.

| Test | NTFS | btrfs |
| --- | --- | --- |
| Power on to desktop | 32.9 s | 38.0 s |
| Write a big file | 1978 MB/s | 763 MB/s |
| Random 4 KB writes, one at a time | 10,099 per s | 4,008 per s |
| Random 4 KB writes, 32 at a time | 14,628 per s | 4,427 per s |
| Safe 4 KB writes, one at a time | 9,752 per s | 957 per s |
| Safe 4 KB writes, 32 at a time | 12,593 per s | 2,958 per s |
| Create 10,000 small files | 3.2 s | 25.7 s |
| Read 10,000 small files | 0.43 s | 5.5 s |
| Delete 10,000 small files | 0.8 s | 0.6 s |
| Copy the `Fonts` folder | 1.66 s | 0.23 s |
| List `System32` | 0.6 s | 0.3 s |

- **Safe small writes are the weak point.** A program that asks "is it on the disk?" after each small write waits
  about ten times longer.
- **Small files vary a lot.** On an older installation, the same driver created the 10,000 files in 10.6 seconds.

## On a real laptop

One measurement from 29 December 2026, on an NVMe SSD of 1 TB. Windows was about an hour old. Chrome and Discord were
open, and Windows Defender was on. Each number is the median of three rounds of
[`real-computer.ps1`](real-computer.ps1), and PowerShell started ten times.

| Test | btrfs |
| --- | --- |
| Create 2,000 files of 4 KB | 467 per s |
| Read them back | 481 per s |
| Delete them | 9,785 per s |
| Write a file of 512 MB, until it is on the disk | 263 MB/s |
| Read it back | 641 MB/s |
| Start PowerShell | 1.2 s |

- **Both reads may come from memory,** not from the disk.
- **There is no NTFS number from this laptop yet,** so nobody can say how much of this comes from btrfs. The driver is
  newer now, too.

## The test computers

Each virtual machine has 4 processors and 3 to 8 GB of memory.

| | Server | Laptop |
| --- | --- | --- |
| Used for | the results in virtual machines | the first experiments, and the real installation |
| Processor | Intel Core i5-13500, 14 cores | Intel Core Ultra 7 155H, 16 cores |
| Memory | 64 GB | 32 GB |
| Disk | NVMe, 512 GB | NVMe, 2 TB, and another of 1 TB for the real installation |
| System | Ubuntu 22.04, Linux 5.15 | Arch Linux |
| Virtual machines | QEMU 6.2 | QEMU |
