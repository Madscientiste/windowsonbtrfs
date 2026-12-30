# Roadmap

What we want later, and why it waits. What works today is in [status.md](status.md). What must work first, and in which
order, is in the [requirements](requirements.md). This page only holds what is not there.

## How much of NTFS we copy

Shaade's rule (2026-12-29): we stay a btrfs. We add an NTFS feature only when Windows or a program doesn't work
without it, and then in its smallest honest form. For example, Store apps ask the change journal three questions about
each file, so the driver answers those, and it keeps no records.

- **A full change journal, to reconsider:** it keeps a record of each change. Search tools such as Everything and
  Windows Search read it instead of scanning the whole disk. Without one, such tools have to scan.

## When `C:` becomes read-only

Our driver stops writing when it can't be sure that a save reached the disk. The disk stays sound, but programs can't
save until a restart. When our own driver causes it, that is a bug, and we fix it first. When the drive or the user
causes it, stopping is safe enough for now, and this comes later:

- **Warn about a drive that gets worse:** Windows should show a notification before the drive dies. The driver already
  counts the errors of each drive, as Linux does. The message needs
  [the helper](architecture.md#what-i-chose-and-why).

## Snapshots on another disk or in the cloud

The first version will keep the [last 7 daily snapshots](requirements.md). They undo a bad update, but they are on the same
disk, so they are lost with it. Later, the user chooses in a setting how many stay. The setting also sends them to
another disk or to cloud storage, and gives an easy way to restore from there. [The new
driver](architecture.md#what-we-decided) leaves out sending a snapshot, so these copies need their own design first.

## Sharing files between Linux and Windows

- **Notice a hibernated Linux:** Windows should keep a shared drive read-only then, from a sign in the swap partition.
  Until then, Linux protects itself, as [this page](features/shared-drive.md#when-linux-hibernates) says.

## Bigger projects

- **More real computers:** [one laptop](status.md#on-a-real-laptop) runs it, beside its other systems. No other was tried.
- **Signing by Microsoft:** so that Windows trusts the driver without a file signed with your own key.
- **Our own driver and boot loader in Rust:** the plan is in the [architecture](architecture.md).
- **One command that checks the code:** `wob check` will check the format of every language, run the tests that need no
  VM, and [keep each job in its home](homes.md#how-it-stays-that-way). A commit hook will run it too.
- **BitLocker:** disk encryption for a Windows on btrfs.
- **Hidden file transactions:** other programs see the changes only once they are confirmed, as on NTFS.
