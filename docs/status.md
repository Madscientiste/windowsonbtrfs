# Status

Updated on 2026-12-28. The plan is in [plan.md](plan.md), the lab guide in
[../tools/lab/README.md](../tools/lab/README.md).

## Where it stands

Windows 11 starts from btrfs in a VM. All of this ran on virtual disks only, with our build of the btrfs driver.
Windows 10 does not start with our boot loader. Its kernel stops with error 0x100, which means that it does not
know the layout of the data that the loader passes.

- **Power cuts:** the test stopped Windows dead 20 times while it wrote. No file that Windows
  had called safe was lost, up to 948 files, and the disk check was clean each time.
- **Hard power cuts:** a real disk also loses what is still in its own memory. A second test does that, on three
  recordings, at 12 moments each. No safe write was lost, and the disk check was clean each time. Linux
  found every safe write. Windows did too, when it started from one more cut of the last two recordings.
- **Registry after a power cut:** 6 cuts, and Windows read the last safe value each time.
- **Full disk:** Windows says that the disk is full, keeps the older files, and works again after a
  delete. About 1.3 GB is still free at that point.
- **Snapshots:** the test breaks Windows on purpose, then starts it from a snapshot in our boot
  menu. The old state is back.
- **Safe small writes:** the driver now writes them to a small log, like Linux does. After a cut,
  Windows replays the log. A real Linux replays our log too, and Windows replays the log of Linux.
- **Low memory:** Windows works through a long shortage of memory, with its page file on btrfs.
- **Damaged index:** btrfs keeps two copies of its index. A test damages the first copy of each of its 43,000
  blocks. Later it damages the first superblock (the block that the rest is found from). Windows starts each time,
  and every file is right. A file's own data has one copy only. When that is damaged, the boot loader gives an
  error instead of wrong data. The page file and the hibernation file have no checksums, so nothing can check them.
  When the disk can't read its first superblock at all, Windows does not start, and Linux refuses the disk too.
- **Microsoft's own loader:** our loader shows the menu, then Microsoft's starts Windows. Windows then runs
  memory integrity and Hyper-V, and gets processor fixes and a random kernel address. See
  [the boot loader](../system/bootloader/README.md).
- **Secure Boot:** Windows starts with Secure Boot on and our own keys, without test mode. A policy file, signed
  with the PC's own key, tells Microsoft's loader to trust our driver:
  [custom-driver-signers.md](research/custom-driver-signers.md). The backup start uses our own loader. It
  checks the signature of each program it loads, and refuses a driver with one changed byte. The registry and
  older signed files are not protected there: see [loader-signatures.md](loader-signatures.md).
- **A disk that stops answering for a moment:** the driver sends a failed write again for up to a minute, and
  programs wait. An NVMe disk that refused every write for 15 seconds cost nothing. After a minute, `C:` becomes
  read-only, so the disk stays sound. One bad sector that btrfs has to write does the same. When the disk fails a
  flush (the request to really keep what it was sent), that happens at once, because a second flush cannot prove
  that nothing was lost. Programs then get the error "The media is write protected", but Windows itself shows no
  warning. Only a restart ends that.
- **Linux's permissions:** a private file of Linux stays private in Windows, and keeps its owner, group and mode when
  a Windows program saves it. See [permissions.md](permissions.md).
- **Hibernation:** Windows hibernates and goes on where it was, even while programs write. If Linux
  changed the disk in between, Windows starts fresh instead, and what Linux wrote stays whole. The
  same happens when the resume itself fails.
- **Memory that changes during a write:** a program can change its data while the driver saves it.
  The checksum still matches what is on the disk. Before this fix, Windows could not read such a block
  any more.
- **NVMe:** Windows starts from an NVMe disk.
- **Resizing the Windows volume:** [`wob-resize`](../apps/resize/README.md) shrank `C:` from 64 to 25 GiB while
  programs wrote files. It then grew `C:` to 67 GiB, the end of the disk, and 16 GiB of files filled the
  new space at once. This ran on a disk made by our installer, with Linux in front of Windows. A power
  cut during the data move, or right after the partition change, left the disk clean. The page file and
  memory dumps must be off for a shrink.
- **The boot volume is a device:** Windows now has C: in its list of devices, like its own volumes.
  SysMain, the service that preloads programs, finds C: there and runs. Before, it stopped with
  "Element not found". The original WinBtrfs has that gap.
- **The disks of a Linux:** Windows shows a Linux btrfs as one drive, with its label and its top folders. It
  reads the files there, and refuses every write. Only a setting for that one disk can allow writes. The disk stays
  the same byte for byte. This also works for a btrfs on two partitions, and no setup file (INF) is needed. A private file of
  Linux stays private, as in [permissions.md](permissions.md). The test takes the disk away twice while Windows
  runs, once with a file open: the drive comes back each time.
- **Linux changes its disk while Windows hibernates:** Windows keeps its open programs, and shows the changes. A
  file of that disk that was open must be opened again. One gap is left: a program that maps such a file into its
  memory after waking up can still see old parts of it.
- **File features:** most work as on NTFS. The failures are listed below.
- **Installing Windows parts:** Telnet and WSL install and stay on after a reboot.
- **Real programs:** Chrome, VS Code and VLC install from the internet, work, and still work after a restart.
  The test opens websites, runs a speed test, edits a file and plays a video.
  FL Studio also installs. It plays a demo song and exports it as a sound file, before and after a restart.
- **AVX:** Windows uses these wide registers of the processor, as on any computer. It only does so when the
  boot loader allows it. Without that, the VS Code installer crashed, and games could too.
- **File transactions:** Windows installs its parts inside them. A transaction is a group of file
  changes that all happen, or none does. A cancelled one is undone, also when its program dies or
  the power is cut. No program can write into the driver's undo folders. [The design
  page](transactions.md) lists the limits.
- **A real Windows update:** the December 2026 update (KB5143899) installs. Windows restarts on the
  new version, and its own checks and the disk check are clean. The install step took 9 to 11
  minutes, and less than 7 on NTFS.
- **Our own installer:** a USB stick installs Windows 11 in the free space of a disk, beside a Linux. The
  copy takes about 8 minutes in a VM, then Windows sets itself up and reaches the desktop. The Linux files
  stay the same. When an installation fails, the stick gives the space back, and a second try works.
  It also works on two virtual disks laid out like Shaade's laptop: the older Windows still starts, and its
  disk check finds no errors.
  The tests for hibernation, power cuts, the registry, safe writes and random writes also pass on a Windows
  that this installer made. Windows Search runs on it.
- **WSL 2 and Docker:** Ubuntu and Docker Desktop install and run, and their files are whole after two restarts.
  Docker's service can still be too late on btrfs, see below.

## What does not work

- **Names of more than 255 bytes:** btrfs can't store a name of 200 Japanese characters. NTFS can.
- **NTFS-only features:** the change journal, shadow copies, NTFS compression, file encryption
  (EFS) and `chkdsk`. Windows' own tools still can't resize `C:`: `wob-resize` does it instead.
- **Hiding a transaction:** other programs see the changes of a file transaction before it is
  confirmed. NTFS hides them until then.

- **A Linux disk on USB:** Windows counts a USB disk, or one in a hot-plug slot, as a hot-plug disk. The driver
  then mounts each partition alone, and a btrfs on two partitions can't be mounted so. Windows shows no drive
  for it. A btrfs on a single partition is not tested yet.
- **The last writes of a Linux that crashed:** Linux keeps them in a small log. Windows does not replay it on a
  disk it may not write, so it does not show those files. Linux finds them at its next start.
- **Names that Windows refuses:** a Linux file named `a:b` or `what?` shows in a folder, but no program can open
  it. Of two names that differ only in case, such as `README` and `Readme`, Windows opens the first.
- **Crash dumps:** when Windows crashes, it can't save its memory for later study (event 46, "not supported").
  Windows itself works without it.
- **Very old scheduled tasks:** the part that reads the task format from before Windows Vista does not
  start (event 701). Normal scheduled tasks work.
- **Docker on a network that does not answer:** Docker's service then waits about 30 of the 45 seconds that Windows
  gives it, on NTFS too. At the second start after its installation, it needed about 47 seconds on btrfs and 33 on
  NTFS. So it sometimes fails there on btrfs. Later starts were in time.
- **More work for Windows Defender:** in that same start, Defender used 33 seconds of processor time on btrfs, and 11
  on NTFS. That was one start of each, read 61 and 41 seconds after power-on. We don't know why yet. A guess:
  without a change journal, it checks files again that it already knows.
- **Windows' own recovery screen:** our installer does not set up the recovery partition of Windows.

The NTFS tools we replace instead of repairing are in [alternatives.md](alternatives.md).

## Not tested yet

- a yearly Windows version upgrade, and a real computer
- the light sleep of recent laptops (Modern Standby), and hibernation on a real computer
- a power cut on a real disk

## Speed

Windows 11 in the same VM, on NTFS and on btrfs with our driver and boot loader. Each number is the median of
three rounds, measured on 2026-12-28 with `tests/benchmark/test.sh`. The server also does other work, so the
numbers are only a rough guide.

| Test | NTFS | btrfs |
| --- | --- | --- |
| Power on to desktop | 32.9 s | 38.0 s |
| Write a big file | 1978 MB/s | 763 MB/s |
| Random 4 KB writes, one at a time | 10,099 per s | 4,008 per s |
| Random 4 KB writes, 32 at a time | 14,628 per s | 4,427 per s |
| Safe 4 KB writes, one at a time | 9,752 per s | 957 per s |
| Safe 4 KB writes, 32 at a time | 12,593 per s | 2,958 per s |
| Create 10,000 small files | 3.2 s | 25.7 s |
| Read 10,000 small files | 0.4 s | 5.5 s |
| Delete 10,000 small files | 0.8 s | 0.6 s |
| Copy the `Fonts` folder | 1.7 s | 0.2 s |
| List `System32` | 0.6 s | 0.3 s |

- **Safe small writes are the weak point.** A program that asks "is it on the disk?" after each small write
  waits about ten times longer. Making them faster is a later project.
- **Small files vary a lot.** This table used a Windows that was installed the same day. The same driver
  creates the 10,000 files in 10.6 s on an older installation. We don't know why yet.
- **Reads of big files look 9 times faster on btrfs.** They are left out of the table, because they
  probably come from memory and not from the disk.

## The driver bugs

Each fix has its own commit in `system/driver/`. The numbers below are those of the patch files we had before:
`git log --grep 'Former patch: 21'` finds the commit. Our own driver will need the same rules.

- **Lost files after a power cut** (01, 03): "flush" and write-through did not save the
  index of the disk. Files that Windows called safe were gone.
- **Lost registry changes after a power cut** (18): Windows' registry asks for a save with its own
  code. Our first fix took that code for "no save needed".
- **Lost space in a snapshot** (17): when Windows ran from a snapshot, the driver counted some deleted
  blocks as still in use. The original WinBtrfs does this too.
- **Lost space after a delete** (49): a program can reserve space for a file before it writes. A delete only
  gave back the space up to the size of the file. The original WinBtrfs does this too.
- **Full disk** (02, 08, 16): the driver ran out of room for its own index and stopped all
  writes. It also never used small gaps, so the last few GB took forever.
- **Hangs** (04, 11): two threads waited for each other. One case was a deleted file whose
  cache was dropped while the driver held its main lock.
- **Access denied** (12): on NTFS, a right on a folder also lets you delete and list its files.
- **Slow lists and small files** (06, 14, 15): the driver threw its index away after each save.
  It read each page from start to end. It also blocked everyone while the disk confirmed a save.

- **Windows parts and updates refused** (40): Windows installs them inside file transactions, and
  the driver refused those with error 6832. It now accepts them and can undo them.
- **Slow safe writes** (21): each one saved the whole index of the disk. The driver now writes only
  the change, in the same log format as Linux.
- **Small changes to a big file** (19): the driver wrote the list of all parts of the file again. It now
  writes only the parts that changed.
- **Old bytes after a shrink** (20): a file made smaller, then bigger, showed its old bytes again
  instead of zeros. The original WinBtrfs does this too.
- **Lost disk priority** (22): the driver dropped the priority that Windows gives to each read and write.
- **A crash on low memory** (23): Windows writes to its page file at any time, even in the middle of a
  save. The driver then looked for free space without a lock. It now keeps a fixed map of the page
  file in memory, as Linux does for swap files.
- **A disk changed during hibernation** (30, 31): Windows woke up with an old idea of the disk, and its
  first write destroyed what Linux had written. The driver now holds every write back until it has
  compared the disk with what it wrote last. If they differ, the computer restarts and Windows starts
  fresh.
- **Sleep with a write unfinished:** the driver waited one minute for the disk to finish its writes, then went
  to sleep anyway. A late write could land after another system had changed the disk. The driver now waits
  until every write is done. If the disk never answers, Windows stops with an error after ten minutes, and
  the disk is as after a power cut.
- **Windows freezes when a file is closed and opened at once** (32): when its last program closed a file,
  the driver dropped the file from memory without a lock. If another program opened it at that moment,
  Windows lost track of it. The next program that shortened the file then waited for ever, with the
  driver's main lock in hand. The same gap could also lose what the other program had just written. The
  original WinBtrfs does this too.
- **Two files with the same name** (33): programs that created the same file at once could each get their
  own. The driver looked for the name a second time, but compared capitals with small letters. The count
  of who has a file open could also go wrong, and then "file in use" stayed for ever. The original
  WinBtrfs does this too.
- **A backup program could not add files to a protected folder** (34): on NTFS, a program with the
  right to restore backups may add files to any folder. The driver refused. DISM, which unpacks Windows
  on a disk, stopped with "Access is denied". The original WinBtrfs does this too.
- **A new Windows could not finish its setup, part 1** (35): NTFS keeps a hidden list of all the links
  on a disk. The setup of a new Windows reads it, and stopped when the driver did not have it. The
  driver now makes that list when an administrator asks for it.
- **A new Windows could not finish its setup, part 2** (36): the service that keeps the list of apps
  asks for the disk's sector sizes. WinBtrfs can answer, but that code was only built with Microsoft's
  compiler. The service did not start, and setup stayed at "Getting ready".
- **Store apps could not be installed** (37): the part of Windows that installs them only accepts a few
  file system names, and Btrfs is not one of them. The driver now answers "NTFS" to it. The list of all
  the places that ask is in [ntfs-checks.md](ntfs-checks.md). The original WinBtrfs does this too.
- **Windows Search and some of Windows' own apps failed on a new Windows** (38): Search wants to mark its
  files with the space they are reserved from, and stopped when the driver refused. The app installer
  asks which parts of a file hold real data. The driver now answers both.
- **Blocks that nobody could read any more** (39): some programs change their data while the driver
  writes it. Windows' own trace logs do. The checksum was made from the first version, and the disk got
  the second. The driver now copies the data first, then uses the copy for both. The page file and files
  without checksums are not copied. The original WinBtrfs has the same bug.
- **Big writes lost speed to that copy** (47): the driver asked Windows for a new block of memory for each
  large write, and Windows is slow at that. It now reuses a few blocks. Writing a big file went from about
  470 to 816 MB/s in a VM, close to the 935 from before the copy.
- **The Windows partition opened twice:** at start-up, our driver makes the partition leave and arrive again,
  and it has no name for a moment. If a program opened it right then, the driver took it for a disk of its own
  and opened a second copy, beside `C:`. That copy failed at its first save, and `C:` was not harmed. We saw
  it in 2 of about 19 starts. The driver now leaves such a partition to the normal way.
- **Windows sometimes waited for its own disk at start-up** (41): this only happened with a second btrfs
  disk in the computer, such as a Linux. Windows asked for our list of disks while the driver was still
  preparing the boot disk. Windows then marked that disk as "not started" and refused to open it. After
  30 seconds or more it restarted by itself. That was 6 of 37 starts in a VM. With former patch 41, the driver
  hides the boot disk until it is ready, and 40 of 40 starts were normal. The original WinBtrfs has the
  same race.
- **Too many marks on one file** (42): a program can put small named values on a file. Windows calls them
  extended attributes. Above 64 KB in total the driver counted wrong, and wrote past the end of its
  memory. It now refuses, as NTFS does. The original WinBtrfs has the same bug.
- **Marks that only Windows may write** (43): names that start with `$Kernel.` belong to Windows' kernel, which
  trusts them. The driver let every program write them. It now drops those, as NTFS does. Marks
  given while a file is emptied were never saved, and now they are. Windows can also ask if the disk
  makes short names such as `PROGRA~1`, and the driver answers no.
- **A crash after a disk was let go** (44): Windows and the driver share a small record that ties a disk to its
  file system. When a disk was dismounted and later removed, that record was freed twice, and Windows
  crashed soon after. The original WinBtrfs has the same bug.
- **A shrink that moved data failed** (45): at the end of a shrink, the driver checks that no
  chunk lies past the new end. The chunks it had just emptied were still listed until the next commit,
  so it gave up with "disk full". It now commits first. The volume also kept the partition size it saw
  at the start, so programs got the old size after a resize. It now asks the partition each time.
  After a grow, the driver marked the wrong space as free: the space past the new end, not the new
  space. Files written before the next restart failed, and Linux found chunks past the end of the
  device. The original WinBtrfs has these three bugs.
- **Free space forgotten in a new chunk's neighbour** (46): the driver keeps a tree of the free space
  in each chunk. When it wrote that list for a new chunk, its search could land on the last entry of
  the chunk before, and it deleted that entry. Linux' check then found free space that the tree did not
  list. `tests/resize` showed it after a grow. The original WinBtrfs has the same bug.
- **One damaged superblock hid the whole disk** (50): the driver can use a spare superblock. But to decide if a
  disk is btrfs, it only looked at the first one. It now looks at the second one too.
- **One wrong byte in the index** (our own bug, in an early version of 19): a write finished its
  bookkeeping after it had let go of its locks. A save could free that memory first, and the write then
  changed one byte of something else. Rule: finish everything before the locks are released.

## The converter damaged system files

Windows 11 keeps most system files compressed, and Ntfs2btrfs unpacks them. It wrote wrong
bytes where a file has a long run of zeros. It damaged 251 of the 253 signed drivers.
`btrfs check` saw nothing, because it does not know what a file should contain.

The cause is a copy loop that promises the compiler aligned addresses. At `-O3`, GCC 14 and 15
then skip some bytes. `tools/converter/patches/unaligned-copy.patch` fixes it.
`tools/lab/to-btrfs.sh` now also compares system files with Microsoft's signatures. The Windows 10
VM was not affected: all 837 signed files match.

A second bug only cost speed. The unpacked files kept the mark "this file is compressed", so the
driver opened each one to list a folder. `unpacked-attributes.patch` removes the mark. Listing
`System32` went from 7.4 seconds to 0.6, the same as NTFS.

## The Quibble bugs

Each fix is a commit of its own. `git log --grep 'Former patch: load-fs-rec'` finds one by its name below. The first
three each stopped the boot before the next could show.

- **A variable never set** (`loader-pages-spanned`): Quibble wrote through an address
  that only exists on Windows 7 and older. The VM restarted in a loop.
- **A lost address** (`kernel-call-stack`): Quibble switched to a new stack, then read
  the kernel's address from it. The processor jumped to nowhere.
- **A missing random number** (`security-cookie`): Windows expects a random "security
  cookie" from the boot loader. The compiler had removed the code that writes it, so the
  kernel stopped with error `0x139`.
- **Too many drivers** (`hardware-config-zero`): Quibble ignored the setting that turns
  off drivers for missing hardware. It loaded 52 extra drivers on Windows 11.
- **No FAT or NTFS disks** (`load-fs-rec`): Quibble skipped `Fs_Rec`, the driver that
  starts the others when a disk needs them.
- **A crash at start-up, now and then** (`no-boot-animation`): Windows starts a small thread
  to draw its boot animation. Quibble gives it nothing to draw, so the thread ends at once,
  sometimes before Windows is ready for that. It stopped with error `0xA` about once in 40
  starts. Quibble now tells Windows to skip the animation.

- **A half-written registry after a power cut** (`registry-log`): Windows writes each registry
  change to a log first, then to the registry itself. After a cut, the boot loader has to finish that
  job from the log. Quibble did not. Once in about 60 cuts, Windows then showed a black screen,
  because its licence data was half old and half new. Quibble now repairs the registry with the same
  rules as Microsoft's loader. It then tells Windows to write the repaired registry back.

- **A Windows that never started before** (`new-windows`): Windows gives the computer a number at
  its first start. Quibble refused to go on without one. It now loads every boot driver instead.

To find where Windows stops, freeze the VM and read its registers and stack through QEMU's
monitor. `tools/lab/debug/symbols.py` then turns the addresses into kernel function names.

## The admin account problem, solved

Windows Setup created the account `lab` as a normal user, although the answer file asks for
an administrator. The cause was the computer's name, `LAB`. When a computer and a user
share a name, Windows reads `lab` as the computer, so Setup could not add the user to the
Administrators group. The computer is now `LAB-VM`, and `lab` is an administrator.

## Things to remember

- **swtpm on Ubuntu:** its AppArmor profile looked like it could block QEMU's connection
  to the virtual TPM. It did not on the devbox.
- **Ntfs2btrfs:** version 20260810 needs CMake 3.28, and Ubuntu 22.04 has 3.22.
  `tools/converter/build.sh` builds it in a container.
- **Windows takes the boot back:** once it can read its boot partition, it makes its own boot entry the first
  choice again. Our installer makes that entry point to our loader. A Windows that was converted from NTFS in the
  lab has Quibble in the place of Microsoft's file instead. Windows can then overwrite it with an update.
- **Hyper-V features:** `tools/lab/vm.sh` turns them on. `HYPERV=0` turns them off.
- **Windows 11 version:** the VM says build 26300, but its kernel is 26100.10248. The
  Quibble patch is for 26100, so no other VM is needed.
- **Rattle:** its build asks for 32 GB of memory. The laptop has 31.5 GB, the devbox 62 GB.
- **Devbox disk space:** 111 GB free on 2026-12-26, shared with the homelab. The lab used
  48 GB on the laptop. Keep it under 60 GB there: delete the downloaded images in
  `.lab/iso/cache` once the ISOs are built, and old test runs.
- **Typing into a VM:** `tools/lab/type.py SOCKET "text" +ctrl+shift+ret` types on the French
  keyboard layout.

## Moving to another machine

Git holds the scripts and docs. The ISOs and VMs are in `.lab/`, which git ignores.
`tools/lab/fetch-windows.sh` and `tools/lab/vm.sh install` rebuild them. The other machine needs KVM
and the tools listed in the lab guide.
