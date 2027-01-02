#!/usr/bin/env python3
"""Waits for a place for a VM, then runs a command in it. At most 4 VMs run at once on a computer.

Usage: tools/lab/place.py [--vms N] COMMAND [ARG]...
  --vms N: how many VMs the command runs at the same time, 1 without it

The command keeps its place until it ends, however it ends, and all VMs that it starts use that place.
vm.sh and linux-vm.sh call this themselves. A script that starts VMs one after the other can wait only once this way:
  tools/lab/place.py ./my-script.sh
It also checks the disks: 25 GB free, and the limit in .lab/disk-limit.
"""

import argparse
import fcntl
import os
import signal
import subprocess
import sys
import time
from collections import Counter
from pathlib import Path

# apps/wob/src/lanes.rs shares these files and this number. apps/wob/tests/places.rs checks that.
LIMIT = 4
FREE_GB = 25
ROOT = Path(__file__).resolve().parents[2]


def die(text):
    sys.exit(f"error: {text}")


def find_lab():
    if os.environ.get("LAB"):
        return Path(os.environ["LAB"])
    git = ["git", "-C", ROOT, "rev-parse", "--path-format=absolute", "--git-common-dir"]
    return Path(subprocess.run(git, check=True, capture_output=True, text=True).stdout.strip()).parent / ".lab"


def open_lock(path):
    try:
        return os.open(path, os.O_RDWR | os.O_CREAT, 0o666)
    except OSError as error:
        die(f"can't write {path}: {error.strerror}")


def is_ours(file):
    try:
        fcntl.flock(file, fcntl.LOCK_EX | fcntl.LOCK_NB)
        return True
    except BlockingIOError:
        return False


def lock(path):
    """The open file with its lock, or None when another program has it. The command inherits the file, and so the lock."""
    file = open_lock(path)
    if is_ours(file):
        os.set_inheritable(file, True)
        return file
    os.close(file)
    return None


def parent(pid):
    try:
        # The name of the program comes first, in brackets, and can hold anything.
        return int(Path(f"/proc/{pid}/stat").read_text(errors="replace").rpartition(")")[2].split()[1])
    except (OSError, IndexError):
        return 0


def line_of(pid):
    """The process and everything above it."""
    found = []
    while pid:
        found.append(pid)
        pid = parent(pid)
    return found


def running_vms():
    """The line of each VM of the lab, also of those that never asked for a place."""
    # For the tests: they start no VM, and would wait for real ones.
    if os.environ.get("WOB_COUNT_VMS") == "0":
        return []
    found = []
    for entry in Path("/proc").glob("[0-9]*/cmdline"):
        try:
            words = entry.read_bytes().split(b"\0")
        except OSError:
            continue
        if b"qemu-system" in words[0] and any(a == b"-name" and b.startswith(b"lab-") for a, b in zip(words, words[1:])):
            found.append(line_of(int(entry.parent.name)))
    return found


def taken(held, vms):
    """A place counts between two starts of its VM too. A VM without a place also counts."""
    places, running, others = Counter(held), Counter(), 0
    for line in vms:
        owner = next((pid for pid in line if pid in places), None)
        if owner is None:
            others += 1
        else:
            running[owner] += 1
    return others + sum(max(count, running[pid]) for pid, count in places.items())


def look(locks):
    """The free places as open files, and who holds the others."""
    free, held = {}, {}
    for number in range(1, LIMIT + 1):
        path = locks / f"lane-{number}"
        file = lock(path)
        if file is None:
            text = path.read_text().strip()
            held[number] = int(text) if text.isdigit() else 0
        else:
            free[number] = file
    return free, held


def take(locks, count):
    free, held = look(locks)
    # The VM of a script that is gone keeps the place busy, and counts by itself.
    owners = [pid for pid in held.values() if not pid or Path(f"/proc/{pid}").exists()]
    enough = len(free) >= count and taken(owners, running_vms()) + count <= LIMIT
    for file in list(free.values())[count if enough else 0 :]:
        os.close(file)
    if enough:
        for number, file in list(free.items())[:count]:
            os.truncate(file, 0)
            os.pwrite(file, str(os.getpid()).encode(), 0)
            # A script with several places can still have a VM on this file. That VM counts as one of its other places.
            (locks / f"lane-{number}-vm").unlink(missing_ok=True)
    return enough


def wait(locks, count):
    start = time.monotonic()
    # It stays open during the whole wait: that is how `wob status` sees who waits.
    queue, first, told = open_lock(locks / "queue"), False, False
    while True:
        # The first in line keeps the queue. Otherwise a program that starts one VM after the other goes before it.
        first = first or is_ours(queue)
        if first and take(locks, count):
            os.close(queue)
            break
        if not told and time.monotonic() - start > 1:
            print(f"waiting: {LIMIT} VMs are the most this computer runs at once", file=sys.stderr, flush=True)
            told = True
        time.sleep(0.2)
    if told:
        print(f"a place is free, after {time.monotonic() - start:.0f} s", file=sys.stderr, flush=True)


def use_ours(locks, count, command):
    """Uses the places of the script that started this one, or that became this one. False when it has none."""
    above = set(line_of(os.getpid()))
    # The VM before this one can need a moment to go away.
    for _ in range(25):
        free, held = look(locks)
        for file in free.values():
            os.close(file)
        ours = [number for number, pid in held.items() if pid in above]
        if not ours:
            return False
        files = [file for number in ours if (file := lock(locks / f"lane-{number}-vm"))]
        if len(files) >= count:
            for file in files[count:]:
                os.close(file)
            return True
        for file in files:
            os.close(file)
        time.sleep(0.2)
    # Waiting longer could block everybody: each script would keep its place, and want one more.
    running = len(ours) - len(files)
    more = min(running + count, LIMIT)
    die(
        f"this script has room for {len(ours)} VMs at once, and {running} run, so there is no place for {command[0]}\n"
        f"Start the script with room for more:  tools/lab/place.py --vms {more} SCRIPT\n"
        f"A test in tests/ gets it from a line in its test.toml:  vms = {more}"
    )


def check_disks(lab):
    try:
        least = int(os.environ.get("WOB_FREE_GB", FREE_GB))
    except ValueError:
        die("WOB_FREE_GB must be a number")
    # A part of the lab can be a link to a second disk.
    places = [lab, *(path for path in lab.iterdir() if path.is_symlink() and path.is_dir())]
    for place in places:
        disk = os.statvfs(place)
        free = disk.f_bavail * disk.f_frsize >> 30
        if free < least:
            die(f"only {free} GB is free on the disk of {place}, and a run needs {least} GB: remove old files first")
    file = lab / "disk-limit"
    if not file.exists():
        return
    # Such as "180 /home/me/scratch": what the lab, the worktrees and those folders may hold together, in GB.
    most, *folders = file.read_text().split() or [""]
    if not most.isdigit():
        die(".lab/disk-limit must start with a number of GB")
    for folder in folders:
        if not Path(folder).is_dir():
            die(f".lab/disk-limit names the folder {folder}, and there is none. Write its full path")
    git = subprocess.run(["git", "-C", ROOT, "worktree", "list", "--porcelain"], capture_output=True, text=True).stdout
    folders += [line.removeprefix("worktree ") for line in git.splitlines() if line.startswith("worktree ")]
    # It counts a folder inside another one only once. It also complains about each file that this user can't read.
    du = subprocess.run(["du", "-scD", "--block-size=1M", *folders, *places], capture_output=True, text=True).stdout
    if not du:
        die("du gave no size")
    used = int(du.splitlines()[-1].split()[0])
    if used > int(most) * 1024:
        die(f"the lab and its folders hold {used // 1024} GB, over the limit of {most} GB: remove old files first")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--vms", type=int, default=1, choices=range(1, LIMIT + 1))
    parser.add_argument("command", nargs=argparse.REMAINDER)
    args = parser.parse_args()
    # Some versions of Python leave this in.
    if args.command[:1] == ["--"]:
        del args.command[0]
    if not args.command:
        parser.error("which command?")
    if signal.getsignal(signal.SIGINT) == signal.default_int_handler:
        signal.signal(signal.SIGINT, signal.SIG_DFL)
    lab = find_lab()
    locks = lab / "locks"
    locks.mkdir(parents=True, exist_ok=True)
    if not use_ours(locks, args.vms, args.command):
        wait(locks, args.vms)
        # After the wait, because the others also fill the disk.
        check_disks(lab)
    # Python ignores these two, and the command would go on ignoring them.
    signal.signal(signal.SIGPIPE, signal.SIG_DFL)
    signal.signal(signal.SIGXFSZ, signal.SIG_DFL)
    # The command keeps this number, and a script knows by it that this place is its own.
    os.environ["WOB_PLACE"] = str(os.getpid())
    try:
        os.execvp(args.command[0], args.command)
    except OSError as error:
        print(f"error: can't start {args.command[0]}: {error.strerror}", file=sys.stderr)
        # As a shell does it.
        sys.exit(127 if isinstance(error, FileNotFoundError) else 126)


if __name__ == "__main__":
    main()
