# Windows checks for "NTFS"

Some parts of Windows ask a disk "which file system are you?", and stop working when the answer is not "NTFS". This
page explains who asks, why, and what the driver answers.

## The short answer

- **The driver says "Btrfs"** to almost everyone. It is the truth, and it keeps NTFS-only tools away from the disk.
- **It says "NTFS" to 8 files of Windows.** Each one only compares the name, and then works the same way on any file
  system. Without that answer, Store apps don't register and `mklink /J` refuses.
- **It says "NTFS" to every 32-bit program,** because it can't see which file asks in them. That is an open risk.
- **Drivers and Windows' kernel always hear "Btrfs".**

The list of files is data: [`ntfs-checks.toml`](../system/driver/ntfs-checks.toml) has one entry for each Windows file
that holds the text "NTFS". An entry says what the file does with the answer, and how I know. This page explains the
groups. To change an answer, change the data file.

## The two questions a program can ask

Many programs only ask the second one.

- **"What can you do?"** Windows has a list of features for this, such as named streams or a change journal. A change
  journal is NTFS' list of the files that changed. The driver should say yes only to what works. So it reports no change
  journal: it answers [three requests about it](../system/driver/store-apps.md), but keeps no records.
- **"What is your name?"** The answer is "Btrfs", or "NTFS" for a file on the list.

A file joins the list only with proof of what it does after it hears "NTFS". A backup or repair tool that hears it may
read or write NTFS structures on the disk. That can damage files.

## Why Windows asks

I read the code around each check. Three things came out of it.

- **The name stands in for a feature.** Almost every NTFS feature sits behind a check of the name, or of a
  [type number](#the-filter-drivers). So a real feature in the driver rarely changes anything alone.
- **Windows Search is the one exception.** It reads the volume's "supports a change journal" flag, which is the right
  way to ask.
- **Most files don't care.** They only show the text, log it, or format a new volume with it.

## The four kinds of check

Each entry in the data file has one kind, in its field `category`.

- **needs-feature:** after the check, the code uses a real NTFS feature. Examples are shadow copies, file encryption
  (EFS), or a control code that the driver refuses. A control code is a request that a program sends to the file
  system, such as "give me the change journal". Their names start with `FSCTL`.
- **raw-disk:** the code reads or writes NTFS structures on the disk itself, below the file system. Telling it "NTFS"
  can damage data.
- **name-only:** the code compares the name, and then works the same way on any file system. Only these can gain from
  another answer.
- **text-only:** the text is only shown, logged, or used to format a new volume.

Here is the data file today. "Any" means that the answer changes nothing that a person sees.

| Kind | Files | "NTFS" | "Btrfs" | Any |
| --- | --- | --- | --- | --- |
| needs-feature | 58 | 0 | 45 | 13 |
| name-only | 37 | 8 | 17 | 12 |
| raw-disk | 37 | 0 | 17 | 20 |
| text-only | 111 | 0 | 0 | 111 |
| not read yet | 4 | 0 | 4 | 0 |

Each entry also says how I know: `code` (read in the disassembly), `documented` (a public page says so), or `guess`.
A guess is never a fact until a test proves it.

## What a person notices

### The files that hear "NTFS"

- **Store apps:** `AppXDeploymentServer.dll` builds a list of allowed names from two numbers in the registry. No bit
  can stand for "Btrfs", so a registry change can't help. Without the answer, the error is 0x80073CFD: "Windows cannot
  deploy to path ... of file system type Btrfs". On a new Windows, the taskbar then never appears. With it, built-in
  apps such as Notepad register and start. Store apps need more than the name:
  [the marks of Windows' kernel](../system/driver/store-apps.md).
- **Where new apps are saved:** `StorSvc.dll` accepts FAT32, exFAT and NTFS. My guess is that it decides which drives
  Settings offers.
- **Administrator rights (UAC):** `mpr.dll` treats only NTFS as a standard local file system. Without the answer, the
  UAC prompt could not raise rights.
- **Junctions:** `mklink /J` in `cmd.exe` accepts NTFS and ReFS only.
- **`fsutil`:** about 50 subcommands check the name first, then send their own control code. One that the driver
  doesn't support fails with "Incorrect function", which is a clean refusal.
- **Lock screen widgets:** `SettingsHandlers_nt.dll` and `twinui.pcshell.dll` look for the text "NTFS" in the name of
  the volume that holds a widget package. My guess is that widgets from Store packages are not offered otherwise.
- **COM+ logs:** `comsvcs.dll` puts strict rights on a new log file only on NTFS.

### The files that hear "Btrfs", and why

For most of these tools, btrfs has another way to do the job: see [what to use instead](alternatives.md).

- **Windows Search:** it runs. On NTFS, `mssrch.dll` asks for the number of NTFS file records. If that fails, it
  counts 0 and still picks its NTFS way of listing files, which reads the change journal. On any other name, Search
  walks the folders, which works. So "NTFS" would make Search worse.
- **Check disk and repair:** the Check button, `chkdsk`, `autochk.exe` and `Repair-Volume` run the NTFS checker. It
  reads and writes NTFS structures on the raw disk. This is the most dangerous place for a wrong answer.
- **System Restore, shadow copies and backups:** Windows' own shadow copy provider supports NTFS and ReFS only. A
  shadow copy saves old disk blocks into a hidden file, and Windows writes that file by its place on the disk. That
  place must never move, and btrfs moves data on each write. So System Restore can't protect `C:`.
- **BitLocker and Device encryption:** they are not offered. My guess: with "NTFS", Windows would encrypt a volume
  that the boot loader can't read, and the computer would not start.
- **Optimize Drives:** its NTFS engine reads the volume bitmap and moves files. The driver refuses both. The tool says
  that the drive can't be optimized. "NTFS" would only trade that message for a failure.
- **Disk Management:** growing and shrinking use two control codes that the driver refuses. Shrink Volume is greyed
  out. [`wob-resize`](../apps/resize/README.md) does that job.
- **Reset this PC and recovery:** these tools format new partitions with NTFS. My guess is that a reset that formats
  replaces btrfs with NTFS. Try it only on a virtual machine.
- **File encryption (EFS):** it needs NTFS, and the driver refuses its control codes.
- **OneDrive:** `SyncEngine.dll` gives a type to NTFS, ReFS, FAT32 and FAT. Any other name is "NotSupported". Its
  files on demand also need [a filter](#the-filter-drivers) that only accepts NTFS.
- **WinGet:** it uses the name to know if a file can carry the "from the internet" mark. That mark is a named stream,
  which btrfs has. So a downloaded installer has no mark today. This file may join the list once a test shows that the
  stream is written. It lies in a subfolder of `System32`, so the driver must first accept that folder.
- **Sandboxed apps:** `processmodel.dll` attaches a filter named `bfs` only when the volume is not NTFS. My guess is
  that "NTFS" would remove it.
- **Small differences:** `thumbcache.dll` keys thumbnails by path, not by file ID. The shell picks a label length
  from the name. Task Scheduler and Robocopy note the name, and I didn't trace what reads it.
- **Company and server features:** BranchCache, Work Folders, File Server Resource Manager, cluster volumes and the
  integrity scrub all refuse btrfs. None matters on a home laptop.

### Not every failure is the name

SysMain, the service that preloads programs, stopped with "Element not found" (1168). It does ask for the name, but
both of its paths work. The cause was elsewhere: SysMain looks for `C:` in Windows' list of volume devices, and the
btrfs boot volume was not in it. The driver now reports each volume to Plug and Play, and SysMain runs. The test
`sysmain` checks it. So read the code before you add a file to the list.

## The filter drivers

A filter is a driver that sits above a file system and sees every request on its volumes. Windows' Filter Manager,
`fltMgr.sys`, runs them. When a volume mounts, Filter Manager asks each filter whether it wants that volume. It passes
a type number for the file system: 2 is NTFS, 27 is the cluster file system CsvFs, 28 is ReFS, 0 is "unknown". A
filter that doesn't know the number answers "do not attach" and leaves the volume alone. That is a clean refusal.

**The number comes from the driver's name, not from the volume's answer.** Filter Manager reads the name of the driver
that owns the file system, such as `\FileSystem\Ntfs`. It looks that name up in a fixed table of 31 names, ignoring
case. No match gives 0. So nothing the driver says to "what is your name?" can change a filter. The scan for the
text "NTFS" can't find these filters either, because they compare a number. I added four of them to the data file by
hand. `luafv.sys` has no entry yet. An entry made by hand needs the field `found_by`, which says how it was found.
Without it, the scan reports the file as gone.

| Filter | What it does | Numbers it accepts |
| --- | --- | --- |
| `cldflt.sys` | OneDrive files on demand | 2 (NTFS) |
| `luafv.sys` | sends an old program's writes away from `Program Files` | 2 (NTFS) |
| `wof.sys` | compressed system files (`compact /compactos`) | 2 and 28 (NTFS, ReFS) |
| `wcifs.sys` | the file system of containers and Windows Sandbox | 2, 6, 13, 28 (NTFS, SMB, network, ReFS) |
| `bindflt.sys` | folder bindings, for containers and packaged apps | 2, 6, 13, 27, 28, 30 (also CsvFs and CimFS) |

**What the driver does:** the installer names it `\FileSystem\CsvFs`. Of the five filters, only `bindflt` accepts that
number, and packaged apps such as Windows Terminal need it. No file of Windows 11 uses that name.
[Why the driver calls itself CsvFs](../system/driver/store-apps.md#why-the-driver-calls-itself-csvfs) has the details.
Without that name, the driver is `\Driver\btrfs` and gets 0.

### The danger of claiming it

I could give the driver a name that gets 2 or 28. I don't, for these reasons.

- **The name of NTFS is taken.** A driver's name must be unique, and Windows' own `ntfs.sys` uses `\FileSystem\Ntfs`.
  Whichever loads second fails. A laptop still has NTFS volumes, such as the recovery partition and USB sticks. Either
  they stop mounting, or the btrfs driver doesn't load and Windows doesn't start.
- **The names of ReFS wake up `wof`,** and folder listings then fail. `cldflt` would still refuse, so OneDrive gains
  nothing.
- **A filter that trusts the number takes every feature for granted.** When it attaches, `cldflt` asks for the NTFS
  volume data and gives up when that fails. It also asks for the change journal. The driver refuses these requests.
  My guess: a filter then either gives up cleanly, or keeps going without what it needed.
- **OneDrive could lose files.** To free space, OneDrive keeps only a placeholder, and the data stays in the cloud.
  The placeholder lives in a reparse point and a named stream. A reparse point is a mark on a file that a filter acts
  on. If either is lost or refused later, the file has no local copy. This is a guess.
- **Compressed system files could break.** `wof` moves a file's data into a named stream, `:WofCompressedData`. The
  driver keeps a named stream inside one btrfs tree node, so a stream holds less than 16 KB. My guess: larger files
  would fail, or end up half written. `wof` also joins file transactions, which
  [work differently here](../system/driver/transactions.md).
- **Every other filter changes path too.** Defender's `WdFilter.sys` and the filters of backup or antivirus programs
  read the same number. My guess: some then send NTFS-only requests, or read NTFS structures from the disk.

For OneDrive's files on demand, the safe route is a small NTFS volume. One example is a virtual disk file on `C:` that
holds the OneDrive folder. I didn't test it.

## How the driver chooses its answer

```mermaid
flowchart LR
  scan["ntfs-scan.py: scan of a Windows image"] --> data["ntfs-checks.toml"]
  data --> gen["ntfs-checks.py"]
  gen --> table["list built into the driver"]
  gen --> tests["checks for the lab"]
  table --> policy["name-policy.c: which name for this program?"]
  query["a program asks for the name"] --> policy
```

All names come from the data file, and none is written by hand in the driver. A new version of Windows needs an
update of the data file, with proof for each new name that gets "NTFS".

### Which name a program gets

[`name-policy.c`](../system/driver/src/windows/name-policy.c) holds the rules, in this order:

1. **Drivers and Windows' kernel:** "Btrfs". In the kernel files that I searched, `ntoskrnl.exe` never asks anyway.
2. **32-bit programs:** "NTFS". The driver can't see through the layer that runs them, so it can't tell which file
   asks.
3. **A listed file is part of the call:** "NTFS".
4. **Everyone else:** "Btrfs".

For example, `svchost.exe` runs many services. When the app installer inside it asks, the call comes through
`AppXDeploymentServer.dll`, so the answer is "NTFS". When a service whose files are not on the list
asks from another `svchost.exe`, the answer is "Btrfs".

### How it knows the caller

The driver walks the program's chain of calls. For each address, it asks Windows' kernel which file is loaded there.
The file must have a listed name, and sit directly in `Windows\System32`. A folder of the component store, `WinSxS`,
counts too: Windows keeps the same files there under a second name. Only Windows itself can change those folders. A
copy of `mpr.dll` in another folder gets the true name.

I don't read the list of loaded files from the program's own memory, because a program can change that list.

### Why not "NTFS" for everyone

It sounds simpler to say "NTFS" to all, and "Btrfs" only to the disk tools. The list shows why it is not.

- **Search gets worse,** as said above.
- **Data is at risk.** Shadow copies, System Restore and BitLocker could start real work on btrfs. That is a guess,
  but being wrong costs lost data or a computer that won't start.
- **The list of exceptions would be longer.** `chkdsk`, format, defrag, Disk Management and Reset each need an entry.
- **Nobody can list other people's programs.** Disk imagers, undelete tools and fast file search tools read NTFS
  structures from the raw disk when they see "NTFS". An image backup could then miss data without any error.
- **32-bit programs already live with this.** An old 32-bit disk tool has this risk today.

"ReFS" is no better. ReFS is Microsoft's other file system. `mpr.dll`, `StorSvc.dll` and the lock screen widgets
refuse it, and [users report][refs-apps] that packaged apps fail on it. So it would not fix Store apps or UAC.

[refs-apps]: https://learn.microsoft.com/answers/questions/1292510/how-to-install-uwp-or-packaged-apps-to-an-refs-vol

So the list stays short. Every other file gets the true answer, and the true answer is the safe one.

### Tests from the same data

An entry can have a `check`: a few lines of PowerShell that fail when the file doesn't work.
`tools/wob test ntfs-checks --vm VM` runs them all. A file that gets "NTFS" must have a check, or say in `untested`
why it has none. The build stops if it has neither. Today 4 of the 8 files have a check.

## Scanning a new Windows build

One command searches a Windows image again, and compares the result with the data file:

```sh
system/driver/ntfs-scan.py                       # .lab/iso/win11.iso
system/driver/ntfs-scan.py ~/Downloads/new.iso   # or an install.wim, .esd, the first .swm, or a folder
```

It needs `wimlib-imagex`, and `7z` or `osirrox` for an ISO. It takes about 3 minutes. It keeps the unpacked files in
`.lab/cache/ntfs-scan`, about 10 GB: delete that folder when you are done.

1. **Unpack:** `System32` with its subfolders, `SysWOW64`, both `Program Files` folders (Store apps are in
   `Program Files\WindowsApps`) and `Windows\SystemApps`. It also opens the OneDrive installer, which carries
   OneDrive's files.
2. **Search:** "NTFS", "Ntfs" and "ntfs", in ASCII and UTF-16. Other mixes, like "ntFS" in "ContentFSystem", are parts
   of other words.
3. **Name the functions:** it finds each instruction that loads the text, and the function around it. Microsoft's
   public symbols give the name. Without symbols, the function is "unnamed".
4. **Compare** with the data file, by folder and file name. A version number in a folder name is ignored, so a new
   Edge is not a new file.

The report lists the files added, the files gone, and the files whose functions changed. It also lists the files
without public symbols, whose functions can't be compared. `SysWOW64` holds 32-bit copies, so its files are only
counted. So are files without code, such as translations.

The exit code is 0 when the data file matches, and 1 when a person has to look. After you read the report, `--write`
adds each new file as "unreviewed" and writes the new function names. Then read the code around each new check, and
give the entry its `category` and its `answer`.

`system/driver/ntfs-checks.py check` guards two rules. An unreviewed file always gets "Btrfs". And no file outside
`System32` gets "NTFS", because the driver only trusts that folder.

## Not proven

- **32-bit programs:** they all hear "NTFS", without proof of what each one does next.
- **Danger of "NTFS" for shadow copies, BitLocker and Reset:** reasoning, not tested.
- **What the filters do on btrfs with the number 2 or 28:** reasoning from their code. Only `wof` with 28 was tried.
- **Lock screen widgets and "where new apps are saved":** the visible effect is a guess, and neither has a check.
- **Old programs that write to `Program Files`:** `luafv` normally sends such a write to another folder. My guess is
  that they get "access denied" on btrfs instead.
- **Object IDs:** the driver reports that it supports them, but a program can only read them. That needs a check.
- **Six files only have a guess:** their entry says `evidence = "guess"`. One is OneDrive's `FileSyncConfig.exe`.
- **Four files are not read:** `ntfs.sys` and `refs.sys` are the file systems themselves. The other two are app files
  that were not in the image.
