#!/usr/bin/env python3
"""Talk to a running lab VM through QEMU's control socket (QMP).

Usage:
  qmp.py SOCKET screenshot OUT.png   save what the VM's screen shows
  qmp.py SOCKET quit                 stop the VM at once
  qmp.py SOCKET ping                 exit 0 if the VM is running
  qmp.py SOCKET cmd NAME [JSON]      run any QMP command, such as device_del '{"id": "x"}', and print its answer
"""
import json
import os
import socket
import struct
import sys
import tempfile
import zlib


def connect(path):
    s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    s.settimeout(60)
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


def ppm_to_png(ppm, png):
    """QEMU before 7.1 only writes PPM, and Pillow is a big dependency for one conversion."""
    with open(ppm, "rb") as f:
        assert f.readline() == b"P6\n"
        width, height = map(int, f.readline().split())
        f.readline()  # the maximum value, always 255
        rows = b"".join(b"\0" + f.read(width * 3) for _ in range(height))

    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    with open(png, "wb") as f:
        f.write(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0))
                + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b""))


def main():
    path, action = sys.argv[1], sys.argv[2]
    f = connect(path)
    if action == "screenshot":
        with tempfile.TemporaryDirectory() as d:
            ppm = os.path.join(d, "screen.ppm")
            cmd(f, "screendump", filename=ppm)
            ppm_to_png(ppm, sys.argv[3])
    elif action == "quit":
        cmd(f, "quit")
    elif action == "ping":
        pass  # connecting was the test
    elif action == "cmd":
        print(json.dumps(cmd(f, sys.argv[3], **json.loads(sys.argv[4] if len(sys.argv) > 4 else "{}"))))
    else:
        sys.exit(f"unknown action: {action}")


if __name__ == "__main__":
    main()
