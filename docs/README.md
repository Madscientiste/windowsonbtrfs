# The docs

Start with the [README](../README.md) of the project. These pages go further.

## Use it

- **[Usage guide](guide.md):** install, update, go back to a snapshot, resize `C:`, use Secure Boot, and
  what to do when Windows doesn't start.
- **[Roadmap](roadmap.md):** what works, what doesn't, what I plan, and what I skip.
- **[Instead of NTFS' tools](alternatives.md):** what to use when a tool such as `chkdsk` doesn't work on btrfs.
- **[A drive for Linux and Windows](features/shared-drive.md):** share one btrfs drive that both write.
- **[Hibernate with that drive](features/shared-drive-sleep.md):** let Linux close it before it hibernates.

## Work on it

- **[Contributing](../CONTRIBUTING.md):** how to send a change, and the rules for using AI.
- **[Test lab](../tools/lab/README.md):** make and run the Windows virtual machines.
- **[Tests](../tests/README.md):** how a test is made, and how to run one.
- **[Speed](../tests/benchmark/README.md):** the numbers against NTFS, and the computers they come from.
- **[Tools for the tests](../tests/planned-tools.md):** a proposal for the next `wob` commands, for less space and time.

## Where it goes

- **[Requirements](requirements.md):** what must work before I call it ready, and in which order.
- **[Architecture](architecture.md):** the plan for my own driver and boot loader, its order, and the way back.
- **[The details](architecture-details.md):** who owns what, and how the parts talk, for people who read or change the code.
- **[One home for each job](homes.md):** where each job of the driver belongs.

## How it works

- **[The driver](../system/driver/README.md)** and **[the boot loader](../system/bootloader/README.md):** the
  code of each one.
- **[Windows checks for "NTFS"](ntfs-checks.md):** the parts of Windows that ask for the file system's name.
- **[File transactions](../system/driver/transactions.md):** groups of file changes that all happen, or none does.
- **[Shared permissions](permissions.md):** what Windows and Linux each allow on the same file.
- **[Store apps](../system/driver/store-apps.md):** the marks that Windows keeps on checked files, the small change
  journal they need, and the driver's name.
- **[Secure Boot with your own keys](../system/driver/policy/README.md):** how Windows accepts a driver without Microsoft's
  signature.
- **[Signature checks](loader-signatures.md):** what the boot loader checks with Secure Boot on.
- **[The boot log](boot-log.md):** what the boot loader writes about each start, and how to read it.

## Where a new page goes

- **About one part:** in the README of its folder, or in a page beside it.
- **About several parts:** here, with a line in this list.
- **A feature that a person switches on:** in [`features/`](features/).
- **A big choice:** in the [architecture](architecture.md#what-i-chose-and-why), in a few sentences.

## The folders

```text
README.md        what it is, and how to start
AGENTS.md        short rules for agents
apps/            what a person runs
  wob/             the one command, for development
  installer/       the USB stick, with its screens in screens/
  resize/          grow or shrink the Windows partition
  recovery/        take, list, keep and delete snapshots
  manager/         WoB Manager, the window for these tools
  updater/         finds and installs new versions
  logs/            say how the last starts of Windows went
system/          what runs under Windows
  driver/          btrfs driver, real source code
  bootloader/      boot loader and boot menu, real source code
crates/          Rust code that the apps share
  disk/            read disks and partitions
  logs/            read the logs of Windows and of the boot loader
tools/           helpers used only while building
  wob              starts the one command of apps/wob
  cargo.sh         runs cargo, in Docker when this computer has no Rust
  dev.sh           finds dev of the real project, also in a fork
  lab/             test VMs
  converter/       NTFS to btrfs, for tests
  driver-update/   give an installed Windows another build of the driver, and take it back
  check/           checks the code before a commit
  release.sh       makes a release, only for the maintainer (release-files.sh builds its files)
tests/           one folder per test
docs/            only what covers several parts
  features/        features that a person switches on
```

**One way only:** `apps` may use `crates`, never the other way around. Nothing that a person installs depends on
`tools` or `tests`.
