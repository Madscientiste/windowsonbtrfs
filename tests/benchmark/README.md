# Speed

How fast Windows is on btrfs, against Windows on NTFS. The numbers come from two kinds of computers, and each has its own part:

- **[A real laptop](#on-a-real-laptop):** Windows runs straight on the computer and its disk. This is what you would notice.
- **[A virtual machine](#in-a-virtual-machine)** on a server: every version runs there before its release. It compares
  versions, and says little about a real disk.

Never compare a number of one part with a number of the other. They come from another computer, another disk and another script.

To draw the two charts again, change the numbers in [`results.toml`](results.toml) and run `tests/benchmark/chart.py`.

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
- **It warns** when the two ran on different disks, or when only one was plugged in or had memory integrity on. Each of these
  changes the speed a lot.
- **The file holds** the version of Windows on btrfs or "NTFS", the model of the disk, the date and the build of Windows. It
  also holds those two states and the numbers. It has no name of the computer or its user, and no serial number.

## On a real laptop

The disk is a Crucial P3 Plus 1 TB (NVMe), for both systems. 100 % is the speed of NTFS, and a longer bar is better:

<img src="../../docs/images/speed-laptop.svg" width="700" alt="Speed of btrfs on a real laptop, in percent of NTFS: delete small files 291, create small files 61, write a big file 55, safe small writes 48, read small files 28, read a big file 25">

The chart shows version 0.4.0. Both systems had memory integrity on, a protection of Windows that slows some things down.

### Version 0.3.0 against NTFS

Two runs of [`real-computer.ps1`](real-computer.ps1) on each system, on 31 December 2026, with driver 0.3.0. Both systems
are Windows 11 on the same disk. The laptop was plugged in, and Windows Defender was on.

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

### Version 0.4.0, with memory integrity on

The same btrfs system, later that day. Its driver has the same code as 0.3.0. Two runs again, plugged in:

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

### An older driver

The same laptop, on 29 December. Windows was about an hour old, memory integrity was on, and Chrome and
Discord were open:

| Test | Older driver | Driver 0.3.0 |
| --- | --- | --- |
| Create 2,000 files of 4 KB | 467 per s | 1,821 per s |
| Read them back | 481 per s | 6,380 per s |
| Delete them | 9,785 per s | 33,589 per s |
| Write a file of 512 MB, until it is on the disk | 263 MB/s | 814 MB/s |
| Read it back | 641 MB/s | 1,338 MB/s |

The new numbers are the average of the two runs above. A part of the difference can come from memory integrity and the
open programs, not from the driver.

## In a virtual machine

The server has a Samsung PM9A1 512 GB (NVMe). 100 % is the speed of NTFS, and a longer bar is better:

<img src="../../docs/images/speed-virtual.svg" width="700" alt="Speed of btrfs in a virtual machine, in percent of NTFS: delete small files 124, create small files 26, write a big file 43, safe small writes 8, read small files 6, power on to desktop 90">

What Windows writes stays in the memory of the server, and never reaches that disk. So a write here costs almost nothing, and
the extra work of btrfs shows much more than on a real disk.

The average of two rounds of `test.sh`, on 1 January 2027, with nothing else running but the other services of the server:

| Test | NTFS | btrfs, 0.4.0 | btrfs, 0.5.0 |
| --- | --- | --- | --- |
| Power on to desktop | 40.4 s | 47.9 s | 45.0 s |
| Write a big file | 1,801 MB/s | 743 MB/s | 774 MB/s |
| Random 4 KB writes, one at a time | 9,293 per s | 2,384 per s | 2,501 per s |
| Random 4 KB writes, 32 at a time | 12,436 per s | 2,206 per s | 2,349 per s |
| Safe 4 KB writes, one at a time | 8,932 per s | 698 per s | 713 per s |
| Safe 4 KB writes, 32 at a time | 12,359 per s | 1,795 per s | 2,684 per s |
| Create 10,000 small files | 3.1 s | 12.9 s | 11.7 s |
| Read 10,000 small files | 0.44 s | 9.2 s | 7.1 s |
| Delete 10,000 small files | 0.85 s | 0.88 s | 0.68 s |
| Copy the `Fonts` folder | 1.73 s | 0.28 s | 0.30 s |
| List `System32` | 0.45 s | 0.46 s | 0.32 s |

- **Safe small writes are the weak point.** A program that asks "is it on the disk?" after each small write waits
  about 12 times longer.
- **The two rounds can differ a lot.** Random writes, 32 at a time, went from 404 to 4,293 per second with the same driver.
- **Reads of big files and random reads are left out.** On btrfs they came from memory, so they say nothing about the disk.

## The test computers

| | Laptop | Virtual machine |
| --- | --- | --- |
| Windows runs | straight on the computer | in QEMU 6.2 with KVM, on a server with Ubuntu 22.04 and Linux 5.15 |
| Model | Lenovo Yoga Pro 7 | |
| Processor | Intel Core Ultra 7 155H, 16 cores | 4 processors, of the server's Intel Core i5-13500 with 14 cores |
| Memory | 32 GB | 6 GB, of the server's 64 GB. Other tests use 3 to 8 GB |
| Disk | Crucial P3 Plus 1 TB, NVMe | a file on the server's Samsung PM9A1 512 GB, NVMe. Windows sees a SATA disk. What it writes stays in memory |
| Windows | Windows 11, build 26300 | Windows 11, build 26300 |

The first experiments ran on the same laptop, in virtual machines on another NVMe disk of 2 TB, under Arch Linux.
