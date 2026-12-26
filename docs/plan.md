# Plan: Windows on btrfs

Written on 2026-12-26. Status: waiting for Shaade's go.

## Goal

Windows should use btrfs the way it uses NTFS today. You format a drive, Windows sees it,
Windows boots from it and updates on it, and nothing breaks.

Today two pieces exist. WinBtrfs, the Windows btrfs driver, works on Windows 11 for data
drives. Quibble, a replacement boot loader, boots Windows from btrfs, but only up to
Windows 10 22H2. On Windows 11 it hangs during boot
([Quibble issue #92](https://github.com/maharmstone/quibble/issues/92)).

## What we build, and what we reuse

**We keep the WinBtrfs driver.** It is about ten years of work and runs well. Rewriting
a Windows filesystem driver from scratch would take months before the first file is read.
We test it hard and fix what we find.

**We rewrite the boot loader in Rust.** This is the missing piece, and the part worth
owning. A boot loader is a UEFI program, and Rust has a mature UEFI library (the `uefi`
crate). We port Quibble piece by piece and keep its tested parts. Quibble's code is
LGPL-3.0, so the ported loader is LGPL-3.0 too.

**Zig was the other choice.** It also builds UEFI programs. Rust wins because its UEFI
library and its Windows tooling are more mature, and because Rattle follows Rust.

**Rattle checks the btrfs disks.** Rattle is Anthropic's research language, released on
2026-12-17. It proves a program correct down to the x86 bytes. Today it only builds
x86-64 Linux programs, so it cannot build a boot loader or a Windows driver. It fits as a
proven btrfs checker on the Linux side. After each Windows test run, it reads the disk
image and confirms that the structures Windows wrote are valid.

## Steps

**1. The test lab**

Scripts that create a Windows VM from an ISO, attach btrfs disks, run a test and read the
result. Each VM starts from a snapshot, so a broken run is undone in seconds. A serial
log and the kernel debugger show where a boot stops. You will see one command that builds
a VM and one that runs a test.

**2. Baseline: btrfs data drive on Windows 11**

A Windows 11 VM gets a second disk formatted as btrfs on Linux. WinBtrfs is installed,
then Windows copies, compresses, snapshots and deletes files. We also run WinBtrfs's own
test program. After shutdown, Linux runs `btrfs check` and `btrfs scrub`, and compares
the SHA-256 of every file. You will see a report: what passed, what failed.

**3. Baseline: Windows 10 booting from btrfs with Quibble**

A Windows 10 VM is converted to btrfs with Ntfs2btrfs and booted with Quibble. It passes
when Windows reaches the desktop and `fsutil fsinfo volumeinfo C:` reports Btrfs. This
gives a known-good boot to compare against later.

**4. The Rust boot loader, first half**

A Rust UEFI program that reads btrfs: it finds the partition, follows the trees and reads
files. It is tested against disk images that Linux creates. Then it loads the Windows
kernel and drivers the way Quibble does, until it boots the same Windows 10 VM from step 3.

**5. The Rust boot loader, Windows 11**

The loader hands the kernel a block of startup data whose layout changes with each Windows
build. We find what changed for Windows 11, using Microsoft's public debug symbols and the
kernel debugger. This is the research-heavy step and can take weeks, not a day.

**6. The Rattle checker**

A small proven program that reads a btrfs image: the superblock, the checksums and the
map from logical to physical addresses. It runs after every test in steps 2 to 5, next to
`btrfs check`.

**7. Native feel**

Things that make btrfs feel built in: Secure Boot left on, the Windows memory protection
called HVCI left on, snapshots before Windows updates, and Linux and Windows side by side
on one btrfs partition. Each one gets its own test before any claim.

## Help from other models

- **Research:** Opus 5.5, or Gemini 4 Neon for a second view. It reads Quibble, ReactOS
  and public notes on how the Windows 11 boot changed.
- **Design and hard debugging:** Fable 5.2, for the loader's structure and boot hangs.
- **Review:** Fable 5.2 reviews each step before the next one starts.

## What today can cover

Steps 1 to 3 are realistic today, and step 4 can start. Steps 5 to 7 are the long run.

## Not in scope

- A WinBtrfs rewrite.
- Real hardware or this laptop's own disks.
- Getting the loader signed by Microsoft.
