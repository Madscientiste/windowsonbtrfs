# wob

One command for the whole project. The name is short for "Windows on btrfs".

```sh
tools/wob setup                 # check this computer
tools/wob build driver          # or bootloader, converter, installer
tools/wob test                  # list the tests
tools/wob test --layer quick    # the tests without a VM, in seconds
tools/wob test --layer quick,features # two layers. The second only starts when the first passed
tools/wob test power-cut        # run one
tools/wob test boot features --jobs 2 # run two, side by side
tools/wob test power-cut -- 10  # with 10 power cuts
tools/wob test power-cut --mine # on the driver and boot loader of your files
tools/wob prove defender --ntfs # show that a driver fix works
tools/wob test --changed --dry-run # which tests your changes need, and why
tools/wob test --changed --together # run them on your own driver
tools/wob test same-name new-nodes --together # in one Windows
tools/wob try -c 'Get-Volume'   # run a line of PowerShell in a throwaway Windows
tools/wob pr setup              # get your branch ready for a pull request
tools/wob status                # VMs running now, lab space, and last 10 runs
tools/wob vm list
```

**A driver fix:** `wob prove TEST...` runs tests on the old driver and on yours, side by side. The old one is from the
commit where your branch left `dev`. A test is proven when it fails on the old driver and passes on yours, and
on NTFS too with `--ntfs`. When it passes on both, it "proves nothing". A run that ends without a clear answer, such as
on a full disk or at the time limit of the VM, is "unclear". One exception: QEMU never pauses a VM for an error of an
NVMe disk. On a full disk, `failing-disk` can therefore still say `FAIL`, and that counts as a failure of the driver.
For a bug that comes at random, `--times 5` runs each test 5 times on each side.

**The driver of each run:** Windows says after its start which driver it has loaded. `prove` stops when that is not the
one of the build. Without such a report, the run is "unclear". So `prove` can't prove a fix for a freeze before the
desktop.

**A quick try:** `wob try` runs a PowerShell script in a throwaway Windows, as an administrator. This one cuts the power, and
looks if a file is still there:

```powershell
if ($Start -eq 1) { Set-Content C:\lab\a.txt hello; Write-VolumeCache C; Cut-Power }
if ((Get-Content C:\lab\a.txt) -eq 'hello') { Pass 'the file is there' } else { Fail 'the file is gone' }
```

- **`Restart` and `Cut-Power`:** the script then runs again from its first line, and `$Start` is one higher.
- **`Hibernate`:** Windows sleeps, starts again, and goes on with the next line. When it refuses to wake up, the script runs
  again from its first line.
- **`As-User { ... }`:** runs the block as a normal user, and returns what it prints. The block doesn't see other variables.
- **`Pass`, `Fail`, `Note` and `Must`:** the same as in [a test of one file](../../tests/README.md#one-file-for-a-test). After
  one `Fail`, the try has failed.
- **Files:** `--with PATH` puts a file or a folder in `$PSScriptRoot`. `--out FOLDER` keeps what the script writes in `$Out`.

A try that is worth keeping becomes a test in `tests/`.

**No result:** a run that is stuck, that hits the time limit of its VM or that checks nothing has neither passed nor failed.
Such a test runs a second time. A pass there is told as such, and the exit code stays 1. `--once` leaves the second try
out. A test that fails gets no second try.

**A run that is stuck:** after 10 minutes without a sign of life, `wob` stops it and its VM. It says the last step, and
where the log and the last picture are. A new line or a changed file of the run is a sign of life. A wait for a free
place does not count. `WOB_SILENCE=1800` in front of a command gives it 1,800 seconds.

**Only the tests of your changes:** `--changed` compares your files with `dev`, those without a commit included.
[tests/covers.toml](../../tests/covers.toml) says which tests use each file. A file that is not there runs all the quick,
features and damage tests. With `--layer features`, only the features tests of your changes run.

**In a fork:** `origin` is then your own copy, and its `dev` can be old. `tools/dev.sh --fetch` gets `dev` of the real
project, and changes none of your remotes. `--changed`, `prove` and `tools/check/push.py` then compare with that one.
`wob pr setup` does this by itself.

**A branch for a pull request:** `wob pr setup` does these steps, and never pushes:

1. It stops when a file has no commit yet, or when you are on `dev`.
2. It merges the newest `dev` into your branch. On a conflict, it names the files, and your branch stays as it was.
   When `dev` changed `wob` itself, it stops there, and you run it again.
3. It runs `tools/check/push.py`.
4. It runs the tests of your changes, as `--changed` does.
5. It prints the "Tested" and "Not tested" parts for the pull request, and writes them to `target/pr.md`.
   Add your notes in the pull request, because each run writes that file again:

```text
## Tested

At the commit 1a2b3c4, with the newest `dev` in it:

- `tools/check/push.py`: passed.
- `tools/wob test --layer quick`: 18 of 18 passed.
- `tools/wob test same-name --mine`: passed.

**Not tested:**

- `hive-log`, `loader-memory`, `loader-signatures`: it needs DISK.qcow2.
```

- **Without KVM or the VM `win11-btrfs`:** the quick tests run. The others are under "Not tested", and that is no failure.
- **On Windows:** use it inside WSL 2.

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
  runs stay separate. `finished` includes `ok`, `no_result`, `seconds`, `log`, and `rerun` (a quoted `tools/wob`
  command). `verdict` includes `before`, `now`, `ntfs`, and `rerun`. `hint` carries the suggested
  next command (`text`). `status` carries `lanes_used`, `lanes_limit`, `running`, `waiting`,
  `disk`, `vms`, `builds`, and `runs`.
- **Plain output (no terminal, or `TERM=dumb`):** stays compact for logs and pipes. Each task
  prints its start line and log path at once. Passing tasks print one line with duration and log
  path (plus any `known:` lines, or full output for benchmarks). Failing tasks print their output
  as one atomic block, with `log:` and `again:`. On a terminal (`TERM=dumb`), control codes are
  stripped. The run ends with one summary line.
- **Exit codes:** `0` means it worked, or that the changes need no test. `1` means that a check or test failed or had no
  result, or that no test ran. `2` means that the command could not run.

## How it is built

- **`commands/`:** one file per command. They never print, they only send events.
- **`event.rs`:** everything a command can say. These names are the JSON format.
- **`ui/`:** three ways to show the events: `rich` for a person, `plain` for logs, `json` for programs.
- **`source.rs`, `builds.rs`:** the files of a build, and the VM made from it.
- **`lanes.rs`:** the 4 places for VMs, shared by every `wob` on the computer.
- **`runner.rs`:** starts a script of the lab, and keeps its output in `.lab/logs/`.
- **`silence.rs`:** stops a run that is stuck.
- **`shared.rs`, `timeline.rs`:** tests that share a Windows, and everything they said, with one clock.
- **`host/`:** what a computer needs, with one file per operating system.
- **`project.rs`:** finds the repository, its tests and its VMs.
- **`port.rs`:** hears what Windows says over its serial port, and cuts the power of a VM.

The scripts do the real work, and they also run without `wob`.
