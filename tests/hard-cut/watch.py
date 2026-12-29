#!/usr/bin/env python3
"""Notes, while the VM runs, how much of the write log was there when Windows called a write safe.
Usage: watch.py SERIAL.LOG WRITES.RAW OUT      (until it is stopped)
Each line of OUT is "ENTRIES FILE KIND NUMBER": a cut after that many entries must keep that write."""
import struct
import sys
import time

serial, log, out = sys.argv[1:]
rest = b""
with open(serial, "rb") as s, open(log, "rb", buffering=0) as w, open(out, "w") as o:
    while True:
        lines = (rest + s.read()).split(b"\n")
        rest = lines.pop()
        # QEMU updates this number at each flush, before Windows hears that the flush is done. It is read after the
        # line was seen, so it can be a few flushes too high, never too low.
        w.seek(16)
        entries = struct.unpack("<Q", w.read(8))[0]
        for line in lines:
            part = line.decode("ascii", "replace").split()
            if len(part) == 3 and part[0] in ("START", "ACK"):
                print(entries, part[1], part[0], part[2], file=o)
        o.flush()
        time.sleep(0.002)
