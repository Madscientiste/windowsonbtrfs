# Removing the playground tools

These tools were installed on the laptop for this project only, on 2026-12-26. Remove
them once the project is done. Add a line here each time the project installs something
new.

## What was installed

| Package | How | Why |
| --- | --- | --- |
| `rustup` | pacman, explicit | Rust with the UEFI and Windows targets. It replaced Arch's `rust` package. |
| `mingw-w64-gcc` | pacman, explicit | Builds WinBtrfs and Quibble on Linux. |
| `mingw-w64-binutils`, `mingw-w64-crt`, `mingw-w64-headers`, `mingw-w64-winpthreads` | pacman, as dependencies | Pulled in by `mingw-w64-gcc`. |
| `wimlib` | pacman, explicit | Edits Windows install images. |
| `bazelisk` | pacman, explicit | Builds Rattle. |
| `ntfs2btrfs` 20260810-1 | AUR, built with `makepkg`, explicit | Converts NTFS to btrfs. |

Files outside pacman:

- **`~/.rustup`:** the Rust toolchains and targets, about 1.7 GB.
- **`~/.cache/bazelisk`:** the Bazel binary that bazelisk downloads.
- **`.lab/` in this repository:** the Windows ISOs, VM disks and test runs. Git ignores it.
  Expect tens of gigabytes.

Snapper snapshots around the installs: 940 and 941 for the pacman packages, 942 and 943
for ntfs2btrfs. Don't roll back to them, since that would also undo every other change made
since then. They are only a record of the state before.

## How to remove

Put Arch's `rust` back first. The `corrosion` package needs a Rust, and `rust` replaces
`rustup` in the same step:

```sh
sudo pacman -S --asdeps rust
```

Pacman asks whether to remove `rustup`: answer yes. Then remove the rest, with the
dependencies they pulled in:

```sh
sudo pacman -Rns mingw-w64-gcc wimlib bazelisk ntfs2btrfs
agent-trash add ~/.rustup ~/.cache/bazelisk ~/workdir/labs/windows-on-btrfs/.lab \
    --why "windows-on-btrfs playground is finished"
```

Check that nothing is left:

```sh
pacman -Q rustup mingw-w64-gcc mingw-w64-crt wimlib bazelisk ntfs2btrfs
```

Each line should say "was not found".
