# Requirements

What "Windows on btrfs" should do before I call it ready, and which test shows each point. What works today is in the
[roadmap](roadmap.md).

**My goal:** Windows 11 lives on btrfs, beside a Linux on the same laptop, and feels native. One disk format serves both
systems, and a snapshot can undo a bad day.

**Who it is for:** first for me, on my own laptop. Then for people who already use Linux on btrfs, and start Windows
sometimes.

## My rules

1. **Never damage a Windows or a Linux.** There is always an easy way back.
2. **Stay a btrfs.** I add an NTFS feature only when [Windows or a program needs it](roadmap.md#what-i-skip-for-now).
3. **Your files come first.** Bugs that can lose files or turn `C:` read-only are fixed in today's driver. Its
   other bugs wait until [my own core](architecture.md) is in.

## What you should see

Each point has a proof: the test that shows it, by its folder in [`tests`](../tests/README.md). "Missing" means that no
test shows it yet.

### Install

1. **The USB stick installs Windows and leaves the rest alone.** You pick free space. Windows appears in the start
   menu, and Linux still starts.
   *Proof:* `install` and `install-laptop`.
2. **It installs with Secure Boot on.** You never turn off a protection in the firmware.
   *Proof:* `install` with `SECURE_BOOT=1`, from the first start of Windows on. *Missing:* the start of the stick
   itself.
3. **It offers what a normal installer does.** You can replace an old Windows, load a driver, or pick an edition.
   *Missing:* one case for each in `install`.

### Every day

4. **Windows starts every time,** also with Secure Boot on.
   *Proof:* `boot`, `secure-boot`, `start-features`, and ten starts in a row on my laptop.
5. **Hibernation gives back your open programs.** If Linux changed the disk in between, Windows starts fresh, and no
   file is lost.
   *Proof:* `hibernate`, `changed-while-asleep`, `linux-disk-asleep` and `shared-drive`. *Missing:* Modern Standby,
   the light sleep of recent laptops.
6. **Windows Update works,** also the large one of each year.
   *Proof:* `windows-update`. *Missing:* the yearly upgrade.
7. **Your programs work.** Browsers, editors, the Store, music software and games start and keep their data.
   *Proof:* `apps`, `fl-studio`, `wsl` and `store-install`. I can only try games on my laptop.
8. **Nothing on the screen surprises you.** No button promises what btrfs can't do.
   *Missing:* a test that compares the tools you can see with a list.

### Safe files

9. **A power cut never loses a file that Windows called saved.**
   *Proof:* every test with `cut` in its name. *Missing:* the same on a real disk.
10. **`C:` never becomes read-only because of a mistake in the driver.** Two causes are known: too
    little memory during a save, and a Linux log that the driver can't read.
    *Proof:* `same-hash-names`, `many-links`. *Missing:* a test for each known cause.
11. **When `C:` does become read-only, Windows tells you why.** For example: "This drive refused 12 writes. Make a
    backup."
    *Missing:* the message. `failing-disk` already makes the failure.

### Going back

12. **A snapshot exists before anything risky happens.** You install a bad update, pick yesterday in the boot menu,
    and work again. There is one snapshot each day, and one before each new driver. The last 7 daily ones
    stay, and one of each week before those.
    *Proof:* `snapshot`, for going back. `snapshot-manager`, for the daily ones. `install`, for the
    daily ones on a new Windows. *Missing:* nothing takes one before a new driver.
13. **You can repair Windows and keep today's work.**
    *Missing:* everything.
14. **The USB stick can rescue a Windows that no longer starts.**
    *Missing:* a test that breaks the boot files, starts the stick, and reaches the desktop.

### Linux

15. **Windows reads your Linux disks, and writes only to the drive that you chose.**
    *Proof:* `linux-disks`, `shared-drive`, `linux-permissions` and `linux-hibernate`.

### The driver and the boot loader

16. **A new driver or loader installs safely, and the old one can come back.** A small window asks you, takes a
    snapshot, and installs. If the snapshot fails, nothing is installed.
    *Missing:* a test that installs a driver that can't start, then [goes back](architecture.md#the-way-back). It then
    does the same after a power cut.
17. **Small safe writes and small files stop being slow.**
    *Proof:* `benchmark`. *Missing:* [a target](#what-i-havent-decided-yet).
18. **My own core and loader replace today's parts,** as the [architecture](architecture.md) says. Nothing changes for
    you.
    *Proof:* every test, except for [what the new driver leaves out](architecture.md#limits-i-set).
19. **Someone new can build and test it on their own computer.**
    *Missing:* a fresh Linux that passes the quick tests with three commands.

## The order

These are the milestones on the way there. Each one ends with something that a test or a list can show. Several can
move forward at the same time. The numbers in brackets are the points above.

1. **One driver passes everything.** The test layers `quick`, `features` and `damage` pass on the same commit.
2. **Tests need less space and time.** The [first three tools](../tests/planned-tools.md) work, and the test lab stays
   under 90 GB.
3. **My laptop works every day** (2, 4, 5, 15). The [roadmap](roadmap.md#what-works) shows what already works there.
4. **`C:` stays writable** (10). A test for each cause fails on the old driver and passes on the new one.
5. **You can always go back** (12, 14, 16). The missing tests exist and pass.
6. **The yearly upgrade works** (6). A test upgrades Windows on btrfs and on NTFS.
7. **Rust starts Windows.** A new boot loader in Rust passes the start tests, and `features` passes with a first small
   part in Rust. These are steps 1 to 4 of [the architecture](architecture.md#the-order-of-work).
8. **The C code is clean.** Each job of the driver has [one home](homes.md), and `wob check` finds no copy elsewhere.
   The old btrfs code stays as it is, because the core replaces it. This is step 5 there.
9. **The new core works in virtual machines.** The three layers of tests pass, and a snapshot with the old driver still
   starts after a power cut. These are step 6 and the first half of step 7.
10. **The new core works on my laptop.** After four weeks without a problem, the old code is deleted. This ends step 7
    and step 8.

## What I haven't decided yet

- **Which speed is good enough.** A program that saves after each small write waits [2 to 12 times
  longer](../tests/benchmark/README.md) than on NTFS. The target I have in mind is a third of the speed of NTFS, and
  10,000 small files in under 10 seconds. My laptop now creates about 1,600 per second, against 2,600 on NTFS. Its
  safe small writes are at about half of the speed of NTFS.
- **How many snapshots from before a driver stay,** and what happens when the disk is almost full.
