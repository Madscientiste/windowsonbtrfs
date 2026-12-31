#!/usr/bin/env python3
"""Show where a running Windows VM spends its processor time.

Usage: profile.py RUNDIR NTOSKRNL.EXE NT.PDB DRIVER.SYS [SAMPLES]
Looks at each virtual processor many times and counts the function it is in.
"""
import bisect
import collections
import os
import re
import struct
import subprocess
import sys
import tempfile
import time

sys.path[:0] = [os.path.dirname(os.path.abspath(__file__)), os.path.dirname(os.path.dirname(os.path.abspath(__file__)))]
import qmp
import symbols

NT = 0xFFFFF80800000000  # where Quibble puts the kernel
run, image, pdb, driver = sys.argv[1:5]
samples = int(sys.argv[5]) if len(sys.argv) > 5 else 200
f = qmp.connect(os.path.join(run, "qmp.sock"))


def hmp(line):
    return qmp.cmd(f, "human-monitor-command", **{"command-line": line})


def read(address, size):
    with tempfile.TemporaryDirectory() as tmp:
        # A processor that runs a program may not map the kernel, so try more than once.
        for _ in range(50):
            hmp(f'memsave {address:#x} {size} "{tmp}/m"')
            data = open(f"{tmp}/m", "rb").read() if os.path.exists(f"{tmp}/m") else b""
            if len(data) == size:
                return data
            time.sleep(0.02)
    raise SystemExit(f"cannot read {address:#x}")


table, _ = symbols.load(open(image, "rb").read(), open(pdb, "rb").read())
# Microsoft's boot loader puts the kernel at another place at each start. The first interrupt handler is a known function in it.
if hmp(f"x /2xb {NT:#x}").split(":")[-1].split() != ["0x4d", "0x5a"]:
    idt = int(re.search(r"IDT=\s+(\w+)", hmp("info registers"))[1], 16)
    low, middle, high = struct.unpack("<HxxxxHI", read(idt, 12))
    first = high << 32 | middle << 16 | low
    NT = next(base for r, n in table if n in ("KiDivideErrorFault", "KiDivideErrorFaultShadow")
              if not (base := first - r) & 0xFFF and read(base, 2) == b"MZ")
known = {"ntoskrnl.exe": ([r for r, _ in table], [n for _, n in table])}
data = open(driver, "rb").read()
base = struct.unpack_from("<Q", data, struct.unpack_from("<I", data, 0x3C)[0] + 48)[0]
text = subprocess.run(["x86_64-w64-mingw32-nm", "-n", driver], capture_output=True, text=True).stdout
rows = [(int(m[1], 16) - base, m[2]) for m in re.finditer(r"^(\w+) [tT] (\S+)$", text, re.M)]
known["driver"] = ([r for r, _ in rows], [n for _, n in rows])

head = NT + next(r for r, n in table if n == "PsLoadedModuleList")
modules, link = [], struct.unpack("<Q", read(head, 8))[0]
while link != head:
    entry = read(link, 0x68)
    n, buf = struct.unpack_from("<H6xQ", entry, 0x58)
    modules.append((*struct.unpack_from("<Q8xI", entry, 0x30), read(buf, n).decode("utf-16le")))
    link = struct.unpack_from("<Q", entry)[0]

count = collections.Counter()
for _ in range(samples):
    for rip, state in re.findall(r"RIP=(\w+).*?HLT=(\d)", hmp("info registers -a"), re.S):
        rip = int(rip, 16)
        if state == "1":
            count["(idle)"] += 1
            continue
        name = "(a program)" if rip < NT else "(unknown)"
        for start, size, module in modules:
            if start <= rip < start + size:
                name = module
                if (key := "driver" if module.startswith("btrfs-") else module) in known:
                    name += "!" + known[key][1][bisect.bisect_right(known[key][0], rip - start) - 1]
        count[name] += 1
    time.sleep(0.03)
total = sum(count.values())
for name, n in count.most_common(25):
    print(f"{100 * n / total:5.1f}%  {name}")
