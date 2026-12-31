# Snapshots

`snapshot.exe` takes, lists and keeps the snapshots of `C:`, from the running Windows. The boot menu lists them too, so
a broken Windows can start again from one. Run it as administrator:

```bat
snapshot take "Before the update"
snapshot list
snapshot keep
```

`keep` is for after a start from a snapshot. It makes the Windows that runs now the one that starts by default.

- **`--json`** makes it print one JSON object per line, for other programs. The names are in `src/event.rs`.
- **`src/rules.rs`** says what each snapshot is. It is pure code, tested on Linux.
- **`build.sh OUT.exe`** builds it.

## Where the snapshots are

They are all in `Snapshots`, at the top of the disk. The driver shows this top as the hidden folder `C:\$Root` when
Windows runs from a copy of a snapshot. The list leaves out everything without a Windows kernel, as the boot menu does.
