# Removing the playground tools

These tools were installed for this project only, on 2026-12-26. Remove them once the
project is done. Add a line here each time the project installs something new.

## On the devbox (Ubuntu 22.04)

One `apt-get install --no-install-recommends` added these packages and their
dependencies, 27 in all. It upgraded nothing.

| Package | Why |
| --- | --- |
| `ovmf` | UEFI firmware for the VMs. |
| `swtpm` | Virtual TPM for the VMs. |
| `wimtools`, `cabextract` | Build the Windows ISOs. |
| `gcc-mingw-w64-x86-64`, `g++-mingw-w64-x86-64` | Build Quibble. |
| `cmake`, `ninja-build` | Build Quibble. |

QEMU, xorriso, mtools and jq were already there, and the homelab uses QEMU. Keep them.

To remove, first run the command with `-s`, which only shows what would go:

```sh
sudo apt-get purge --autoremove -s ovmf swtpm wimtools cabextract \
    gcc-mingw-w64-x86-64 g++-mingw-w64-x86-64 cmake ninja-build
```

`--autoremove` also takes any older package that nothing needs any more. Read the list,
then run it again without `-s`.

The project also downloaded two Docker images: `gcc:15` builds the converter, and
`debian:trixie` ran a few one-off tools. It made a third one, `lab-winbtrfs`, to build the
driver. `docker image rm gcc:15 debian:trixie lab-winbtrfs` removes them.

The ISOs, VMs and test runs are in `/home/projects/windows-on-btrfs/.lab`. That folder is
on another filesystem than the trash, so `agent-trash` refuses it. Delete it by hand.
Old test VMs wait in its `trash` subfolder.

## On the laptop (Arch)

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

### How to remove from the laptop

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
