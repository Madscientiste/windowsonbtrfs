# Tools for faster and smaller tests

Ideas for new `wob` commands. None of them exists yet, and each gain is calculated, not measured.

## Why

- **Space:** on my server, the lab, the scratch folders and the worktrees reach their limit of 180 GB.
- **Time:** 13 of the 21 tests of the `features` layer take 44 minutes, one after the other. For the `damage` layer,
  10 of 21 take 61 minutes.
- **What repeats:** each test starts Windows, signs in and stops, which takes 45 to 90 seconds.

Building the driver takes 15 seconds, so it is not the problem.

## The rule: each layer trusts the one below

Each layer is tested once, in its own place. The layer above starts from its finished result and doesn't
test it again. A test loads only what it needs, and a stand-in plays the rest.

| Layer | Its own test | The next layer then trusts |
| --- | --- | --- |
| One block of btrfs | Rust on Linux, in milliseconds | that a bad block is refused |
| Reading and saving a disk | once the core exists: a simulated disk on Linux, in seconds. It also plays the power cuts | that a save is whole |
| The Windows part of the driver | one short Windows start for each promise | that files work as programs expect |
| Whole Windows: start, sleep, updates | a few long tests, before a merge or a release | |

- **The lowest layer gets the most tests,** because a mistake there loses files, and a test there costs almost nothing.
- **Cheap tests run first.** When one fails, the layers above don't start.
- **Shared runs find what single tests miss.** A failure there is [replayed](#8-wob-replay-run-find-what-broke) in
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

`wob` already waits when 4 VMs run on the server. This option starts several tests from one command. At the end it
prints one line for each layer, and the path of the log only for a failure: `features: 20 passed, 1 failed: resize,
"disk check found errors"`.

- **Gain:** the 44 minutes become about 19.
- **Risk:** a busy server makes timing tests fail. So a failed test runs once more, alone, and both results are shown.
- **Never side by side:** the `speed` layer.

### 3. A disk budget inside `wob test`

It refuses to start above the limit or below 25 GB of free space, and shows what `wob clean` could remove. Each
`test.toml` says how much room its test needs.

### 4. `wob test --changed`: pick the tests for a change

This exists. `tests/covers.toml` names the tests of each source file. The command picks those tests for a branch. A file
that every start of Windows needs adds a fixed core: `quick`, `boot`, `features`, `random-writes`, `hibernate` and
`power-cut`.

- **Gain:** a change in one file of the driver needs about 35 minutes instead of 105, before tool 2 helps too.
- **Risk:** the highest here, because a wrong list hides a bug. A file without a line in that list picks everything, and
  so does a header, or a line that is only a guess. The full layers still run before a merge.

### 5. `wob vm save`: VMs with programs inside

It keeps one Windows with Chrome, VS Code and VLC, and a fresh one from the newest installer. `wob vm renew` makes
them again.

- **Gain:** about 5 minutes for each run of `tests/apps`, for 2 to 5 GB of space.
- **Risk:** programs that an old driver installed can carry its mistakes. So the test from an empty Windows stays,
  before a release.

### 6. `wob test --together`: several tests in one Windows

Starting Windows costs more than many tests, and a real computer never does one thing at a time. So tests share one
Windows, one after the other or at the same moment.

- **Power cuts, sleep and disk errors can be shared too.** Several programs write, then one power cut hits all of them.
  After the restart, each test checks its own files. One cut then says much more than today.
- **Real programs run beside the tests:** Chrome, VS Code, VLC and FL Studio, from the prepared VM of tool 5. A game
  needs a real graphics card, so that one stays on the laptop.
- **Each test cleans up.** `wob` compares files, programs and settings before and after it. What a test leaves behind
  is a failure of that test.
- **Its own Windows** is only for a test that changes how Windows starts, such as `secure-boot`.
- **One test alone stays easy:** `wob test NAME` runs only that one, as today.

### 7. One timeline for each run

Everything goes into one log with the same clock. That is each step of each test, the driver's messages, and what the
host did, such as "power cut". It also holds the driver, the tests, their order and their random numbers.

### 8. `wob replay RUN`: find what broke

A failed test already prints the command that runs it again. This one repeats a whole run. It takes the timeline of a
failed run and does the same again: the same tests, order, random numbers and moment of the cut. Then it makes the run
smaller by itself:

1. Each test runs alone. If one fails, the bug is there.
2. If none fails, it tries half of them together, then half of that. The answer is the smallest group that still fails,
   such as "`resize` with Chrome open".
3. If nothing fails again, it says so, and keeps the timeline. Two runs never have exactly the same timing, so each try
   runs a few times.

## Four tests at once, or three?

This isn't measured yet, and the measurement comes before tool 2 is built. Four are worth it when the 13 measured tests take less than 30 minutes together, and at most one
of them fails only because the server is busy. Otherwise, also when
the result is unclear, three is the better number.

## Not now

- **Compressing the base VMs** saves about 16 GB. But everyone who tests on the server shares them, so changing
  one can break somebody else's test. The other ways to save space are safer.
- **Saving a running Windows** and going on from there saves about 35 seconds for each start. But the old driver is
  inside, it hides mistakes at the start, and my server's QEMU 6.2 can't save its NVMe disk.
