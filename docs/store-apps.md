# Store apps and the marks of Windows' kernel

When Windows installs a Store package, the app service checks each file against the package's list of hashes. It keeps
the result on the file, in an extended attribute named `$KERNEL.PURGE.APPXFICACHE`, so it doesn't check again at each
start. Code integrity does the same for a signed program, in `$KERNEL.PURGE.ESBCACHE`. Windows trusts these marks. So
only its kernel may set one, and the file system drops a `$KERNEL.PURGE.` mark when the data of the file changes.

Before it sets a mark, each service asks the NTFS change journal two things: its ID, and the file's number in it. A
package whose files can't be marked is flagged "NeedsRemediation", and its apps don't start.

## What our driver answers

btrfs has no change journal, and we don't add one (see the [roadmap](roadmap.md)). The driver answers those questions
from what btrfs has. Each subvolume counts as a journal, and its ID comes from the subvolume's uuid. A file's number
comes from its inode sequence, which grows with each change, in Windows and in Linux. The journal holds no records, and
says so. A program that wants to read records, such as a search tool, still hears that there is no journal.

## Where the marks live

On the disk, the kernel's marks go in the xattr `trusted.EA`, which only root can write in Linux. A stamp comes first:
the journal ID, the inode, and the inode's generation and sequence. When Windows loads the file, a purge mark whose
stamp no longer fits is dropped. That happens after a change made in Linux, a copy, a received subvolume or a snapshot.
Code integrity then checks the signature again. What the app service does with an app file changed in Linux was not
tested.

Two kinds of marks never reach the disk, so they last only until the driver forgets the file. A NODATACOW file keeps
no purge mark on the disk: Linux writes it in place, so after a crash its data may change without its sequence. And a
file's kernel marks are not saved when they need more than one tree node, about 16 KB.

## Packages installed with an older driver

Those packages were flagged at install, and the new driver doesn't change that by itself. Alone, the Store repairs
only part of them: in a test, it stopped with 15 still flagged, because those used flagged frameworks.

After the driver update and a restart, run this once as an administrator, with internet:

```powershell
powershell -ExecutionPolicy Bypass -File tools\repair-store-apps.ps1
```

It checks each flagged package against the hashes in its `AppxBlockMap.xml`, and clears the flag when all files match.
Then it asks the Store for updates and waits for them. In a test with 46 flagged packages and one file changed on
purpose, it took 40 minutes. It cleared 45, and kept the flag of the changed one. The Store installed 44 updates, which
also replaced that one, and no package stayed flagged. Notepad, Calculator and the Store started.
Windows Terminal still doesn't, for another reason: a filter of Windows refuses btrfs.

Without internet, the flags are cleared, but an app may still refuse to start.
