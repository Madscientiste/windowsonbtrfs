#!/usr/bin/env python3
"""Check the files of the safe-write cut test outside Windows, by the rules of SafeWrites.cs.
Usage: check.py TAR SAFE.TXT"""
import hashlib
import struct
import sys
import tarfile

FILES = {"direct": (4096, 16384), "flushed": (1000, 20000), "small": (1500, 1)}


def place(n, count):
    return n * 2654435761 % 4294967291 % count


want = {name: [0] * count for name, (_, count) in FILES.items()}
for line in open(sys.argv[2]):
    name, first, last = line.split()
    for n in range(int(first), int(last) + 1):
        want[name][place(n, FILES[name][1])] = n

bad = 0
with tarfile.open(sys.argv[1]) as tar:
    for name, (size, count) in FILES.items():
        data = tar.extractfile(f"{name}.bin").read()
        for i in range(count):
            part = data[i * size:(i + 1) * size]
            whole = len(part) == size and hashlib.md5(part[24:]).digest() == part[8:24]
            n = struct.unpack_from("<q", part)[0] if len(part) >= 8 else -1
            if not whole or n < want[name][i] or (n and place(n, count) != i):
                bad += 1
                if bad <= 5:
                    print(f"BAD {name} part {i}: has {n}, wants {want[name][i]}{'' if whole else ', damaged'}")
print(f"Linux: {bad} bad parts")
sys.exit(bad > 0)
