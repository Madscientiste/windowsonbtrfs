# Architecture

Where the code is going. Shaade approved this plan on 30 December 2026. Most of it isn't built yet: the [status
page](status.md) says what works today.

Whoever builds a part also needs [the details](architecture-details.md) and [the home of each job](homes.md).

## The idea

Today btrfs is written four times: in the driver, the boot loader, a library for our tools, and the program that
formats a disk. We write it once, in Rust. We call that part **the core**.

The core never touches a disk by itself. It says "I need this block", or "write these, then flush". The driver, the
loader or a test does it. So the same code runs in Windows, before Windows, and on Linux in seconds.

What talks to Windows stays in C, because Rust can't catch the exceptions of Windows' file cache. That C code gets
cleaned: each job gets one home.

```mermaid
flowchart TD
    tools["Our programs: installer, resize, helper"] --> core
    loader["New boot loader, Rust"] --> core
    windows["Windows part of the driver, C"] --> core
    tests["Tests on Linux, with a simulated disk"] --> core
    core["The core: all of btrfs, once, in Rust"]
    loader -. "starts it when the normal way does not work" .-> quibble["Quibble, the backup loader"]
```

## One real example

You save `notes.txt` in Notepad.

1. The Windows part takes the request. It checks your rights and takes the locks, in one place for all requests.
2. The core picks a free place on the disk. The Windows part writes your text there.
3. The core notes "unsaved" by itself. Nobody can forget it, because only the core can change that note.
4. Within 30 seconds, the core plans a save: a list of writes, with a flush at the right moments. The Windows part
   carries it out.
5. If the power goes out in the middle, the disk still has the complete state from before. A test tries this after
   each single step.

## The order of work

Each step is useful or can be undone, and `C:` can still shrink after each one.

| Step | What happens | How we see that it works |
| --- | --- | --- |
| 1 | A small piece of Rust runs inside today's driver. It only checks blocks | Windows starts, and nothing is slower |
| 2 | The core can read btrfs, in our tools on Linux | It reads the same as Linux, also on damaged disks |
| 3 | The new boot loader uses it | All start tests pass. The old loader stays in the firmware's list |
| 4 | The core can write a little, on Linux only | It shows what the driver must ask the core |
| 5 | The C code is cleaned: one home for each job, one door to btrfs | Every test passes, because nothing may change |
| 6 | The core can do everything we keep, on Linux only | Each possible power cut is tried, and Linux checks the disk |
| 7 | **The switch:** the driver gets the core instead of the old C code | First a data disk, then `C:` in a virtual machine, then the laptop, only with Shaade's go |
| 8 | The old C code is deleted | `C:` ran four weeks on the laptop without a problem |
| 9 | Programs wait less during a save | The speed test, and all power cut tests again |

**A driver holds one engine,** the old C code or the core. There is no setting for it, and no line in the boot menu.

**The laptop, only with Shaade's go.** This holds for each step and each new driver or loader, also when all tests
pass. The approval of this plan is not that go.

## What we decided

- **The new driver leaves some things out.** It reads RAID5 and RAID6 when all disks are there, and never writes them,
  because [btrfs itself](https://btrfs.readthedocs.io/en/latest/Status.html) calls them unstable. It can't send a
  snapshot, run a full balance, or add and remove disks. Linux can do all of these.
- **Until the core is in, today's driver gets fixes for bugs that can lose files or turn `C:` read-only.**
  Other bugs in it wait.
- **No new features in the old save code from step 5 on.** Each one would be written twice. This also stops faster
  safe writes until the core has them. Features everywhere else go on.
- **No step makes the driver more than 10 percent slower.** Five runs of `tests/benchmark` on the driver from before
  step 1 give the fixed numbers. If those five differ more by themselves, that difference is the limit.

## What I chose, and why

- **One btrfs core, with no operating system inside.** It never calls out for data. It answers "I need this block", and
  the driver reads it and asks again. A core that waits for its host is easier to write, but it would wait inside
  Windows, often with a lock held. It comes in three crates: the layouts, the reader and the writer. The loader only
  gets the first two, so it can't write by mistake. The core stays under the LGPL, because its code may come from the C
  driver.
- **The Windows part of the driver stays in C,** about 38,000 lines. Microsoft's Rust library for drivers calls itself
  not ready for production. Bindings of my own would copy each structure of Windows by hand, and one wrong field
  damages memory without a message. I tried the build: a Rust library for `x86_64-pc-windows-gnu` links into
  `btrfs.sys` on Linux, without unwinding code. Windows has not loaded that file yet.
- **The core replaces the old engine in one piece,** about 44,000 lines of C. The index, the free space and the saves
  share their structures, so half of them in Rust would give the same data two owners. A driver with both engines and
  a setting would be an easier way back. I left it out, because there is one laptop and one tester.
- **A small Rust loader, with Quibble as the backup.** Quibble can start Windows without Microsoft's loader. That
  takes about 16,600 lines that depend on private parts of Windows, so I don't write them again. Quibble needs one
  small change: it must accept the choice that was made in the first menu.
- **When Quibble can go:** when nobody needed it for six months, and its two special cases have another answer. The
  first is a snapshot that was hibernated. Hiding its `hiberfil.sys` may solve that one. The second is Secure Boot
  without the policy file for the driver.
- **Quibble's reader limits `C:`.** It refuses a disk with a feature that it doesn't know. So `C:` gets no new btrfs
  feature as long as Quibble may have to start it.
- **The core is tested on a simulated disk, and Linux is the judge.** Such a test can cut the power after any step, in
  seconds. My own reader never judges my own writer alone, because both could share a mistake. Three rules make it
  honest:
  - Every write, flush and erase goes through the plan of the core. The test can't see one outside it.
  - The test remembers every "yes, your file is safe", and compares the disk with it after each power cut.
  - Other work runs between two steps of a save, in random order: readers, writes, a shrink, and failed writes.

  It doesn't test the C code around the core, so the tests in a real Windows stay.
- **One background program, `apps/helper`.** It warns when `C:` becomes read-only, takes snapshots and updates the
  driver. A driver can't show a message, and a snapshot needs administrator rights. So Windows' Task Scheduler starts
  the same program twice: once with rights for the work, and once without them for the messages. The driver tells it how
  the disk is doing. A snapshot before each new driver must exist before the new core reaches the laptop, at least as a
  script. I don't know yet how to notice a Windows update before it starts.
- **One folder, `ntfs-compat`, for what only NTFS has.** The core never knows NTFS. A piece goes in there only when a
  real program needs it, and Linux can still read the disk. A complete NTFS on top of btrfs would be far more code, and
  most of it would help nobody. Named streams, rights, links and the marks of Windows' kernel stay outside the folder,
  because every open or every write has to look at them.

## The way back

| What went wrong | What you do |
| --- | --- |
| Windows doesn't start with a new driver | In the boot menu, start the snapshot from before the update. It has the old driver inside |
| The same, but you want today's files | Start Linux and put the old driver file back |
| The new loader doesn't start | Pick the old one in the firmware's list |
| The new core wrote wrong data | Nothing here helps. See below |

- **The old driver must be able to read what the new one wrote.** So the new driver adds nothing to the disk that the
  last C driver doesn't know. A test proves it, with a power cut.
- **An update makes the snapshot itself,** or it stops.
- **Wrong data is a known and accepted risk.** A snapshot doesn't help, because all snapshots share one disk and one
  index. Only a full copy on another disk would. Shaade accepts this risk, so step 7 doesn't wait for a copy.

## The largest risks

- **Step 5 changes old code that works,** and nobody sees anything new. It starts with the smallest part. If that
  doesn't get simpler, we stop.
- **On the laptop, all btrfs disks switch at the same moment.** That is why the virtual machines run the new driver
  first.
- **Windows may refuse Rust in the driver.** Step 1 finds that out, for little work.
- **It takes long.** Steps 1 to 3 already give a smaller loader and faster tests, even if we stop there.
