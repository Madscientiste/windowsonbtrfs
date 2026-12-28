# The btrfs driver

Windows uses it to read and write btrfs, including its own `C:` drive. It started as WinBtrfs 1.10, by Mark
Harmstone, and our fixes from December 2026 are on top.

**Licence:** the whole driver, our changes included, is under the LGPL, version 3 or later. Its text is in
[LICENCE](LICENCE). It builds on the GPL, whose text is in [LICENCE.GPL](LICENCE.GPL).

**Fix numbers:** some pages say "former patch 41". Our first 44 fixes were numbered patch files, and
`git log --grep 'Former patch: 41'` finds the commit that replaced
number 41.

- **`src/`:** the driver. `git blame` on a line leads to the commit that says why it is there.
  - `treelog.c` logs safe writes and replays the log after a power cut.
  - `pagefile.c` keeps a map of the page file, and `sleep.c` protects the disk around a hibernation.
  - `name-policy.c` picks the name that a program hears when it asks for the file system.
  - `txf.c` undoes cancelled file transactions, which Windows uses to install its parts.
    [This page](../../docs/transactions.md) explains them.
  - `refusals.c` is for test builds with `DEFINE=LOG_REFUSALS`. The driver then writes each request that it
    refuses to the serial port, with the name of the program that asked. It shows what Windows misses.
- **`src/zstd/` and `src/zlib/`:** compression code from others, unchanged. Each has its own licence file.
  zstd can be used under two licences, and we use its BSD one.
- **`ntfs-checks.toml`:** the Windows files that ask for that name, and what we answer. The driver's list
  and some lab tests are made from it. [This page](../../docs/ntfs-checks.md) explains it.
- **`ntfs-scan.py`:** scans a Windows image for the text "NTFS", and compares what it finds with `ntfs-checks.toml`.
- **`build.sh`:** builds the driver in Docker.

`cargo wob build driver` writes `.lab/winbtrfs/btrfs.sys`. Then `tools/lab/update-driver.sh VM` puts it in a
copy of a VM.

A fix from a newer WinBtrfs does not come in by itself. Compare its changes since commit a064819 of
https://github.com/maharmstone/btrfs, and bring in what we want by hand, one commit per fix.
