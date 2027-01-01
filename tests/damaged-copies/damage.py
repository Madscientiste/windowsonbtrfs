"""Puts 4 KB of noise in the first copy of every index block of a btrfs partition, or damages its first superblock.

The second copies stay good. "leftover" puts a newer superblock of another btrfs in the second place instead, as if the
disk was formatted again. Usage: damage.py PARTITION index|superblock|leftover
PARTITION is a file that shows the partition. It is changed.
"""

import re
import struct
import subprocess
import sys

PIECE = 1 << 20
SUPERBLOCK = 0x10000
SECOND = 0x4000000
path, what = sys.argv[1:]


def crc32c(data):
    crc = 0xFFFFFFFF
    for byte in data:
        crc ^= byte
        for _ in range(8):
            crc = crc >> 1 ^ (0x82F63B78 if crc & 1 else 0)
    return crc ^ 0xFFFFFFFF


if what == "leftover":
    with open(path, "r+b", buffering=0) as disk:
        disk.seek(SUPERBLOCK)
        top = bytearray(disk.read(4096))
        if top[196:198] != b"\0\0":
            sys.exit("the superblock has no crc32c checksum")
        for start in (32, 267, 283):  # the ID of the filesystem, of the device, and of the device's filesystem
            top[start : start + 16] = bytes(b ^ 0xFF for b in top[start : start + 16])
        struct.pack_into("<Q", top, 48, SECOND)
        generation, root = struct.unpack_from("<QQ", top, 72)
        node = struct.unpack_from("<I", top, 148)[0]
        struct.pack_into("<QQ", top, 72, generation + 1000, root + node)
        struct.pack_into("<I", top, 0, crc32c(top[32:]))
        disk.seek(SECOND)
        disk.write(top)
    print(f"LEFTOVER superblock of generation {generation + 1000}, the real one has {generation}")
    sys.exit()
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
