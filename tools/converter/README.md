# The converter

Ntfs2btrfs with my fixes. It turns an NTFS disk into btrfs in place, with all its files.

> [!WARNING]
> I don't recommend converting an existing Windows from NTFS to btrfs. It mostly works, but it may cause unknown
> issues or leave Windows in a bad state. The project uses it for tests.

- **`patches/`:** my fixes for files that came out damaged or slow.
- **`build.sh`:** downloads Ntfs2btrfs, applies the patches and builds it in Docker. `BUILD=NAME` in front keeps
  your build apart from the others.

`tools/lab/to-btrfs.sh` uses it to make a btrfs VM from an NTFS one. Give it the same `BUILD=NAME`.
