# Store apps and the marks of Windows' kernel

When Windows installs a Store package, the app service checks each file against the package's list of hashes. It keeps
the result on the file, in an extended attribute named `$KERNEL.PURGE.APPXFICACHE`, so it doesn't check again at each
start. Code integrity does the same for a signed program, in `$KERNEL.PURGE.ESBCACHE`. Windows trusts these marks. So
only its kernel may set one, and the file system drops a `$KERNEL.PURGE.` mark when the data of the file changes.

Before it sets a mark, each service asks the NTFS change journal two things: its ID, and the file's number in it. A
package whose files can't be marked is flagged "NeedsRemediation", and its apps don't start.

## What the driver answers

btrfs has no change journal, and I do not add one: see the [roadmap](../../docs/roadmap.md). The driver answers those
questions from what btrfs has. Each subvolume counts as a journal, and its ID comes from the subvolume's uuid. A
file's number comes from its inode sequence, which grows with each change, in Windows and in Linux. The journal holds
no records, and says so. A program that wants to read records, such as a search tool, still hears that there is no
journal.

## Where the marks live

On the disk, the kernel's marks go in the xattr `trusted.EA`, which only root can write in Linux. A stamp comes first:
the journal ID, the inode, and the inode's generation and sequence. When Windows loads the file, a purge mark whose
stamp no longer fits is dropped. That happens after a change made in Linux, a copy, a received subvolume or a snapshot.
Code integrity then checks the signature again. What the app service does with an app file changed in Linux was not
tested.

Two kinds of marks never reach the disk, so they last only until the driver forgets the file. A NODATACOW file keeps
no purge mark on the disk: Linux writes it in place, so after a crash its data may change without its sequence. And a
file's kernel marks are not saved when they need more than one tree node, about 16 KB.

## Why the driver calls itself CsvFs

Windows gives most packaged desktop apps, such as Windows Terminal and Claude, their own view of `AppData`. A filter
named `bindflt` makes that view. It only accepts file systems that Windows knows, and Windows knows them by the name of
the driver's object. The text value `ObjectName` in the driver's service key sets that name.

- **My choice:** `\FileSystem\CsvFs`, the name for the disks of a server cluster. No file of Windows 11 uses it. Only
  the name of the driver changes: programs that ask for the file system's name get the same answer as before.
- **Rejected:** the names of ReFS. They also wake up `wof`, the filter for compressed system files, and folder listings
  then fail.
- **On a Windows that is already installed:** the update to a new driver adds the value. When an older updater installed the
  driver, WoB Manager adds it at its next start, and asks for a restart. A driver from before the value gets none, because
  that one stops Defender's scans.
- **To switch it off:** set `ObjectName` to another name, such as `\Driver\btrfs`, and restart. Those apps then don't start.
  A missing value comes back.

Windows Defender also looks at the driver's name. When Windows knows it, Defender maps a file to scan it, and first
sends `FSCTL_SET_PURGE_FAILURE_MODE`. The driver must then refuse a change that the mapped pages would not show.
Without an answer, Defender skips the scan and says nothing.

## Packages installed with an older driver

Those packages were flagged at install, and the new driver doesn't change that by itself. Alone, the Store repairs
only part of them: in a test, it stopped with 15 still flagged, because those used flagged frameworks.

WoB Manager counts them when it starts. When there are some, its first page shows a card with the button "Repair". No
restart is needed. This does the same, as an administrator:

```bat
"C:\Program Files\Windows on btrfs\wob-update.exe" repair-store-apps
```

It checks each flagged package against the hashes in its `AppxBlockMap.xml`, and clears the flag when all files match.
A package with a changed file keeps its flag, and WoB Manager names it. Then it asks the Store for updates, which Windows
installs in the background. In a test with 46 flagged packages and one file changed on purpose, it cleared 45. The Store
then installed 44 updates in 40 minutes, which also replaced that one, and no package stayed flagged.
Windows Terminal also needs the driver's name, above.

Without internet, the flags are cleared, but an app may still refuse to start.
