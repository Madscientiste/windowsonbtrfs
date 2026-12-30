# One home for each job

Every job of the driver has one place in the code. This page says which place, and how it stays that way. It is the
plan for [step 5](architecture.md#the-order-of-work), and most of these files don't exist yet. Paths start in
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
    W["Windows"] --> R["request: begin, end, tables"]
    R --> F["files: open, new, read, write, size, names, rights"]
    R --> V["volume: save, health, snapshots, disks, resize"]
    S["start: driver, mount, boot, sleep"] --> V
    F --> V
    F --> C["The core, through one header"]
    V --> C
    V --> D["disk-io: one way to a disk"]
    F --> D
```

An arrow means "may call". Nothing calls back up. Each folder has one header for others, and a private one for itself.

| Folder | It knows | It must not know |
| --- | --- | --- |
| `request` | Windows' requests, rights, locks | what a file or a snapshot is |
| `files` | Windows' cache and security, one open file | how to answer a request, how a btrfs block looks |
| `volume` | one whole disk: saves, health, snapshots, size | open handles of programs |
| `disk-io` | disk requests, trying again, the gate for sleep | btrfs, files |
| `start` | loading, finding disks, mounting, sleep | how a request is handled |

**The main rule:** a function that does the work never takes the disk's lock, never answers Windows, and never builds
a disk request. It gets a `request` with everything ready, and returns a status.

## One way to do each common thing

### Begin and end a request

A table of operations, run by one function:

```c
static const struct operation operations[] = {
    // Windows' number               our function    lock     the handle needs        the disk
    { FSCTL_BTRFS_CREATE_SUBVOL,     create_subvol,  SHARED,  FILE_ADD_SUBDIRECTORY,  WRITABLE },
    { FSCTL_GET_RETRIEVAL_POINTERS,  get_pointers,   SHARED,  0,                      ANY },
};

NTSTATUS run(request* r, const struct operation* op) {
    NTSTATUS Status = request_begin(r, op);     // mounted, healthy, rights, writable, then the lock
    if (NT_SUCCESS(Status)) Status = op->does(r);
    return request_end(r, Status);              // locks back, messages, copy the answer, complete
}
```

- **Two tables:** one for requests with a number, and one for the kinds of file information.
- **Work that needs the lock twice,** such as the undo of a transaction, uses `with_lock` from the same file. So do
  fast calls that come without a request.
- **Windows' cache holds our locks already** when it sends a page. The request says so, and `request_begin` takes
  nothing.
- **Who may take the disk's lock:** `request.c`, `files/cache.c`, `volume/save.c`, and `volume/lock.c` to close a
  disk.

### Mark a change

In the core, only the functions of `File` can change a file, and each one marks it. The C function `file_changed(r, f,
what)` does the rest: times, the change number for Store apps, and one message to other programs. `request_end` sends
the message after all locks are back.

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
  disk?".
- **`stop_writing(volume, reason)`** is the only way to make a disk read-only or failed. It tells Windows, and keeps
  the reason for [the helper](decisions/2026-12-30-background-program.md).
- **`disk-io`** has two functions, read some places and write some places.
- **`TRY(call)`** logs a failed call with its file and line, then goes to `end`. In Rust, the `?` sign does this.

**What we don't use:** classes in C, events between modules, or a layer for "any file system". They would add code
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
| Windows' cache: flush and drop | `files/cache.c` |
| Holes, ranges, shared pieces, for Windows | `files/ranges.c` |
| Requests for snapshots, resizing, the scrub, the name and free space of a disk | one file each in `volume` |

- **Already one home:** `start/sleep.c`, `start/boot.c`, `files/kernel-marks.c`, `files/linux-rules.c`,
  `files/pagefile.c` and `windows/usn.c`. They show that it works.
- **A scrub is not a normal read.** `give` stops at the first good copy, and a scrub must look at all of them. So it
  has its own loop, with the same check.

## How it stays that way

1. **The compiler:** private fields in Rust, and in C structures that only their own folder can see. Windows needs the
   first part of an open file, so that part stays visible.
2. **The build:** each folder may only include the headers that the diagram allows. After the switch, C has no header
   with the layouts of btrfs.
3. **A list of words in `wob check`,** a command that comes with step 5: each home owns some words, and no other file
   may use them.

```toml
[[home]]
job = "Answer a request"
words = ["IoCompleteRequest("]
home = ["request/request.c"]
elsewhere = 32        # today's number. It may only go down
```

The number makes the check work from the first day. A new copy makes it grow, so the check fails. At 0, the home is
done.

No check sees the same idea written with other words. So each review asks: "Does a home for this exist already?"

## What we don't clean

About 44,000 lines of C go when the core comes, and about 38,000 stay. The first group only gets fixes: no new names
and no split. It is all of `disk`, except `retry.c` and `calcthread.c`, and these parts of other files:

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
- **Events and progress:** each program has its own `event.rs` for now. They become one crate when the helper needs it
  too.
- **Test jobs in Windows:** `tests/lib.ps1` gets `Say`, `Check`, `Step` and `Need`, which many jobs repeat today. Old
  jobs move when somebody changes them.
