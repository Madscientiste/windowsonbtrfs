#!/usr/bin/env python3
"""Show what the threads of a frozen Windows VM are waiting for.

Usage: stacks.py RAM CR3 NTOSKRNL.EXE NT.PDB [DRIVER.SYS [CONTEXT]]
RAM and CR3 come from ram.py. DRIVER.SYS is our driver as we built it, with its symbols.
Prints the threads that have DRIVER.SYS on their stack, or every thread without it. The stacks
are scanned, not unwound, so a line can be left over from an older call.
IDT=ADDRESS in the environment, also from ram.py, finds a kernel that Quibble did not start.
CONTEXT is the address of a crash's registers, the fourth number of error 0x3b: prints only that stack.
"""
import bisect
import mmap
import os
import re
import struct
import subprocess
import sys

import symbols


class Memory:
    def __init__(self, path, cr3):
        self.low = self.map(path + ".low")
        try:
            self.high = self.map(path + ".high")
        except FileNotFoundError:
            self.high = b""
        self.cr3, self.cache = cr3 & 0xFFFFFFFFFF000, {}

    @staticmethod
    def map(path):
        with open(path, "rb") as f:
            return mmap.mmap(f.fileno(), 0, access=mmap.ACCESS_READ)

    def physical(self, at, n):
        return self.high[at - 0x100000000:at - 0x100000000 + n] if at >= 0x100000000 else self.low[at:at + n]

    def page(self, va):
        va &= ~0xFFF
        if va not in self.cache:
            table, found = self.cr3, None
            for shift in (39, 30, 21, 12):
                raw = self.physical(table + (va >> shift & 511) * 8, 8)
                entry = struct.unpack("<Q", raw)[0] if len(raw) == 8 else 0
                if not entry & 1:
                    break
                table = entry & 0xFFFFFFFFFF000
                if shift == 12 or (shift in (30, 21) and entry & 0x80):
                    mask = (1 << shift) - 1
                    found = (table & ~mask) + (va & mask)
                    break
            self.cache[va] = None if found is None else self.physical(found, 4096)
        return self.cache[va]

    def read(self, va, n):
        out = b""
        while n > 0:
            page = self.page(va)
            if not page:
                return None
            part = page[va & 0xFFF:][:n]
            out, va, n = out + part, va + len(part), n - len(part)
        return out

    def word(self, va, fmt="<Q"):
        raw = self.read(va, struct.calcsize(fmt))
        return struct.unpack(fmt, raw)[0] if raw else 0


def number(data, at):
    """A size or offset in a type record: small ones are inline, others have a prefix."""
    n = struct.unpack_from("<H", data, at)[0]
    if n < 0x8000:
        return n, at + 2
    fmt = {0x8002: "<H", 0x8003: "<i", 0x8004: "<I", 0x8001: "<h"}[n]
    return struct.unpack_from(fmt, data, at + 2)[0], at + 2 + struct.calcsize(fmt)


def fields(pdb, wanted):
    """{structure: {field: offset}} for the wanted structures."""
    tpi = symbols.streams(pdb)(2)
    header, first = struct.unpack_from("<II", tpi, 4)
    at, index, lists, structs = header, first, {}, {}
    while at + 4 <= len(tpi):
        n, kind = struct.unpack_from("<HH", tpi, at)
        body = tpi[at + 4:at + 2 + n]
        if kind == 0x1203:
            lists[index] = body
        elif kind == 0x1505:
            _, end = number(body, 16)
            name = body[end:body.index(b"\0", end)].decode()
            if name in wanted and not struct.unpack_from("<H", body, 2)[0] & 0x80:
                structs[name] = struct.unpack_from("<I", body, 4)[0]
        at, index = at + n + 2, index + 1
    out = {}
    for name, which in structs.items():
        out[name], body, at = {}, lists[which], 0
        while at + 4 <= len(body):
            kind = struct.unpack_from("<H", body, at)[0]
            if kind == 0x150D:
                offset, end = number(body, at + 8)
                stop = body.index(b"\0", end)
                out[name][body[end:stop].decode()] = offset
            elif kind == 0x1510:
                stop = body.index(b"\0", at + 8)
            else:
                break
            at = stop + 1
            while at < len(body) and body[at] >= 0xF0:
                at += 1
    return out


def main():
    mem = Memory(sys.argv[1], int(sys.argv[2], 16))
    image, pdb = (open(p, "rb").read() for p in sys.argv[3:5])
    nt = 0xFFFFF80800000000  # where Quibble puts the kernel
    if "IDT" in os.environ:
        # The first interrupt handler is inside the kernel, and the kernel's file starts with "MZ".
        low, middle, high = struct.unpack("<HxxxxHI", mem.read(int(os.environ["IDT"], 16), 12))
        nt = (high << 32 | middle << 16 | low) & ~0xFFF
        while mem.read(nt, 2) != b"MZ":
            nt -= 0x1000
    table, size = symbols.load(image, pdb)
    address = {name: nt + rva for rva, name in table}
    types = fields(pdb, {"_KTHREAD", "_EPROCESS", "_KPROCESS", "_LDR_DATA_TABLE_ENTRY", "_ETHREAD"})
    thread_t, process_t = types["_KTHREAD"], types["_EPROCESS"]
    modules = []
    link = mem.word(address["PsLoadedModuleList"])
    while link and link != address["PsLoadedModuleList"]:
        n, _, buf = struct.unpack("<HH4xQ", mem.read(link + 0x58, 16))
        modules.append((mem.word(link + 0x30), mem.word(link + 0x40, "<I"), (mem.read(buf, n) or b"").decode("utf-16le")))
        link = mem.word(link)
    known = {nt: ([r for r, _ in table], [n for _, n in table])}
    driver = None
    if len(sys.argv) > 5:
        driver = next(m for m in modules if m[2].startswith("btrfs"))
        # Sections of a mingw driver start at section * 4096 + ..., so let nm give full addresses.
        text = subprocess.run(["x86_64-w64-mingw32-nm", "-n", sys.argv[5]], capture_output=True, text=True).stdout
        rows = [(int(m[1], 16), m[2]) for m in re.finditer(r"^(\w+) [tT] (\S+)$", text, re.M)]
        base = struct.unpack_from("<Q", (d := open(sys.argv[5], "rb").read()), struct.unpack_from("<I", d, 0x3C)[0] + 48)[0]
        known[driver[0]] = ([a - base for a, _ in rows], [n for _, n in rows])

    def name(va):
        for base, length, module in modules:
            if base <= va < base + length:
                if base in known:
                    i = bisect.bisect_right(known[base][0], va - base) - 1
                    return module, f"{module}!{known[base][1][i]}+0x{va - base - known[base][0][i]:x}"
                return module, f"{module}+0x{va - base:x}"
        return None, None

    def scan(start, end):
        for at in range(start, end, 8):
            va = mem.word(at)
            if va < nt:
                continue
            module, label = name(va)
            code = mem.read(va - 6, 6) if module else None
            # Keep addresses that follow a call instruction.
            if code and (code[1] == 0xE8 or code[0:2] == b"\xff\x15" or code[4] == 0xFF or code[3] == 0xFF):
                yield module, f"    {at:x} {label}"

    if len(sys.argv) > 6:
        context = int(sys.argv[6], 16)
        print(name(mem.word(context + 0xF8))[1])
        start = mem.word(context + 0x98)
        print("\n".join(line for _, line in scan(start, start + 0x3000)))
        return

    head = address["PsActiveProcessHead"]
    link = mem.word(head)
    while link and link != head:
        process = link - process_t["ActiveProcessLinks"]
        title = (mem.read(process + process_t["ImageFileName"], 15) or b"").split(b"\0")[0].decode("latin1")
        first = process + types["_KPROCESS"]["ThreadListHead"]
        entry = mem.word(first)
        while entry and entry != first:
            thread = entry - thread_t["ThreadListEntry"]
            top, stack = mem.word(thread + thread_t["StackBase"]), mem.word(thread + thread_t["KernelStack"])
            if mem.word(thread + thread_t["State"], "<B") == 2:
                stack = top - 0x6000  # it runs now, so its saved position is old
            found = list(scan(stack, min(top, stack + 0x8000)))
            lines = [line for _, line in found]
            hit = driver is None or any(module == driver[2] for module, _ in found)
            if hit and lines:
                state, why = mem.word(thread + thread_t["State"], "<B"), mem.word(thread + thread_t["WaitReason"], "<B")
                print(f"{title} thread {thread:x} state {state} wait reason {why}")
                print("\n".join(lines if state == 2 else lines[:60]))
            entry = mem.word(entry)
        link = mem.word(link)


if __name__ == "__main__":
    main()
