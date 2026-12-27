# Windows checks for "NTFS"

Some parts of Windows ask a volume for the name of its file system. Our driver answers
"Btrfs". Some of these parts then refuse to work, or take another path. This page lists
every such place we found, what it does with the answer, and what we should answer.

The same list is kept as data in [../driver/ntfs-checks.toml](../driver/ntfs-checks.toml):
one entry per Windows file. This page explains the entries. The data file is the one to
change.

## How the list was made

- **Search:** every file in `C:\Windows\System32` that holds the UTF-16 text "NTFS". There
  are 72 such files, from Windows 11 build 10.0.26300.
- **Reading:** a script found each place in the code that uses the text. Microsoft's public
  symbols then gave the name of the function around it. Each function was read in the
  disassembly. All files but one have public symbols. `AppXDeploymentServer.dll` has none,
  and was read by hand.
- **Not searched:** subfolders of System32 (so no drivers), Program Files, and programs
  like OneDrive. The search was also case-sensitive: "Ntfs" in mixed case was not searched.
  The section "Places not searched yet" names the likely ones.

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

So only 8 files are helped by the answer "NTFS". Five of them already get it today:
`mpr.dll`, `cmd.exe`, `fsutil.exe`, `StorSvc.dll` and `AppXDeploymentServer.dll`.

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

## Places not searched yet

These were outside the search. Each is a guess until read.

- **OneDrive:** it refuses non-NTFS folders, ReFS included. News sites quoted Microsoft
  ([ghacks](https://www.ghacks.net/2017/07/03/onedrive-blocks-all-non-ntfs-locations/),
  [Windows Central](https://windowscentral.com/recent-onedrive-update-limiting-file-system-options-ntfs-was-intentional)).
  Files On-Demand uses NTFS file attributes
  ([Microsoft blog](https://techcommunity.microsoft.com/t5/microsoft-onedrive-blog/onedrive-files-on-demand-for-the-enterprise/ba-p/117234)).
  Its filter `cldflt.sys` runs in the kernel, where our answer is always "Btrfs". For a
  daily laptop, this is likely the most important gap.
- **Drivers in `System32\drivers`:** `fltmgr.sys`, `volsnap.sys`, `wof.sys` (compressed
  system files), `bindflt.sys` and `wcifs.sys` (containers, Sandbox), `bfs.sys`,
  `cldflt.sys`.
- **Windows Update and servicing:** `System32\` subfolders and `WinSxS`.
- **Program Files and the Store:** Defender, Edge, game launchers, backup tools, and tools
  like Everything that read the NTFS record list directly.
- **Mixed-case text:** "Ntfs", as in `\FileSystem\Ntfs` in `ntoskrnl.exe`, which sits in a
  table not traced yet.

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
3. **Move the list to data:** the design below.
4. **Read the places not searched:** OneDrive first, then the drivers.
5. **Bigger features later:** a change journal would help Search, backups and sync tools.
   Growing the volume would help Disk Management.

## Design: one policy module fed by data

### The idea

Today the list of names lives in `btrfs.c`, next to the code that walks the stack. The
answer to "which name for this caller" should live in one module, and its list should come
only from `driver/ntfs-checks.toml`. When Windows changes, we change the data, not the
code.

```mermaid
flowchart LR
  data["ntfs-checks.toml"] --> gen["generator at build time"]
  gen --> table["policy table in the driver"]
  gen --> tests["lab test checks"]
  scan["scan of a new Windows build"] --> diff["report: added, removed, changed"]
  diff --> data
  table --> policy["policy module: which name for this caller?"]
  query["volume name query"] --> policy
```

### What the policy module does

- **One question:** "which name do we give this request?" The volume query code calls it
  and does nothing else with names.
- **Default:** the true name, "Btrfs".
- **Rules, in order:** kernel callers get "Btrfs". Listed files get "NTFS". 32-bit programs
  get "NTFS", as one explicit rule with its own entry, so it can be turned off.
- **Log:** in debug builds, each "NTFS" answer is logged with the entry that caused it.

### Knowing the caller safely

Today the driver reads the program's own list of loaded files (the PEB) and walks the
program's call stack. Three weak points:

- **The list belongs to the program:** a program can change it, or it can be wrong.
- **Names match by their end:** "MPR.DLL" matches a file of that name in any folder.
- **Cost:** every name query walks the whole list.

A sturdier way, using what the kernel itself knows:

1. **Record listed files when they load:** `PsSetLoadImageNotifyRoutineEx` tells the driver
   each time a file is mapped into a program. The kernel gives the full path and the
   address range. The driver keeps the range only when the full path is a listed file,
   such as `\Windows\System32\mpr.dll` on the system volume.
2. **Check the signature:** the same notice carries the file's signature level. Keep only
   files signed by Microsoft, so a renamed copy does not count.
3. **Forget at exit:** `PsSetCreateProcessNotifyRoutineEx` drops a program's ranges when it
   ends.
4. **At query time:** walk the user call stack as today, and compare each return address
   with the kept ranges. No read of the program's own memory is needed for the list.
5. **Fallback for one address:** `ZwQueryVirtualMemory` with
   `MemoryMappedFilenameInformation` gives the real file of an address, from the kernel's
   own records.

The stack walk stays, because one program loads both listed and unlisted files. For
example, `svchost.exe` hosts many services.

### Building the table

A small generator reads `ntfs-checks.toml` at build time. It writes a C header with one
row per "NTFS" entry. A row holds the full path, the entry name, and a reason number for
the log. The build fails when the data file has an unknown field or value. The driver
source never lists a file name by hand.

### Tests from the same data

The same generator writes one lab check per entry that has a `test_command`. Each check
carries the entry's file name, so a failure points at one entry. A second output lists the
entries whose test is "missing". That list is the testing backlog.

### Scanning a new Windows build

The scan repeats what made this list:

1. Extract System32, its subfolders and the drivers from the new image.
2. Find the text "NTFS", in both cases.
3. Download the public symbols and name the functions.
4. Compare with the data file, by file and function.

The report has three parts: files added, files removed, and files whose functions changed.
New files enter the data file as "unreviewed", with the answer "Btrfs" until someone reads
them. Each entry then records the newest build it was seen on.

## Not proven

- **Search on a new Windows:** the driver log showed the refused request, a "storage reserve" mark on a
  file. Patch 38 answers it. Search has not yet been checked on a finished new Windows.
- **Cause of the SysMain failure:** not known.
- **Danger of "NTFS" for shadow copies, BitLocker and Reset:** reasoning, not tested.
- **Visible effect of the lock screen widget check:** a guess.
- **How Filter Manager picks a type number:** a guess.
- **Everything outside System32:** not searched.
