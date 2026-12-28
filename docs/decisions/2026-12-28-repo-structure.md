# How the repository is organized

Shaade agreed to this on 2026-12-28. The folders move after everything is merged into `main`.

## The folders

```text
README.md        what it is, how to start, map of the folders
AGENTS.md        short rules for agents
apps/            what a person runs
  wob/             the one command, for development
  installer/       the USB stick, with its screens in screens/
  resize/          grow or shrink the Windows partition
  recovery/        take a snapshot
system/          what runs under Windows
  driver/          btrfs driver, real source code
  bootloader/      boot loader and boot menu, real source code
crates/          Rust code that the apps share
  disk/            read disks and partitions
  events/          the messages the apps show
tools/           helpers used only while building
  lab/             test VMs
  converter/       NTFS to btrfs, for tests
tests/           one folder per test
docs/            only what covers several parts
```

- **One way only:** `apps` may use `crates`, never the other way around. Nothing we ship depends on `tools`
  or `tests`.
- **Docs near the code:** how the driver works goes in `system/driver/README.md`.
- **Big choices are written down** in `docs/decisions/`, one short page each.

## The choices behind it

- **Real source code, not patches:** the driver and the boot loader were patch files on other people's code.
  Patches can't be formatted or linted, and one fix could touch three of them. The original authors and licences
  stay. New versions from the original authors come in by hand.
- **Only `main`:** there is no staging or production, so a second long-lived branch would only add work. Changes
  come through a pull request with a fresh review.
- **No checks on GitHub for now:** `wob check` and a commit hook run on the developer's machine.
- **Quality rules live in `wob check`:** format and lint every language, run the tests that need no VM, a reason
  for each `unsafe` block, and a warning for files over about 400 lines.

## The order

1. Merge everything into `main`.
2. Move the folders without changing code.
3. Bring in the boot menu design, then replace the driver patches with real code, then the boot loader's.
4. Add `wob check` and the commit hook.
5. Write the docs on the final structure.
