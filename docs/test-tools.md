# Tools for faster and smaller tests

**Proposed on 30 December 2026.** Shaade has not approved this page yet, and [some
decisions](requirements.md#open-decisions-for-shaade) are open.

These are new `wob` commands, in the order to build them. Each gain is calculated, not measured.

## Why

- **Space:** on our server, the lab, the scratch folders and the worktrees reach their limit of 120 GB.
- **Time:** 13 of the 21 tests of the `features` layer take 44 minutes, one after the other. For the `damage` layer,
  10 of 21 take 61 minutes.
- **What repeats:** each test starts Windows, signs in and stops, which takes 45 to 90 seconds. A new driver needs a
  whole Windows start too, only to copy one file.

Building the driver takes 15 seconds, so it is not the problem.

## The rule: each layer trusts the one below

Shaade's rule (2026-12-30): a layer is tested once, in its own place. The layer above starts from its finished result
and doesn't test it again. A test loads only what it needs, and a stand-in plays the rest.

| Layer | Its own test | The next layer then trusts |
| --- | --- | --- |
| One block of btrfs | Rust on Linux, in milliseconds | that a bad block is refused |
| Reading and saving a disk | a simulated disk on Linux, in seconds. It also plays the power cuts | that a save is whole |
| The Windows part of the driver | one short Windows start for each promise | that files work as programs expect |
| Whole Windows: start, sleep, updates | a few long tests, before a merge or a release | |

- **The lowest layer gets the most tests,** because a mistake there loses files, and a test there costs almost nothing.
- **Cheap tests run first.** When one fails, the layers above don't start.
- **Shared runs find what single tests miss.** A failure there is [replayed](#10-wob-replay-run-find-what-broke) in
  smaller groups, until the cause is alone.
- **One test for each seam.** A stand-in can be wrong about the real thing. So a few real power cuts, a real failing
  disk and a real Windows stay.
- **No second test for the same promise.** A new test names what no other test shows. If it can't, it isn't added.
- **Today's C driver has no such low layer.** Its save code only runs inside Windows, so its tests stay slow until the
  core replaces it.

## The tools

### 1. `wob clean`: remove old things safely

It lists old runs, builds and VMs with their size. `wob clean --mine` moves what its caller made to the trash. It
never touches a base in use, a running VM, or something without a maker's name.

- **Gain:** about 10 GB.
- **It needs:** a maker's name on each run and build. Only named builds have one today.
- **Risk:** the log of a failed run could go, so logs stay for 14 days.

### 2. `wob test --jobs 4`: run a set side by side

It counts the VMs of everyone, and waits when 4 run. At the end it prints one line for each layer, and the path of the
log only for a failure: `features: 20 passed, 1 failed: resize, "disk check found errors"`.

- **Gain:** the 44 minutes become about 19.
- **Risk:** a busy server makes timing tests fail. So a failed test runs once more, alone, and both results are shown.
- **Never side by side:** the `speed` layer.

### 3. `wob vm shrink`: compress the base VMs

It writes a compressed copy, compares both with `qemu-img compare`, then swaps them. Only reading is compressed, and a
base never changes.

- **Only with Shaade's go:** all agents share these VMs, and nobody may change one that another agent made. This is
  [an open decision](requirements.md#may-we-replace-the-shared-base-vms-with-compressed-copies).
- **Gain:** about 16 GB, from a sample of 300 pieces of each disk.
- **Risk:** reading needs more processor time. So `speed` compares two bases that are both compressed, or both not.

### 4. A disk budget inside `wob test`

It refuses to start above the limit or below 25 GB of free space, and shows what `wob clean` could remove. Each
`test.toml` says how much room its test needs.

### 5. `wob test --changed`: pick the tests for a change

Each `test.toml` names the files that it covers. The command picks those tests for a branch, plus a fixed core:
`quick`, `boot`, `features`, `random-writes`, `hibernate` and `power-cut`.

- **Gain:** a change in one file of the driver needs about 35 minutes instead of 105, before tool 2 helps too.
- **Risk:** the highest here, because a wrong list hides a bug. A file that no test names picks everything, and the
  full layers still run before a merge.

### 6. `wob vm driver`: change the driver without starting Windows

The base always loads a file with a fixed name. A small Linux replaces that file, as `tools/lab/linux-vm.sh` can
already do.

- **Only on your own VM:** the driver goes into a new overlay. A base that already loads that fixed name is a new base
  beside the old one, so no shared VM changes.
- **Gain:** 35 to 80 seconds, and about 450 MB, for each build.
- **Risk:** Windows then never installs the driver itself. So one test keeps today's way.

### 7. `wob vm save`: VMs with programs inside

It keeps one Windows with Chrome, VS Code and VLC, and a fresh one from our newest installer. `wob vm renew` makes
them again.

- **Gain:** about 5 minutes for each run of `tests/apps`, for 2 to 5 GB of space.
- **Risk:** programs that an old driver installed can carry its mistakes. So the test from an empty Windows stays,
  before a release.

### 8. `wob test --together`: several tests in one Windows

Starting Windows costs more than many tests, and a real computer never does one thing at a time. So tests share one
Windows, one after the other or at the same moment. Shaade asked for this on 30 December 2026.

- **Power cuts, sleep and disk errors can be shared too.** Several programs write, then one power cut hits all of them.
  After the restart, each test checks its own files. One cut then says much more than today.
- **Real programs run beside the tests:** Chrome, VS Code, VLC and FL Studio, from the prepared VM of tool 7. A game needs
  a real graphics card, so that one stays on the laptop.
- **Each test cleans up.** `wob` compares files, programs and settings before and after it. What a test leaves behind
  is a failure of that test.
- **Its own Windows** is only for a test that changes how Windows starts, such as `secure-boot`.
- **One test alone stays easy:** `wob test NAME` runs only that one, as today.

### 9. One timeline for each run

Everything goes into one log with the same clock: each step of each test, the driver's messages, and what the host did,
such as "power cut". It also holds the driver, the tests, their order and their random numbers.

### 10. `wob replay RUN`: find what broke

It takes the timeline of a failed run and does the same again: the same tests, order, random numbers and moment of the
cut. Then it makes the run smaller by itself:

1. Each test runs alone. If one fails, the bug is there.
2. If none fails, it tries half of them together, then half of that. The answer is the smallest group that still fails,
   such as "`resize` with Chrome open".
3. If nothing fails again, it says so, and keeps the timeline. Two runs never have exactly the same timing, so each try
   runs a few times.

## Three experiments first

An unclear result counts as "no".

| Before tool | Try | Stop when |
| --- | --- | --- |
| 2 | Run the 13 measured tests with four side by side | it takes over 30 minutes, or two tests fail only because of load. Then use three |
| 3 | Compress a copy of `win11-btrfs`, and start each three times | it saves less than 25 percent, or a start takes 5 seconds longer |
| 6 | Replace the driver from Linux, start Windows, compare the loaded file, run `btrfs check` | two tries fail |

## Not now

- **Saving a running Windows** and going on from there saves about 35 seconds for each start. But the old driver is
  inside, it hides mistakes at the start, and our QEMU 6.2 can't save its NVMe disk.

`boot`, `start-features`, `secure-boot`, `backup-start`, `hibernate`, `snapshot`, `damaged-copies` and `failing-disk`
need a real start each time. So does every test with `cut` or `asleep` in its name.
