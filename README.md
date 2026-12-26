# Windows on btrfs

A proof of concept: make Windows work on a btrfs filesystem as close to natively as
possible. That covers btrfs data drives on Windows 11, and booting Windows itself from
btrfs.

It builds on three existing projects by Mark Harmstone:

- **[WinBtrfs](https://github.com/maharmstone/btrfs):** the Windows btrfs driver, v1.10
  (2026-09-01). It reads and writes btrfs on Windows XP to 11.
- **[Quibble](https://github.com/maharmstone/quibble):** an open-source replacement for
  the Windows boot loader that can boot Windows from btrfs. It stops at Windows 10 22H2.
- **[Ntfs2btrfs](https://github.com/maharmstone/ntfs2btrfs):** converts an NTFS drive to
  btrfs in place.

Everything runs in throwaway QEMU virtual machines on this laptop. No real disk is
touched.

The plan is in [docs/plan.md](docs/plan.md).
