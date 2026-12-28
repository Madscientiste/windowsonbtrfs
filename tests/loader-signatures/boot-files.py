#!/usr/bin/env python3
"""Lists the programs that the boot loader loads: the kernel, the registry's boot drivers, and all they import.

Usage: boot-files.py SYSTEM32
Prints one path per line, as found in the SYSTEM32 folder copied from a Windows disk.
"""
import os
import struct
import sys

SYSTEM32 = sys.argv[1]
with open(os.path.join(SYSTEM32, "config", "SYSTEM"), "rb") as f:
    hive = f.read()


def cell(offset):
    return 0x1000 + offset + 4


def key(offset):
    """The name, subkey list and value list of a registry key."""
    c = cell(offset)
    flags, = struct.unpack_from("<H", hive, c + 2)
    subkeys, = struct.unpack_from("<I", hive, c + 0x14)
    subkey_list, = struct.unpack_from("<I", hive, c + 0x1C)
    values, value_list = struct.unpack_from("<II", hive, c + 0x24)
    length, = struct.unpack_from("<H", hive, c + 0x48)
    raw = hive[c + 0x4C:c + 0x4C + length]
    name = raw.decode("latin1") if flags & 0x20 else raw.decode("utf-16le")
    return name, (subkey_list if subkeys else None), values, value_list


def walk(offset):
    c = cell(offset)
    kind = hive[c:c + 2]
    count, = struct.unpack_from("<H", hive, c + 2)
    for i in range(count):
        if kind in (b"lf", b"lh"):
            yield struct.unpack_from("<I", hive, c + 4 + 8 * i)[0]
        elif kind == b"li":
            yield struct.unpack_from("<I", hive, c + 4 + 4 * i)[0]
        elif kind == b"ri":
            yield from walk(struct.unpack_from("<I", hive, c + 4 + 4 * i)[0])


def subkeys(offset):
    subkey_list = key(offset)[1]
    return walk(subkey_list) if subkey_list is not None else []


def find(offset, name):
    return next(k for k in subkeys(offset) if key(k)[0].lower() == name.lower())


def values(offset):
    _, _, count, value_list = key(offset)
    found = {}
    for i in range(count):
        c = cell(struct.unpack_from("<I", hive, cell(value_list) + 4 * i)[0])
        name_len, size, data, _ = struct.unpack_from("<HIII", hive, c + 2)
        name = hive[c + 0x14:c + 0x14 + name_len].decode("latin1").lower()
        if size & 0x80000000:  # small values sit in the offset field itself
            found[name] = hive[c + 8:c + 8 + (size & 0x7FFFFFFF)]
        else:
            found[name] = hive[cell(data):cell(data) + size]
    return found


def boot_drivers():
    root, = struct.unpack_from("<I", hive, 0x24)
    current, = struct.unpack("<I", values(find(root, "Select"))["current"])
    for service in subkeys(find(find(root, "ControlSet%03d" % current), "Services")):
        v = values(service)
        if "start" in v and struct.unpack("<I", v["start"][:4])[0] == 0:
            path = v["imagepath"].decode("utf-16le").rstrip("\0") if "imagepath" in v else key(service)[0] + ".sys"
            yield path.split("\\")[-1].lower()


def imports(path):
    with open(path, "rb") as f:
        d = f.read()
    pe = struct.unpack_from("<I", d, 0x3C)[0]
    count, = struct.unpack_from("<H", d, pe + 6)
    optional_size, = struct.unpack_from("<H", d, pe + 20)
    optional = pe + 24
    directories = optional + (112 if struct.unpack_from("<H", d, optional)[0] == 0x20B else 96)
    sections = [struct.unpack_from("<IIII", d, optional + optional_size + 40 * i + 8) for i in range(count)]

    def offset(rva):
        for virtual_size, address, raw_size, raw in sections:
            if address <= rva < address + max(virtual_size, raw_size):
                return rva - address + raw
        return None

    table = offset(struct.unpack_from("<I", d, directories + 8)[0])
    while table:
        name = struct.unpack_from("<I", d, table + 12)[0]
        if not name:
            break
        start = offset(name)
        yield d[start:d.index(b"\0", start)].decode().lower()
        table += 20


have = {}
for folder in ("drivers", "."):
    for name in os.listdir(os.path.join(SYSTEM32, folder)):
        have.setdefault(name.lower(), os.path.join(folder, name))

todo = list(boot_drivers()) + ["ntoskrnl.exe", "hal.dll", "kdcom.dll"]
seen = {}
while todo:
    name = todo.pop()
    # A name that is not a file is a set of functions (an "API set") that another program here provides.
    if name not in seen and name in have:
        seen[name] = have[name]
        todo += imports(os.path.join(SYSTEM32, have[name]))
print("\n".join(sorted(seen.values())))
