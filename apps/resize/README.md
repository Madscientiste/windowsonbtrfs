# wob-resize

Windows' own tools only grow or shrink NTFS and ReFS volumes. Disk Management, `diskpart` and
`Resize-Partition` refuse a btrfs `C:`. `wob-resize` does the same job for btrfs. It comes with WoB
Manager. Run it as administrator in the running Windows:

```bat
cd "C:\Program Files\Windows on btrfs"
.\wob-resize show C:
.\wob-resize grow C:
.\wob-resize shrink C: --size 64424509440
```

- **`show`:** prints the size of the file system, of its partition, and of the free space right
  behind the partition. It also prints the smallest size: a shrink below it can't work.
- **`grow`:** grows the partition into the free space right behind it, then the file system.
  `--size BYTES` stops earlier.
- **`shrink`:** the driver makes the file system smaller first, and moves the data that lies past the
  new end. This can take minutes. Only then does the partition shrink.
- **`--json`:** one JSON object per line, for other programs, like the installer.

Sizes are rounded down to whole MiB. The tool never moves another partition, and it checks that the
others are the same afterwards. It refuses a btrfs that spans several partitions, and a disk with an
old MBR table.

Before it changes the partition, the tool saves the old partition table in `C:\ProgramData\WindowsOnBtrfs`, and prints
the name of the file. `--copy-to D:\` keeps it on a USB stick instead, which is safer: a copy on the same disk helps
nobody when that disk doesn't start. `sgdisk --load-backup=FILE /dev/DISK` puts it back from a Linux.

[WoB Manager](../manager) has a button for `grow`, on its page Drives.

## How a grow stays safe

The partition grows first, and the file system only after that. So the file system always fits. After a power cut between
the two, Windows starts as before, and the new space is not used yet. The same `grow` then finishes it.

Windows can write a wrong partition table on a disk that Linux partitioned. The tool corrects it at once, and also at the
start of each `grow`, for when the power went off in between.

Only one `wob-resize` can change sizes at a time. A second one stops, and changes nothing.

## How a shrink stays safe

1. The tool refuses a size below the smallest size before it changes anything.
2. The driver moves the data and saves the new size. A power cut here leaves the partition as it
   was, so the file system always fits in it.
3. The tool reads the superblock, the first block of the btrfs, straight from the disk. It cuts the
   partition only when that block says the file system is no larger.

The smallest size is the data plus 1 GiB of room. Above it, a shrink can still fail when the data is
spread out. The driver then stops, and the sizes stay as they were.

The driver can't move a file that Windows writes as memory. These are the page file, the hibernation
file, and the files Windows keeps ready for a memory dump, such as `C:\DumpStack.log.tmp`. When one of
them lies past the new end, the shrink is refused. Turn them off first, and restart:

- **Page file:** System properties, Advanced, Performance settings, Virtual memory: no paging file.
- **Hibernation:** `powercfg /h off`.
- **Memory dumps:** System properties, Advanced, Startup and Recovery, Write debugging information: none.

Then delete `C:\DumpStack.log.tmp` if it is still there, and restart once more. Windows opens that old
log at the start, and the driver keeps its place until the next restart. `tests/resize` does all this.

Turn them on again after the shrink.

`build.sh` builds `wob-resize.exe`. The tests are `tests/resize`, `tests/resize-cut` and
`tests/grow-cut`.
