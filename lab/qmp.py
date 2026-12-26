#!/usr/bin/env python3
"""Talk to a running lab VM through QEMU's control socket (QMP).

Usage:
  qmp.py SOCKET screenshot OUT.png   save what the VM's screen shows
  qmp.py SOCKET keys SECONDS         press Enter once a second, to get past
                                     "Press any key to boot from CD or DVD"
  qmp.py SOCKET quit                 stop the VM at once
"""
import json
import os
import socket
import sys
import tempfile
import time


def connect(path):
    s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    s.connect(path)
    f = s.makefile("rw")
    json.loads(f.readline())  # greeting
    cmd(f, "qmp_capabilities")
    return s, f


def cmd(f, name, **args):
    f.write(json.dumps({"execute": name, "arguments": args}) + "\n")
    f.flush()
    while True:
        msg = json.loads(f.readline())
        if "return" in msg:
            return msg["return"]
        if "error" in msg:
            raise RuntimeError(msg["error"])
        # anything else is an event: skip it


def main():
    path, action = sys.argv[1], sys.argv[2]
    if action == "keys":
        end = time.time() + float(sys.argv[3])
        while time.time() < end:
            try:
                s, f = connect(path)
                cmd(f, "send-key", keys=[{"type": "qcode", "data": "ret"}])
                s.close()
            except OSError:
                pass  # VM not up yet, or already gone
            time.sleep(1)
        return
    s, f = connect(path)
    if action == "screenshot":
        from PIL import Image

        with tempfile.TemporaryDirectory() as d:
            ppm = os.path.join(d, "screen.ppm")
            cmd(f, "screendump", filename=ppm)
            Image.open(ppm).save(sys.argv[3])
    elif action == "quit":
        cmd(f, "quit")
    else:
        sys.exit(f"unknown action: {action}")


if __name__ == "__main__":
    main()
