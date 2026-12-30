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

The large choices have a page each: [the core](decisions/2026-12-30-one-btrfs-core.md), [C in the
driver](decisions/2026-12-30-driver-languages.md), [two loaders](decisions/2026-12-30-two-boot-loaders.md), [replacing
the C](decisions/2026-12-30-replace-the-c.md), [tests](decisions/2026-12-30-tests-without-windows.md), [the
helper](decisions/2026-12-30-background-program.md) and [what only NTFS has](decisions/2026-12-30-ntfs-compat.md).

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
