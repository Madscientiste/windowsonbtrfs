# The btrfs driver

WinBtrfs 1.10 with our fixes. Windows uses it to read and write btrfs, including its own `C:` drive.

- **`patches/`:** our fixes, applied in the order of their numbers. [The status page](../docs/status.md)
  explains each bug.
- **`experimental/`:** changes that are not safe yet. Today, one that accepts file transactions, which
  Windows needs to install updates. It can't undo them.
- **`build.sh`:** downloads WinBtrfs, applies the patches and builds the driver in Docker.

`cargo wob build driver` writes `.lab/winbtrfs/btrfs.sys`. Then `lab/update-driver.sh VM` puts it in a
copy of a VM.
