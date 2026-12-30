# Roadmap

What we want later, and why it waits. What works today is in [status.md](status.md).

## How much of NTFS we copy

Shaade's rule (2026-12-29): we stay a btrfs. We add an NTFS feature only when Windows or a program doesn't work
without it, and then in its smallest honest form. For example, Store apps ask the change journal three questions about
each file, so the driver answers those, and it keeps no records.

- **A full change journal, to reconsider:** it keeps a record of each change. Search tools such as Everything and
  Windows Search read it instead of scanning the whole disk. Without one, such tools have to scan.

## When `C:` becomes read-only

Our driver stops writing when it can't be sure that a save reached the disk. The disk stays sound, but programs can't
save until a restart. When our own driver causes it, that is a bug, and we fix it first. When the drive or the user
causes it, stopping is safe enough for now, and the items below come later.

- **Warn about a drive that gets worse:** Windows should show a notification before the drive dies. For example: "This
  drive refused 12 writes this week. Make a backup." The driver already counts the errors of each drive, as Linux does.
  Windows shows no message from a driver by itself, so this needs a small program in the user's session.
- **Say why `C:` is read-only:** the same program can say it when it happens, and what to do.
- **Too little memory during a save:** `C:` becomes read-only at once, although the drive is fine. The driver should wait
  and try again, as it does for a refused write.
- **Saves that Linux left unfinished:** when our driver can't read them, `C:` starts read-only without a word. Starting
  Linux once finishes them.

## Sharing files between Linux and Windows

- **Notice a hibernated Linux:** Windows should keep a shared drive read-only then, from a sign in the swap partition.
  Until then, Linux protects itself, as [this page](shared-drive.md#when-linux-hibernates) says.

## Going back when Windows breaks

- **Automatic snapshots:** one before each update or driver installation, and one a day. Today you take them by hand.
- **Repair a broken Windows from a snapshot:** this keeps the work done since the snapshot.
- **Clean up:** nothing deletes the old copies of a snapshot yet.
- **Recovery on the USB stick:** its pages exist, but they only show made-up disks.

## Installing and updating

- **More real computers:** [one laptop](status.md#on-a-real-laptop) runs it, beside its other systems. No other was tried.
- **More choices in the installer:** its screens can't replace an old Windows, load a driver, or pick the Windows edition
  yet.
- **Secure Boot on during the installation:** today it must be off until the first start.
- **Updates of our driver and boot loader:** a small Windows program that finds a new version, takes a snapshot and asks
  before it installs. It keeps the old version, for when Windows doesn't start with the new one.

## Bigger projects

- **Speed of small writes and of many small files:** the numbers are in [status.md](status.md#speed).
- **Signing by Microsoft:** so that Windows trusts the driver without a file signed with your own key.
- **Our own driver and boot loader in Rust:** they must pass every test that today's pass. The
  [tool survey](research/toolchain-survey.md) and the [notes on how Windows 11 starts](research/win11-boot-handoff.md)
  are the preparation.
- **One command that checks the code:** `wob check` will check the format of every language and run the tests that need no
  VM. A commit hook will run it too.
- **BitLocker:** disk encryption for a Windows on btrfs.
- **Hidden file transactions:** other programs see the changes only once they are confirmed, as on NTFS.
