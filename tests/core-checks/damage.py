"""Gives one index block of a btrfs partition a wrong file system id, and makes its checksum right again.

The C code of the driver never looks at that id, so only the Rust code can notice it.
Usage: damage.py PARTITION ADDRESS
"""

import sys


def crc32c(data):
    total = 0xFFFFFFFF
    for byte in data:
        total ^= byte
        for _ in range(8):
            total = total >> 1 ^ (0x82F63B78 if total & 1 else 0)
    return total ^ 0xFFFFFFFF


path, address = sys.argv[1], int(sys.argv[2])
with open(path, "r+b") as disk:
    disk.seek(0x10000)
    top = disk.read(4096)
    size = int.from_bytes(top[148:152], "little")
    wanted = top[32:48] + address.to_bytes(8, "little")
    disk.seek(0)
    data = disk.read()
    [at] = [at for at in range(0, len(data), size) if data[at + 32 : at + 56] == wanted]
    block = bytearray(data[at : at + size])
    if crc32c(block[32:]).to_bytes(4, "little") != block[:4]:
        sys.exit("the block was not right before")
    block[32] ^= 1
    block[:4] = crc32c(block[32:]).to_bytes(4, "little")
    disk.seek(at)
    disk.write(block)
