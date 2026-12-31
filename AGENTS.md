# Rules for agents

Read [CONTRIBUTING.md](CONTRIBUTING.md) first. It lists the AI models that may write a pull request. If yours is not listed,
say so before you write code.

Then read only what your task needs:

- **Driver or boot loader:** the README of [the driver](system/driver/README.md) or of
  [the boot loader](system/bootloader/README.md), then [the test layers](tests/README.md#the-layers).
- **Installer:** [its README](apps/installer/README.md). Its tests are `install` and `install-laptop`. They
  take the build from the USB stick, so `--vm` changes nothing there. Put your `BUILD=NAME` in front of
  `cargo wob build installer` too. Without it, the stick gets the driver and boot loader without a name.
- **Another tool:** the README in its folder. [The list of folders](docs/README.md#the-folders)
  shows where it is.
- **A test:** [the test page](tests/README.md).
- **Docs only:** [where a page goes](docs/README.md#where-a-new-page-goes). A docs change needs no virtual machine (VM) and
  no new test.

[The roadmap](docs/roadmap.md) says what works today.

## Tests

- **Virtual disks only:** never write to a real disk. No new driver or loader goes on the maintainer's laptop without
  their go, also when all tests pass.
- **Test your own build:** `cargo wob test` uses the VM `win11-btrfs`, which holds an older driver and boot loader. Add
  `--mine` to test your files: `cargo wob test boot --mine`. It builds both parts, and makes a VM only when they changed.
- **A script of your own** needs a build with a name, and the three commands of [Your builds](#the-shared-lab) below.
  `tools/lab/update-driver.sh` replaces the VM that the same `BUILD` made, and never another one. If you made other VMs
  from it, it stops and names them: remove those first.
- **A fix gets a test** that fails without it. For a driver fix, `cargo wob prove TEST --ntfs` shows it. Say what you did
  not check.
- **Clean up:** `cargo wob test` removes the disks of a test when it ends, also when it fails. A script that you start
  yourself does not always do it, so check.

## The shared lab

All worktrees and all agents on a computer use the same `.lab` folder, in the main checkout.

- **Other agents' work:** never change or remove a VM, a build or a run that you did not make. If one is in your way, say
  so.
- **Your builds:** name them after your branch, with a dash instead of a slash, and build both parts with that name:

  ```sh
  BUILD=sleep-fix cargo wob build driver
  BUILD=sleep-fix cargo wob build bootloader
  BUILD=sleep-fix tools/lab/update-driver.sh win11-btrfs    # puts both in win11-btrfs-sleep-fix
  ```

  The quick tests only work once the boot loader was built on this computer. A build with a name counts.

- **Boot loader:** `BUILD=sleep-fix tools/lab/update-bootloader.sh VM` writes your boot loader into that VM. Without
  `BUILD`, it takes the build without a name. Only give it a VM that you made, never `win11-btrfs`.
- **Small disks:** put an overlay on a base VM, as `tools/lab/vm.sh run` does. Never copy a whole disk.
- **Load:** at most 4 VMs at the same time, those of other agents included. More of them make tests fail for no real
  reason. `cargo wob test` and `cargo wob try` wait by themselves. Before you start a script yourself, count them:
  `pgrep -fc '^qemu-system.*-name lab-'`. When 4 run, wait.
- **Disk space:** on the maintainer's server, `.lab`, your scratch folder and the worktrees stay under 180 GB together.
  `cargo wob` checks this before each VM. Over the limit, remove your own finished files. If that is not enough, say so.
- **No backup:** `.lab` can be lost at any time, and git ignores it. Put a result worth keeping in the pull request.

## Changes

- **Pull requests:** fill in the template, and get a fresh review of the last commit. At most 700 changed lines: see
  [the rule and its two exceptions](CONTRIBUTING.md#keep-it-small).
- **Draft first:** keep a branch on your computer until it has something to show. Open a draft pull request right after
  the first push, and mark it ready once it is tested. No pushed branch stays without a pull request.
- **Branches:** start from `origin/dev`, and open the pull request to `dev`. Nothing goes to `main` but a
  [release](CONTRIBUTING.md#releases), and only the maintainer makes one. Never push a tag.
- **Merging:** only the maintainer merges. When yours is ready, say so and stop.
- **Commits:** never list an AI as an author, and add no `Co-Authored-By` line for one.
- **Style:** simple code, short sentences, plain ASCII. Follow [the rule for comments](CONTRIBUTING.md#comments).
