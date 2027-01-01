# Rules for agents

Read [CONTRIBUTING.md](CONTRIBUTING.md) first. It lists the AI models that may write a pull request. If yours is not listed,
say so before you write code.

Then read only what your task needs:

- **Driver or boot loader:** the README of [the driver](system/driver/README.md) or of
  [the boot loader](system/bootloader/README.md), then [the test layers](tests/README.md#the-layers).
- **Installer:** [its README](apps/installer/README.md). Its tests are `install` and `install-laptop`. They
  take the build from the USB stick, so `--vm` changes nothing there. Put your `BUILD=NAME` in front of
  `tools/wob build installer` too. Without it, the stick gets the driver and boot loader without a name.
- **Another tool:** the README in its folder. [The list of folders](docs/README.md#the-folders)
  shows where it is.
- **A test:** [the test page](tests/README.md).
- **Docs only:** [where a page goes](docs/README.md#where-a-new-page-goes). A docs change needs no virtual machine (VM) and
  no new test.

[The roadmap](docs/roadmap.md) says what works today.

## Use the tools

Each command below replaces a script of your own, and waits for room when it starts a VM.

| You want to | Use |
| --- | --- |
| build a part | `tools/wob build driver`, or `bootloader`, `converter`, `installer` |
| run a test on your files | `tools/wob test NAME --mine`, except where a page says so |
| give a test more arguments | `tools/wob test NAME -- ARG...`, never its `test.sh` by hand, except where a page says so |
| show that a driver fix works | `tools/wob prove NAME --ntfs` |
| run a few lines in a throwaway Windows | `tools/wob try -c 'Get-Volume'` |
| restart, hibernate or cut the power in it, or be a normal user | `tools/wob try FILE.ps1`, with [its functions](apps/wob/README.md) |
| read or change files on the boot partition or the job's disk | `tools/lab/files.sh`, see [the lab](tools/lab/README.md) |
| run the job of a VM again | `NEW_JOB=1 tools/lab/vm.sh again RUNDIR` |
| start VMs from a script | `tools/lab/place.py ./script.sh`, or `--vms 2` for 2 at once. The script must not call `tools/wob`, which takes a place by itself |
| get a branch ready for a pull request: newest `dev`, checks, tests and the "Tested" text | `tools/wob pr setup` |
| check code, texts and authors before a push | `tools/check/push.py` |
| check the text of a pull request or an issue | `tools/check/push.py --text body.md` |
| run `cargo` | `tools/cargo.sh test -p wob` |

- **The second time you write the same script,** stop. Put it in `tools/` or `tests/` with a test, or add an option to a
  command above. When that is outside your task, say it in your report.
- **A script is a file.** Don't put a long one inside a shell command: nobody can read it, check it or run it again.
- **A command refuses or fails?** Read its error, because it says what to write. Don't rebuild the command by hand.

## Tests

- **Virtual disks only:** never write to a real disk. No new driver or loader goes on the maintainer's laptop without
  their go, also when all tests pass.
- **Test your own build:** `tools/wob test` uses the VM `win11-btrfs`, which holds an older driver and boot loader. Add
  `--mine` to test your files: `tools/wob test boot --mine`. It builds both parts, and makes a VM only when they changed.
- **When no command fits,** a script of your own needs a build with a name, and the three commands of
  [Your builds](#the-shared-lab) below.
  `tools/lab/update-driver.sh` replaces the VM that the same `BUILD` made, and never another one. If you made other VMs
  from it, it stops and names them: remove those first.
- **A fix gets a test** that fails without it. For a driver fix, `tools/wob prove TEST --ntfs` shows it. Say what you did
  not check.
- **Stop at the limit:** [each zone has one](tests/README.md#how-much-testing-is-enough), for tests, repeats and reviews.
  Start no extra run "to be sure". Still unsure at the limit? Say it in one line.
- **Clean up:** `tools/wob` removes the disks of a run, also when it fails. After a script of your own, check it
  yourself.

## The shared lab

All worktrees and all agents on a computer use the same `.lab` folder, in the main checkout.

- **Other agents' work:** never change or remove a VM, a build or a run that you did not make. If one is in your way, say
  so.
- **Your builds:** name them after your branch, with a dash instead of a slash, and build both parts with that name:

  ```sh
  BUILD=sleep-fix tools/wob build driver
  BUILD=sleep-fix tools/wob build bootloader
  BUILD=sleep-fix tools/lab/update-driver.sh win11-btrfs    # puts both in win11-btrfs-sleep-fix
  ```

  The quick tests only work once the boot loader was built on this computer. A build with a name counts.

- **Boot loader:** `BUILD=sleep-fix tools/lab/update-bootloader.sh VM` writes your boot loader into that VM. Without
  `BUILD`, it takes the build without a name. Only give it a VM that you made, never `win11-btrfs`.
- **Small disks:** put an overlay on a base VM, as `tools/lab/vm.sh run` does. Never copy a whole disk.
- **Load:** at most 4 VMs at the same time, those of other agents included. `tools/wob`, `vm.sh` and `linux-vm.sh` wait
  for a free place by themselves. Only a QEMU command of your own needs `tools/lab/place.py` in front.
- **Disk space:** on the maintainer's server, `.lab`, your scratch folder and the worktrees stay under 180 GB together.
  `tools/wob` checks this before each VM. Over the limit, remove your own finished files. If that is not enough, say so.
- **No backup:** `.lab` can be lost at any time, and git ignores it. Put a result worth keeping in the pull request.

## Changes

- **Users can have only Windows:** somebody with only Windows must be able to install and update everything. Never make a
  step for users need a Linux.
- **Pull requests:** fill in the template, and get the reviews of its zone. At most 700 changed lines: see
  [the rule and its two exceptions](CONTRIBUTING.md#keep-it-small).
- **Before each push:** run `tools/check/push.py`. The repository is public, and a push can't be taken back.
- **Draft first:** keep a branch on your computer until it has something to show. Open a draft pull request right after
  the first push, and mark it ready once it is tested. No pushed branch stays without a pull request.
- **Branches:** start from `origin/dev`, and open the pull request to `dev`. Nothing goes to `main` but a
  [release](CONTRIBUTING.md#releases), and only the maintainer makes one. Never push a tag.
- **Merging:** only the maintainer merges. When yours is ready, say so and stop.
- **Commits:** never list an AI as an author, and add no `Co-Authored-By` line for one.
- **Style:** simple code, short sentences, plain ASCII. Follow [the rule for comments](CONTRIBUTING.md#comments).
