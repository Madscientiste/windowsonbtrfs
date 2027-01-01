# The btrfs driver

Windows uses it to read and write btrfs, including its own `C:` drive. It started as WinBtrfs 1.10, by Mark
Harmstone, and my fixes from December 2026 are on top.

**Licence:** the whole driver, my changes included, is under the LGPL, version 3 or later. Its text is in
[LICENCE](LICENCE). It builds on the GPL, whose text is in [LICENCE.GPL](LICENCE.GPL).

**Fix numbers:** some pages say "former patch 41". My first 44 fixes were numbered patch files, and
`git log --grep 'Former patch: 41'` finds the commit that replaced it.

## Where things are

`git blame` on a line leads to the commit that says why it is there. For the time before the folders, use
`git log --follow FILE`.

**`src/start/`:** how the driver starts, and how Windows starts, sleeps and wakes on btrfs.

- `btrfs.c`: starts the driver, mounts a disk, and passes each request on.
- `boot.c`: finds the disk and the snapshot that Windows starts from.
- `registry.c`: reads the driver's settings.
- `sleep.c`: protects the disk around a hibernation. `sleepnote.c` tells the boot loader how the disk was before it,
  and says if Windows may write [crash dumps](../../tools/lab/README.md#crash-dumps).

**`src/files/`:** what programs do with files.

- `create.c` opens files and makes new ones. `read.c` and `write.c` move their data.
- `fileinfo.c`: sizes, dates, renames and deletes. `dirctrl.c` lists folders. As in Linux, a file or folder can't move to
  another subvolume. The driver answers as for another disk, and programs then copy.
- `cache.c` and `fastio.c`: work with Windows' file cache, and short ways for common requests.
  A closed file stays in memory until Windows needs the room, or until someone locks or removes the disk.
- `security.c`: who may do what. `linux-rules.c`: the same for files that only have Linux's permissions.
  [This page](../../docs/permissions.md) explains the rules.
- `reparse.c` and `fsrtl.c`: links.
- `worker-thread.c`: reads and writes that wait on another thread, so the program can go on.
- `pagefile.c`: a map of the page file.
- `kernel-marks.c`: the `$KERNEL.` marks that code integrity and the app service set on a file. Windows
  trusts them, so only the kernel sets one, and a change of the data drops it. [This page](store-apps.md) explains them.
- `txf.c`: undoes cancelled file transactions, which Windows uses to install its parts.
  [This page](transactions.md) explains them.

**`src/disk/`:** how btrfs keeps the data on the disk.

- `flushthread.c`: saves the changes. `retry.c`: sends a failed write again.
  `treelog.c`: logs safe writes, and replays the log after a power cut.
- `treefuncs.c`: finds and changes items in the index. `extent-tree.c`: tracks which file uses which space.
- `free-space.c`: keeps the map of free space. `balance.c`: moves data, for example to shrink a disk.
- `compress.c`: compression. `scrub.c`: checks all data. `send.c`: writes a snapshot as a stream.
- `calcthread.c`: runs checksums and compression on several threads.
- `checksums/`: checksums, and the sums for disks in RAID.

**`src/windows/`:** what Windows expects from a disk.

- `name-policy.c`: picks the name that a program hears when it asks for the file system.
- `fsctl.c` and `devctrl.c`: special requests, to a file or to the disk.
- `usn.c`: the few requests of the change journal that the app service needs, without keeping records.
- `search.c`, `volume.c` and `pnp.c`: notice disks that come and go, and show them to Windows.
- `refusals.c`: only for test builds with `DEFINE=LOG_REFUSALS`. The driver then writes each request that it
  refuses to the serial port, with the name of the program that asked. It shows what Windows misses.
- `setup/`: WinBtrfs' setup files, and the version text inside the driver. My own driver needs no setup file.

**In `src/` itself:** `btrfs_drv.h` is shared by every file. `btrfs.h` is the format on the disk, and
`btrfsioctl.h` lists the requests that only btrfs has.

**Not built here yet:** these parts of WinBtrfs.

- `src/mkbtrfs/` and `src/ubtrfs/` format a disk. The installer uses WinBtrfs' ready-made copies of them.
- `src/shellext/` adds btrfs actions to Explorer's menus. The installer copies it, but does not switch it on.
- `src/tests/` is WinBtrfs' own test program.

**`libs/`:** zstd and zlib, compression code from others, unchanged. Each has its own licence file. zstd can be
used under two licences, and I use its BSD one. `zstd-shim.h` keeps zstd
away from the C library, which a driver does not have.

**Beside them:**

- **`ntfs-checks.toml`:** the Windows files that ask for that name, and what the driver answers. The driver's list
  and some lab tests are made from it. [This page](../../docs/ntfs-checks.md) explains it.
- **`ntfs-scan.py`:** scans a Windows image for the text "NTFS", and compares what it finds with `ntfs-checks.toml`.
- **`build.sh`:** builds the driver in Docker.

`tools/wob build driver` writes `.lab/winbtrfs/btrfs.sys`. Then `tools/lab/update-driver.sh VM` puts it in a
copy of a VM.

`BUILD=NAME` in front of both commands keeps your build apart from the others, and calls the copy `VM-NAME`. The second
one also needs the boot loader, built with the same name.

A fix from a newer WinBtrfs does not come in by itself. Compare its changes since commit a064819 of
https://github.com/maharmstone/btrfs, and bring in each useful fix by hand, one commit per fix.
