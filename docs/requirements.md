# Requirements

**Proposed on 30 December 2026.** Shaade approved the [architecture](architecture.md), but not this page yet. [Five
decisions](#open-decisions-for-shaade) at the end are still open.

This page says what a person must see before we call "Windows on btrfs" ready, and which test proves it. What works
today is in the [status](status.md). Wishes without a place here are in the [roadmap](roadmap.md).

**The goal:** Windows 11 lives on btrfs, beside a Linux on the same laptop, and feels native. One disk format serves
both systems, and a snapshot can undo a bad day.

**Who it is for:** first Shaade, on one laptop. Then people who already use Linux on btrfs and start Windows
sometimes.

## Rules for every requirement

1. **Never damage a Windows or a Linux,** and always leave an easy way back.
2. **Stay a btrfs.** We add an NTFS feature only when [Windows or a program needs
   it](roadmap.md#how-much-of-ntfs-we-copy).
3. **Some bugs don't wait for our own driver.** Until the new core is in, today's driver gets fixes for bugs that can
   lose files or turn `C:` read-only. Other bugs in it wait.
4. **Nothing goes on Shaade's laptop without their go,** also when all tests pass.

Left out on purpose: OneDrive, System Restore, Windows 10, BitLocker, a full change journal, and a signature from
Microsoft. The [roadmap](roadmap.md) says which of them may come later.

## The list

"Missing" means that no test proves it yet. Tests without a folder are in `tests`.

### Install

| You see | Proof |
| --- | --- |
| **1. The USB stick installs Windows and leaves the rest alone.** You pick free space. Windows appears in the start menu, and Linux still starts | `install`, `install-laptop` |
| **2. It installs with Secure Boot on.** You never turn a protection off in the firmware | `install` with `SECURE_BOOT=1` for the first start of Windows. Missing: the stick itself |
| **3. It offers what a normal installer does.** You can replace an old Windows, load a driver, or pick an edition | Missing, one case each in `install` |

### Every day

| You see | Proof |
| --- | --- |
| **4. Windows starts every time,** also with Secure Boot on | `boot`, `secure-boot`, `start-features`, and ten starts in a row on the laptop |
| **5. Hibernation gives back your open programs.** If Linux changed the disk, Windows starts fresh and no file is lost | `hibernate`, `changed-while-asleep`, `linux-disk-asleep`, `shared-drive`. Missing: Modern Standby |
| **6. Windows Update works,** also the yearly one | `windows-update`. Missing: the yearly upgrade |
| **7. Your programs work.** Browsers, editors, the Store, music software and games start and keep their data | `apps`, `fl-studio`, `wsl`, `store-install`. Games only on the laptop |
| **8. Nothing on the screen surprises you.** No button promises what btrfs can't do | Missing: compare the visible tools with a list |

### Safe files

| You see | Proof |
| --- | --- |
| **9. A power cut never loses a file that Windows called saved** | every test with `cut` in its name. Missing: a real disk, never the laptop's |
| **10. `C:` never becomes read-only because of our own mistake.** Known causes: [many names with the same hash](../../../issues/31), too little memory during a save, and a Linux log that we can't read | Missing, one test for each cause |
| **11. When `C:` does become read-only, Windows tells you why.** "This drive refused 12 writes. Make a backup." | Missing. `failing-disk` already makes the failure |

### Going back

| You see | Proof |
| --- | --- |
| **12. A snapshot exists before anything risky happens.** You install a bad update, pick yesterday in the boot menu, and work again | `snapshot` for going back. Missing: the automatic snapshot |
| **13. You can repair Windows and keep today's work** | Missing |
| **14. The USB stick can rescue a Windows that no longer starts** | Missing: break the boot files, start the stick, reach the desktop |

### Linux

| You see | Proof |
| --- | --- |
| **15. Windows reads your Linux disks, and writes only to the drive that you chose** | `linux-disks`, `shared-drive`, `linux-permissions`, `linux-hibernate` |

### Our own parts

| You see | Proof |
| --- | --- |
| **16. A new driver or loader installs safely, and the old one can come back.** A small window asks, takes a snapshot and installs. Without a snapshot, it stops | Missing: install a driver that can't start, then [go back](architecture.md#the-way-back). Once more after a power cut |
| **17. Small safe writes and small files stop being slow** | `benchmark`. The target is [an open decision](#which-speed-is-good-enough) |
| **18. Our own loader and driver replace today's parts,** as in the [architecture](architecture.md). Nothing changes for you | every test, except for [what we leave out](architecture.md#what-we-decided) |
| **19. Someone new can build and test it on their own computer** | Missing: a fresh Linux passes the quick tests with three commands |

## The order

Each milestone ends with something that a command or a filled list can show. Several can run at the same time.

1. **One driver passes everything.** *End:* the layers `quick`, `features` and `damage` pass on the same commit.
2. **Tests need less space and time.** *End:* those of the [first four tools](test-tools.md) that Shaade allows work,
   and the lab stays under 90 GB.
3. **The laptop works every day:** 2, 4, 5 and 15. *End:* a list in the repository, with a date for each line. Only
   Shaade can fill it.
4. **`C:` stays writable:** 10. *End:* a test for each cause fails on the old driver and passes on the new one.
5. **You can always go back:** 12, 14 and 16. *End:* the missing tests exist and pass.
6. **The yearly upgrade:** 6. *End:* a test upgrades Windows on btrfs and on NTFS.
7. **Rust starts Windows:** steps 1 to 4 of [the architecture](architecture.md#the-order-of-work). *End:* the start
   tests pass with the new loader, and `features` passes with the small Rust part in the driver.
8. **The C code is clean:** step 5. *End:* `wob check` finds no copy of a job outside [its home](homes.md). The old
   engine doesn't count here, because it stays as it is until the switch.
9. **The new engine works in virtual machines:** steps 6 and 7, without the laptop. *End:* the three layers pass, and
   a snapshot with the old driver starts after a power cut.
10. **The new engine works on the laptop:** steps 7 and 8. It starts only with Shaade's go. *End:* four weeks without
    a problem. Then the old C code goes.

## Open decisions for Shaade

Nothing here is decided. Until Shaade answers, the rules of today stay.

### How many automatic snapshots stay?

We want a snapshot before each update, and one each day. Each one holds on to old files, so the disk fills up.

**How many do we keep?** *Recommendation:* the last 3 before an update or a driver, and the last 7 daily ones. The
oldest goes when less than 10 percent of the disk is free.

### Which speed is good enough?

A program that saves after each small write waits much longer than on NTFS, as [the table](status.md#speed) shows.
Without a target, this work never ends.

**Which target do we take?** *Recommendation:* safe small writes at a third of the speed of NTFS or better, and 10,000
small files in under 10 seconds. Decide it after we have NTFS numbers from the laptop.

### May an agent merge its own work inside a milestone?

[Today](../CONTRIBUTING.md#how-a-pull-request-is-handled) only the maintainer merges. So each change waits for Shaade,
also at night. The risk is a bad merge that nobody sees for a while.

**May an agent merge there, after a fresh review and the right tests?** *Recommendation:* yes for the milestones 1, 2
and 4, which change nothing on a real computer. It stays no for the installer's disk code, the format on the disk, and
everything for the laptop. A yes needs its own change to `CONTRIBUTING.md`.

### May we replace the shared base VMs with compressed copies?

All agents share the base VMs of the lab, and nobody may change one that another agent made. Compressing them saves
about 16 GB of our 120 GB. It replaces each one once, while nobody uses it.

**May we do that once?** *Recommendation:* yes, when [the experiment](test-tools.md#three-experiments-first) works.
The old file goes only after the new one starts Windows.

### Do we remove the Windows 10 VM?

Windows 10 doesn't start on btrfs, and no test uses this VM. With its DVD image, it takes about 9 GB.

**May it go?** *Recommendation:* yes. The image can be downloaded again.
