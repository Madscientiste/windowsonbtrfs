#!/usr/bin/env python3
"""Save the memory of a running lab VM to a file. The VM stays paused while it does.
Usage: ram.py RUNDIR OUT"""
import os
import re
import sys

sys.path[:0] = [os.path.dirname(os.path.abspath(__file__)), os.path.dirname(os.path.dirname(os.path.abspath(__file__)))]
import qmp

f = qmp.connect(os.path.join(sys.argv[1], "qmp.sock"))
f_out = os.path.abspath(sys.argv[2])


def save(start, size, name):
    # Not the command of the same name in the monitor: that one refuses 4 GB, and its error is only a text.
    qmp.cmd(f, "pmemsave", val=start, size=size, filename=name)


qmp.cmd(f, "stop")
regs = qmp.cmd(f, "human-monitor-command", **{"command-line": "info registers"})
size = qmp.cmd(f, "query-memory-size-summary")["base-memory"]
below = min(size, 0x80000000)  # q35 puts what goes over 2 GB at 4 GB
print("cr3", re.search(r"CR3=(\w+)", regs).group(1))
print("idt", re.search(r"IDT=\s+(\w+)", regs).group(1))
print("gs", re.search(r"GS =\w+ (\w+)", regs).group(1))
save(0, below, f"{f_out}.low")
if size > below:
    save(0x100000000, size - below, f"{f_out}.high")
