# One home for each job

This is the plan for cleaning the C code of the driver, which is [step 5](architecture.md#the-order-of-work) of the
architecture. Every job gets one place in the code. This page says which place, and how it stays that way. Most of these
files don't exist yet. Paths start in
`system/driver/src`.

## The problem, in one example

A program sets a file to "hidden". The driver enters, checks the disk, checks the rights and takes the lock. It
changes the mark, raises the version and notes "unsaved". Then it tells other programs, and answers.

Only one of these nine things is about "hidden". The other eight are written again for the size, the name, the rights,
and dozens of other requests. When one copy misses a step, the mistake is hard to see. Afterwards, "hidden" is one
line in a table and one short function.

These jobs were the most scattered on 30 December 2026:

| Job | Then | The new home |
| --- | --- | --- |
| Begin and end a request | the disk's lock taken at 98 places in 19 files | `request/request.c` |
| Mark a change | "unsaved" at 104 places in 15 files | `File` in the core, `files/changed.c` |
| Named streams and Windows' attributes | 136 branches in 14 files | `files/stream.c`, `files/attributes.c` |
| Save, then forget blocks | 38 places in 13 files | `volume/save.c` |
| Which copy is right | 37 checks in 5 files | `give` in the core |
| Make a new file | 27 places in 6 files | `new_file` in the core, `files/new-file.c` |
| The size of a file | 96 places in 8 files | `files/size.c` |
| Stop writing to a disk | 17 places in 7 files | `volume/health.c` |
| Take and free space | 45 list changes in 9 files | `Space` in the core |
| Say what went wrong | 1,165 messages in 29 files | the macro `TRY`, `core/status.c` |

`windows/fsctl.c` and `start/btrfs.c` hold many jobs that share nothing. Neither file exists afterwards.

## The inside of the Windows part

```mermaid
flowchart TD
    W["Windows"] --> R["request: every way in, begin and end"]
    R --> S["start: load, mount, boot, sleep"]
    S --> N["ntfs-compat: journal, transactions, the name NTFS"]
    N --> F["files: open, new, read, write, size, names, rights, snapshots"]
    F --> V["volume: save, health, disks, resize, scrub"]
    V --> C["The core, through one header"]
    V --> D["disk-io: one way to a disk"]
    D --> B["base: locks, open files, Windows' cache, gate for sleep, errors"]
```

A folder may call every folder below it, and never one above it. Each folder has one header for others, and a private
one for itself.

| Folder | It knows | It must not know |
| --- | --- | --- |
| `request` | Windows' requests, rights, which locks a request needs | what a file or a snapshot is |
| `start` | loading, finding disks, mounting, sleep | how a request is handled |
| `ntfs-compat` | what Windows or a program expects from NTFS only | how a btrfs block looks |
| `files` | Windows' security, one open file, the folder it is in | how to answer a request, how a btrfs block looks |
| `volume` | one whole disk: saves, health, size | open handles of programs |
| `disk-io` | disk requests, trying again | btrfs, files |
| `base` | how to take a lock, which files are open, when writes must wait | why somebody needs it |

**The main rule:** a function that does the work never takes the disk's lock, never answers Windows, and never builds
a disk request. It gets a `request` with everything ready, and returns a status.

**`base` holds what several folders need,** so nobody has to call up:

- **`base/locks.c`** is the only file that takes the disk's lock. Only eight files may use it: `request/request.c`,
  `base/cache.c`, `ntfs-compat/transactions.c`, `volume/save.c`, `volume/scrub.c`, `volume/lock.c` to close a disk,
  `start/mount.c`, and `start/arrival.c` for a disk that comes or goes.
- **`base/open-files.c`** lists the open files, each with its lock, its `File` of the core, and its place in Windows'
  cache. A save uses it to tell each file about moved pieces. It needs nothing else from `files`.
- **`base/cache.c`** flushes and drops pages in Windows' cache, and gives that cache the locks that it asks for.
- **`base/gate.c`** holds back every write during sleep. `disk-io` goes through it. `start/sleep.c` closes and opens
  it.

**When a lower folder must wake an upper one,** the upper one hands it a function before. This happens in four
places:

- **The gate** calls `start/sleep.c` when the computer runs again.
- **A save** calls `request.c` when a file is safe.
- **`files` asks `ntfs-compat`** when a file is opened, loaded or closed, when a name is made, moved or deleted, and
  when a folder is listed. A transaction may hold that file.
- **`volume` asks `ntfs-compat`** before a disk is locked or removed, and before a file goes into the log.

The step `prepare` is above `ntfs-compat`, so it calls it directly before a change. A function that is called with locks
held never takes the disk's lock.

For a change through a handle, such as a write, the old state and its undo note are there before the change. For a name
that is made or moved, the note is prepared before and written right after, in the same hold of the lock.

The [architecture](architecture.md#what-i-chose-and-why) says why `ntfs-compat` is a folder of its own, and what may
go in it.

## One way to do each common thing

### Begin and end a request

Every way into the driver goes through `request/request.c`. It has four small steps, always in this order:

1. **`check`:** the disk is mounted and healthy, and the program may do this. The driver holds no lock yet.
2. **`prepare`:** what must wait before the locks of the driver. A transaction keeps the old state. For a write,
   Windows' cache must have room: with the driver's lock held, the save that makes room could never start.
3. **`take`:** the driver's locks, in [the one order](architecture-details.md#who-owns-what-in-the-driver). It takes
   only what this thread doesn't hold yet.
4. **`finish`:** gives the locks back, sends the messages to other programs, then ends the request.

A request can end in three ways. Mixing them up completes a request twice, and that crashes Windows.

| The work returns | What it means | What `finish` does |
| --- | --- | --- |
| a status of Windows | it is over | completes the request |
| `LATER` | it must wait, and this thread may not | locks the program's memory in place, and gives the request to a worker. The worker starts again at `check`, and may wait |
| `KEPT` | somebody else completes it: Windows' list of watched folders, a save, another driver | never touches Windows' request again, because it can be gone already |

**Most requests are one row in a table,** and one function runs them all:

```c
static const struct operation operations[] = {
    // Windows' number               the function    locks                    the handle needs       the disk
    { FSCTL_BTRFS_CREATE_SUBVOL,     create_subvol,  DISK,                    FILE_ADD_SUBDIRECTORY, WRITABLE },
    { FSCTL_GET_RETRIEVAL_POINTERS,  get_pointers,   DISK | FILE_SHARED,      0,                     ANY },
    { IRP_MN_NOTIFY_CHANGE_DIRECTORY, watch_folder,  DISK | FILE_ALONE,       FILE_LIST_DIRECTORY,   ANY },
};

NTSTATUS run(request* r, const struct operation* op) {
    NTSTATUS Status = check(r, op);
    if (NT_SUCCESS(Status)) Status = prepare(r, op);
    if (NT_SUCCESS(Status)) Status = take(r, op->locks);
    if (NT_SUCCESS(Status)) Status = op->does(r);   // LATER and KEPT are no success, so they go to finish
    return finish(r, Status);
}
```

There is a table for requests with a number, one for the kinds of file information, and one for folders and rights.

**Four ways in don't fit a row.** Each has its own function in the same file, made of the same four steps:

| What comes in | Its function | What differs |
| --- | --- | --- |
| A program reads or writes | `run_data` | It can end with `LATER`. When the disk is full, it saves once and tries again. A write that must be safe asks [`is_safe`](architecture-details.md#is-it-safe) after the locks are back, and the save may keep the request |
| Windows' cache reads or writes a page | `run_page` | No rights and no transaction. The cache mostly took both locks before, through `base/cache.c`. It never ends with `LATER`. When the disk is full, it only wakes the save, and Windows tries again. The page file goes to `files/pagefile.c` first, without its locks |
| A fast call, which has no request | `run_fast` | It never waits and completes nothing. It answers "no", and Windows sends a normal request. A write that makes the file longer takes the file's lock alone, until the core has the new size |
| A program opens or closes a file | `run_open`, `run_close` | An open has no handle yet, and also takes the list of open names. A close can't fail |

**Work that needs the lock twice,** such as the undo of a transaction, uses `with_lock` from `base/locks.c`.

### Mark a change

In the core, only the functions of `File` can change a file, and each one marks it. The C function `file_changed(r, f,
what)` does the rest: times, the change number for Store apps, and one message to other programs. `finish` sends the
message after all locks are back.

### Make a file, a folder, a stream or a subvolume

`new_file(folder, name, kind)` in the core gives the number, the name in the folder and the folder's new size. It does
all of it or nothing. `files/new-file.c` adds the rights and opens it. Everyone who makes a file uses this one.

### Named streams and attributes

A named stream, such as `movie.mp4:Zone.Identifier`, is stored as an attribute of the main file.

- **Most code only wants the main file.** So each open object has a field `owner`. A normal file owns itself, and a
  stream is owned by its file. The question "is this a stream?" disappears there.
- **Four actions differ:** read, write, set the size, give the size. `files/stream.c` has a table of these four for
  files, and one for streams.
- **`files/attributes.c`** is the only file that knows names such as `user.DOSATTRIB`.

### Size, save, health, disk and errors

- **`set_size`** sets Windows' three sizes and the core's one in the right order, and tells the cache.
- **`save(volume, extra)`** is the only way to start a save. `is_safe(file)` is the only answer to "is it on the
  disk?". When that takes a write, `when_safe` calls back later.
- **`stop_writing(volume, reason)`** is the only way to make a disk read-only or failed. It tells Windows, and keeps
  the reason for [the helper](architecture.md#what-i-chose-and-why).
- **`disk-io`** has two functions, read some places and write some places.
- **`TRY(call)`** logs a failed call with its file and line, then goes to `end`. In Rust, the `?` sign does this.

**What I don't use:** classes in C, events between modules, or a layer for "any file system". They would add code
here.

## Where the other jobs go

| Job | Home |
| --- | --- |
| Layouts, checksums, "is this superblock right", unknown features, names in UTF-8 and UTF-16 | `btrfs-format` |
| Search the index, find a name in a folder, places of an address | `btrfs-read` |
| Pieces of a file, areas of the disk, snapshots, shared pieces, moving data for a shrink, scrub | `btrfs-write` |
| Settings from the registry | `start/registry.c` |
| Disks that arrive or leave | `start/arrival.c` |
| Buffers of a program, work for later | `request/buffers.c`, `request/later.c` |
| Open, close | `files/open.c`, `files/close.c` |
| Rename, move, delete, hard links | `files/names.c` |
| Show and set information, list a folder | `files/info.c`, `files/folder.c` |
| Windows' cache: flush and drop | `base/cache.c` |
| Transactions and their undo | `ntfs-compat/transactions.c` |
| The three answers about the change journal | `ntfs-compat/journal.c`, today in `windows/usn.c`. Counting a write goes to `files/changed.c` |
| The name "NTFS" or "Btrfs", and the list of features | `ntfs-compat/identity.c`, today `windows/name-policy.c` and `start/btrfs.c`. The name is chosen in the program's own thread, without a lock |
| NTFS' transaction log and its hidden list of links, which Windows asks for | `ntfs-compat/answers.c` |
| New and removed subvolumes and snapshots, because they are names in a folder | `files/subvolumes.c` |
| Holes, ranges, shared pieces, for Windows | `files/ranges.c` |
| Requests for resizing, the scrub, the name and free space of a disk | one file each in `volume` |

- **Already one home:** `start/sleep.c` without its gate, `start/boot.c`, `files/kernel-marks.c`,
  `files/linux-rules.c` and `files/pagefile.c`. They show that it works.
- **A scrub is not a normal read.** `give` stops at the first good copy, and a scrub must look at all of them. So it
  has its own loop, with the same check.

## How it stays that way

1. **The compiler:** private fields in Rust, and in C structures that only their own folder can see. Windows needs the
   first part of an open file, so that part stays visible.
2. **The build:** each folder may only include the headers that the diagram allows. After the switch, C has no header
   with the layouts of btrfs.
3. **A list of words in `wob check`,** a command that doesn't exist yet: each home owns some words, and no other file
   may use them.

```toml
[[home]]
job = "Answer a request"
words = ["IoCompleteRequest("]
home = ["request/request.c"]
elsewhere = 32        # today's number. It may only go down
```

The number makes the check work from the first day. A new copy makes it grow, so the check fails. At 0, the home is
done. The old engine, all of `disk`, has its own count until it goes.

No check sees the same idea written with other words. So each review asks: "Does a home for this exist already?"

## What I don't clean

About 44,000 lines of C go when the core comes, and about 38,000 stay. The first group gets no new names and no split,
only [the fixes that can't wait](architecture.md#limits-i-set). It is all of `disk`, except `retry.c` and
`calcthread.c`, and these parts of other files:

- **`files/write.c` and `files/read.c`:** choosing space, writing copies, cutting pieces, and the five readers.
- **`files/create.c`:** loading a file from the index.
- **`windows/fsctl.c`:** copying the index of a snapshot, sharing pieces, adding a disk.
- **`start/btrfs.c`:** reading the superblock, the roots and the map of the disk.

## The loader, the tools and the tests

- **Loader:** `choice.rs` decides what to start, without a screen, so Linux can test it. `screen.rs` draws,
  `session.rs` guards a hibernated Windows, `files.rs` answers Microsoft's loader, and `firmware.rs` is the only file
  with `unsafe`.
- **Numbers of the driver's requests:** `contract`. Today the driver, the tools and the tests each repeat them.
- **Talking to the driver from Rust:** `crates/disk`, for resize and the helper.
- **Reading the logs of Windows and of the loader:** `crates/logs`, for `apps/logs`.
- **Events and progress:** each program has its own `event.rs` for now. They become one crate when the helper needs it
  too.
- **Test jobs in Windows:** `tests/lib.ps1` gets `Say`, `Check`, `Step` and `Need`, which many jobs repeat today. Old
  jobs move when somebody changes them.
