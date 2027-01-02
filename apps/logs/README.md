# wob-logs

It says in one sentence how the last start of Windows went. Below that, it shows the details. Use it when Windows
crashed, froze, or did not start.

It reads two things: the diary of my boot loader, and the event logs of Windows. It works in Windows, and in Linux
when Windows does not start.

```text
  [STOPPED]  The last start froze in the boot loader, which was busy with: linking file 47,
             btrfs.sys, to ntoskrnl.exe.
```

## Use it

**In Windows:** it comes with WoB Manager. Open a terminal as administrator, and run this. Without those rights, the diary
of the boot loader is missing.

```bat
cd "C:\Program Files\Windows on btrfs"
.\wob-logs
```

Windows keeps its logs open. So its own tool `wevtutil` first copies them to a temporary folder. The program deletes these
copies at the end, also after an error.

**In Linux:** mount the Windows drive in a way that writes nothing. Then name its folder.

```sh
lsblk -f                                             # which partition is Windows?
sudo mount -o ro,rescue=nologreplay /dev/nvme0n1p3 /mnt
sudo wob-logs --windows /mnt
```

After a power loss, the last seconds can be missing. They are in the part of btrfs that this mount leaves alone. The
diary of the boot loader is on the boot partition, which Linux often mounts by itself. If not, use `--boot-log FILE`.

| Option | What it does |
| --- | --- |
| `--start N` | Shows one start. `0` is the last one, `1` the one before. |
| `--list` | Lists all the starts, the newest first. |
| `--json` | Prints one line of JSON, for programs. |
| `--windows PATH` | The folder where the Windows drive is mounted. |
| `--boot-log FILE` | The diary of the boot loader, when it is not found by itself. |
| `--save FILE` | Also writes the report to a new file, always in words. |

The exit code is 0 when there is a report, also about a crash. It is 2 when no log could be read.

## What it can't tell

- **The driver behind a crash:** Windows writes the code of a blue screen in its log, but not the name of the driver.
- **A blue screen on btrfs, without a crash dump:** Windows can't save its code then. It leaves the same trace as a freeze
  or a power loss, so the answer says that it is not sure. Since version 0.2.0, Windows can write a dump on btrfs, and then
  it can save the code too. No test has shown that yet.
- **A wake-up from hibernation** is a start of its own in the list, because my boot loader runs then too.
- **A snapshot:** its events are in the snapshot, not in the normal Windows. Inside a snapshot, it is the other way round.
- **The exact time of a crash:** the logs only have the last event before it. So the answer says "some time after 18:12".
- **A shutdown that hangs at the very end:** Windows writes its last word before it closes the drive. When Windows is off,
  only its next start can tell if the shutdown finished.
- **A start without the boot loader's log:** only that log knows a start that never reached Windows. Without it, the
  answer is `UNCLEAR`, even when all the rest is good.

## Your private data

The report stays on your computer, and nothing is sent. It leaves out the names of people and of the computer,
addresses, keys, and the paths of your files. A word in brackets, such as `(name)`, takes their place. Only the events
on my own list are shown, so an unknown one can't bring something personal with it.
Read the report before you share it all the same.

## How it is built

[`crates/logs`](../../crates/logs) does the work, and this folder only holds the command.

- **`event.rs`:** reads an `.evtx` file, and skips what is damaged.
- **`boot_log.rs`:** reads the diary of the boot loader.
- **`starts.rs`:** puts both together, and finds out how each start ended.
- **`facts.rs`:** the list of events that are shown, in plain words.
- **`privacy.rs`:** cleans each value.
- **`answer.rs`:** the sentence about one start, and the only place that decides if it is sure.
- **`report.rs`:** picks the starts that the answer needs, and holds all that `--json` shows.
