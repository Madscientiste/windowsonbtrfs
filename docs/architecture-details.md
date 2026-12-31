# Architecture: the details

This page continues [the architecture](architecture.md), for people who want to read or change the code. It says who
owns what, how the parts talk, and which rules the code follows. [Another page](homes.md) gives each job its home.
Names in the sketches may change, but not who asks whom.

Some plain words stand for btrfs terms here. The index is the trees of btrfs, and a save is a commit. A piece is an
extent of a file, an area is a block group, and the log is the tree log. An address is a place in btrfs' own numbering,
and a place is where the data lies on one disk. A host is whatever uses the core.

## The parts

```mermaid
flowchart TD
    subgraph apps ["Programs that a person runs"]
        tools["Installer, resize, wob"]
        helper["Helper: warnings, snapshots, updates"]
    end
    subgraph system ["What runs under Windows"]
        loader["Boot loader, Rust"]
        windows["Windows part of the driver, C"]
        border["Border of the driver, Rust"]
    end
    subgraph core ["The core, no operating system"]
        write["btrfs-write"] --> read["btrfs-read"] --> format["btrfs-format"]
    end
    subgraph shared ["Shared, not btrfs"]
        contract["contract"]
        codec["codec"]
    end
    tools --> read
    tools --> contract
    helper --> contract
    loader --> read
    loader --> shared
    windows --> border
    border --> write
    border --> shared
    sim["simdisk, only in tests"] --> write
```

An arrow means "uses". The core has no arrow to anything outside itself. That is the most important rule on this page.

| Part | What it does | Never knows |
| --- | --- | --- |
| `crates/btrfs-format` | Layouts, checksums, the check of one block, names, unknown features | what a disk request is |
| `crates/btrfs-read` | Which disk holds an address, the index, files, snapshots, Linux's log | that writing exists |
| `crates/btrfs-write` | Changes, free space, saves, the driver's own log | threads, Windows, what a program is |
| `crates/contract` | The boot note, the numbers of the driver's requests, shared names | who uses it |
| `crates/codec` | zlib and zstd in C, LZO in Rust | btrfs |
| `system/driver/core` | The border: turns C calls into core calls | requests, users |
| `system/driver/src` | Requests, cache, rights, sleep, disk requests, locks | how a block looks inside |
| `system/loader` | Menu, snapshots, the note, start of Microsoft's loader | how to save |
| `system/backup-loader` | Quibble, with its own old btrfs reader | the core |

- **Packed data:** the core says where it is and how it is packed. The host unpacks it with `codec`.
- **Panic:** the finished library must not contain Rust's panic functions. A build check looks for their names.
- **The C headers** of the border and of `contract` are made at each build, by `cbindgen`. Nobody edits them.
- **The boot note never changes.** It is the note that the boot loader leaves for the driver. An old driver ignores a
  note of another size, so new content needs a note with a new name.

## Who owns what in the driver

Inside the driver, the core is not one object behind one lock. Windows' cache takes the lock for the whole disk
"shared" before it sends a write. If that write then needed the lock alone, the thread would wait for itself. So each
part of the state has one home and its own locks. There are three kinds of lock:

- **`tree_lock`** is for the whole disk. Many threads can hold it "shared", or one thread holds it "alone".
- **The file's lock,** `Header.Resource`, has the same two forms. Each open file has one.
- **A short lock** is held for a few steps in memory, never while a disk works.

| State | Its home | Lock |
| --- | --- | --- |
| The index and its blocks in memory, the number of the next save | core, `Volume` | `tree_lock`: shared to search and to add a block, alone to save or to forget blocks |
| The list of changed files | core, `Volume` | its own short lock |
| The list of subvolumes | core, `Volume` | `tree_lock`: shared to read, and only a save changes it |
| The next file number of a subvolume | core, `Volume` | one atomic number |
| Which disk places belong to an address | core, `Map` | its own short lock, and the answer is copied out |
| Free space, promised space, the waiting list | core, `Space` | its own short lock |
| An open file: pieces, checksums, size, and [two numbers](#is-it-safe) for its changes | core, `File` | the file's lock to read. To change it, `tree_lock` shared too |
| The names in an open folder | core, the `File` of the folder | the folder's lock for names, `dir_children_lock`. To change them, `tree_lock` shared too |
| The log, for files that must be safe at once | core, `Log` | `commit_lock`, plus `tree_lock` shared |
| A save that is planned or running | core, `Plan`, then `Save` | `commit_lock` |
| The health of the disk: good, read-only or failed | C | one atomic value |
| Handles, sharing rights, cache sections, transactions, the page file, the gate for sleep | C | as today |

The C code takes the two large locks. The core never takes `tree_lock` or a file's lock. For the short locks it uses a
small trait, `Short`. The driver gives it a Windows lock, and the tests a plain one.

**Rules for the locks**

1. **One order:** `commit_lock`, `tree_lock`, the lock for a file's size, the list of open names, the file's lock, the
   folder's lock for names, `Map`, then `Space`.
2. **No memory is requested under a short lock.** Otherwise a write of the page file can wait for itself.
3. **Whoever changes a file holds `tree_lock` shared, and that file's lock alone.** For names it is the folder's lock
   for names. Then no change can come between a plan and its `seal`. Some places in C don't do that yet, see below.
4. **Reading a file takes no `tree_lock`.** So a read may still run while a save holds it alone. A save may read a
   `File` freely, but it changes one only with that file's lock.
5. **The border asks Windows how `tree_lock` is held,** before each call that needs it. Rust checks this for its own
   code, but not for C.

**Places that miss a lock today:** `set_basic_information`, `drv_set_ea`, `set_file_security` and `set_inode_info`
take only the file's lock. That is safe with the old save, which takes it too. The cleaning of the C code fixes them,
in step 5.

## How the parts talk

The core never reads or writes a disk. It says what it needs, and the C code does it.

### Reading: ask, fetch, ask again

C asks the core for an item of the index. The core answers with the item, or with the block that it needs first.

```rust
pub enum Look<T> { Found(T), Absent, Need(Need) }        // Need: "read this block, then ask me again"
pub enum Given { Kept, Next(Need), Damaged }             // Next: "that copy is bad, read this one"

impl Volume {
    pub fn find(&self, tree: TreeId, key: &Key) -> Result<Look<Item<'_>>, Error>;
    pub fn give(&self, need: Need, block: Option<&[u8]>) -> Result<Given, Error>;   // None: the disk gave an error
    pub fn forget(&mut self, most: usize);               // remove blocks from memory, down to a limit
}
```

A `Need` names one place on one disk, and how to check what comes back. `File` has the same two calls for its data.

- **One loop in C** asks, reads and gives. Its caller holds `tree_lock` shared from before the loop until the end of
  its whole operation. So the index can't move, and no block leaves memory. The loop ends after one question per
  level and copy.
- **Adding a block needs no lock alone.** It is one atomic step. A thread that asked for the lock alone would wait for
  itself.
- **`forget` runs every 30 seconds,** also without a save. Otherwise a read-only disk fills the memory. It never
  removes a block that the disk doesn't have yet.
- **The good copy repairs the bad one,** as today. The core never uses a bad copy.

### Writing into a file

The data of a file goes to the disk at once, to a free place. The index only learns about it at the next save.

1. **`Space` gives a free place,** and sets aside what a later save needs. A full disk gives an error here.
2. **C writes the data** to that place.
3. **`File` takes the new piece** and gives back the old one. The old one goes on the waiting list.

When the write fails, the place goes back and the file stays as it was.

### Saving: plan, tell, execute

A save has three parts. The core plans every block that must change. It tells each open file where its pieces went.
Then it hands out the writes and flushes one by one, and C carries them out.

```rust
impl Volume { pub fn plan(&mut self, extra: &[Extra], now: Time) -> Plan<'_>; }
pub enum Planned<'a> {
    Need(Need),                                          // read a block, then `give`
    Copy { to: &'a [Place], data: &'a [u8] },            // moved data of a shrink, into free space
    NoRoom, Ready,                                       // no memory, or complete
}
impl Plan<'_> {
    pub fn next(&mut self) -> Result<Planned<'_>, Error>;
    pub fn give(&self, need: Need, block: Option<&[u8]>) -> Result<Given, Error>;
    pub fn seal(self) -> Sealed;                         // only after Ready, and it can't fail
}
impl Sealed {
    pub fn tell(&self, file: &mut File);                 // each open file with a moved piece, under its own lock
    pub fn told(self) -> Save;
}
pub enum Step<'a> {
    Write { to: &'a [Place], data: &'a [u8] },
    Flush,                                               // wait for all writes, then flush every disk
    Publish { to: &'a [Place], block: &'a [u8] },        // the superblock
    Saved,                                               // only now may anyone say "it is safe"
    Erase { what: &'a [Place] },                         // tell the disk that these are empty, and wait for it
    End,                                                 // only now call `finish`
}
impl Save {
    pub fn next(&mut self) -> Step<'_>;
    pub fn done(&mut self, result: Outcome);
    pub fn finish(self, vol: &Volume);                   // the waiting space of this save is free now
}
```

- **A plan is all or nothing.** Until `seal`, the index and the files are unchanged. When memory is missing, C throws
  the whole plan away, lets `tree_lock` go, waits, and plans again. Half a plan would store a file without its name.
- **Moved pieces are told before anyone else runs.** The data is already on its new place then. If a file heard it
  later, the next save would store the old place again.
- **After `told`,** `tree_lock` can change from alone to shared until `finish`. The first version keeps it alone while
  it writes the index, as today. A later version changes that, so that programs wait less (step 9).
- **`Extra`** is work that must be in the same save, such as a new snapshot. Nobody starts a save inside other work.

**The waiting list** holds each freed place and each removed area, with the number of its save. Nobody uses them
before `finish` of that save. When the free space of an area is loaded from the index, these places are left out too.
Without this, a power cut finds the old index with new data under it.

**Erasing (TRIM)** comes after `Saved` and before `finish`. Earlier, a power cut finds the old index without its data.
Later, the erase removes what a program just wrote there. When an erase fails, nothing is lost and the save goes on.

**When a write or a flush fails for good,** the disk is failed. It stays readable, but each later question "is it
safe?" gets an error until the disk is mounted again. The same holds after a minute without memory. A failed flush is
never tried again. A disk that was read-only from the start is different: nothing changed there, so the answer is yes.

### Is it safe?

A program can ask whether its file is on the disk. A wrong "yes" loses a file, so this is the strictest rule here. The
answer can come from a full save, or from **the log**, which is a small save for one file.

Each `File` has two numbers, because one is not enough:

- **The save that will store it:** each change writes down the number of the next save. `seal` moves that number on.
- **The count of its changes:** each change adds one. A write in place counts too. It moves no piece, but its data
  still needs a flush.

The rules:

1. **C first writes out what Windows' cache still holds** of the file. If that fails, the program gets the error.
   Then the question notes both numbers.
2. **The path comes first.** When no save has the present name of the file, or of a folder above it, only a full save
   gives the answer.
3. **The log notes the count when it reads the file,** under the file's lock. It keeps that count only after its last
   flush. A write that comes in between isn't in the log, so it must not count.
4. **A full save empties the log,** and the log then forgets all counts. A changed file keeps its `File` and its count
   in memory until a full save, also when every program closed it. Only after that save may it count from zero.
5. **The answer is yes** when the noted save has reached `Saved`, or when the log kept the noted count or a higher one.
6. **When the log can't hold a change,** such as a shorter file or a running transaction, it stores nothing of that
   file. A full save gives the answer.

**Why one number fails:** the next save is 42. A database writes A and asks. The log stores A, so "42" is safe. The
database writes B, which also carries 42, and asks again. The answer is yes, and a power cut loses B.

### Hard cases

- **Windows' cache writes a page** on a thread that already holds `tree_lock` shared and the file's lock. So no write
  may need `tree_lock` alone.
- **The page file never enters the core.** C keeps its real places in memory that is never paged out. The core
  promises that this space doesn't move.
- **The undo of a transaction** reads the old checksums first. Only then does it change the file and remove the note,
  in one hold of `tree_lock`. So a save sees both or neither.
- **Before sleep,** the save tries for its locks for about a second and plans once. Otherwise it gives up, and the
  disk is as after a power cut. A save that is running stops at the gate and goes on after waking up.
- **At a mount,** the core replays a log that another system left. When it can't, the disk stays read-only. It never
  ignores a log.
- **A balance that Linux left unfinished** stays paused. A cut shrink leaves nothing to finish.

## The new boot loader

The firmware can't read btrfs, so the loader stands between the firmware and Microsoft's loader. It reads only, with
one exception.

- **It gives Microsoft's loader a file interface.** Through it, that loader reads Windows from btrfs.
- **It guards a hibernated session.** It marks the session as used before anything else starts. When Windows refuses
  to wake up, it discards the session and restarts.
- **That mark is its only write.** It overwrites the first page of `hiberfil.sys` in every copy, then flushes. It
  refuses a file with checksums, compression or holes, and a copy on another disk.
- **It starts Quibble** for the backup start. First it takes its own file interface away, because Quibble brings the
  same one. This isn't tested yet.

## The simulated disk

`simdisk` is the disk under the core in the tests on Linux. A test can stop after any step, and lose any write that
was not flushed. Linux judges the result, with `btrfs check` and a mounted disk.

- **Every write, flush and erase goes through the plan of the core.** One outside it would be invisible to the test.
- **Every "yes, your file is safe" is remembered.** After each power cut, the test compares the disk with it.
- **Other work runs between two steps of a save,** in random order: open readers, writes, a shrink, removed areas, and
  failed writes.

## Rules for the code

The core runs inside the kernel of Windows, where a panic stops the whole computer. Memory can run out there too.

- **Damaged data is an error, never a panic.** Raw bytes become a type only after all checks.
- **Few kinds of errors:** `Damaged`, `Unsupported`, `NoMemory`, `NoSpace`, and `Bug` with a line number. After a
  `Bug`, that disk is failed and Windows goes on.
- **The core refuses in `clippy`:** `unwrap`, `expect`, `panic!`, `list[i]`, plain `+` on numbers from a disk, and
  each call that requests memory without an error, such as `push`.
- **Reserve, then change:** each step first finds its blocks and its memory.
- **Refuse early:** what a save can't store is refused when the program asks.
- **`unsafe` stays in five places:** the border, the loader's firmware file, `codec`, one list type, and the table of
  blocks.
- **Memory of a program:** Rust never makes a slice of it, because the program can change it. C copies it first.
- **Exceptions:** C catches all of them before it calls Rust or returns to it. Rust calls Windows only for memory,
  short locks, the question about `tree_lock`, and a panic.
- **Stack:** no recursion, and no local buffer over 512 bytes. A kernel thread has about 24 KB.
- **No `async`,** because it hides where the code waits. **No clock,** so a test always gives the same result.
- **What the core writes must stay readable** for the last C driver and for Quibble. This covers log items and both
  kinds of features. An unknown "read-only" feature makes the disk read-only, and then a snapshot can't start.

## More about the steps

The [order of work](architecture.md#the-order-of-work) lists all nine steps. These five have more to say. After each
step, `tests/resize` and `tests/resize-cut` show that `C:` can still change its size.
Old code is only deleted when no later step needs it.

- **Step 1, a small piece of Rust in the driver:** the core checks each index block beside the C code, and reports a
  difference.
- **Step 4, the core writes a little:** one changed file, one save, one log entry. This shows what the header between C
  and the core needs, and how many writes and flushes a safe write takes.
- **Step 5, the C code is cleaned,** in this order:
  1. The list of words from [the homes page](homes.md#how-it-stays-that-way), in `wob check`. One header for each
     folder.
  2. The small homes that all others need: the folder `base`, disk requests, health, save.
  3. [Begin and end](homes.md#begin-and-end-a-request), first for the 20 simplest requests.
  4. The missing locks from above. Then changes, sizes, streams, attributes and new files.
  5. The header of the core as the only door. A thin C file answers it for the old engine. The old btrfs code moves
     behind that door once, unchanged.
- **Step 6, the core can do everything:** the same changes also go to the C driver in a virtual machine, and both
  disks must match.
- **Step 7, the switch:** RAID5 and RAID6 become read-only, and requests that the new driver leaves out answer "not
  supported". `FSCTL_BTRFS_QUERY_BALANCE` stays, because `wob-resize` follows a shrink with it. Before the switch, two
  tests must show that the way back works. In one, the new driver writes, the power is cut, and a snapshot with the
  old driver starts. The other one puts the old file back from Linux.

**What would change this plan:**

- **Windows refuses a driver with Rust inside.** Then the core can't run in the driver at all.
- **The design makes the driver too slow,** past [the limit](architecture.md#limits-i-set).
- **`btrfs check` finds an error that the simulated disk missed.** Then the simulation is wrong, and its results can't
  be trusted until it is repaired.
- **The old btrfs code can't be separated.** If the rest of the C code still uses the index or the free space at more
  than about 50 places after step 5, the switch can't happen in one piece.
- **The cleaned code isn't simpler.** The first 20 requests show it: they should get shorter.
