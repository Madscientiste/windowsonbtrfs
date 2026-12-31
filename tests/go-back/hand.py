"""Does what a person would do at the PC. Waits until the job says WORD over the serial port.
usage: hand.py RUNDIR blocked|broken PICTURE
blocked: a program stops the restart, so press Escape to cancel it. broken: the snapshot can't start, so press reset."""
import os
import sys
import time

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "../../tools/lab"))
import qmp

run, word, picture = sys.argv[1:]


def heard():
    try:
        return open(f"{run}/serial.log", "rb").read()
    except FileNotFoundError:
        return b""


def wait(seconds, what):
    end = time.time() + seconds
    while not what():
        if time.time() > end:
            sys.exit(f"nothing to do for {word}")
        time.sleep(0.5)


said = f"GOBACK {word}".encode()
wait(1500, lambda: said in heard())
if word == "broken":
    # Microsoft's loader gets the snapshot, and stops at its own message.
    wait(180, lambda: b"LOADER-START" in heard().split(said)[-1])
    time.sleep(40)
else:
    time.sleep(20)
f = qmp.connect(f"{run}/qmp.sock")
qmp.cmd(f, "screendump", filename=f"{run}/hand.ppm")
qmp.ppm_to_png(f"{run}/hand.ppm", picture)
if word == "broken":
    qmp.cmd(f, "system_reset")
else:
    qmp.cmd(f, "send-key", keys=[{"type": "qcode", "data": "esc"}])
