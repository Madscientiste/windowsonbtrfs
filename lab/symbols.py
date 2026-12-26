#!/usr/bin/env python3
"""Names Windows kernel addresses with Microsoft's public symbols.

Usage: symbols.py IMAGE PDB BASE < text
Copies the text, and adds function+offset after every address inside IMAGE loaded at BASE.
"""
import bisect
import re
import struct
import sys


def streams(pdb):
    """The numbered streams of a PDB file (Microsoft's MSF container)."""
    size, _, _, dir_bytes, _, dir_map = struct.unpack_from("<6I", pdb, 32)
    pages = lambda n: (n + size - 1) // size
    read = lambda nums, n: b"".join(pdb[p * size:(p + 1) * size] for p in nums)[:n]
    count = pages(dir_bytes)
    root = read(struct.unpack_from(f"<{count}I", pdb, dir_map * size), dir_bytes)
    n = struct.unpack_from("<I", root)[0]
    sizes = [0 if s == 0xFFFFFFFF else s for s in struct.unpack_from(f"<{n}I", root, 4)]
    at, out = 4 + 4 * n, []
    for s in sizes:
        out.append((struct.unpack_from(f"<{pages(s)}I", root, at), s))
        at += 4 * pages(s)
    return lambda i: read(*out[i])


def load(image, pdb):
    """Sorted (rva, name) pairs of the public symbols."""
    pe = struct.unpack_from("<I", image, 0x3C)[0]
    nsec, opt = struct.unpack_from("<H", image, pe + 6)[0], struct.unpack_from("<H", image, pe + 20)[0]
    rvas = [struct.unpack_from("<I", image, pe + 24 + opt + 40 * i + 12)[0] for i in range(nsec)]
    stream = streams(pdb)
    records = stream(struct.unpack_from("<H", stream(3), 20)[0])
    at, found = 0, []
    while at + 4 <= len(records):
        length, kind = struct.unpack_from("<HH", records, at)
        if kind == 0x110E:  # S_PUB32
            offset, section = struct.unpack_from("<IH", records, at + 8)
            if 0 < section <= nsec:
                name = records[at + 14:records.index(b"\0", at + 14)].decode()
                found.append((rvas[section - 1] + offset, name))
        at += length + 2
    return sorted(found), struct.unpack_from("<I", image, pe + 24 + 56)[0]


def main():
    image, pdb = (open(p, "rb").read() for p in sys.argv[1:3])
    base = int(sys.argv[3], 16)
    table, size = load(image, pdb)
    keys = [rva for rva, _ in table]

    def name(match):
        rva = int(match[0], 16) - base
        if not 0x1000 <= rva < size:
            return match[0]
        i = bisect.bisect_right(keys, rva) - 1
        return f"{match[0]} {table[i][1]}+0x{rva - keys[i]:x}"

    for line in sys.stdin:
        print(re.sub(r"(?:0x)?[0-9a-f]{16}", name, line.rstrip("\n")))


if __name__ == "__main__":
    main()
