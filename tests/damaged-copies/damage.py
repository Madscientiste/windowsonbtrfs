"""Puts 4 KB of noise in the first copy of every index block of a btrfs partition, or damages its first superblock.

The second copies stay good. Usage: damage.py PARTITION index|superblock
PARTITION is a file that shows the partition. It is changed.
"""

import re
import subprocess
import sys

PIECE = 1 << 20
SUPERBLOCK = 0x10000
path, what = sys.argv[1:]
if what == "superblock":
    with open(path, "r+b", buffering=0) as disk:
        disk.seek(SUPERBLOCK + 300)
        byte = disk.read(1)[0]
        disk.seek(SUPERBLOCK + 300)
        disk.write(bytes([byte ^ 1]))
    print("DAMAGED the first superblock")
    sys.exit()

tree = subprocess.run(
    ["btrfs", "inspect-internal", "dump-tree", "-t", "chunk", path], capture_output=True, text=True, check=True
).stdout
chunks = re.findall(
    r"CHUNK_ITEM (\d+)\).*?length (\d+) .*?type (\S+).*?stripe 0 devid \d+ offset (\d+)(.*?)(?=\n\titem|\Z)", tree, re.S
)

count = 0
with open(path, "r+b", buffering=0) as disk:
    disk.seek(SUPERBLOCK)
    top = disk.read(4096)
    uuid, node = top[32:48], int.from_bytes(top[148:152], "little")
    for logical, length, kind, offset, rest in chunks:
        if "METADATA" not in kind and "SYSTEM" not in kind:
            continue
        if "stripe 1 " not in rest:
            sys.exit(f"the index has one copy only ({kind}), so nothing was damaged")
        for at in range(0, int(length), PIECE):
            disk.seek(int(offset) + at)
            piece = bytearray(disk.read(PIECE))
            before = count
            for block in range(0, len(piece), node):
                address = int.from_bytes(piece[block + 48 : block + 56], "little")
                if piece[block + 32 : block + 48] == uuid and address == int(logical) + at + block:
                    piece[block : block + 4096] = bytes(b ^ 0xFF for b in piece[block : block + 4096])
                    count += 1
            if count != before:
                disk.seek(int(offset) + at)
                disk.write(piece)
print(f"DAMAGED {count} blocks")
if not count:
    sys.exit("no block found")
