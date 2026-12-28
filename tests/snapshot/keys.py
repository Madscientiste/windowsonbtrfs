"""Waits for the boot menu of a VM, then presses keys. Saves a screenshot before the first and last key.
usage: keys.py RUNDIR PICTURE KEY..."""
import os
import sys
import time

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "../../tools/lab"))
import qmp

run, picture, keys = sys.argv[1], sys.argv[2], sys.argv[3:]
for _ in range(300):
    try:
        f = qmp.connect(f"{run}/qmp.sock")
        break
    except (FileNotFoundError, ConnectionRefusedError):
        time.sleep(0.1)


def shot(name):
    qmp.cmd(f, "screendump", filename=f"{run}/screen.ppm")
    qmp.ppm_to_png(f"{run}/screen.ppm", name)


# The blue of the Windows logo (LOGO in picker.cpp) only shows up with the menu.
for _ in range(600):
    qmp.cmd(f, "screendump", filename=f"{run}/screen.ppm")
    if open(f"{run}/screen.ppm", "rb").read().count(b"\x00\x78\xd4") > 300:
        break
    time.sleep(0.2)
else:
    sys.exit("the menu did not show up")
shot(f"{picture}-menu.png")
for n, key in enumerate(keys):
    if n and n == len(keys) - 1:
        shot(f"{picture}-choice.png")
    qmp.cmd(f, "send-key", keys=[{"type": "qcode", "data": key}])
    time.sleep(0.6)
