# Snapshots

`wob-snapshot.exe` takes, lists, keeps and deletes the snapshots of `C:`, from the running Windows. The boot menu lists
them too, so a broken Windows can start again from one. [WoB Manager](../manager) is its window. Run it as administrator:

```bat
wob-snapshot take "Before the update"
wob-snapshot list
wob-snapshot delete 258
wob-snapshot start 258
wob-snapshot keep
wob-snapshot name 268 "Before the trip"
```

`start` restarts the PC and starts that snapshot once, without a choice in the boot menu. The start after it is normal again,
also when the snapshot can't start. It leaves the choice in a variable of the firmware, `src/once.rs` has its form. The boot
loader deletes it before it uses it. A boot loader from before this feature leaves no word about itself, so `start` refuses
then, and WoB Manager explains the boot menu instead.

- **Only an administrator** can write that variable. The boot loader takes nothing from it but the number of a snapshot that
  its own menu shows.
- **The restart is an ordinary one.** A program with unsaved work can stop it. Then `start` takes the choice back after 5
  minutes. Each other command takes it back too, and so does opening WoB Manager.
- **What stays possible:** a person cancels the restart, and restarts within those 5 minutes in another way. When something
  ended `wob-snapshot` before, a left choice stays until WoB Manager opens. The snapshot then starts once.

`keep` is for after a start from a snapshot. It makes the Windows that runs now the one that starts by default.

- **`--json`** makes it print one JSON object per line, for other programs. The names are in `src/event.rs`.
- **The rules** are in `src/rules.rs`: what may be deleted, and which daily ones go. They are pure code, tested on Linux.
- **`build.sh OUT.exe`** builds it.

## Where the snapshots are

They are all in `Snapshots`, at the top of the disk. The driver shows this top as the hidden folder `C:\$Root` when
Windows runs from a copy of a snapshot. The daily ones are in `Snapshots\Daily`. So a snapshot that you name "Daily"
yourself is never deleted by the daily run.

A snapshot has no `pagefile.sys`, `hiberfil.sys` and `swapfile.sys`. Their copies are worth nothing, and Windows makes these
files again when it starts from the snapshot. They can take many GB: Windows makes a new page file at each start, and the
old one stays on the disk as long as a snapshot has it. While a snapshot shares the page file, Windows also
[can't write a crash dump](../../tools/lab/README.md#crash-dumps) in the first seconds of its next start.

Older snapshots still have these files. The program takes them out at each daily run, and each time it takes a snapshot. It
leaves a snapshot alone when Linux made it, or when somebody made it writable. It knows its own ones by the date in the name.

## The daily run

`wob-snapshot settings --daily on` makes a scheduled task that runs `wob-snapshot daily` at midnight, or as soon as the computer
is on again. It takes one snapshot a day. `wob-snapshot settings` has three numbers for how many stay:

- **`--keep 7`:** the newest 7.
- **`--weekly 4`:** before those, the newest one of each week, for 4 weeks.
- **`--monthly 3`:** before those, the newest one of each month, for 3 months.

A week or month that has a newer one that stays gets no second one. So each snapshot counts once, one that is kept for a
week stays until its weeks are over, and a week in which the PC was off costs nothing. This needs no date of today, because the
clock can be wrong. A new Windows starts with 7 and 4. An older one that gets this version keeps only its daily ones, until
somebody changes the numbers.

After a lower number, the rest goes in the following days: one run deletes at most 2, so a wrong number never costs many
in one night. With less than 10 GB free on `C:`, the daily run takes nothing and deletes no old one, because a deletion
needs room too. It only finishes what is half deleted.

Everyone can open an old file there, when that file's own rights allow it. Only administrators and Windows itself can
change the folder. The program repairs this at each daily run, and each time it takes a snapshot. A subvolume that a
normal user put there earlier never counts as one of ours. The list says "made by another user" then.

The settings are inside each Windows, so an old snapshot brings back its old numbers. The daily run therefore does nothing
in a snapshot that was started and not kept. After you keep a Windows from before the weekly ones, its older program knows
only the daily number, and deletes the others.

**To keep a daily one for good,** give it a name: `wob-snapshot name 268 "Before the trip"`. The daily run only deletes one
without a name, also in an older version of this program.

The daily task counts as on only when it starts this same program with all rights. `--daily on` first deletes any task
with that name.

## Why a deletion takes minutes

The driver only deletes a snapshot that is empty. So the program first deletes each file in it. It starts with the
Windows kernel, and from then on the boot menu no longer offers this snapshot. When the deletion stops halfway,
`wob-snapshot list` says so, and you can delete it again to finish.

Other users can work in a snapshot that was started, also during the deletion. So the program opens each file in its own
folder, checks that it is still in the snapshot, and deletes it through that same handle. It never follows a link. When
another subvolume is inside, it names that one and deletes nothing.

After a deletion, an empty folder with the snapshot's name stays in `Snapshots`. Only administrators can open it. The
driver keeps a hidden folder of its own in each snapshot, `$Txf`, and no program may delete that one. It uses a few KB,
and no list shows it.
