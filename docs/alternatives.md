# What to use instead of NTFS' tools

Some Windows tools only make sense on NTFS. I don't make them work on btrfs. There is another way to do
the same job, and this page is the list.

A tool belongs here when it works on NTFS' own structures on the disk, and btrfs can do the same job.
A tool that only needs a feature the driver can offer does not belong here: the driver gets that feature.

| Windows tool | What people use it for | On btrfs | Exists today |
| --- | --- | --- | --- |
| System Restore | go back after a bad update or driver | a snapshot, started from the boot menu | the boot menu does; automatic snapshots before an update do not exist |
| Check disk (`chkdsk`) | find and repair damage | btrfs' own check and scrub | from Linux; nothing simple in Windows yet |
| Optimize Drives | tell the SSD which blocks are free (TRIM) | the driver does it | in the driver; not tested on a real SSD |
| Previous Versions, Windows Backup | get an old file back, copy a running Windows | read-only snapshots | no tool in Windows yet |
| NTFS compression | save space | btrfs compression | in the driver; no simple switch tested yet |
| File encryption (EFS) | encrypt some files | nothing yet: BitLocker comes last | no |
| Disk Management, `diskpart`, `Resize-Partition` | grow or shrink `C:` | `wob-resize`, a small tool of this project | yes, tested in VMs |

## What works as it is

People expect Windows updates, Windows Search, SysMain and Store apps to work as they are. So the driver has to
support them, and they are not on the list above.

## Growing or shrinking C:

Windows' tools refuse to resize a btrfs volume: they only do it for NTFS and ReFS. The driver doesn't tell
them that btrfs is NTFS. Instead, [`wob-resize`](../apps/resize/README.md) asks the driver to resize the
file system, and changes the partition table itself. Its `--json` output is for other programs.

- **Shrink:** the file system shrinks first, and the partition only after the disk says it is done.
- **Grow:** only into free space right behind the partition. Nothing else moves.
- **Not yet:** no button in Disk Management, and no btrfs that spans several partitions.

## Idea for later: hide what does not apply

The installer could remove these tools from the new Windows, so nobody meets a button that can't work. Windows' own
settings and policies may be enough to hide or turn off many of them. That would be safer than changing Microsoft's
files, because an update can bring those back.
