# wob

One command for the whole project. The name is short for "Windows on btrfs".

```sh
cargo wob setup                 # check this computer
cargo wob build driver          # or bootloader, converter, installer
cargo wob test                  # list the tests
cargo wob test --layer quick    # the tests without a VM, in seconds
cargo wob test --layer quick,features # two layers. The second only starts when the first passed
cargo wob test power-cut        # run one
cargo wob test boot features --jobs 2 # run two, side by side
cargo wob test power-cut -- 10  # with 10 power cuts
cargo wob test power-cut --mine # on the driver and boot loader of your files
cargo wob prove defender --ntfs # show that a driver fix works
cargo wob test --changed --dry-run # which tests your changes need, and why
cargo wob test --changed --together # run them on your own driver
cargo wob test same-name new-nodes --together # in one Windows
cargo wob try -c 'Get-Volume'   # run a line of PowerShell in a throwaway Windows
cargo wob status                # VMs running now, lab space, and last 10 runs
cargo wob vm list
```

**A driver fix:** `wob prove TEST...` runs tests on the old driver and on yours, side by side. The old one is from the
commit where your branch left `origin/dev`. A test is proven when it fails on the old driver and passes on yours, and
on NTFS too with `--ntfs`. When it passes on both, it "proves nothing". A run that ends without a clear answer, such as
on a full disk or at the time limit of the VM, is "unclear". One exception: QEMU never pauses a VM for an error of an
NVMe disk. On a full disk, `failing-disk` can therefore still say `FAIL`, and that counts as a failure of the driver.
For a bug that comes at random, `--times 5` runs each test 5 times on each side.

**The driver of each run:** Windows says after its start which driver it has loaded. `prove` stops when that is not the
one of the build. Without such a report, the run is "unclear". So `prove` can't prove a fix for a freeze before the
desktop.

**When a test fails:** it runs a second time, to show whether it always fails. A test that only passes at the second try
is told as such, and it still counts as a failure. `--once` leaves the second try out.

**Only the tests of your changes:** `--changed` compares your files with `origin/dev`, those without a commit included.
[tests/covers.toml](../../tests/covers.toml) says which tests use each file. A file that is not there runs all the quick,
features and damage tests. With `--layer features`, only the features tests of your changes run.

**Several tests in one Windows:** `--together` starts Windows once for all the tests that allow it. A test that did not
pass there runs again alone, so no other test can be to blame.
[The page of the tests](../../tests/README.md#several-tests-in-one-windows) has the rules.

**A disk that is almost full:** no VM starts with less than 25 GB free. For a limit on the lab as a whole, write it in
GB in `.lab/disk-limit`, with the other folders that count. The worktrees always count, and each folder must exist.
Example: `180 /home/me/scratch`. A part of the lab can be a link to a second disk, such as `.lab/vms`. It still counts,
and that disk needs 25 GB free too.

**When 4 VMs run already:** a test waits for its turn, because more VMs at once make tests fail for no real reason. VMs
that were started without `wob` count too. The first in line gets the next free place.

A test that starts more VMs of its own waits for a place for each of them, with `vms` in its `test.toml`. Example:
`vms = 3` for `hard-cut`.

`VNC=20` in front of a command gives its VM a screen number of 20 or higher.

**Your own build:** `--mine` builds the driver and the boot loader from your files, without a commit. It then makes a VM
with both on top of `--vm`. The same files are never built twice. The first time, Windows itself prepares a VM, in about
two minutes. After that, a small Linux only swaps the driver's file, in seconds. The last 5 of these VMs stay, and older
ones go at the next run.

## For scripts and agents

- **JSON (`--json`):** prints one JSON object per line, with stable `event` names from `event.rs`.
  `started` includes `log` and optional `rerun`. `output` includes `task` and `log` so parallel
  runs stay separate. `finished` includes `ok`, `seconds`, `log`, and `rerun` (a quoted `cargo wob`
  command). `verdict` includes `before`, `now`, `ntfs`, and `rerun`. `hint` carries the suggested
  next command (`text`). `status` carries `lanes_used`, `lanes_limit`, `running`, `waiting`,
  `disk`, `vms`, `builds`, and `runs`.
- **Plain output (no terminal, or `TERM=dumb`):** stays compact for logs and pipes. Each task
  prints its start line and log path at once. Passing tasks print one line with duration and log
  path (plus any `known:` lines, or full output for benchmarks). Failing tasks print their output
  as one atomic block, with `log:` and `again:`. On a terminal (`TERM=dumb`), control codes are
  stripped. The run ends with one summary line.
- **Exit codes:** `0` means it worked, `1` means a check or test failed, and `2` means the command
  could not run.

## How it is built

- **`commands/`:** one file per command. They never print, they only send events.
- **`event.rs`:** everything a command can say. These names are the JSON format.
- **`ui/`:** three ways to show the events: `rich` for a person, `plain` for logs, `json` for programs.
- **`source.rs`, `builds.rs`:** the files of a build, and the VM made from it.
- **`lanes.rs`:** the 4 places for VMs, shared by every `wob` on the computer.
- **`runner.rs`:** starts a script of the lab, and keeps its output in `.lab/logs/`.
- **`shared.rs`, `timeline.rs`:** tests that share a Windows, and everything they said, with one clock.
- **`host/`:** what a computer needs, with one file per operating system.
- **`project.rs`:** finds the repository, its tests and its VMs.

The scripts do the real work, and they also run without `wob`.
