# Snapshots

`snapshot.exe` takes, lists, keeps and deletes the snapshots of `C:`, from the running Windows. The boot menu lists
them too, so a broken Windows can start again from one. Run it as administrator:

```bat
snapshot take "Before the update"
snapshot list
snapshot delete 258
snapshot keep
```

`keep` is for after a start from a snapshot. It makes the Windows that runs now the one that starts by default.

- **`--json`** makes it print one JSON object per line, for other programs. The names are in `src/event.rs`.
- **The rules** are in `src/rules.rs`: what each snapshot is, and what may be deleted. They are pure code, tested on
  Linux.
- **`build.sh OUT.exe`** builds it.

## Where the snapshots are

They are all in `Snapshots`, at the top of the disk. The driver shows this top as the hidden folder `C:\$Root` when
Windows runs from a copy of a snapshot.

Everyone can open an old file there, when that file's own rights allow it. Only administrators and Windows itself can
change the folder. The program repairs this each time it takes a snapshot. A subvolume that a normal user put there
earlier never counts as one of ours.

## Why a deletion takes minutes

The driver only deletes a snapshot that is empty. So the program first deletes each file in it. It starts with the
Windows kernel, and from then on the boot menu no longer offers this snapshot. When the deletion stops halfway,
`snapshot list` says so, and you can delete it again to finish.

Other users can work in a snapshot that was started, also during the deletion. So the program opens each file in its own
folder, checks that it is still in the snapshot, and deletes it through that same handle. It never follows a link. When
another subvolume is inside, it names that one and deletes nothing.

After a deletion, an empty folder with the snapshot's name stays in `Snapshots`. The driver keeps a hidden folder of its
own in each snapshot, `$Txf`, and no program may delete that one. It uses a few KB, and no list shows it.
