# The boot log

My boot loader keeps a short diary of each start of the computer. When a start freezes, the last line of the diary
names the step that froze. Before this, a photo of the screen was the only trace.

The diary is one text file on the boot partition: `EFI\WindowsOnBtrfs\boot.log`. A computer that was not installed by
my installer may not have that folder. The file is then in the folder of the loader itself, such as
`EFI\Microsoft\Boot\boot.log`.

## Read it

In Windows, open a terminal as administrator and give the boot partition a letter. In Linux, the file is under the place
where the boot partition is mounted, such as `/boot/efi`.

```bat
mountvol S: /S
type S:\EFI\WindowsOnBtrfs\boot.log
```

This is one start that went well:

```text
=== start 57 ===
time: 2026-12-30 14:03:21
loader: 27482d8 2026-12-30
secure boot: off
   0.00 s  preparing the screen
   0.01 s  loading the btrfs reader
   0.24 s  looking for disks
   0.25 s  reading the menu
   0.26 s  waiting for a choice
choice: Windows
options: MSLOADER
   8.30 s  opening the disk of Windows
   8.31 s  looking for a hibernated session
started by: microsoft
log: 8 writes, 11 ms
   8.35 s  handed over to Windows
```

Another one froze. The loader was busy with one file for three seconds, so it wrote the name of that file:

```text
   6.10 s  linking files
   9.10 s  still busy with: linking file 47, btrfs.sys, to ntoskrnl.exe
```

## Empty it, or put it back

Don't delete the file: the loader never makes a new one, and there is no log without it. To empty the log, or to put a
missing file back, open PowerShell as administrator. No other system may be hibernated on this computer. The second line
makes the file with its right size:

```powershell
mountvol S: /S
[IO.File]::WriteAllText('S:\EFI\WindowsOnBtrfs\boot.log', (' ' * 2047 + "`n") * 64)
mountvol S: /D
```

When `S:\EFI\WindowsOnBtrfs` doesn't exist, use the folder of the loader instead. The next start is then in the log.

## The format, for programs that read it

**The file** is always 131,072 bytes (128 KB). It is plain ASCII, and a line ends with one line feed.

**The blocks:** the file has 64 blocks of 2,048 bytes. Each start of the computer has one block.

- **Its number:** a block in use begins with `=== start N ===` and a line feed. `N` starts at 1 and grows by one at
  each start. It has at most 9 digits. After start 999999999, the file is made empty and `N` is 1 again.
- **Its place:** start `N` is in block `N modulo 64`, counted from 0. So start 57 is at byte 57 x 2048, and start 64 is
  at byte 0. The new start replaces the oldest one.
- **Its end:** spaces fill the rest of the block, and its last byte is a line feed.
- **When to skip a block:** it does not begin with that first line, or its number does not fit its place. It was never
  used, or it is damaged.

The blocks are not in the order of time. Sort them by `N`: the highest one is the newest.

**Two kinds of lines** follow the first line of a block. Ignore a line that you don't know, because a later version may
add some.

- **A fact** is `name: value`, and begins with a letter.
- **A step** begins with a space: the seconds since the loader began, ` s  `, then the text.
  The regular expression is `^ +([0-9]+[.][0-9][0-9]) s  (.+)$`.

| Fact | Value |
| --- | --- |
| `time` | `YYYY-MM-DD HH:MM:SS` from the computer's clock. The line is missing when there is no such clock. Windows keeps that clock in local time by default, and Linux in UTC. |
| `loader` | The commit of the loader and its date. `+` after the commit marks a build with other changes, or a test build. |
| `secure boot` | `on` or `off` |
| `choice` | `Windows`, or `snapshot 257` with the number of the snapshot's subvolume. Never the name in the menu, because a person can type anything there. |
| `chosen in` | `WoB Manager`, when it asked for this one start of a snapshot. Nobody had to choose in the menu then. |
| `options` | The options of the menu entry, or `none`. Only `SUBVOL` shows its value, in base 16. The others show `=hidden`, because one of them can hold a key. |
| `session` | Only when a hibernated Windows waited. `woken`: it goes on where it was. The other three mean that it starts fresh. `changed`: another system changed the disk meanwhile. `unknown`: the loader could not tell. `discarded`: any other reason, such as a wake that failed before. |
| `started by` | `microsoft` or `own`: whose loader starts Windows. It is there twice when Microsoft's loader came back and mine took over. The last one counts. |
| `error` | A step that failed, with the firmware's name for the error. The loader may still go on. At most five. |
| `log` | What this log cost: the number of writes before this line, and the time for them and for reading the log. |

## What the last step says

Each step is written before it begins. So the last step of a block tells how the start ended:

| Last step | What happened |
| --- | --- |
| `handed over to Windows` | My loader finished its work. When the firmware then refuses to end, later steps follow. |
| `waiting for a choice` | The computer went off in the menu. That is no failure. |
| `left the menu` | Somebody left the menu without starting Windows. That is no failure. |
| `starting the older boot loader` | Somebody chose the older loader in the menu. That one writes its own block, if it has a log. |
| `the older boot loader did not start Windows` | The firmware refused the older loader, or that loader came back. An `error` line may say why. |
| `log pauses here: ...` | Writing was too slow, or the block was full. The loader then only writes its last step. That one did not come, so the start ended later, and the log can't tell where. |
| `still busy with: ...` | The loader froze. The text names the file. |
| `stopped: ...` | The loader gave up, and the text says why. |
| Anything else | The start ended during this step: a freeze, a power cut, or somebody who turned the computer off. |

The last block can also be the start that runs right now. A program inside Windows always sees its own start there.

## After a start that failed

The loader looks in the log for its own last start. When that one failed, the menu says so in one sentence:

> The last start with this boot loader stopped before Windows at this step: linking file 47, btrfs.sys, to
> ntoskrnl.exe.

After several failures in a row, it also says how many. The message stays until this version of the loader hands over to
Windows. These starts change nothing, so the loader skips them:

- **One that ended in the menu**, or where the log ends with a pause.
- **One of another version**, by its `loader` line. An older loader that works does not repair this one.

**The older loader:** the menu then also offers `EFI\WindowsOnBtrfs\loader-old.efi`, when that file is there. It comes
below the entries for Windows, and above "Snapshots". The default choice stays the normal start, so nothing changes
without a person.

**What it can't repair:** both loaders use the same `freeldr.ini` and the same btrfs reader, `drivers\btrfs.efi`. When one
of those files is the fault, the older loader fails too.

**Who puts it there:** the update tool of the lab, `tools/lab/update-bootloader.sh`. It keeps the loader that it replaces,
and there is only ever one.

- **After a freeze:** a loader only becomes the older one when the log has a good start of it. Its last step must be
  `handed over to Windows`. So a loader that froze before the hand-over never replaces one that worked.
- **After a test build:** a version with `+` is no proof, because two different builds can have the same one.
- **The same loader again:** the older one stays.
- **Little room:** when less than 2 MB would stay free, the tool only puts the new loader there, and says so.
- **Secure Boot:** the older one gets the same signature as the new one.

My installer always makes a new boot partition, so it has no older loader to keep.

**With Secure Boot on**, the firmware checks the signature of the older loader, as for any program it starts. When it
refuses, the loader says so and restarts the computer after a key.

## Was the start good?

"Handed over to Windows" does not prove that the desktop came. After that line, Microsoft's loader or the Windows
kernel does the work, and my loader can't write any more.

**The simple proof is Windows itself.** A program that reads the log inside Windows knows that the newest start was
good, because it runs. For the older ones, it can ask the event log of Windows. Each start of the Windows kernel is
there, as event 12 of `Kernel-General`. A start in the boot log without such an event just after it never got that far:

```powershell
Get-WinEvent -FilterHashtable @{LogName='System'; ProviderName='Microsoft-Windows-Kernel-General'; Id=12}
```

## Why the log can't harm the boot partition

**The loader only writes over the log's own bytes.** It never makes the file, removes it or changes its size. So no space
is taken or given back, and the lists of used space stay as they are. The firmware's own code for this kind of partition
(FAT) then saves two things: the block, and the time in the file's entry. It saves whole pieces of up to 64 KB, but all
other bytes in them are the same as before. So a power cut leaves old bytes or new bytes, and both are valid.

**Why it never makes the file:** Windows or Linux may be hibernated while the loader runs, with this partition still open.
Such a system wakes with its old list of free space. It could then give the space of a new log to another file, and the
loader would write into that file.

**A cut in the middle of a new block:** its first line is saved last. Until then, the block still belongs to the oldest
start. Each step saves the whole block again, with the same text and one more line.

**Who makes the file:** my installer, still empty. On the lab's VMs, `tools/lab/update-bootloader.sh` does it.

**When there is no log:** the file is missing or has another size, it is read-only, or the disk gives an error. Windows
then starts as usual, and the loader says nothing. When all writes together take over 0.2 seconds, the loader only writes
its last step.

**The file name of a freeze** costs nothing in a good start. A timer of the firmware runs while the loader links files,
which takes less than a second. Only when it takes over 3 seconds, the timer writes the current file. This catches an
endless loop. A processor fault also writes its place and file. When the whole processor hangs, only the step is there.
