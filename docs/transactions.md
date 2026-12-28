# File transactions on btrfs: the design

Written on 2026-12-27. It covers stages 2 and 3 of step 10 in [plan.md](plan.md): undo a cancelled
transaction, and undo an unconfirmed one after a power cut. Stage 4 is not built.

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

There are three kinds of notes:

| Note | Written when | How it is undone |
| --- | --- | --- |
| created | a new file, folder or hard link | the name is deleted |
| moved | a rename, or a delete | the file is moved back |
| saved | the first change to an existing file | data and properties come back from the copy |

A delete inside a transaction is a move into the undo folder. A rename over an existing file first
moves that file there. Only standard btrfs items are used, so Linux and `btrfs check` read the disk.

A note names its file by path, from the top of the subvolume. A file number would not do. This
driver gives a file a new number when it moves to another folder, and so do all files below a moved
folder. The notes are undone from the last to the first, so each path is right again at its turn.

Programs may look into the undo folders, but the driver refuses them every change there.

## Commit, rollback and power cut

- **Rollback:** the driver reads the notes from the last to the first and undoes each one. Then it
  deletes the undo folder.
- **Commit:** the driver writes the cached data of the transaction's files. It marks the folder as
  confirmed and deletes it with the kept files. Then it saves the disk index, and only then tells KTM.
- **A program that dies:** KTM cancels its transactions, so this is a rollback.
- **Power cut:** at the next start, the driver looks for undo folders in each writable subvolume. A
  folder with the "confirmed" mark is deleted. Any other is rolled back, with the same code as above.
- **Old handles:** after the end of a transaction, its file handles refuse every change.

The log for safe small writes (patch 21) saves one file without the index. It would save a change
without its note. So a file touched by a transaction gets a full save instead.

## Locks

The driver's lock order stays: `tree_lock`, then `size_lock`, then the file's `Header.Resource`, and
`fileref_lock` before `Header.Resource`.

- **No new lock around operations.** A transaction counts the operations in flight (a Windows
  "rundown" counter). Commit and rollback wait for zero, and hold no file system lock while they wait.
- **The undo list** has one small mutex. Nothing else is taken while it is held.
- **Notes are written under the same `tree_lock` hold as their change.** A save takes `tree_lock`
  alone, so it sees both or neither.
- **Each undo step takes its locks like a normal operation,** and removes its note in the same hold.
  A save in the middle of a rollback leaves a shorter list that is still right.
- **The cache** is written before a file is put back, without locks. Its pages are then dropped under
  the file's lock, in pieces with a real length, never with length 0.

## What it does not do

- **Other programs see the changes before the commit.** This is stage 4. Until then a program
  outside the transaction can read a half-installed file. The driver refuses to open a file for
  writing when another transaction has changed it, as NTFS does.
- **A file that someone else replaced in the meantime.** If a name is taken again when a file must
  move back, the file stays in the undo folder. Nothing is deleted. Stage 4 removes this case.
- **Registry and files together, at a power cut.** Windows updates change the registry in the same
  transaction. NTFS and the registry agree on the result through KTM's own log. Our driver decides
  alone: a transaction counts as confirmed once its index save is on the disk. A cut in the short
  time between the two can leave the registry confirmed and the files undone. Closing this gap means
  registering as a "durable" member with KTM, which is a later step.
- **Extra data streams and moves between subvolumes** are refused inside a transaction. So is a
  path longer than 1900 bytes, because a note must fit in one item of the index.
- **Writes through a memory map** are not noticed, so they are not undone.
- **A file that another program holds in a memory map** can show the cancelled content to that
  program until it closes the file. The file on the disk is right.
- **Folder times.** A rollback puts the names back, but the "last changed" time of the folders moves.
- **A volume that is removed in the middle of a commit** is not handled with care. The next start
  finishes or undoes the transaction from the notes.
- **Linux in between:** Linux does not undo anything. After a power cut, start Windows first.

## Sizes

Measured on 2026-12-27 with the December 2026 update (KB5143899), from build 26300.10251 to 26300.10253.
The whole update used three file transactions. The largest made 137 changes: 21 new names, 74 moves
and 42 changed files. The two others made one change each. Windows moves most update files without a
transaction.

A note takes its paths plus 5 bytes, about 200 bytes for a Windows system file. It lives in memory
and on the disk until the transaction ends. So the largest transaction needed about 30 kB. The kept
files share their data with the originals, and take space only where the originals change.

`DEFINE=TXF_LOG driver/build.sh` builds a driver that writes these counts to the serial port, one
line per transaction.

## What stage 4 would add

Stage 4 hides the changes of a transaction until its commit. These limits wait for it:

- **A program outside the transaction reads a half-installed file.**
- **The boot loader does too.** After a power cut it reads the disk before the driver undoes anything.
  A system file changed by an open transaction is loaded in its changed form for that one start.
- **A snapshot taken in the middle of a transaction** holds the changes made so far.
- **A name taken by another program** blocks the way back of a file, as described above.
