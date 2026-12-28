# Windows checks for "NTFS"

Some parts of Windows ask a volume for the name of its file system. Our driver answers
"Btrfs". Some of these parts then refuse to work, or take another path. This page lists
every such place we found, what it does with the answer, and what we should answer.

The same list is kept as data in [../driver/ntfs-checks.toml](../driver/ntfs-checks.toml):
one entry per Windows file. This page explains the entries. The data file is the one to
change.

## How the list was made

- **First search:** every file in `C:\Windows\System32` that holds the UTF-16 text "NTFS". There
  were 72 such files, from Windows 11 build 10.0.26300.
- **Reading:** a script found each place in the code that uses the text. Microsoft's public
  symbols then gave the name of the function around it. Each function was read in the
  disassembly. All files but one have public symbols. `AppXDeploymentServer.dll` has none,
  and was read by hand.
- **The scan:** `driver/ntfs-scan.py` now repeats the search on a whole Windows image, in more
  places and in any usual letter case. It found 171 more files. All but four are read now: `ntfs.sys`
  and `refs.sys` are the file systems themselves, and two app files were not in the image. The section
  "Scanning a new Windows build" explains the scan.

Each entry has an evidence label:

- **code:** read in the disassembly.
- **documented:** a public page says so. The link is given.
- **guess:** reasoning only. Never a fact until a test proves it.

## The four kinds of check

- **needs-feature:** after the check, the code uses a real NTFS feature. Examples: a
  control code our driver refuses, shadow copies, or file encryption (EFS). A control code
  ("FSCTL") is a request a program sends to the file system, such as "give me the change
  journal".
- **raw-disk:** the code reads or writes NTFS structures on the disk itself, below the
  file system. Telling it "NTFS" can damage data.
- **name-only:** the code compares the name and then works the same way on any file
  system. These are the ones a different answer can fix.
- **text-only:** the text is only shown, logged, or used to format a new volume.

Counts over the 72 files:

| Kind | Files | Answer they need |
| --- | --- | --- |
| needs-feature | 31 | 27 keep "Btrfs", 4 don't care |
| name-only | 15 | 8 need "NTFS", 5 keep "Btrfs", 2 don't care |
| raw-disk | 10 | 8 keep "Btrfs", 2 don't care |
| text-only | 16 | none care |

So only 8 files are helped by the answer "NTFS". All eight get it from our driver.

## Why Windows asks, after reading all the files

- **None of the new files needs the answer "NTFS" today.** The driver's list keeps its 8 files. One more may
  join it: WinGet asks the name to know if a file can carry the "from the internet" mark, which btrfs can.
- **A real feature rarely changes anything alone.** Almost every feature sits behind a check of the name, or of
  a type number that Windows takes from the name of the driver itself (`\Driver\btrfs`). Evidence: code.
- **The one exception is Windows Search.** It asks for the change journal with a flag, the right way.
- **OneDrive files on demand can't work.** Its filter needs type number 2, and only NTFS' own driver gets it.
  It then needs the NTFS volume data, a change journal and the list of links. Microsoft also documents
  that it only supports NTFS.

What this means for our driver, best value first:

| Work | Who gains | Size | Needs a name answer |
| --- | --- | --- | --- |
| Grow and shrink C: in our own tool | anyone who moves to a bigger disk. The driver already resizes | small | no |
| Answer "short names are off" (code 0x9023c) | programs that ask before they use short names | small | no |
| Protect names that start with `$Kernel.` | Smart App Control: a program may be able to fake where a file came from | small | no |
| Change journal | Windows Search finds changes without watching folders | large | no |
| Upgrade from an ISO | the yearly Windows upgrade, when started by hand | not known | probably, for `Setup.exe` |
| NTFS volume data, bitmap, moving blocks | Optimize Drives, shadow copies: we replace those | large, risky | yes |

If the driver ever reports a file's change number (`FSCTL_READ_FILE_USN_DATA`), it must change on every write.
Defender uses it to skip files it has already scanned.

## What a person notices, most important first

### Store apps don't install

**What asks:** `AppXDeploymentServer.dll`, in a part its own log calls `fspolicy.cpp`.
Evidence: code.

**What it does:** it reads two numbers from the registry, `SupportedInternalFSTypes` and
`SupportedExternalFSTypes`, under `HKLM\Software\Microsoft\Windows\CurrentVersion\Appx`.
Each bit stands for one name: FAT, FAT32, exFAT, NTFS, XRFS, ReFS, CimFS. It then opens
the install folder and asks `GetVolumeInformationByHandleW` for the name. When the name is
not in the list, it fails with 0x80073CFD. Microsoft lists that code as
"ERROR_INSTALL_PREREQUISITE_FAILED"
([documented](https://learn.microsoft.com/windows/win32/appxpkg/troubleshooting)).

**Why:** a pure name list. No bit can stand for "Btrfs", so a registry change can't help.

**What a person sees:** "Windows cannot deploy to path ... of file system type Btrfs".
On a new Windows, the taskbar never appears. Measured.

**Best fix:** answer "NTFS" to this file, as the driver does now. Measured on a converted Windows:
Notepad, Terminal and two of Windows' own packages register again.

**Test:** `$p = Get-AppxPackage Microsoft.WindowsNotepad; Add-AppxPackage
-DisableDevelopmentMode -Register "$($p.InstallLocation)\AppxManifest.xml"`. Expected: no
error. The lab job `tests/features/job/run.ps1` already has this check.

**Related:** `StorSvc.dll`, `StorageService::SupportsAppXInstall`, accepts FAT32, exFAT and
NTFS. Guess: it decides which drives Settings offers for new apps. It is already in the
driver list.

### Lock screen widgets

**What asks:** `SettingsHandlers_nt.dll` and `twinui.pcshell.dll`, both in
`LockScreenWidgetPackageHelperBase::IsFileSystemSupported`. Evidence: code.

**What it does:** it looks for the text "NTFS" inside the name of the volume that holds a
widget package.

**What a person sees:** guess: widgets from Store packages are not offered on the lock
screen.

**Best fix:** answer "NTFS" to both files, once a test shows the problem.

**Test:** missing. First find a widget package and watch it on NTFS and on btrfs.

### Administrator rights (UAC)

**What asks:** `mpr.dll`, in `MprIsStandardMSFileSystem`, `MprGetConnection` and
`WNetGetUniversalNameW`. Evidence: code.

**What it does:** it treats only NTFS as a standard local Microsoft file system.

**What a person sees:** without the answer "NTFS", the UAC prompt could not raise rights
(the driver's own comment). It works today.

**Test:** `Start-Process cmd -Verb RunAs`, by hand. Expected: the prompt shows.

### Windows Search does not run

**What asks:** `mssrch.dll`, in `FileNameIndexingUtils::IsLocalNtfsVolume`. Evidence: code.

**What it does:** on a local NTFS volume, Search asks `FSCTL_GET_NTFS_VOLUME_DATA` for the
number of NTFS file records. If that fails, it counts 0. Zero is under its limit, so it
then picks its "Mft" way of listing files. That way reads the change journal and the NTFS
record list (`FSCTL_QUERY_USN_JOURNAL`, `FSCTL_ENUM_USN_DATA`). Our driver refuses both.
On any other name, Search walks the folders instead, which works.

Search decides about the change journal in another way: `IsUsnJournalSupportedForPath`
reads the volume's "supports a change journal" flag. That is the right way to ask, and our
driver does not set the flag.

**Why:** a real NTFS feature, not a name list.

**What a person sees:** on btrfs, the WSearch service is not running. On a Windows
installed on btrfs from the start, it stops with 0xD0000002. That value is the kernel code
"not implemented" (STATUS_NOT_IMPLEMENTED) wrapped as an error number.

**Cause:** not known. The name check is not it. Guess: some request our driver answers
with "not implemented". The driver does that in four places. They are an unknown folder
listing class (`dirctrl.c`) and an unknown "set file information" class (`fileinfo.c`).
The others are "set volume information" (`btrfs.c`) and unknown device requests
(`devctrl.c`).

**Best fix:** keep "Btrfs" here. Answering "NTFS" would send Search into the NTFS path.
Find the real cause with the driver's debug log while the service starts.

**Test:** `Get-Service WSearch`. Expected: Running. Then the driver log must show no
"unknown" line while it starts.

### SysMain stops

**What asks:** `sysmain.dll`, in `PfsVolumeGetInfo` and `DvcInfoGetFileSystemInfo`.
Evidence: code.

**What it does:** on NTFS it asks `FSCTL_GET_NTFS_VOLUME_DATA` for cluster sizes. If the
name is not NTFS, or the request fails, it asks the plain size question. Both ways work.
`DvcInfoGetFileSystemInfo` only serves ReadyBoost cache sticks.

**What a person sees:** SysMain stops with "Element not found" (1168).

**Cause:** not known. The name check is not it. About 30 places in `sysmain.dll` return
1168. One of them, `PfApLaunchGetSystemDiskIndex`, asks the system volume for its disk
(`IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS`). Guess: one of the volume requests the btrfs
volume answers differently. `FSCTL_FILE_PREFETCH` is also refused by our driver; guess:
it matters to the prefetcher.

**Best fix:** keep any answer. Find the cause with the driver log and a Process Monitor
boot log.

**Test:** `sc.exe start SysMain; sc.exe query SysMain`. Expected: `STATE: RUNNING`.

### Junctions and fsutil

**What asks:** `cmd.exe`, `MaybeVolumeLocalNTFS`, called by `mklink /J`. And `fsutil.exe`,
whose 5 helpers (`IsVolumeLocalNTFS` and the like) guard about 50 subcommands. Evidence:
code.

**What it does:** a name check, then each command sends its own control code. A command
our driver does not support then fails with "Incorrect function", which is a clean
refusal.

**Best fix:** "NTFS", as today.

**Test:** `cmd /c mklink /J C:\wobt\j C:\wobt\d`. Expected: "Junction created".

### Optimize Drives and TRIM

**What asks:** `defragsvc.dll`, `_GetVolumeDefragmentableStatus` and
`_CreateVolumeForFileSystem`. Evidence: code.

**What it does:** it has one engine for NTFS, one for REFS and one for CSVFS. The NTFS
engine reads the volume bitmap and moves files. Our driver refuses both requests.

**What a person sees:** Optimize Drives says the drive can't be optimized. The weekly
"retrim" of an SSD does not run on C:. Our driver can trim on its own (`balance.c`).

**Best fix:** keep "Btrfs". Answering "NTFS" only trades this message for a failure.

**Test:** `Optimize-Volume -DriveLetter C -Analyze -Verbose`. Expected: a clear error.

### System Restore, shadow copies, backups

**What asks:** `srrstr.dll` and `sdrsvc.dll` (`IsNTFS`), `swprv.dll`, `vssapi.dll`,
`VSSVC.exe`, `sdengin2.dll`, `wbadmin.exe`. Evidence: code.

**What it does:** System Restore and backups use shadow copies. Windows' own provider
(`swprv.dll`) supports NTFS and ReFS only.

**Why:** a shadow copy saves old disk blocks into a hidden file. Windows writes that file
by its position on the disk, and that position must never move. Btrfs moves data on each
write. Guess: an answer "NTFS" here could let Windows write over btrfs data.

**What a person sees:** System Restore can't protect C:. Our boot menu snapshots do that
job instead.

**Best fix:** keep "Btrfs". Never answer "NTFS" to these files.

**Test:** `Enable-ComputerRestore -Drive C:\`. Expected: a clear error, and `btrfs check`
stays clean.

### BitLocker and Device encryption

**What asks:** `fveapi.dll` and `fveapibase.dll` (`CheckSystemVolume`, which returns
0x8031002B), and `SystemSettings.DeviceEncryptionHandlers.dll`
(`GetIsSupportedFsVolume`). Evidence: code.

**What a person sees:** BitLocker and Device encryption are not offered.

**Best fix:** keep "Btrfs". Guess: with "NTFS", Windows would start to encrypt a volume
that our boot loader, Quibble, can't read. The computer would then not start.

**Test:** `manage-bde -status C:`. Expected: no encryption, and `manage-bde -on C:` fails.

### Check disk and repair

**What asks:** `shell32.dll` (the Check button in drive Properties), `svsvc.dll` (Spot
Verifier), `autochk.exe`, `untfs.dll`, `fmifs.dll`, `mispace.dll` (`Repair-Volume`).
Evidence: code.

**What it does:** these run the NTFS checker, `untfs.dll`. It reads and writes NTFS
structures on the raw disk.

**Best fix:** keep "Btrfs". This is the most dangerous place for a wrong answer.

**Test:** `chkdsk C:`. Expected: the btrfs checker runs, or chkdsk says it can't check;
the NTFS checker never runs.

### Disk Management and partitions

**What asks:** `vds.exe`, `dmvdsitf.dll`, `mispace.dll`,
`SettingsHandlers_Storage.dll`, `setupcl.dll`. Evidence: code.

**What it does:** grow and shrink use `FSCTL_EXTEND_VOLUME` and `FSCTL_SHRINK_VOLUME`. Our
driver refuses both. Settings also refuses to mount a volume into a folder unless the
folder is on NTFS or ReFS.

**What a person sees:** Shrink Volume is greyed out, and C: can't grow.

**Best fix:** keep "Btrfs". Growing is a real feature to add to the driver later.

**Test:** `Get-PartitionSupportedSize -DriveLetter C`. Expected: a clear error or no
change, never a resize.

### Reset this PC and recovery

**What asks:** `ResetEngine.dll`, `WinREAgent.dll`, `ReAgent.dll`, `MBR2GPT.EXE`,
`bootsect.exe`. Evidence: code.

**What it does:** these format new partitions with NTFS. `ResetEngine.dll` also "cleans
NTFS metadata" with a control code on the volume.

**What a person sees:** guess: a reset that formats replaces btrfs with NTFS.

**Best fix:** keep "Btrfs". Test only on a VM snapshot.

### File encryption (EFS)

**What asks:** `cipher.exe`, `rekeywiz.exe`. Evidence: code. EFS needs NTFS, and our
driver refuses its control codes. Already listed in [status.md](status.md).

### Small changes in behaviour

- **Thumbnails:** `thumbcache.dll` keys thumbnails by file ID on NTFS, by path otherwise.
- **COM+ logs:** `comsvcs.dll` puts strict rights on a new log file only on NTFS. "NTFS"
  is the safer answer here.
- **Task Scheduler:** `mstask.dll` and `taskcomp.dll` keep an "is NTFS" flag. What reads it
  was not traced.
- **Robocopy:** `Robocopy.exe` notes whether source and target are NTFS or ReFS. What
  depends on it was not traced.
- **Drive labels:** `windows.storage.dll` and `shell32.dll` pick a label length from the
  name.
- **Sandboxed apps:** `processmodel.dll` attaches the BFS filter to a volume only when it
  is NOT NTFS. Guess: answering "NTFS" there would remove that filter.

### Company and server features

BranchCache (`PeerDistSvc.dll`, `PeerDistCacheProvider.dll`, `PeerDistCleaner.dll`,
`PeerDistSh.dll`), Work Folders (`workfolderssvc.dll`), File Server Resource Manager
(`srmclient.dll`, `srmscan.dll`), cluster volumes (`fsavailux.exe`, `pstask.dll`), and the
integrity scrub (`discan.dll`). All refuse btrfs. None matters on a home laptop.

## Files that only show or log the text

`bdesvc.dll`, `cnvfat.dll`, `computestorage.dll`, `esentutl.exe`, `fltMC.exe`,
`ntoskrnl.exe`, `ntkrla57.exe`, `ReAgent.dll`, `SessEnv.dll`, `SpaceControl.dll`,
`vmrdvcore.dll`, `windlp.dll`, `WinREAgent.dll`, `wpx.dll`, `wsp_fs.dll`,
`wsp_health.dll`, `wsp_sr.dll`, and the boot loader `winload.exe`, which Quibble replaces.

## OneDrive and the filter drivers

The scan reached these places on 2026-12-27. Entries are in the data file.

- **OneDrive:** `SyncEngine.dll`, in the OneDrive installer, asks the volume for its name. NTFS,
  ReFS, FAT32 and FAT each get a type number. Any other name, so "Btrfs", is "NotSupported". What
  OneDrive does next was not traced. Evidence: code.
- **Files on demand:** OneDrive's kernel filter, `cldflt.sys`, refuses to attach unless Filter
  Manager's type number is 2, NTFS. Evidence: code. So answering "NTFS" to OneDrive would not help.
- **Other filters:** `wof.sys` (compressed system files) accepts NTFS and ReFS. `wcifs.sys`
  (containers, Sandbox) and `bindflt.sys` (folder bindings) accept NTFS, ReFS and network types.
  Evidence: code.
- **Where the number comes from:** Filter Manager, `fltMgr.sys`, holds a table with
  `\FileSystem\Ntfs` and "NTFS". Guess: it maps the driver's name to the number, so btrfs gets 0,
  "unknown", whatever our driver answers.
- **The text scan can't see these filters:** they compare a number, not a text. Their entries have
  `found_by`, so the scan does not call them gone.

Still to read: Defender (`WdFilter.sys`, `MsSense.dll`), Windows Update and servicing, and the other
unreviewed files.

## Choosing who gets "NTFS"

### The three options

1. **Today's list:** answer "NTFS" only when the call comes through a listed file.
2. **Everyone except disk tools:** answer "NTFS" to every program, and "Btrfs" only to
   tools that would read or write NTFS structures.
3. **Real support:** add the missing feature or control code, so no lie is needed.

### What goes wrong with option 2

Option 2 sounds simpler. The inventory shows it is not.

- **Search gets worse:** `mssrch.dll` would take its NTFS path and fail on the change
  journal (read in the code).
- **Data at risk:** shadow copies, System Restore and BitLocker would start real work on
  btrfs. This is a guess. But being wrong costs lost data or a computer that won't start.
- **Disk tools:** chkdsk, format, defrag, Disk Management and Reset each need an entry.
  The deny list would be longer than today's allow list.
- **Unknown programs:** some third-party tools read NTFS structures from the raw disk when
  they see "NTFS". Examples: disk imagers that copy only used blocks, undelete tools, and
  fast file search tools. No list can name them all. Guess: an image backup could then miss
  data without any error.
- **32-bit programs already get option 2:** the driver answers "NTFS" to every 32-bit
  program. Older 32-bit disk tools share this risk today.

### How refusals are handled

With the answer "NTFS", these files send control codes our driver refuses:

- **Clean:** `fsutil.exe` prints "Incorrect function". `sysmain.dll` falls back to the
  plain size question (read in the code).
- **Worse:** `mssrch.dll` treats the failed `FSCTL_GET_NTFS_VOLUME_DATA` as 0 records and
  then picks the NTFS path (read in the code).
- **Not traced:** defrag, Disk Management and backup tools. Their refusals are probably
  clean error messages (guess).

### ReFS and Dev Drive

ReFS is Microsoft's other file system. A Dev Drive is a ReFS volume
([documented](https://learn.microsoft.com/windows/dev-drive/)). In the code read here:

- **Accept ReFS:** `cmd.exe`, `fsutil.exe`, `defragsvc.dll`, the shadow copy files,
  `wbadmin.exe`, Disk Management, `Robocopy.exe`, Settings mount folders.
- **Refuse ReFS:** `mpr.dll`, `StorSvc.dll` (new apps), `mssrch.dll` (NTFS path),
  `srrstr.dll`, BitLocker's system check, lock screen widgets, BranchCache, Work Folders.
- **Store apps:** ReFS has a bit in the registry mask. Its default value was not read.
  Users report that packaged apps fail on ReFS
  ([Microsoft Q&A](https://learn.microsoft.com/en-us/answers/questions/1292510/how-to-install-uwp-or-packaged-apps-to-an-refs-vol)).

So Microsoft ships ReFS with the same gaps: no Store apps, no System Restore, no OneDrive.
Answering "ReFS" instead of "NTFS" would not fix Store apps or UAC.

### Callers in the kernel

The driver only lies to requests from user mode (`btrfs.c`, `Irp->RequestorMode ==
UserMode`). Drivers and filters always get "Btrfs". Filter Manager gives each filter a file
system type number. Guess: that number comes from the driver's name, not from our answer;
ReactOS' version of Filter Manager does it that way
([ReactOS source](https://doxygen.reactos.org/d4/dae/Volume_8c_source.html)). If so, no
answer can change a kernel filter such as OneDrive's. In the kernel files searched,
`ntoskrnl.exe` never asks a volume for its name.

### Recommendation

Keep option 1, as a data-driven allow list. Add option 3 where a feature is cheap and
proven to matter. Don't take option 2.

The allow list stays short: 8 files out of 72. Each entry has a reason and a test. Every
other file gets the true answer, and the true answer is the safe one.

Order of work:

1. **Prove Store apps:** run the Notepad test with `AppXDeploymentServer.dll` in the list.
2. **Find the Search and SysMain causes:** start each service with the driver's debug log
   on. Record every "unknown" or "not implemented" line. Then fix that request in the
   driver (option 3).
3. **Read the places not searched:** OneDrive first, then the drivers.
4. **Bigger features later:** a change journal would help Search, backups and sync tools.
   Growing the volume would help Disk Management.

## How the driver uses the list

```mermaid
flowchart LR
  data["ntfs-checks.toml"] --> gen["driver/ntfs-checks.py"]
  gen --> table["list built into the driver"]
  gen --> tests["checks for the lab"]
  scan["driver/ntfs-scan.py: scan of a Windows image"] --> data
  table --> policy["name-policy.c: which name for this program?"]
  query["a program asks for the name"] --> policy
```

When Windows changes, we change the data file. No code changes, and no file name is written by hand
in the driver.

### Which name a program gets

`driver/src/name-policy.c` holds the rules, in this order:

1. **Drivers and Windows' kernel:** "Btrfs".
2. **32-bit programs:** "NTFS". The driver can't see which file asks in them.
3. **A listed file is part of the call:** "NTFS".
4. **Everyone else:** "Btrfs".

For example, `svchost.exe` runs many services. When the app installer inside it asks, the call comes
from `AppXDeploymentServer.dll`, so the answer is "NTFS". When Search asks, the answer is "Btrfs".

### How it knows the caller

The driver looks at each address in the program's chain of calls. It asks Windows' kernel which file
is loaded there. The file must have a listed name and be in `System32`, or in the component store
(`WinSxS`), where Windows keeps the same files under a second name. Only Windows itself can change
those folders. A copy of `mpr.dll` in another folder gets the true name.

The first version read the list of loaded files from the program's own memory. A program can change
that list, so we no longer use it.

### Tests from the same data

An entry can have a `check`: a few lines of PowerShell that fail when the file does not work.
`cargo wob test ntfs-checks --vm VM` runs them all. A file that gets "NTFS" must have a check, or say
in `untested` why not. The build stops if it has neither.

### Scanning a new Windows build

One command repeats the search on a Windows image, and compares it with the data file:

```sh
driver/ntfs-scan.py                       # .lab/iso/win11.iso
driver/ntfs-scan.py ~/Downloads/new.iso   # or an install.wim, .esd, the first .swm, or a folder
```

It needs `wimlib-imagex`, and `7z` or `osirrox` for an ISO. It takes about 3 minutes, and keeps
the files it unpacked in `.lab/cache/ntfs-scan` (about 10 GB). Delete that folder when done.

1. **Unpack:** System32 with all its subfolders, `SysWOW64`, `Program Files`, `Program Files (x86)`
   (Store apps are in `Program Files\WindowsApps`), and `Windows\SystemApps`. It also opens the
   OneDrive installer, which carries OneDrive's own files inside it.
2. **Search:** "NTFS", "Ntfs" and "ntfs", in ASCII and UTF-16. Other mixes, like "ntFS" in
   "ContentFSystem", are parts of other words, so they are skipped.
3. **Name the functions:** it finds each instruction that loads the text, and the function
   around it. Microsoft's public symbols give the name. Without symbols the function is
   "unnamed".
4. **Compare** with the data file, by folder and file name. A version number in a folder name
   is ignored, so a new Edge is not a new file.

The report lists files added, files gone, and files whose functions changed. It also lists the
files without public symbols, whose functions can't be compared. `SysWOW64` holds 32-bit copies,
so it is only counted. Files without code, like translations, are only counted too.

The exit code is 0 when the data file matches, and 1 when a person has to look. After reading
the report, `driver/ntfs-scan.py --write` adds each new file as "unreviewed" and writes the new
function names. An unreviewed file always gets "Btrfs": `driver/ntfs-checks.py check` refuses
anything else. It also refuses "NTFS" for a file outside System32, because the driver only
trusts that folder. `tests/ntfs-scan` tests the scan on small made-up files.

## Not proven

- **Search on a new Windows:** the driver log showed the refused request, a "storage reserve" mark on a
  file. Patch 38 answers it. Search has not yet been checked on a finished new Windows.
- **Cause of the SysMain failure:** not known.
- **Danger of "NTFS" for shadow copies, BitLocker and Reset:** reasoning, not tested.
- **Visible effect of the lock screen widget check:** a guess.
- **How Filter Manager picks a type number:** a guess.
- **The 171 unreviewed files:** found by the scan, most not read yet.
