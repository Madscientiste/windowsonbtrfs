"""Checks that our entry comes after every other system, then writes a list that starts with ours.

Usage: boot-order.py VARS.json FIRST.json   (files of virt-fw-vars)
"""

import json
import sys

variables = json.load(open(sys.argv[1]))
boot = {v["name"]: v for v in variables["variables"] if v["name"].startswith("Boot")}
data = bytes.fromhex(boot["BootOrder"]["data"])
order = [int.from_bytes(data[i : i + 2], "little") for i in range(0, len(data), 2)]


def value(number):
    return bytes.fromhex(boot[f"Boot{number:04X}"]["data"])


def place(name):
    wide = name.encode("utf-16-le")
    return next(i for i, number in enumerate(order) if wide in value(number))


ours, limine = place("Windows on btrfs"), place("limine.efi")
if ours < limine:
    sys.exit(1)
order.insert(0, order.pop(ours))
boot["BootOrder"]["data"] = b"".join(n.to_bytes(2, "little") for n in order).hex()
variables["variables"] = [boot["BootOrder"]]
json.dump(variables, open(sys.argv[2], "w"))
