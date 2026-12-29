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

**We rewrite the driver in Rust too, later.** Shaade's call on 2026-12-26: time is not a
limit, so the goal is our own stack. WinBtrfs stays the reference until our driver passes
the same tests. Every test that WinBtrfs passes becomes a test our driver must pass. We
port its well-built parts and write the rest fresh.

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

This was true in December 2026 with the older Quibble. Our boot loader does not start Windows 10.

A Windows 10 VM is converted to btrfs with Ntfs2btrfs and booted with Quibble. It passes
when Windows reaches the desktop and PowerShell reports Btrfs as the format of `C:`.
WinBtrfs tells `fsutil` that the drive is NTFS, so `fsutil` can't be the proof. This gives a known-good boot to compare against later.

**4. The Rust boot loader, first half**

A Rust UEFI program that reads btrfs: it finds the partition, follows the trees and reads
files. It is tested against disk images that Linux creates. Then it loads the Windows
kernel and drivers the way Quibble does, until it boots the same Windows 10 VM from step 3.

**5. The Rust boot loader, Windows 11**

The loader hands the kernel a block of startup data whose layout changes with each Windows
build. We find what changed for Windows 11, using Microsoft's public debug symbols and the
kernel debugger. This is the research-heavy step.

**6. The Rattle checker**

A small proven program that reads a btrfs image: the superblock, the checksums and the
map from logical to physical addresses. It runs after every test in steps 2 to 5, next to
`btrfs check`.

**7. The Rust driver**

A Windows filesystem driver in Rust, built with Microsoft's `windows-drivers-rs`. It starts
read-only, then gains writing, compression, snapshots and RAID. It replaces WinBtrfs once
it passes every test from step 2, then boots Windows with our loader.

**8. Going back when Windows breaks**

Shaade wants this on a laptop that also runs Linux. There, the Limine boot menu already lists
btrfs snapshots of Linux: pick an older one, start it, fix the problem, restart. Windows should
work the same way. A snapshot of Windows is taken before each update or driver install, and once
a day. The Linux side can also put a snapshot back when Windows does not start at all.

Limine stays as it is, with one Windows entry. That entry opens our loader's own menu, which
takes the place of the Windows Boot Manager screen. The menu lists each Windows and its
snapshots, with a look we choose. A Windows still on NTFS stays in the list too: our loader
hands it over to Microsoft's boot manager.

Starting a snapshot runs a copy of it, so the snapshot itself never changes. From there, two ways
lead back to a working computer:

- **Keep the copy.** It becomes the normal Windows. This is quick, and nobody has to know what broke.
- **Repair the broken Windows from the copy**, then restart into it. This saves the work done since the
  snapshot.

Still to decide for the repair: how the broken Windows shows up (an extra drive, for example), how to
copy recent files out of it, which of Windows' repair tools work on it, and when old copies are deleted.

It passes when a VM with a deliberately broken Windows starts again from a snapshot chosen in
the menu. No real computer gets our driver before this step passes, along with long stress and
power-cut tests.

**What the laptop needs first.** Shaade's list, on 2026-12-27:

- **Secure Boot** stays on, with Shaade's own keys. It works in the VM. The loader still has to check
  the signature of each file it loads.
- **Hibernation** works, and never damages the disk, even if Linux changed it in between.
- **Recovery** after a Windows update that breaks Windows. A small recovery tool lists the snapshots
  and puts a good one back. It is a normal program, so it is written in Blood, a new language that
  Shaade wants to try. The driver can't be: Blood has no Windows kernel target.
- **The menu** looks like Windows, with Microsoft's Fluent design.
- **BitLocker** is nice to have, and comes last.

Before the first test on the laptop, this repository gets a clean-up with Shaade. It needs a clear
structure and common tools, so other people can work on it too. The first test puts a second Windows beside the
current one, in about 150 GB of free space.

**Installing on a real computer.** Microsoft's installer only knows NTFS, so we have our own
[USB stick](../apps/installer/README.md). It starts a small Windows with our driver. It makes its partitions in the
free space, formats them, and unpacks Windows there with Microsoft's own tool, DISM. It never changes
another partition. The screens for it are made with the boot menu. Still to do: Secure Boot during the
install, and choosing the Windows edition.

**Updating** is done by hand while the project is internal. Later, a small Windows program can look for
new releases and ask before it installs one. It takes a snapshot first, keeps the old driver and loader
beside the new ones, and goes back to them if Windows does not start.

**9. Native feel**

Things that make btrfs feel built in. Secure Boot stays on, and so does HVCI, a Windows
memory protection. Windows updates take a snapshot first. Linux and Windows share one btrfs
partition. Each one gets its own test before any claim.

**10. File transactions**

Windows installs its own parts through "file transactions": a group of file changes that all
happen, or none does. NTFS has them (Microsoft calls them TxF). The btrfs driver does not, so
Windows features such as WSL can't be turned on, and updates are likely to fail too.

btrfs already saves a group of changes in one go, so it is a good base. Four stages:

1. **Accept them.** The driver says yes to a transaction, and makes the changes right away.
   Done on 2026-12-27: Telnet and WSL install and stay on after a reboot.
2. **Undo them.** Before the first change to a file, the driver keeps a cheap btrfs copy of it. The
   driver registers with Windows' transaction manager, which tells it when to undo or confirm.
   Done on 2026-12-27: a cancelled transaction, or one of a dead program, leaves every file as it was.
3. **Survive a power cut.** The list of kept copies is saved on the disk. At the next start, the
   driver undoes every transaction that was not confirmed.
   Done on 2026-12-27: after 16 power cuts while transactions ran, none was left half-done.
4. **Hide them until confirmed.** Other programs keep seeing the old files until then, as on
   NTFS.

It passes when Telnet and WSL install, a cancelled transaction leaves every file as it was,
and a power cut in the middle does too. Stages 1 to 3 are in the normal driver since 2026-12-27.
[The design page](transactions.md) lists what still waits for stage 4.

## Tools

**On the laptop, already installed:** QEMU with UEFI firmware (OVMF), swtpm for a virtual
TPM, libvirt, btrfs-progs, CMake, Ninja, clang, gdb, 7-Zip and git.

**On the laptop, to install:**

- **rustup:** to add the UEFI and Windows targets to Rust. It replaces Arch's `rust`
  package.
- **mingw-w64-gcc:** to build WinBtrfs and Quibble from source on Linux.
- **wimlib:** to add drivers and an answer file to the Windows ISOs, so installs run
  unattended.
- **ntfs2btrfs:** from the AUR, or built from source in this repository.
- **bazelisk:** to build Rattle.

**Inside a Windows build VM:** Visual Studio Build Tools, the Windows Driver Kit (WDK),
WinDbg and Rust for Windows. Windows drivers only build cleanly there. WinDbg in this VM
also debugs the test VMs' kernels over the virtual network.

**Downloads:** Windows 11 and Windows 10 22H2 ISOs from microsoft.com, which need no
account. Windows runs unactivated in the lab. Debug symbols come from Microsoft's public
symbol server.

**Disk space:** about 200 GB for ISOs and VMs. The disk has 739 GB free.

## Help from other models

- **Research:** Opus 5.5, or Gemini 4 Neon for a second view. It reads Quibble, ReactOS
  and public notes on how the Windows 11 boot changed.
- **Design and hard debugging:** Fable 5.2, for the loader's structure and boot hangs.
- **Review:** Fable 5.2 reviews each step before the next one starts.

## What today can cover

Steps 1 to 3 are realistic today, and step 4 can start. Steps 5 to 10 are the long run.

## Not in scope

- A driver signed by Microsoft. Windows accepts ours because our own boot loader starts it.
- Real hardware or this laptop's own disks.
- Getting the loader signed by Microsoft.
