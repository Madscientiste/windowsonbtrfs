# Speed

How fast Windows is on btrfs, against the same Windows on NTFS. [The test page](../README.md) says how to run the two
scripts in this folder.

## Measure your computer

This needs only Windows. Put [`real-computer.ps1`](real-computer.ps1) and [`compare.ps1`](compare.ps1) in one folder on the
disk that you want to measure. Plug the computer in, close big programs, and wait some minutes after a start of Windows.
Then run this in a terminal in that folder:

```bat
powershell -ExecutionPolicy Bypass -File real-computer.ps1
```

It takes about a minute, and saves the numbers in a file such as `speed 2026-12-31 21.14.05.json`. Do this after each update,
and keep the files. Then compare an old one with a new one:

```bat
powershell -ExecutionPolicy Bypass -File compare.ps1 "speed 2026-12-31 21.14.05.json" "speed 2027-01-20 18.30.12.json"
```

- **Two numbers for reading a big file:** `read 512 MB` may come from the memory of Windows, because the file was just
  written. `read 512 MB from the disk` goes past that memory. Files from before 2027 have only the first one.
- **It marks** each number that is more than 10 percent slower with `SLOWER`. Two runs without any change can differ too,
  so run the new one once more before you believe it.
- **It warns** when only one of the two was plugged in, or had memory integrity on. Both change the speed a lot.
- **The file holds** the version of Windows on btrfs or "NTFS", the date, those two states, the build of Windows and the
  numbers. It has no name of the computer or its user, and nothing about the disk.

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

Two runs of [`real-computer.ps1`](real-computer.ps1) on each system, on 31 December 2026, with driver 0.3.0. Both systems
are Windows 11 on the same NVMe SSD of 1 TB. The laptop was plugged in, and Windows Defender was on.

| Test | NTFS | btrfs |
| --- | --- | --- |
| Create 2,000 files of 4 KB | 2,452 and 2,787 per s | 1,792 and 1,850 per s |
| Read them back | 17,681 and 18,627 per s | 6,487 and 6,272 per s |
| Delete them | 9,006 and 11,170 per s | 33,731 and 33,447 per s |
| Write a file of 512 MB, until it is on the disk | 1,535 and 1,687 MB/s | 806 and 821 MB/s |
| Read it back | 4,959 and 5,329 MB/s | 1,333 and 1,342 MB/s |
| Safe 4 KB writes, one at a time | 455 and 452 per s | 212 and 215 per s |
| Start `cmd` | 23 and 19 ms | 16 and 16 ms |
| Start PowerShell | 670 and 560 ms | 175 and 158 ms |

- **The two systems are not equal.** The NTFS one is an older installation with many programs, and memory integrity ran on
  it. That is a protection of Windows that slows some things down. So the last two lines say little about btrfs.
- **Both reads may come from memory,** not from the disk.
- **The power cable matters.** On battery, btrfs created 1,166 and 1,509 files per second, and PowerShell took about
  300 ms.

The same btrfs system with memory integrity on, later that day. This is version 0.4.0, and its driver has the same code
as 0.3.0. Two runs again, plugged in:

| Test | Memory integrity off | Memory integrity on |
| --- | --- | --- |
| Create 2,000 files of 4 KB | 1,792 and 1,850 per s | 1,598 and 1,604 per s |
| Read them back | 6,487 and 6,272 per s | 5,082 and 4,904 per s |
| Delete them | 33,731 and 33,447 per s | 27,629 and 31,101 per s |
| Write a file of 512 MB, until it is on the disk | 806 and 821 MB/s | 905 and 867 MB/s |
| Read it back | 1,333 and 1,342 MB/s | 1,305 and 1,303 MB/s |
| Safe 4 KB writes, one at a time | 212 and 215 per s | 219 and 219 per s |
| Start `cmd` | 16 and 16 ms | 19 and 20 ms |
| Start PowerShell | 175 and 158 ms | 175 and 167 ms |

**With memory integrity, small files are 10 to 25 percent slower.** Big files and safe writes are about the same.

The same laptop with an older driver, on 29 December. Windows was about an hour old, memory integrity was on, and Chrome
and Discord were open:

| Test | Older driver | Driver 0.3.0 |
| --- | --- | --- |
| Create 2,000 files of 4 KB | 467 per s | 1,821 per s |
| Read them back | 481 per s | 6,380 per s |
| Delete them | 9,785 per s | 33,589 per s |
| Write a file of 512 MB, until it is on the disk | 263 MB/s | 814 MB/s |
| Read it back | 641 MB/s | 1,338 MB/s |

The new numbers are the average of the two runs above. A part of the difference can come from memory integrity and the
open programs, not from the driver.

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
