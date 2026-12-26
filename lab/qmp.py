#!/usr/bin/env python3
"""Talk to a running lab VM through QEMU's control socket (QMP).

Usage:
  qmp.py SOCKET screenshot OUT.png   save what the VM's screen shows
  qmp.py SOCKET quit                 stop the VM at once
"""
import json
import os
import socket
import sys
import tempfile


def connect(path):
    s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    s.settimeout(10)
    s.connect(path)
    f = s.makefile("rw")
    s.close()  # f keeps the connection; closing f then really ends it
    json.loads(f.readline())  # greeting
    cmd(f, "qmp_capabilities")
    return f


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
    f = connect(path)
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
