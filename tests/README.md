# Tests

Each folder is one test. `tools/wob test` lists them, and `tools/wob test NAME` runs one. A test works on
a throwaway copy of a VM, so nothing it breaks stays broken.

A test has three parts:

- **`test.toml`:** one line that says what the test proves, its layer, and the arguments of its script.
- **`job/run.ps1`:** what runs inside Windows.
- **`test.sh`:** starts and stops the VM, then checks the result. A test without one only runs its job,
  and fails when the job throws an error or writes a line that starts with `FAIL` in `results.txt`.

Some checks fail on btrfs on purpose, such as `chkdsk`. `test.toml` names them under `known`, each with words of the error
and the page in `docs` that explains it. The same check with another error is a new failure. When such a check
passes one day, the test fails too, so the list stays true.

For a quick try, no test is needed. This runs one line in a throwaway Windows and prints the answer:

```sh
tools/wob try -c 'Get-Volume -DriveLetter C'
```

A script can also restart Windows, hibernate it, or cut its power: see "A quick try" on
[the page of `wob`](../apps/wob/README.md).

Ideas for faster and smaller tests are on [their own page](planned-tools.md).

## The layers

`tools/wob test --layer NAME` runs all the tests of a layer, one after the other. With `--jobs 3`,
up to 3 run side by side. The `quick` tests always do, so a new one must keep its files in a folder of its own.

`--changed` runs only the tests that your changes can break. When a new test or a new source file arrives, give it a line
in [covers.toml](covers.toml). Without one, a change there runs almost every test. The `quick` tests always run,
unless only pages changed. The test `unit` fails when no line names a new test, or when a test uses a file of another
test and the list doesn't say so.

`--layer quick,features,damage` runs three layers, the quickest first. When a test of one layer fails, the
next layer doesn't start, unless you add `--keep-going`.

| Layer | What it needs | When to run it |
| --- | --- | --- |
| `quick` | No VM, a few seconds | on every change |
| `features` | A throwaway VM per test | when the driver or the boot loader changes, up to [the limit](#how-much-testing-is-enough) |
| `damage` | A throwaway VM per test | before a merge, up to [the limit](#how-much-testing-is-enough) |
| `story` | A throwaway VM per test, for longer | before a release |
| `speed` | The whole computer | when you work on speed |

Two computers never give the same speed, so a benchmark always compares NTFS and btrfs on the same one.

**Disk space:** when a test ends, `wob` removes its virtual disks and keeps the logs in `.lab/runs`. Start it
with `KEEP=1` to look at the disks. A test makes small disks on top of a base VM, never full copies.

## How much testing is enough

Every change belongs to one of three zones. The zone is the worst thing that a mistake there can do. A change that
touches two zones takes the stricter one. When the list and the worst mistake disagree, the worst mistake decides.

| Zone | What is in it | Tests before a merge, at most | Reviews, at most |
| --- | --- | --- | --- |
| **Red:** you lose files, or Windows doesn't start | driver, boot loader, installer, updates, resizing `C:`, deleting or restoring snapshots | one hour of VM time | 2 |
| **Orange:** a button or a tool fails | the rest of WoB Manager, the tools of the lab | 15 minutes of VM time, only when it needs Windows | 1 |
| **Green:** something looks wrong | the screens of `wob`, docs, texts | the `quick` tests, no VM | 1 short one |

**What to run for red:** the `quick` tests, the test of your fix, and the tests of the part you changed. A change
that writes to the disk also gets one power cut test.

**How often:**

- **A test runs once,** on the finished code. The test of a fix also runs once without the fix.
- **A test that waits for a rare moment,** such as two programs at once, runs at most 20 times. Repeats inside one run
  don't count.
- **Power cuts:** at most 200, at the moments when the disk changes.
- **A random test** runs for at most 10 minutes.

**When you reach the limit:**

- **All passed:** the change is safe enough. Nobody asks for one more test.
- **A test failed:** fix it, then run that test and the tests of the changed part again. These runs don't count in
  the limit. After three rounds, stop and say what you know.
- **A review asked for a fix:** only the tests of what it changed run again. The pull request names the commit of each
  result.
- **A small problem is left:** it becomes an issue, and doesn't stop the merge.
- **Files can be lost, or Windows can't start:** this always stops the merge.

**Before a release,** all the tests run once, on the last commit. After a fix, only the ones that failed run again.
So a bug can reach `dev`, but the full run comes before anybody installs it.

## One file for a test

A test that only needs a running Windows is one file, `tests/NAME/test.ps1`. This is all of `same-name`:

```powershell
Add-Type -Path "$PSScriptRoot\SameName.cs"
function Change { Pass "$([SameName]::Run($Dir, $Seconds)) created once" }
```

It has up to three functions, and each one runs in a new PowerShell. `Change` changes files. `Check` looks at the
result, also when `Change` failed or died. `Clean` always runs, and takes back what lies outside the test's own folder.

They get `$Dir` (that folder) and `$Seconds` (from `test.toml`, or the number after `--`).
They answer with `Pass TEXT`, `Fail TEXT` and `Note TEXT`. `Must TEXT { ... }` passes when its block throws no error.
A program that ends with an error code throws nothing, and `$false` is no error either: check those with `Pass` and `Fail`.

What has to be made on Linux first comes from `prepare.sh FOLDER`, in the same place.

The lines go over the serial port with a number, so a lost line is no pass. A test without one `Pass` has no
result, and one that stops before its end has failed. `timeline.jsonl` in the folder of the run keeps every line with its time.

A test that starts Windows more than once, or that checks the disk from Linux, keeps its `test.sh`.

**A test that is quiet for long:** `wob` stops a run after 10 minutes without a sign of life. `seconds = 600` in its
`test.toml` adds 10 minutes. To prove a fix for a freeze, let the test itself `Fail` after some seconds.

## Several tests in one Windows

```sh
tools/wob test same-name new-nodes link-list --together
tools/wob prove same-name new-nodes --together
```

Only a test in one file can do this. Windows starts once and runs them one after the other, in your order. A test with
`last = "why"` in its `test.toml` goes after the others. The disk is checked once, at the end.

The right test gets the blame:

- **A test that failed** runs again alone. When it passes there, it still counts as a failure.
- **A test that did not run,** because Windows stopped before it, runs alone too. That is its first try.
- **A disk check that failed** can come from any of them. So each test runs again alone, with its own check.

**Something left behind is a failure.** Before and after each test, `wob` lists the user's files, programs, apps,
services, tasks, users and the driver's settings. The test's own folder stays until the end. A file that is gone can't
be checked, and the disk check comes after the last test.

With `prove`, a test that only fails beside others is "unclear", and never a proof.

A run before a release still gives each test its own Windows.

## What each test does

- **`install/test.sh [VM]`:** starts my USB stick in a VM, on a disk that already holds a Linux. Windows must
  install in the free space, start from its own entry in the firmware's list, and leave the Linux as it was.
  That Linux spans two partitions and has crashed, so its last file is only in its log. Windows must
  show that Linux disk once, read its files, and be refused when it writes.
  It must also be set to small crash dumps, and keep another choice over a restart.
  With `SECURE_BOOT=1`, Secure Boot is on from the first start of the new Windows. Windows must then accept my
  driver because of the policy on its boot partition, without test mode.
  It needs the first half of that policy: run `tools/lab/policy-template.sh VM` once before.
  With `VENTOY=1`, a real Ventoy starts my ISO, and the answers come from the `wob` folder beside it.
  `install/ventoy.sh` makes that stick.
  With `UNREADABLE=1`, a part of one file of WoB Manager on my stick gives a read error. Windows must be installed and start without it.
- **`install-laptop/test.sh [VM]`:** the same installation on a computer with two disks. The first disk holds
  an older Windows on NTFS and a free space. The second disk holds an Arch Linux and the only boot
  partition, which all systems share. The new Windows must reach the desktop, the Linux must not change,
  and the older Windows must still start. A real Limine must also still start a real
  Linux: before the installation, right after it, and at the end. The installer starts the new Windows once by itself, and
  the test leaves that one start out.
- **`data-drive/test.sh VM`:** Linux makes an 8 GiB btrfs disk with zstd compression
  and 212 seed files. Windows reads the seed files, then writes, renames, deletes, links and
  snapshots files. My driver first gets `Readonly` 0 for this disk, because the driver allows writes to
  Windows' own btrfs only. A VM on btrfs does this with my driver, one on NTFS with the original WinBtrfs 1.10. Linux then runs `btrfs check` with data
  checksums and reads every file back with `btrfs restore`. The report is `report.md` in
  the run folder.
- **`linux-disks/test.sh VM`:** a second disk holds a Linux btrfs on two partitions, made by a real Linux. It has
  owners and modes, and the subvolumes `root` and `home`. It also has names that Windows refuses, a link to a full
  path, and a log left by a crash. Windows must show it as one drive, and no drive letter for its partitions. It must read
  the files, refuse 12 kinds of writes, and keep private files private. The disk must be the same byte for byte afterwards, and
  Linux must still replay its log.
- **`shared-drive/test.sh VM`:** Linux and Windows take turns on one btrfs drive, also while Windows hibernates.
  Before that, `wob-update share` must refuse a drive that Linux doesn't protect, and turn off one that is gone. While
  a program uses the drive, it must ask for a restart, and the drive must stay open for everybody.
  Each Linux turn runs `btrfs check`, a scrub, and compares every file's hash and owner.
- **`linux-hibernate/test.sh`:** a Linux with Arch's kernel hibernates with a btrfs mounted, and another writes to it.
  With `/sys/power/freeze_filesystems` 1, the drive must turn read-only and lose nothing. About 2 minutes.
- **`shared-drive-sleep/test.sh [CASE]...`:** an Arch with systemd and udisks hibernates with
  `tools/shared-drive-setup.sh` run before, and another Linux writes to the shared drive. The new files must show, the
  disk check must be clean, and only the programs that use the drive may end. 24 cases: the drive is free, busy, half closed,
  absent, or missing after waking up, changed or not, held by a container, or changed just before a power cut. Trims must
  not touch it. When the script can't protect it, such as with a mounted disk image, Arch must not hibernate. The setup script must refuse each drive that it
  doesn't support, and never leave its small file on the drive without the protection. With
  `WINDOWS=VM`, a Windows with our driver makes the change. About 19 minutes.
- **`linux-disk-asleep/test.sh VM`:** Windows hibernates, then a real Linux changes files on its own disk, and Windows
  wakes up. The session must go on, because Windows only reads that disk, and the changes must show. A file that was
  open during sleep must give an error, not old data. The test also writes to the bare disk as an administrator, and
  takes away a general `Readonly` rule, which older versions of the driver followed. Windows must still not change one byte.
- **`unplug/test.sh VM [HOW]`:** the disk of `linux-disks` goes away and comes back 3 times while Windows runs:
  with a file that is closed while the disk is away, with a file that stays open, and with nothing open. Windows must not
  crash, and must show the drive again.
  By default Windows takes the disk offline. With `usb` or `nvme`, QEMU pulls it out, and the result records that
  Windows shows no drive for a two-partition btrfs on a hot-plug disk.
  A driver from `DEFINE=CHECK_TEARDOWN system/driver/build.sh` crashes when it frees a volume that it still works on.
  It also lets go of the unplugged volume when the disk comes back, as a shutdown does.
- **`reserved-space/test.sh VM`:** a program can reserve space for a file before it writes. The test makes 90
  such files, deletes them, and cuts the power while some are still open. The disk check must find no lost
  space, right after the cut and after the next start.
- **`boot/job`:** runs in a Windows that boots from btrfs. It checks that `C:` is Btrfs, and
  that Windows knows which partition it was started from. Windows must also use AVX, the wide
  registers of the processor. It then writes a 50 MB file, reboots, and checks
  that the file is intact.
  Run it with a driver from `DEFINE=SLOW_REMOVAL=10 system/driver/build.sh` too. When that driver hears that a
  partition left, it waits 10 ms first. On a busy computer that happens by itself, in about 1 start of 90.
  Windows must still find its disk.
- **`start-features/test.sh VM`:** asks Windows what its boot loader gave it: processor fixes, a new kernel
  address at each start, the TPM's record of the start. It then turns on Hyper-V and memory integrity. Both
  must run after a restart. Run it on the NTFS VM too: Microsoft's own loader passes.
- **`features/job`:** tries the file features that Windows programs use, then Windows'
  own repair and install tools. Run it on the NTFS VM too, to know which failures are normal.
- **`power-cut/test.sh VM [CUTS]`:** stops the VM dead while it writes, starts it again, and
  checks that no file Windows had called safe is lost. Some files are only saved by a flush of the whole volume. The test
  is milder than a real power cut: writes that the disk still had in its own memory are kept.
- **`hard-cut/test.sh VM [CUTS]`:** closer to a real power cut. It records every write of a VM once, then cuts that recording
  at 12 moments. After each cut it throws away a random part of the writes that were not flushed, as a real disk
  can. The btrfs disk must be sound, and Linux must find every write that Windows had called safe. At the
  end, Windows itself starts from one more cut. The test also checks itself: it must notice a disk that ignores
  flushes, and safe writes that are missing. It can miss a driver that calls a write safe one flush
  too early. It takes about 10 minutes, and `wob test` removes the recording (3 GB) at the end.
- **`registry-cut/test.sh VM [CUTS]`:** the same for a value in Windows' registry. With `WAIT=40`
  the cut lands while Windows copies the registry, so the boot loader has to repair it.
- **`hive-log/test.sh DISK`:** runs the boot loader's registry repair on Linux. It uses the disk
  of a VM that was stopped dead, then damaged copies of its registry.
- **`loader-signatures/test.sh DISK`:** runs the boot loader's signature check on Linux, on the boot
  files of a VM's disk. Every boot file must pass. Then it changes one byte at a time, and each changed
  copy must be refused. It takes about 2 minutes.
- **`loader-rules/test.sh`:** checks the boot loader's rules that need no Windows disk, on Linux. Test
  mode must not pass in any spelling. A signer without the code signing use must be refused. A second
  signature inside the first must count. A 250-letter name must stay inside its message. Windows is only told about
  Secure Boot when its build, its kernel's own code and its registry fit. A damaged firmware table about the computer
  is never passed on. The menu leaves out a system that a normal user made, and keeps every good one. An older loader
  still finds the names of the snapshots. It takes about 15 seconds, and needs the boot loader's sources from one build.
- **`loader-once/test.sh`:** gives the boot loader the choice of a snapshot for one start, on Linux. A choice that is
  damaged, unknown or can't be removed must lead to the normal menu. A few seconds, and needs the boot loader's sources
  from one build.
- **`loader-sleep/test.sh`:** runs the boot loader's check of a hibernated Windows' disk on Linux, in 15 cases. Any
  change and any doubt must stop the wake. It takes a few seconds, and needs the boot loader's sources from one build.
- **`loader-damage/test.sh`:** runs the boot loader's btrfs reader on Linux, on two small disks that it damages in
  memory. With one bad copy of the index, every file must still be right. With no good copy left, the reader must
  give an error, never wrong data. An empty folder at the very end of the index must be listed as empty.
  It then reads disks with made-up contents, to catch crashes. When a person
  owns `C:\`, the menu must still show their snapshots. It takes about 20 seconds, and needs the boot loader's sources
  from one build.
- **`loader-memory/test.sh DISK`:** runs the boot loader's own start on Linux, with the boot files of a VM's disk. The
  compiler watches each memory access, and the loader must never read or write outside its own memory. It must also
  print the same when the memory first holds other garbage. At the end, it must take back the services that it gave to
  the firmware, or another loader would use them. It stops before the page tables, which need the real
  processor. `FILES=FOLDER` takes the files of another Windows. It takes about 20 seconds, and needs the boot
  loader's sources from one build.
- **`loader-fault/test.sh VM`:** builds a boot loader with `DEFINE=TEST_FAULT=20`. It reads an address that does not
  exist while it links file 20. The serial port must say where that happened, and in which step. The screen shows the
  same, but only a person can check that picture. With a Windows folder that does not exist, a key at the error must
  bring back the firmware's menu. About 1 minute.
- **`boot-log/test.sh VM`:** starts Windows with Microsoft's loader, also from the older loader in the menu with Secure
  Boot on. Then my loader starts it itself, with Secure Boot off. A build with
  `DEFINE=TEST_FREEZE=20` then hangs while it links file 20. Its menu must start my normal loader as the older one, and
  Windows must come. With `DEFINE=TEST_EXIT=3`, the firmware refuses three times to end, and Windows must still come.
  With 99, it always refuses. The log must have the right last step for each start. About 7 minutes.
- **`boot-log-disk/test.sh VM [PART]`:** starts the loader of this VM in a small VM without Windows, about 25 times. The
  log must keep its size. When it is missing, read-only or of another size, the start must go on, and no byte of the
  disk may change. The power is cut after each write, and `fsck.fat` must find no damage. After a failed start, the menu must say so and offer the older loader. With Secure
  Boot on, one without a signature must be refused. It takes about 3 minutes.
- **`older-loader/test.sh`:** updates the boot loader on a small boot partition, with made-up loaders. The one from before
  must stay as the only older one when it worked. When the boot log says that it froze or came back, the one before it
  must stay. A test build never counts as one that worked. The older one has a signature when Secure Boot is on. The
  same loader again, or a full partition, must change nothing else. An empty boot log must come where none is, or where
  one has the wrong size, also on a computer without my installer's folder. A few seconds, without a VM.
- **`failing-disk/test.sh VM`:** an NVMe disk refuses every write. When it comes back after 15 seconds, no save may
  have failed. When it stays away, or when one sector stays bad, the program must get an error. The same holds when the
  disk only once refuses to confirm what it kept. After such an error, Windows must not call any file safe. Linux must
  find every file that Windows called safe before. A second disk fails too: first in one block of a file, then for every
  write. Windows must say no to a flush and to a lock of that volume. It must still let go of it, and lock it once it
  is mounted again as read-only.
- **`linux-permissions/test.sh VM`:** Linux makes private and public files on the Windows disk. In Windows, the account
  that is linked to the Linux user must have the same rights as there, and another account must not get more. The
  linked user then saves files in the ways that programs do, and Linux must find its owner, group and mode again.
- **`damaged-copies/test.sh VM`:** the same with a real Windows. It damages the first copy of every index block of
  the disk, then the first superblock (the block that the rest is found from). Before that, it puts a newer superblock of
  another btrfs in the second place, as a disk that was formatted again can have. Each time, Windows must start and
  find its files as they were.
- **`secure-boot/test.sh VM`:** needs a VM with Secure Boot on, and tests my own loader. A good Windows must start. Then
  Windows asks for test mode, and the loader must ignore that. Windows also makes a driver without a
  signature inside a boot driver, and the loader must find it in a catalog. Windows must say that Secure Boot is on,
  and say that it is off after the firmware turned it off. Last, Linux changes one byte of a boot driver, and the
  loader must refuse to start.
- **`full-disk/job`:** fills the disk. Windows must say that there is no space, keep the
  older files, and work again after a delete.
- **`snapshot/test.sh VM`:** takes snapshots, breaks Windows on purpose, then picks a
  snapshot in the boot menu. The old state must be back.
- **`snapshot-manager/test.sh VM`:** takes, lists and deletes snapshots with `wob-snapshot.exe`, and keeps one that was
  started. It moves the clock through eight days: the daily run must delete the oldest daily one, and nothing else.
  A daily one that gets a name must stay, as one taken by hand.
  It must also take the hibernation file out of an old snapshot, and give its space back.
- **`manager/test.sh VM`:** installs, repairs and removes WoB Manager with its setup file. Then it does the same as
  `snapshot-manager` in the window, by its controls and by keyboard.
  The page Help must say how the last start went, and save a report. The window must answer within a second during a
  deletion, and grow with Windows' text size. At the end, `C:` takes the 3 GB behind it, also when the window closes halfway.
- **`go-back/test.sh VM`:** starts a snapshot with `wob-snapshot start`, without a hand on the boot menu. Windows must be
  normal again after it, also when the snapshot can't start. A damaged choice, a deleted snapshot, a cancelled restart
  and a hibernated Windows must all lead to the normal Windows. A normal user can't make a choice. About 10 minutes.
- **`first-release/test.sh VM`:** tries a whole release as one user has it. The real files of a release, a throwaway key,
  the setup file, the button, a restart, a snapshot, a hibernation, and the way back. Run it on a VM with the driver and
  the boot loader that people have now, because an update leaves the boot loader as it is.
- **`update/test.sh VM`:** looks for new versions on a small server in the VM. Only one with a right signature counts.
  It also repairs Store apps that Windows marked as damaged. Calculator must then start without a restart.
  Run it with `--mine`: the older driver in `win11-btrfs` can't keep [Windows' marks](../system/driver/store-apps.md) on
  those apps, so Calculator doesn't start there.
  Programs that an older updater left out must come at the next check, and only with the right checksum.
- **`update-install/test.sh VM`:** installs one, refuses wrong ones, and goes back from a driver that can't
  start. Then it deletes a partition before `C:`, and a new boot loader must still land on the right one.
- **`loader-update/test.sh VM`:** needs a VM with Secure Boot. It takes the PC's key from a Linux disk, signs a new boot
  loader in Windows, and starts with it. Without the key, nothing may change.
- **`hypervisor/test.sh VM`:** needs a VM with Secure Boot. `wob-update hypervisor on` lets Microsoft's loader start Windows,
  and memory integrity must then run. A snapshot from before must still start, and `off` must bring back our own loader.
- **`update-cut/test.sh VM`:** cuts the power at many moments of an update. Windows must start after each one.
- **`snapshot-attack/test.sh VM`:** a normal user plants links and own subvolumes in the folder of the snapshots. The
  snapshot program, which has all rights, must change nothing outside a snapshot.
- **`boot-manager-update/test.sh VM`:** Windows writes a new boot manager on the boot partition, as it does for
  Secure Boot. My loader must still be there, and Windows must start twice more.
- **`backup-start/test.sh VM`:** picks "backup start" in the boot menu. My own loader must start Windows alone.
  Windows must then know the maker, the model and the BIOS version of the computer.
- **`snapshot-asleep/test.sh VM`:** hibernates a snapshot, then writes 500 MB from the normal Windows. The snapshot
  must then start fresh. Its old session would write with an old idea of the disk.
- **`snapshot-after-cut/test.sh VM`:** cuts the power while Windows writes safely, then starts
  a snapshot. Those last writes are only in the driver's log, and starting a snapshot writes on
  the disk. The other Windows must still have every one of them.
- **`fl-studio/test.sh VM`:** installs the trial of FL Studio from the internet. It plays a demo song, exports
  it as a sound file, restarts Windows and does both again. QEMU records what Windows plays, and the test
  checks that there is music. It can't measure the delay of the sound, or test real music hardware.
- **`apps/test.sh VM`:** installs Chrome, VS Code and VLC from the internet and uses each one: web pages, a
  speed test, two downloads, a text file, a video. Windows then restarts, and all three must work again.
  Each step has a time, and most have a screenshot. Run it on the NTFS VM too, to compare. Only this test
  and `fl-studio` have internet. Their Windows can't reach this computer or private networks.
- **`wsl/test.sh VM`:** installs WSL 2 with Ubuntu, and Docker Desktop. Linux and a container write big files and
  many small ones. Windows restarts in between, and every file must be whole. The host downloads the installers
  once (1.4 GB), so the VM needs no internet. Run it on the NTFS VM too, to compare the times.
- **`safe-write-cut/test.sh VM [CUTS]`:** three programs overwrite parts of their files, and
  Windows confirms each write as safe. The power is cut, and every confirmed write must still be there.
  When a cut leaves the driver's log on the disk, a real Linux kernel replays that log on a copy. It has
  to find the same writes. When no cut leaves a log, the answer is "unclear".
- **`linux-log/test.sh VM`:** the other way round. Linux writes to a file on the Windows disk
  and crashes, so the change is only in Linux's log. Windows must find it.
- **`low-memory/test.sh VM [SECONDS]`:** a VM with 3 GB of memory runs a program that wants 4 GB,
  while four others save files. Windows must not freeze. `KEEP=1` leaves a frozen VM running.
- **`hibernate/test.sh VM`:** Windows hibernates, and must go on where it was at the next
  start. The power is cut right after: the saved session must be unusable by then. Windows then
  hibernates twice more. The first time, the VM comes back with less memory. The second time, the
  boot manager's settings are hidden, so it stops on its error screen. Both times, Windows must
  then start fresh.
- **`driver-update/test.sh VM`:** gives a Windows another build of the driver with
  [`tools/driver-update`](../tools/driver-update/README.md), and takes it back. In nine starts, it installs the same update
  twice, hibernates with the new driver, and goes back from Windows and from Linux. After each start, the files must be whole
  and the disk check clean. The update must also refuse a damaged driver, one with another signature, and a second update
  before a restart. The old driver is the one of the VM. `NEW_DRIVER=FILE` is the new one. Without it, the test signs the
  driver of the VM once more, which gives another file with the same code. `LOADER_DIR=FOLDER` tries another boot loader.
  With `NEW_LOADER_DIR=FOLDER` too, a new loader comes first, and at the end each one goes back alone. It took 38 minutes
  on a busy computer.
- **`changed-while-asleep/test.sh VM [--untouched | --log]`:** Windows hibernates while it writes, and
  Linux then adds 200 files to its disk. Windows must start fresh, and the 200 files must stay whole. The boot log must
  show that the boot loader saw the change before it woke Windows. With `--untouched` Linux adds nothing, and Windows
  must go on where it was. With `--log` Linux makes one safe write and crashes, so the change is only in its log.
- **`crash-dump/test.sh VM [wake | taken | shared | own]`:** Windows gets blue screens on purpose, and each one must leave a good
  crash dump. They come right after a start, long after a second hibernation, and after Linux took the blocks of the page
  file during hibernation. No dump may land in Linux's file, or in a page file that a snapshot shares. `wake` and
  `taken` crash Windows right after waking up, before our driver looks at the disk. They want a VM with a driver from
  `DEFINE=CRASH_ON_WAKE system/driver/build.sh`. `shared` wants `DEFINE=CRASH_ON_SHARED`: Windows crashes at the start,
  while a snapshot still shares its page file. The snapshot must not change. `own` is only the last step, in about 2
  minutes: after a snapshot of `wob-snapshot`, Windows must be ready for a dump from the start.
- **`windows-update/test.sh VM`:** installs a real monthly Windows update (a 5 GB download),
  restarts, and compares the version number. Run it on an NTFS VM too, to know that the update is good.
- **`resize/test.sh VM [GIB]`:** shrinks `C:` to 25 GiB with `wob-resize`, while two programs write
  files. Windows first writes 768 MB that the driver may have to move. Before that, it turns off its
  page file and memory dumps, because the driver can't move them. Windows restarts, then `C:` grows
  into all the free space, and 16 files of 1 GB fill it before the next restart. Each time, every file
  must be whole. Linux then checks the disk, and only the size of `C:` may change in the partition
  table.
- **`resize-cut/test.sh VM [GIB] [WHEN]`:** cuts the power during a shrink. With `move`, the default,
  the cut comes while the driver moves data. With `partition`, it comes right as the partition
  changes. The disk check must be clean, and the partition must not be smaller than the file system.
  After the restart, the files must be whole, and the same shrink must work.
- **`grow-cut/test.sh VM [CUTS]`:** records all disk writes while `C:` grows, and cuts that recording at 10 moments. One
  is right after the partition is larger. The disk check must be clean each time. Windows starts once for each pair of sizes
  that a cut left: before, halfway and after. There it must finish the grow.
- **`random-writes/test.sh VM [SECONDS]`:** four programs change files at random, and compare
  each file with a copy in memory. Then again after a reboot.
- **`kept-in-memory`:** reads a closed file of 200 MB again, which must come from memory and not from the disk. Then it
  replaces, empties, deletes or clones closed files. None of them may show content that it no longer has.
- **`free-space-once`:** makes and deletes thousands of small files, and saves the disk after each round. The files must
  keep their content, and the disk check must find no error. With a driver from
  `DEFINE=COUNT_SPACE_SAVES system/driver/build.sh`, no list of free space may be written twice in one save.
- **`late-request/test.sh VM`:** shuts Windows down, and wants no crash. A driver from
  `DEFINE=ASK_AT_SHUTDOWN system/driver/build.sh` also asks each btrfs disk its size right after the
  shutdown let go of it, as a part of Windows can. It must still answer.
- **`growing-file`:** two threads make the same file longer at the same moment, over and
  over, while a third one saves it. The file must keep the longer size, and each block must reach the disk. The bad
  moments are so short that only a driver from `DEFINE=SLOW_SIZE=20 system/driver/build.sh` shows them: that one
  waits 20 microseconds there.
- **`new-nodes`:** three threads create pipes for Linux, while a fourth one takes
  snapshots. No snapshot may hold a file without its name.
- **`shrink-while-reading`:** 16 programs open, read, shorten and close the same
  files, over and over. No program may get stuck, and what was cut off must come back as zeros.
- **`changing-memory`:** writes files while another thread changes the same memory. Windows must
  still be able to read every block.
- **`ntfs-checks`:** tries each Windows file that insists on the name "NTFS". The checks are
  written in `system/driver/ntfs-checks.toml`. Run it on the NTFS VM too, to know that the checks are right.
- **`ntfs-scan/test.sh`:** tests `system/driver/ntfs-scan.py` on small made-up programs. It must find the text and
  the functions that use it, and compare them with an inventory. A new file must never get "NTFS".
- **`lab-builds/test.sh`:** checks that `tools/lab/update-driver.sh` gives each named build its own VM, and only
  replaces a VM that the same name made, and that a swap only writes another boot loader when it changed. A small stand-in takes the place of Windows.
- **`release/test.sh`:** makes releases in a small repository of its own, with `tools/release.sh`. `main` and the tag must
  move together or not at all, and the list of changes must be right.
- **`lab-trouble/test.sh`:** kills the programs that the lab scripts use, such as QEMU and `btrfs check`. Each script must
  say so in words that `wob prove` knows. Small stand-ins take their place.
- **`driver-update-linux/test.sh`:** runs the way back from Linux of `tools/driver-update` on a made-up `C:`. It must put the
  old driver back, and take only plain files in the folder of the drivers.
- **`lab-files/test.sh`:** reads and changes files with `tools/lab/files.sh` on a small made-up disk. It must refuse a VM
  that runs, a base VM of somebody else, and a disk that another one needs.
- **`one-file/test.sh`:** runs small tests in PowerShell on Linux, such as one that prints `FAIL: two`. Each must tell
  the host exactly what it found.
- **`sysmain/job`:** lists volumes the way SysMain does, and C: must be in the list. Windows must show C:
  once, as a started device. SysMain must run after two boots and after 5 restarts. It fails without
  former patch 41, which makes the boot volume a device that Windows knows.
- **`kernel-marks/test.sh VM`:** a program writes named marks on files. Its own must stay, and those of Windows' kernel
  must be dropped, from an administrator, a normal user, a new file or the driver's own requests. Code integrity then marks
  copies of a signed program. Each change that drops the mark on NTFS must drop it here, and the others must not. Windows
  restarts, and on btrfs a real Linux first changes one marked file and copies a mark to two others. Windows must then
  drop every mark that no longer fits. Run it on the NTFS VM too: both must pass.
- **`store-install/test.sh VM`:** installs Windows Terminal Preview from its package file, without internet. The host
  downloads the file once. Windows must check every file of the package and mark it, and keep the marks over a restart.
  A small app of my own must then start, and its file must land in its own copy of `AppData`.
  Run it on the NTFS VM too: both must pass.
- **`defender`:** the EICAR test file, a harmless text that virus scanners report, arrives on `C:` as a new
  file, a write and a mapped write. Windows Defender must find it each time. Then a program changes 40 large files, 41
  times each, while Defender scans them. It must see no error, and read its new content back at once. Last, 100
  transactions change a file during its scan and are cancelled. The old content must be back at once. Run it on the
  NTFS VM too. `LATE=1` wants a driver that never waits for a scan (`DEFINE=SCAN_TRIES=0 system/driver/build.sh`).
  There, the old content must be back once the scan has ended.
- **`transactions/test.sh VM`:** changes files inside a transaction, a group of changes that all happen
  or none does. After a commit the files must be the same as without a transaction. After a rollback, or
  when the program dies, every file must be as it was: content, times, access rules and extended
  attributes. It also tries what other programs do meanwhile: they read the files, hold them open, or
  want to write them. It tries that again 36 seconds later, once the driver has forgotten the files. The
  rollback then puts back a file that grew twice and is still open. More cases cover a file that is
  deleted and then changed, a delete that is taken back, two transactions on one file, and symbolic
  links. A delete with POSIX rules must wait for the handles of its transaction. On btrfs, no program
  may write into the driver's undo folders. The kept copy of a file that was just made must be readable
  there. A file of a second subvolume must be refused.
  The test attaches a second btrfs volume of 1 GB, with three files that Linux wrote. A transaction
  deletes one of them. The volume must then refuse a lock. It is dismounted before a rollback, and before a commit, which
  must fail. Each time the file must be as it was once Windows has mounted the volume again.
  The job stops two Windows services that write a file on each new volume. Windows' cache keeps such
  a file open, and a dismounted volume stays in memory as long as a file is open.
  Run it on the NTFS VM too: it skips some cases there, and says why.
  Which case Windows stopped in is in `out/progress.txt`.
  `TEST_BUILD=1` wants a test build of the driver (`DEFINE=TXF_TEST system/driver/build.sh`). Then a failed
  transaction must not be committed. One rollback must try a step again and end. Two rollbacks stop
  on purpose, one of them for low memory, and a program then writes new content into their files.
  Windows starts a second time. Both must be left alone, with the new content, until an administrator
  removes their folders. A third rollback stops on the second volume, and the volume is dismounted
  in the 800 ms that the driver tries again. The driver's log must also show that every file a rollback
  put back has its checksums in memory.
- **`transactions-cut/test.sh VM [CUTS]`:** the power is cut in the middle of transactions. At the
  next start, each folder must hold all the changes of its transaction or none of them. It must hold
  all of them when Windows had confirmed the transaction. For the first cut, one transaction makes
  all its changes and they are saved. So the next start always has one to undo. The other cuts come
  at random.
- **`link-list`:** makes 600 links, then compares the volume's hidden list of links with a walk
  through all folders. The setup of a new Windows reads that list.
- **`below-a-file`:** asks for new names below a plain file, such as `plain.txt\x`: create, rename, link, streams, and
  in a transaction. It also moves folders into themselves. Each must be refused, most of them with
  the exact error of NTFS, and the files must stay whole. A second btrfs disk starts in a subvolume, so it shows its top
  folder twice: as `H:\` and as `H:\$Root\top`. Moving the second one into `H:\deep` must fail too, and `btrfs check`
  must find both disks sound.
- **`same-name`:** four programs create the same file at once. Exactly one may
  succeed each time.
- **`list-one-handle`:** four threads list one folder of 500 files at the same time. First each thread asks for names of
  its own, and must get only those. Then they share each list, and together they must get each name once.
- **`list-while-deleting`:** lists a folder in four threads for 20 seconds. Other threads make, rename and
  delete junctions, symbolic links, folders and pipes in it. All of them must keep going. Each list must have the 100
  junctions that stay, with the right kind of link, and `btrfs check` must find no error.
- **`move-to-subvolume`:** moves files and folders into another btrfs subvolume, and back. The driver must answer each
  time that it is another disk, before it changes anything. Explorer, `File.Move` and `move` must then copy, also right
  after a delete and a rename. A subvolume itself must still move. A file that Explorer deletes in the subvolume must not
  be lost. Windows restarts three times, and `btrfs check` must find no error.
- **`same-hash-names/test.sh VM`:** btrfs keeps the names of a folder that share a hash in one item of the disk index,
  and an item has a fixed limit. The test makes such names until no more fit: new files, folders, subvolumes and
  snapshots, renames, moves, hard links, deletes, a cancelled transaction, and streams. Each name too many must get an
  error, `C:` must stay writable, and Windows and Linux must still read every file.
- **`many-links/test.sh VM`:** gives one file more names in a folder than one item of the disk index holds. First one name
  too many, then hundreds at once, then hundreds added, removed and renamed in one save. Each save must end. After a
  restart, no link and no other file may be missing, and Linux must find a sound disk.
- **`benchmark/test.sh ROUNDS VM VM...`:** compares the speed of the same Windows in several
  VMs. Run nothing else on the machine during it.
- **`benchmark/real-computer.ps1`:** measures one disk of a real computer in about a minute. Run it in Windows, from a
  folder on that disk. It removes its own files, and saves the numbers for `compare.ps1`.
- **`benchmark-compare/test.sh`:** compares two saved results. Only what became more than 10 percent slower may be marked.
