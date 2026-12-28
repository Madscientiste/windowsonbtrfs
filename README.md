# Windows on btrfs

Windows that starts from a btrfs disk and works as close to normal as possible. btrfs is the file
system many Linux computers use. It keeps snapshots, so a broken Windows can go back to a good state.

**It only runs in virtual machines today.** Don't put it on a real computer yet.
[docs/status.md](docs/status.md) says what works and what doesn't.

## The parts

- **`apps/`:** programs a person runs.
- **`system/`:** what runs under Windows.
- **`crates/`:** Rust code that the apps share.
- **`tools/`:** what the lab needs to build and test.

| Folder | What it is |
| --- | --- |
| [`apps/wob/`](apps/wob/README.md) | `wob`, the command that builds and tests everything |
| [`apps/installer/`](apps/installer/README.md) | A USB stick that installs Windows on btrfs |
| [`apps/resize/`](apps/resize/README.md) | `wob-resize`: grows or shrinks `C:` and its partition |
| [`apps/recovery/`](apps/recovery/README.md) | Takes snapshots from inside Windows |
| [`system/driver/`](system/driver/README.md) | The btrfs driver for Windows: WinBtrfs with our fixes |
| [`system/bootloader/`](system/bootloader/README.md) | Starts Windows from btrfs, with a menu: Quibble with our fixes |
| `crates/disk/` | Partition tables and btrfs superblocks, for the installer and `wob-resize` |
| [`tools/lab/`](tools/lab/README.md) | Makes and runs the Windows VMs |
| [`tools/converter/`](tools/converter/README.md) | Turns an NTFS disk into btrfs: Ntfs2btrfs with our fixes |
| [`tests/`](tests/README.md) | One folder per test |
| [`docs/`](docs/plan.md) | The plan, the status, the [decisions](docs/decisions/) and the research |

## Start

You need Linux with KVM, [Docker](https://docs.docker.com/get-docker/) and [Rust](https://rustup.rs).
The first command checks the rest, and says how to fix what is missing.

```sh
cargo wob setup
cargo wob build driver
cargo wob test
```

Then make the test VMs with the [lab guide](tools/lab/README.md). They need about 40 GB. A test runs on the
driver inside its VM. To test a driver you just built, first put it in a VM with `tools/lab/update-driver.sh`.

## Credits

The driver, the boot loader and the converter are by Mark Harmstone:
[WinBtrfs](https://github.com/maharmstone/btrfs), [Quibble](https://github.com/maharmstone/quibble) and
[Ntfs2btrfs](https://github.com/maharmstone/ntfs2btrfs). This repository only holds our changes to them.
