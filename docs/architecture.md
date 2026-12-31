# Architecture

Where the code is going. Most of it isn't built yet: the [roadmap](roadmap.md) says what works today.

Two other pages go deeper: [the details](architecture-details.md) of each part, and [the home of each job](homes.md) in
the code.

## The idea

Today the rules of btrfs are written four times. The driver, the boot loader, a library for my tools and the program
that formats a disk each have a copy. When one copy gets a fix, the others don't. I write them once, in Rust. I call
that part **the core**.

The core never touches a disk by itself. It says "I need this block", or "write these, then flush". The driver, the
boot loader or a test does it. So the same code runs in Windows, before Windows starts, and on Linux. There, a test
takes seconds.

The code that talks to Windows stays in C, because Rust can't catch the exceptions of Windows' file cache. I clean
that C code: each job gets one home.

```mermaid
flowchart TD
    tools["My programs: installer, resize, helper"] --> core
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

The work has nine steps. Each one is useful alone or can be undone, and resizing `C:` keeps working all the way.

| Step | What happens | What shows that it works |
| --- | --- | --- |
| 1 | A small piece of Rust runs inside today's driver. It only checks blocks | Windows starts, and nothing is slower |
| 2 | The core can read btrfs, in my tools on Linux | It reads the same as Linux, also on damaged disks |
| 3 | The new boot loader uses it | All start tests pass. The old loader stays in the firmware's list |
| 4 | The core can write a little, on Linux only | It shows what the driver must ask the core |
| 5 | The C code is cleaned: one home for each job, one door to btrfs | Every test still passes, because Windows behaves the same |
| 6 | The core can do everything that the driver needs, on Linux only | Each possible power cut is tried, and Linux checks the disk |
| 7 | **The switch:** the driver gets the core instead of the old C code | It runs on a data disk first, then as `C:` in a virtual machine, then on my laptop |
| 8 | The old C code is deleted | `C:` ran four weeks on my laptop without a problem |
| 9 | Programs wait less during a save | The speed test, and all power cut tests again |

**A driver holds one engine,** the old C code or the core. There is no setting for it, and no line in the boot menu.

**Virtual machines come first.** A new driver or loader passes all tests there before it runs on a real computer.

## Limits I set

- **The new driver leaves some things out.** It reads RAID5 and RAID6 when all disks are there, and never writes them,
  because [btrfs itself](https://btrfs.readthedocs.io/en/latest/Status.html) calls them unstable. It can't send a
  snapshot, run a full balance, or add and remove disks. Linux can do all of these.
- **Today's driver only gets the important fixes:** for bugs that can lose files, and for bugs that turn `C:` read-only.
  Its other bugs wait until the core is in. The core solves those in the btrfs code. The rest get their fix after it.
- **The old save code gets no new features** once the cleaning of the C code starts, in step 5. Each one would be
  written twice. So faster small writes come with the core. The rest of the driver still gets new features.
- **The driver never gets more than 10 percent slower than it was before step 1.** Each step is compared with that same
  driver, measured with five runs of `tests/benchmark`. If those five differ more by themselves, that difference is the
  limit.

## What I chose, and why

### One btrfs core, with no operating system inside

The core never calls out for data. It answers "I need this block", and the driver reads it and asks again. A core that
calls its host and waits is easier to write.

But it would wait inside Windows, often with a lock held. I also looked at `lambutter`, a crate that reads btrfs in a
boot loader. It doesn't check the data of files, and almost nobody uses it.

### Three crates: layouts, reader and writer

A crate is a Rust library. The loader only gets the first two, so it can't write by mistake. The core's code may come
from the C driver, so the core stays under the LGPL.

### The Windows part of the driver stays in C

That is about 38,000 lines: requests, the file cache, rights and sleep. Microsoft's Rust library for drivers calls
itself not ready for production. It has only raw bindings for file systems, and it builds only on Windows. Bindings of
my own would copy each structure of Windows by hand, and one wrong field damages memory without a message.

So a small border connects Rust and C, and the build stays on Linux.

### The core replaces the old engine in one piece

The old engine is about 44,000 lines of C. The index, the free space and the saves share their structures in memory.
Half of them in Rust would give the same data two owners. A second driver beside the old one would need each fix in
the Windows part twice.

### One engine in each driver

The build picks the engine. Both engines in one driver, with a setting for each disk, would be an easier way back.
That needs the setting, a second note from the boot loader, and a line in the boot menu. I left it out, because there
is one laptop and one tester.

The core has every feature that stays before the switch happens, also the scrub and the shrink of `C:`.

### A small Rust loader, with Quibble as the backup

Quibble is today's loader, and it starts Windows in two ways. Normally it lets the firmware read btrfs, and
Microsoft's loader starts Windows. As a backup, it loads Windows alone.

Two starts need the backup: a snapshot that was hibernated, and Secure Boot without the policy file for my driver. The
backup is about 16,600 of Quibble's 29,000 lines. They depend on private structures of Windows, which change with new
versions. So I write only the normal way again, and Quibble stays as a second file.

It needs one small change: it must accept the choice from the first menu.

### What Quibble costs, and when it can go

Quibble's reader limits `C:`. It refuses a disk with a feature that it doesn't know. So `C:` gets no new btrfs feature
as long as Quibble may have to start it. Quibble can go when both starts have another way, and nobody needed it for
six months.

One idea for the snapshot is to hide its `hiberfil.sys`. Microsoft's loader would then start it fresh. This isn't
tried yet.

### A simulated disk, with Linux as the judge

`tests/hard-cut` cuts the power at 12 moments in about 10 minutes, and a wrong order of two writes can hide between
them. On a simulated disk, a test stops after any step and loses any write that was not flushed, in seconds. A formal
model such as TLA+ would be a second copy that the real code can differ from.

Linux judges with `btrfs check` and a mount. My own reader never judges my own writer alone, because both could share
a mistake. The C code around the core is not tested this way, so `hard-cut` and `failing-disk` stay required.

### One background program, `apps/helper`

It warns when `C:` becomes read-only, takes snapshots and updates the driver. A driver can't show a message, and a
snapshot needs administrator rights. A service with a separate window would be two programs to install, sign and
update.

So Windows' Task Scheduler starts one program twice. The worker has the rights: it takes snapshots, checks the disks
and installs updates. The messenger has none, and shows what the worker wrote to a file. `apps/recovery` becomes a
command of this program.

The driver tells the program how each disk is doing.

I don't know yet how it can notice a Windows update before that one starts.

### One folder, `ntfs-compat`, for what only NTFS has

One example is the change journal, a list of the files that changed. Today that code sits between the rest. The core
never knows NTFS. A piece goes in only when [a real program needs it](roadmap.md#what-i-skip-for-now), and what it
stores is a normal file or attribute that Linux can ignore.

A complete NTFS on top of btrfs would be far more code, and most of it would help nobody. Named streams, rights and
reparse points stay outside, because every open looks for them. The marks
of Windows' kernel stay outside too, because each write must check them.

Each piece in the folder has a test, and the test names the program that needs it.

### The driver says "Btrfs"

That is the honest answer to a program that asks for the file system's name. A Windows part on [my
list](ntfs-checks.md) hears "NTFS", because it compares the name and then works the same way. A new name on the list
needs proof of what the program does next. A backup tool that hears "NTFS" may write NTFS structures to the disk.

All 32-bit programs hear "NTFS" today without such proof, and that is an open risk.

## The way back

| What went wrong | What you do |
| --- | --- |
| Windows doesn't start with a new driver | In the boot menu, start the snapshot from before the update. It has the old driver inside |
| The same, but you want today's files | Start Linux and put the old driver file back |
| The new loader doesn't start | Pick the old one in the firmware's list |
| The new core wrote wrong data | Nothing here helps. See below |

- **The old driver can still read what the new one wrote.** The new driver adds nothing to the disk that the last C
  driver doesn't know. A test will check this, with a power cut.
- **An update will take that snapshot by itself.** If the snapshot fails, nothing is installed. This isn't built yet,
  and the new core only comes to a real computer once it is.
- **Wrong data is the one risk without a way back.** A snapshot doesn't help, because all snapshots share one disk and
  one index. Only a full copy on another disk does, and the project doesn't make one for you. So keep a real backup.

## The largest risks

- **Cleaning the C code can break what works today** (step 5). You won't notice any difference when it goes well, only
  when it goes wrong. So it happens in small parts, and the tests run after each one.
- **All btrfs disks of a computer get the new core at the same moment** (step 7). One bad mistake could reach all of
  them. That is why virtual machines run it first.
- **Windows may refuse Rust in the driver.** A Rust library already links into `btrfs.sys`, but Windows has not loaded
  that file yet. Step 1 is small, and answers this question early.
- **It takes long.** The first three steps are already useful alone: they give a smaller loader and faster tests.
