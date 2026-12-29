# Rules for agents

Read [CONTRIBUTING.md](CONTRIBUTING.md) first. It lists the AI models that may write a pull request. If yours is not listed,
say so before you write code.

Then read only what your task needs:

- **Driver or boot loader:** the README of [the driver](system/driver/README.md) or of
  [the boot loader](system/bootloader/README.md), then [the test layers](tests/README.md#the-layers).
- **Installer:** [its README](apps/installer/README.md). Its tests are `install` and `install-laptop`.
- **Another tool:** the README in its folder. [This page](docs/decisions/2026-12-28-repo-structure.md#the-folders) shows
  all the folders.
- **A test:** [the test page](tests/README.md).
- **Docs only:** [where a page goes](docs/README.md#where-a-new-page-goes). It needs no virtual machine (VM) and no new
  test.

[The status page](docs/status.md) says what works today.

## Tests

- **Virtual disks only:** never write to a real disk.
- **Test your own build:** `cargo wob test` uses the VM `win11-btrfs`, which holds an older driver and boot loader. So put
  your build in a VM first, and name it: `cargo wob test boot --vm win11-btrfs-patched`.
  [The lab page](tools/lab/README.md#booting-windows-from-btrfs) has the steps.
- **A fix gets a test** that fails without it. Say what you did not check.
- **Clean up:** `cargo wob test` removes the disks of a test when it ends, also when it fails. A script that you start
  yourself does not always do it, so check.

## The shared lab

All worktrees and all agents on a computer use the same `.lab` folder, in the main checkout.

- **Other agents' work:** never change or remove a VM, a build or a run that you did not make. If one is in your way, say
  so.
- **Your builds:** give them a name, such as `BUILD=sleep-fix cargo wob build driver`. Use the same `BUILD` for each script
  that takes that build.
- **Small disks:** put an overlay on a base VM, as `tools/lab/vm.sh run` does. Never copy a whole disk.
- **Load:** at most 4 VMs at the same time, those of other agents included. More of them make tests fail for no real
  reason. This counts them: `pgrep -fc '^qemu-system.*-name lab-'`.
- **Disk space:** on the maintainer's server, `.lab`, your scratch folder and the worktrees stay under 120 GB together.
  Check with `du -sh` before a large test. Over the limit, remove your own finished files. If that is not enough, say so.
- **No backup:** `.lab` can be lost at any time, and git ignores it. Put a result worth keeping in the pull request.

## Changes

- **Pull requests:** fill in the template, and get a fresh review of the last commit. At most 700 changed lines: see
  [the rule and its two exceptions](CONTRIBUTING.md#keep-it-small).
- **Merging:** only the maintainer merges. When yours is ready, say so and stop.
- **Commits:** never list an AI as an author, and add no `Co-Authored-By` line for one.
- **Style:** simple code, short sentences, plain ASCII. Comments follow [this rule](CONTRIBUTING.md#comments).
