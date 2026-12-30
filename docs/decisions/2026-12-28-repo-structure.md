# How the repository is organized

Why the folders are the way they are.

## The folders

```text
README.md        what it is, and how to start
AGENTS.md        short rules for agents
apps/            what a person runs
  wob/             the one command, for development
  installer/       the USB stick, with its screens in screens/
  resize/          grow or shrink the Windows partition
  recovery/        take a snapshot
system/          what runs under Windows
  driver/          btrfs driver, real source code
  bootloader/      boot loader and boot menu, real source code
crates/          Rust code that several parts share
  btrfs-format/    how btrfs looks on a disk, also for the driver
  disk/            read disks and partitions
tools/           helpers used only while building
  lab/             test VMs
  converter/       NTFS to btrfs, for tests
tests/           one folder per test
docs/            only what covers several parts
```

- **One way only:** `apps` and `system` may use `crates`, never the other way around. Nothing we ship depends on `tools`
  or `tests`.
- **Docs near the code:** how the driver works goes in `system/driver/README.md`.
- **Big choices are written down** in `docs/decisions/`, one short page each.

## The choices behind it

- **Real source code, not patches:** the driver and the boot loader were patch files on other people's code.
  Patches can't be formatted or linted, and one fix could touch three of them. The original authors and licences
  stay. New versions from the original authors come in by hand.
- **Only `main`:** there is no staging or production, so a second long-lived branch would only add work. Changes
  come through a pull request with a fresh review.
- **No checks on GitHub for now:** a command `wob check` and a commit hook will run on the developer's machine. Neither
  exists yet: see the [roadmap](../roadmap.md#bigger-projects).
