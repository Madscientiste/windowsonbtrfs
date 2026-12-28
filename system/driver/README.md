# The btrfs driver

WinBtrfs 1.10 with our fixes. Windows uses it to read and write btrfs, including its own `C:` drive.

- **`patches/`:** our fixes, applied in the order of their numbers. [The status page](../../docs/status.md)
  explains each bug.
- **`experimental/`:** changes that are not safe yet. It is empty today.
- **`debug/refusals.patch`:** for test builds only. The driver writes every request it refuses to the
  serial port, with the name of the program that asked. It shows what Windows misses.
- **`src/`:** our own files, added to WinBtrfs. `name-policy.c` picks the name that a program hears when it
  asks for the file system. `txf.c` undoes cancelled file transactions, which Windows uses to install
  its parts. [This page](../../docs/transactions.md) explains them.
- **`ntfs-checks.toml`:** the Windows files that ask for that name, and what we answer. The driver's list
  and some lab tests are made from it. [This page](../../docs/ntfs-checks.md) explains it.
- **`ntfs-scan.py`:** scans a Windows image for the text "NTFS", and compares what it finds with `ntfs-checks.toml`.
- **`build.sh`:** downloads WinBtrfs, applies the patches and builds the driver in Docker.

`cargo wob build driver` writes `.lab/winbtrfs/btrfs.sys`. Then `tools/lab/update-driver.sh VM` puts it in a
copy of a VM.
