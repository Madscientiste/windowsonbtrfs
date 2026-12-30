# The boot log

Our boot loader keeps a short diary of each start of the computer. When a start freezes, the last line of the diary
names the step that froze. Before this, a photo of the screen was the only trace.

The diary is one text file on the boot partition: `EFI\WindowsOnBtrfs\boot.log`. A computer that was not installed by
our installer may not have that folder. The file is then in the folder of the loader itself, such as
`EFI\Microsoft\Boot\boot.log`.

## Read it

**In Windows**, open a terminal as administrator, and give the boot partition a letter:

```bat
mountvol S: /S
type S:\EFI\WindowsOnBtrfs\boot.log
```

**In Linux**, the file is under the place where the boot partition is mounted, for example
`/boot/efi/EFI/WindowsOnBtrfs/boot.log`.

This is one start that went well:

```text
=== start 57 ===
time: 2026-12-30 14:03:21
loader: 27482d8 2026-12-30
secure boot: off
   0.01 s  loading the btrfs reader
   0.24 s  looking for disks
   0.25 s  reading the menu
   0.26 s  waiting for a choice
choice: Windows
options: MSLOADER
   8.31 s  looking for a hibernated session
started by: microsoft
log: 7 writes, 11 ms
   8.35 s  handed over to Windows
```

This one froze. The loader was busy with one file for three seconds, and it wrote the name of that file:

```text
=== start 58 ===
time: 2026-12-30 19:40:02
loader: 27482d8 2026-12-30
secure boot: off
   0.01 s  loading the btrfs reader
   0.24 s  looking for disks
   0.25 s  reading the menu
   0.26 s  waiting for a choice
choice: Windows
options: none
   5.02 s  looking for a hibernated session
started by: own
   5.04 s  loading files
   6.10 s  linking files
   9.10 s  still busy with: linking file 47, btrfs.sys, to ntoskrnl.exe
```

## The format, for programs that read it

**The file** is always 131,072 bytes (128 KB). It is plain ASCII, and a line ends with one line feed.

**The blocks:** the file has 64 blocks of 2,048 bytes. Each start of the computer has one block.

- **Its number:** a block in use begins with `=== start N ===` and a line feed. `N` starts at 1 and
  grows by one at each start. It has at most 9 digits.
- **Its place:** start `N` is in block `N modulo 64`, counted from 0. So start 57 is at byte 57 x 2048, and start 64 is
  at byte 0. The new start replaces the oldest one.
- **Its end:** spaces fill the rest of the block, and its last byte is a line feed.
- **When to skip a block:** it does not begin with that first line, or its number does not fit its place. It was never
  used, or it is damaged.

The blocks are not in the order of time. Sort them by `N`: the highest one is the newest.

**Two kinds of lines** follow the first line of a block. Ignore a line that you don't know, because a later version may
add some.

- **A fact** is `name: value`, and begins with a letter.
- **A step** begins with a space: the seconds since the loader began, ` s  `, then the text. This finds it:
  `^ +([0-9]+\.[0-9][0-9]) s  (.+)$`.

| Fact | Value |
| --- | --- |
| `time` | `YYYY-MM-DD HH:MM:SS` from the computer's clock, or `unknown`. Windows keeps that clock in local time by default, and Linux in UTC. |
| `loader` | The commit of the loader and its date. `+` after the commit means that its files had other changes. |
| `secure boot` | `on` or `off` |
| `choice` | `Windows`, or `snapshot 257` with the number of the snapshot's subvolume. Never the name in the menu, because a person can type anything there. |
| `options` | The options of the menu entry, or `none`. Only `SUBVOL` shows its value. The others show `=hidden`, because one of them can hold a key. |
| `started by` | `microsoft` or `own`: whose loader starts Windows. It is there twice when Microsoft's loader came back and ours took over. The last one counts. |
| `log` | What this log cost: the number of writes before this line, and their time. |

## What the last step says

Each step is written before it begins. So the last step of a block tells how the start ended:

| Last step | What happened |
| --- | --- |
| `handed over to Windows` | Our loader finished its work. |
| `waiting for a choice` | The computer went off in the menu. That is no failure. |
| `left the menu` | Somebody left the menu without starting Windows. That is no failure. |
| `log ends here: ...` | Writing was too slow, or the block was full. We don't know how the start ended. |
| `still busy with: ...` | The loader froze. The text names the file. |
| `stopped: ...` | The loader gave up, and the text says why. |
| Anything else | The start ended during this step: a freeze, a power cut, or somebody who turned the computer off. |

The last block can also be the start that runs right now. A program inside Windows always sees its own start there.

**"Handed over" does not prove that the desktop came.** After it, Microsoft's loader or the Windows kernel does the
work, and our loader can't write any more.
