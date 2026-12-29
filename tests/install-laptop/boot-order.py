"""Writes a boot list that starts with one entry. With AFTER, that entry must come after this other one before.

Usage: boot-order.py VARS.json OUT.json ENTRY [AFTER]   (files of virt-fw-vars, and parts of the entries' text)
"""

import json
import sys

variables = json.load(open(sys.argv[1]))
boot = {v["name"]: v for v in variables["variables"] if v["name"].startswith("Boot")}
data = bytes.fromhex(boot["BootOrder"]["data"])
order = [int.from_bytes(data[i : i + 2], "little") for i in range(0, len(data), 2)]


def place(name):
    wide = name.encode("utf-16-le")
    return next(i for i, number in enumerate(order) if wide in bytes.fromhex(boot[f"Boot{number:04X}"]["data"]))


entry = place(sys.argv[3])
if len(sys.argv) > 4 and entry < place(sys.argv[4]):
    sys.exit(1)
order.insert(0, order.pop(entry))
boot["BootOrder"]["data"] = b"".join(n.to_bytes(2, "little") for n in order).hex()
variables["variables"] = [boot["BootOrder"]]
json.dump(variables, open(sys.argv[2], "w"))
