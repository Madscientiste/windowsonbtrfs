# File transactions on btrfs: the design

How the driver undoes a cancelled transaction, and an unconfirmed one after a power cut. Hiding the changes until they
are confirmed is not built. This page calls that stage 4.

## What a transaction is here

A file transaction is a group of file changes that all happen, or none does. A program opens files
"inside" a transaction, changes them, then confirms (commit) or cancels (rollback). Windows' own
installer does this for its parts and its monthly updates.

Windows has one referee for all transactions, the kernel transaction manager (KTM). A file system
that takes part registers with it. KTM then tells it when a transaction is confirmed or cancelled.
A program that dies cancels its transactions.

## The idea: change at once, and keep the way back

The driver makes each change right away, as it does without a transaction. Before the change, it
keeps what it needs to undo it. This is the simplest design that fits btrfs:

- **Keeping the old state is cheap.** A deleted file is only moved. A changed file gets a copy that
  shares its data blocks (a reflink).
- **A save writes everything in one go.** btrfs saves the whole disk index at once. The driver notes
  each change in the same save as the change itself. So the disk never has one without the other.

The other design keeps the changes apart until the commit. It hides them from other programs, which
is stage 4. It needs a second view of every folder, so it is much bigger.

## The undo folder

Each transaction has one hidden folder, `\$Txf\NUMBER`, at the top of its subvolume. A subvolume is
a btrfs folder tree that can be snapshotted. The folder holds two things:

- **The undo list.** One small note per change, stored as an extended attribute of the folder. The
  notes are numbered in the order of the changes.
- **The kept files.** Deleted files, and the copies of changed files. Each is named by its number.

A copy shares the data blocks of its file. It also takes over the checksums that the file has in
memory. So an administrator can read a copy at once, also when its file is too new to be on the disk.
A rollback gives the file its old blocks back with their checksums. It reads them from the disk first
if the copy was forgotten in the meantime. So reads of the file are checked as before.

There are three kinds of notes:

| Note | Written when | How it is undone |
| --- | --- | --- |
| created | a new file, folder or hard link | the name is deleted |
| moved | a rename, or a delete | the file is moved back |
| saved | the first change to an existing file | data and properties come back from the copy |

A delete inside a transaction is a move into the undo folder. A rename over an existing file first
moves that file there. Only standard btrfs items are used, so Linux and `btrfs check` read the disk.

A note names a file by its file number (the btrfs inode number), and a name by the number of its
folder. These numbers stay the same when a file or a folder above it moves inside a subvolume, and a
transaction stays in one subvolume. An undo step only runs when the number at the name is still the
one in the note. So a note never touches a file that took the name later.

A changed file is found by its number alone, wherever it is. So a transaction can delete a file and
still change it, through a handle from before the delete or through a second name. The rollback
first puts the content back, in the undo folder, and then the file.

Opening a file by its number is upstream code. For a folder that had moved, it gave the deleted old
name until the next save. Former patch 40 fixes that too: the rollback of a moved folder needs it.

Everything that can fail for a note happens before its change: the undo folder is made and the note
gets its memory. After the change, putting the note in place can't fail. The note of a new file is
put as soon as the file exists. So a create that fails after that point is undone too.

## Who may touch the undo folders

The driver runs the notes in `\$Txf` as the system. So no program may write any there:

- **No change inside.** Every create, write, delete, rename and hard link in `\$Txf` is refused.
  This holds for all users, and for requests that come from the kernel, such as a file server's.
  The one exception is an administrator who deletes a folder with the "failed" mark, as described
  below.
- **The name is taken.** No program can create, rename or link anything to `$Txf` at the top of a
  subvolume, in any case of letters.
- **Notes can't be written.** The driver's own "set attribute" request refuses the names of notes.
- **Only its own folder counts.** The driver marks the `\$Txf` it makes, and gives it access rules for
  the system and administrators only. One without the mark is never run. An empty one is taken over.
  One that holds something is left alone, and transactions fail in that subvolume until it is removed
  from Linux.
- **Hidden.** `\$Txf` does not show in the list of its folder, so copy and backup tools pass it by.

## When an undo step fails

A step can fail: another program took the old name of a file, or the memory ran out. Low memory
often passes, so a step that fails for it is tried again, up to five times, 200 ms apart. A move
that failed after it began is not tried again: nobody knows how far it got.

Then the driver stops at that step. The earlier changes count on it, so undoing them would hit the
wrong files. The undo folder stays with its notes and kept files, and gets a "failed" mark. The
driver never tries a folder with this mark again on its own, whatever the reason was:

- **Programs work on the files again** once the transaction is over. A later try would undo their
  work without a word.
- **The numbers may mean other files** weeks later.

The mark can't get lost for low memory: its memory is set aside when the transaction begins. It is
saved on the disk before other programs get to the files.

A moved folder can't go back when its old folder now lies inside it: the way back would be a loop.
The rollback stops there too.

btrfs keeps the names of a folder that share a hash together, and the links of a file too, in items with a fixed limit.
Another program can fill the place of the old name with such names. Then the file can't get its name back, and the
rollback stops.

The stop writes an error into Windows' system event log, with the source `btrfs` and the event number
1000. Its text names the folder, for example
`\$Txf\000000000000002a: the rollback of a file transaction stopped`. Its data holds the status code
of the step that failed. The driver has no text file for its events, so the Event Viewer first says
that the description can't be found.

One case does not stop a rollback. When another program put files into a new folder of the
transaction, the rollback leaves that folder with those files, and goes on.

A transaction can also fail before its end: a change stops half way, or a delete can't be done. From
then on the driver refuses its requests, and refuses its commit. KTM then cancels the transaction.

### Clearing a failed folder

The files of the transaction stay as the stopped rollback left them. The kept files in the failed
folder hold their old content, and an administrator can read and copy them. Once nothing in it is
needed, an administrator removes the folder from Windows:

```
rd /s /q C:\$Txf\000000000000002a
```

The driver allows this only for a folder with the "failed" mark. The person must be allowed to
delete it by its access rules, which name the system and administrators. Every other undo folder
stays closed.

## Commit, rollback and power cut

- **Rollback:** the driver reads the notes from the last to the first and undoes each one. Then it
  deletes the undo folder and saves the disk index.
- **Commit, first half:** KTM asks if the driver can commit. The driver stops new requests, writes
  the cached data of the transaction's files and saves the disk index. If any of this fails, it
  answers no, and the transaction is cancelled.
- **Commit, second half:** the driver marks the folder as confirmed and deletes it with the kept
  files. Then it saves the index again, and only then tells KTM.
- **A program that dies:** KTM cancels its transactions, so this is a rollback.
- **Power cut:** at the next start, the driver looks for undo folders in each writable subvolume. A
  folder with the "confirmed" mark is deleted. One with the "failed" mark stays. Any other is rolled
  back, with the same code as above. Without the memory for a "failed" mark, nothing is undone and
  the volume is read-only until the next start.
- **Old handles:** after the end of a transaction, its file handles refuse every change. A delete
  that such a handle still carries is dropped.
- **Writes:** every write of a transaction takes the driver's normal path, where the old content is
  copied first. The cache has a shorter path for writes, and the driver refuses it for these files.
- **A delete while others have the file open:** the file moves to the undo folder when the last
  handle of the transaction on it closes. The other programs keep reading it. Until then the
  transaction can take the delete back through one of its handles.
- **A delete with POSIX rules** takes the name away at the first close when no transaction is there.
  Inside a transaction it follows the rule above, like any other delete.

The log for safe small writes (former patch 21) saves one file without the index. It would save a change
without its note. So a file touched by a transaction gets a full save instead.

## How the files stay closed to others

Other programs and other transactions can't change a file that a running transaction created,
changed, moved or deleted. This holds until the end of the transaction is saved on the disk, so
also during its rollback. Otherwise a rollback would throw their work away. Two things keep it so:

- **A mark on the file in memory.** Every open for writing and every change looks at it.
- **A list in the transaction:** the file numbers of all its files, in a hash table. The driver
  forgets a file that nobody has open at each save, every 30 seconds, and the mark goes with it.
  When such a file is read from the disk again, the driver looks its number up in the running
  transactions, and puts the mark back.

The room for a number is set aside before the change, so marking the file after it can't fail.

The other way would be to keep every marked file in memory until the end. The list won for these
reasons:

- **Unmount and a removed volume:** a list of numbers holds nothing that must be let go in time. It
  is only freed.
- **A file deleted in the transaction** keeps its number in the undo folder, so the list still fits.
- **Hundreds of thousands of files:** a number takes 16 bytes, and 32 to 64 with the free room of the
  table. That is 16 MB for 300 000 files. A file kept in memory takes about 1 kB, as an estimate.
- **No transaction, no cost:** reading a file from the disk first reads one counter. It is zero as
  long as no transaction has changed a file.

If the end of a transaction can't be saved, its files stay closed until the volume is mounted again.
The next start then undoes or finishes it from the disk, before any program runs.

The list is for one subvolume, the one of the undo folder. A file of a second subvolume is refused
at its first change. So is its delete, which is in the list before it has a note.

## A volume that goes away

A volume can be dismounted, or its disk pulled, while a transaction is open on it. The driver frees
all it knows about a volume once nothing has a file open there. A commit or a rollback that still
ran at that time would work on freed memory.

- **A transaction counts as an open file** of its volume, from its first open until its end is
  done. The volume is not freed before. The end itself frees it, if it was the last to hold it.
- **The count is taken under `tree_lock`,** where the driver also marks a volume as going away. So
  the count is either seen by whoever removes the volume, or not taken at all.
- **An end that finds the volume gone writes nothing.** Its notes are on the disk, and the next
  mount undoes or finishes the transaction from them. A commit whose first half comes too late
  answers no. The files stay closed in memory until the volume is freed.
  One gap is left: a commit already said yes in its first half, and the volume goes away before the
  second. The program then sees a commit, and the next mount undoes it. The time between the two is a
  few milliseconds, and `C:` only goes away at the end of a shutdown.
- **A dismount waits for an end that already runs.** The end sets a flag before it looks at the
  volume, and the dismount looks at the flags after it marked the volume. So one of the two sees the
  other, and nothing is written once the dismount has returned.

The other way was to let the code that frees a volume wait for the ends. It was not taken: one
caller of that code can hold `tree_lock`, which an end needs, so the wait could block for ever.

**Locking a volume.** A program locks a volume to have it for itself, to check or to format it. A
transaction that changed something still changes the volume at its end. So the lock is refused as
long as one has an undo folder or ends right now, as it is for an open file. The same holds when
Windows asks if a disk can be removed.

## Locks

The driver's lock order stays: `tree_lock`, then `size_lock`, then the file's `Header.Resource`, and
`fileref_lock` before `Header.Resource`.

- **No new lock around operations.** A transaction counts the operations in flight (a Windows
  "rundown" counter). Commit and rollback wait for zero, and hold no file system lock while they wait.
- **The undo list** has one small mutex. Only the locks of the undo folders are taken inside it.
- **The list of transactions,** with their handles and their file numbers, has one lock. Nothing is
  taken inside it. Reading a file from the disk looks a number up there, under the lock of the
  volume's list of files.
- **The first undo folder of a subvolume** is looked for and made under one mutex. So two
  transactions that start together can't both make `\$Txf`.
- **Joining a transaction** calls KTM, and KTM calls the driver back at the end. The join has its own
  lock, so the lock that the callback needs is never held across a call to KTM.
- **Notes are written under the same `tree_lock` hold as their change.** A save takes `tree_lock`
  alone, so it sees both or neither.
- **Each undo step takes its locks like a normal operation,** and removes its note in the same hold.
  A save in the middle of a rollback leaves a shorter list that is still right.
- **The cache** is written before a file is put back, without locks. During a virus scan it is written once more, under
  the file's locks. Its pages are then dropped under
  the file's lock, in pieces with a real length, never with length 0.

## What it does not do

- **Other programs see the changes before the commit.** This is stage 4. Until then a program
  outside the transaction can read a half-installed file.
- **One writer side per file.** A program outside the transaction can't change, rename, replace or
  delete a file that a running transaction changed. A transaction can't open a file for writing
  while another program has it open for writing. NTFS has the same rule.
- **One transaction per file.** The first transaction that changes a file has it until it ends. A
  change or a delete from a second transaction is refused (error 6800), also through a handle that
  it opened earlier.
- **Symbolic links to files** work like files: a transaction can change, delete or replace one, and
  turn a file into one. A file with several names that becomes a link keeps its old kind under the
  other names until Linux repairs it. The driver does the same without a transaction.
- **A name that someone else took in the meantime.** If the old name of a file is taken when the
  file must move back, the rollback stops there, as described above. Nothing is deleted.
- **Registry and files together, at a power cut.** Windows updates change the registry in the same
  transaction. NTFS and the registry agree on the result through KTM's own log. Our driver decides
  alone: a transaction counts as confirmed once its index save is on the disk. A cut in the short
  time between the two can leave the registry confirmed and the files undone. Closing this gap means
  registering as a "durable" member with KTM, which is a later step.
- **Two requests of the btrfs driver** can't be undone: "set inode info" and "set attribute", which
  its own Explorer pages use. They are refused inside a transaction. Other programs can't use them on
  a file that a running transaction changed.
- **A rollback waits for a save of the disk index,** as a commit does.
- **A delete still asked for at the commit** is dropped, when the transaction has the file open under
  another handle at that time.
- **Extra data streams and moves between subvolumes** are refused inside a transaction. So is an
  overwrite of a file that has extra streams, because the overwrite deletes them.
- **Writes through a memory map** are not noticed, so they are not undone.
- **A subvolume that has a `\$Txf`** can't be removed like a folder from Windows any more. Delete it
  as a subvolume.
- **A file that another program holds in a memory map** can show the cancelled content to that
  program until it closes the file. The file on the disk is right. A small write into that part of the file can put
  the cancelled content back there. A virus scan also maps the file, so the rollback waits for it, up to about 5
  seconds for all its files together. If the scan takes longer, the driver drops the old pages when it ends.
- **Folder times.** A rollback puts the names back, but the "last changed" time of the folders moves.
- **A volume whose disk is pulled** does not wait for an end that runs. The writes of that end
  fail, and the next mount finishes or undoes the transaction from the notes.
- **A dismounted volume stays in memory** as long as a transaction is open on it, like with an open
  file. Windows can't mount it again before that transaction ends.
- **Linux in between:** Linux does not undo anything. After a power cut, start Windows first.

## Where NTFS answers differently

Seen with tests/transactions on Windows build 26300:

- **Extended attributes:** NTFS refuses them inside a transaction (status c000004f). The btrfs driver
  takes them, and undoes them at a rollback.
- **A writer outside the transaction:** NTFS says the file is in use (error 32). The btrfs driver
  says there is a transaction conflict (error 6800).
- **An overwrite of a file with extra streams:** NTFS accepts it. The btrfs driver refuses it. After
  the rollback of one, Windows itself stopped on NTFS with error 0x34, so the test skips that case
  there.
- **Two transactions on one file:** NTFS refuses the second one when it opens the file (error 32).
  The btrfs driver lets it open, and refuses its first change (error 6800).
- **A new folder of a transaction:** on NTFS, another program can't put a file into it. On btrfs it
  can, because the folder shows at once.
- **A delete with POSIX rules:** NTFS refused it inside a transaction (error 6800), where it takes a
  plain delete. The btrfs driver takes it, and lets it wait for the handles of the transaction.
- **A file that becomes a symbolic link through its handle:** NTFS wants the privilege to make links
  switched on (status c0000061). The btrfs driver does not ask for it, with or without a transaction.

## Sizes

Measured on 2026-12-27 with the December 2026 update (KB5143899), from build 26300.10251 to 26300.10253.
The whole update used three file transactions. The largest made 137 changes: 21 new names, 74 moves
and 42 changed files. The two others made one change each. Windows moves most update files without a
transaction.

On 2026-12-28 the same update ran on a Windows that our own installer made. It used nine
transactions there. The largest made 655 moves. The one of 137 changes came back with the same
counts.

A note takes its names plus 29 bytes, about 80 bytes for a Windows system file. It lives in memory
and on the disk until the transaction ends. So the largest transaction needed about 11 kB. The kept
files share their data with the originals, and take space only where the originals change.

`DEFINE=TXF_TEST system/driver/build.sh` builds a test driver. It writes these counts to the serial port,
one line per transaction. Four file names make it fail on purpose, which is how the tests see a
failure:

- **`txf-test-fail`:** a transaction that creates this file fails, so its commit is refused.
- **`txf-test-undo-fail`:** the rollback can't undo the creation of this file, and stops there.
- **`txf-test-undo-nomem`:** the same, but the step fails like low memory, at each of the five tries.
- **`txf-test-undo-retry`:** the step fails like low memory twice, and works at the third try.

## What stage 4 would add

Stage 4 hides the changes of a transaction until its commit. These limits wait for it:

- **A program outside the transaction reads a half-installed file.**
- **The boot loader does too.** After a power cut it reads the disk before the driver undoes anything.
  A system file changed by an open transaction is loaded in its changed form for that one start.
- **A snapshot taken in the middle of a transaction** holds the changes made so far.
- **A name taken by another program** blocks the way back of a file, as described above.
