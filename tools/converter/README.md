# The converter

Ntfs2btrfs with our fixes. It turns an NTFS disk into btrfs in place, with all its files.

- **`patches/`:** our fixes for files that came out damaged or slow.
- **`build.sh`:** downloads Ntfs2btrfs, applies the patches and builds it in Docker.

`tools/lab/to-btrfs.sh` uses it to make a btrfs VM from an NTFS one.
