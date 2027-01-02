#!/usr/bin/env python3
"""Replays the writes a VM made, up to a power cut that loses what was never flushed.

A real disk keeps new writes in memory and may save them in any order, or never, until Windows asks
for a flush. The log comes from QEMU (vm.sh with RECORD=1), in the format of Linux's dm-log-writes.

  lose-writes.py info LOG                       counts the writes and flushes
  lose-writes.py cut LOG DISK SEED [ENTRY]      writes to DISK, a raw view of the disk from before
                                                the recording, what survives a cut after ENTRY
                                                (default: the last one). SEED decides what is lost.
  lose-writes.py table LOG ENTRY                finds the first write of the partition table after
                                                ENTRY, and prints the entry of the flush after it
"""

import mmap
import os
import random
import struct
import sys

MAGIC, FLUSH, DISCARD = 0x6A736677736872, 1, 4
SECTOR = 512
PIECE = 4096  # a disk saves this much whole, or not at all


def read_log(path):
    """Every entry as (offset, length, flags, place of its data in the log)."""
    with open(path, "rb") as f:
        log = mmap.mmap(f.fileno(), 0, access=mmap.ACCESS_READ)
    magic, version, count, size = struct.unpack_from("<QQQI", log)
    if (magic, version, size) != (MAGIC, 1, SECTOR):
        sys.exit(f"{path} is not a write log")
    entries, at = [], SECTOR
    # The count is only updated at a flush, or after 4096 entries, so also take what follows: an empty header ends the log.
    while at + SECTOR <= len(log):
        sector, sectors, flags, _ = struct.unpack_from("<QQQQ", log, at)
        if len(entries) >= count and not (sectors or flags):
            break
        at += SECTOR
        entries.append((sector * SECTOR, sectors * SECTOR, flags, at))
        if not flags & (FLUSH | DISCARD):
            at += sectors * SECTOR
    if len(entries) < count:
        sys.exit(f"{path} ends after {len(entries)} of {count} entries")
    return log, entries


def pieces(offset, length):
    end = offset + length
    while offset < end:
        size = min(PIECE - offset % PIECE, end - offset)
        yield offset, size
        offset += size


class Disk:
    def __init__(self, path):
        self.fd = os.open(path, os.O_RDWR)

    def apply(self, log, entry, survives=lambda: True):
        """Does ENTRY again. Returns how many of its pieces were lost."""
        offset, length, flags, at = entry
        kept = [(o, n) for o, n in pieces(offset, length) if survives()]
        for o, n in join(kept):
            if flags & DISCARD:
                self.zero(o, n)
            else:
                data = memoryview(log)[at + o - offset : at + o - offset + n]
                if os.pwrite(self.fd, data, o) != n:
                    sys.exit("the disk took only part of a write")
        return sum(1 for _ in pieces(offset, length)) - len(kept)

    def zero(self, offset, length):
        while length:
            n = min(length, 1 << 20)
            if os.pwrite(self.fd, bytes(n), offset) != n:
                sys.exit("the disk took only part of a write")
            offset, length = offset + n, length - n


def join(parts):
    run = None
    for o, n in parts:
        if run and run[0] + run[1] == o:
            run = (run[0], run[1] + n)
            continue
        if run:
            yield run
        run = (o, n)
    if run:
        yield run


def cut(log_path, disk_path, seed, last=None):
    log, entries = read_log(log_path)
    if last and int(last) > len(entries):
        sys.exit(f"{log_path} has only {len(entries)} entries")
    entries = entries[: int(last)] if last else entries
    flushes = [i for i, e in enumerate(entries) if e[2] & FLUSH]
    # FORGET=N plays a disk that ignored the last N flushes: a test can check that it notices.
    flushes = flushes[: len(flushes) - int(os.environ.get("FORGET", 0))]
    safe = flushes[-1] + 1 if flushes else 0
    disk = Disk(disk_path)
    for entry in entries[:safe]:
        if not entry[2] & FLUSH:
            disk.apply(log, entry)
    # Nothing survives, half of it, or nearly all: each finds other mistakes.
    rng = random.Random(seed)
    chance = rng.choice([0, 0.5, 0.95])
    tail = entries[safe:]
    lost = sum(disk.apply(log, e, lambda: rng.random() < chance) for e in tail)
    os.fsync(disk.fd)
    os.close(disk.fd)
    total = sum(1 for e in tail for _ in pieces(e[0], e[1]))
    print(f"{safe} entries were safe; of the {sum(1 for e in tail if not e[2] & FLUSH)} writes after them, {lost} of {total} pieces were lost")


def table(log_path, start):
    _, entries = read_log(log_path)
    wrote = False
    for i, (offset, _, flags, _) in enumerate(entries[int(start) :], int(start) + 1):
        if wrote and flags & FLUSH:
            print(i)
            return
        # The table is in the first 34 sectors.
        wrote = wrote or (not flags and offset < 34 * SECTOR)
    sys.exit(f"{log_path} has no saved partition table after entry {start}")


def info(log_path):
    _, entries = read_log(log_path)
    flushes = [i for i, e in enumerate(entries) if e[2] & FLUSH]
    size = sum(e[1] for e in entries if not e[2]) >> 20
    print(f"{len(entries)} entries, {len(flushes)} flushes, {size} MB written, {len(entries) - 1 - max(flushes, default=-1)} after the last flush")


if len(sys.argv) >= 3 and sys.argv[1] == "info":
    info(sys.argv[2])
elif len(sys.argv) == 4 and sys.argv[1] == "table":
    table(*sys.argv[2:])
elif len(sys.argv) in (5, 6) and sys.argv[1] == "cut":
    cut(*sys.argv[2:])
else:
    sys.exit(__doc__)
