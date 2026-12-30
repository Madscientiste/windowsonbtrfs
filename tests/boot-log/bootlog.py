"""Reads the boot log as docs/boot-log.md describes it.
usage: bootlog.py PARTITION START LINE... LAST_STEP     fails when that start does not have them"""
import re
import subprocess
import sys

BLOCK, BLOCKS, SIZE = 2048, 64, 131072
PLACE = "::/EFI/WindowsOnBtrfs/boot.log"


def blocks(data):
    """Every start in the log, by its number."""
    assert len(data) == SIZE, f"the log has {len(data)} bytes"
    assert all(c == 10 or 32 <= c < 127 for c in data), "the log is not plain text"
    found = {}
    for i in range(BLOCKS):
        text = data[i * BLOCK : (i + 1) * BLOCK].decode()
        head = re.match(r"=== start ([0-9]{1,9}) ===\n", text)
        if head and int(head[1]) % BLOCKS == i:
            assert text[-1] == "\n", f"block {i} does not end with a line feed"
            found[int(head[1])] = text.rstrip().split("\n")
    return found


def steps(lines):
    return [m[2] for m in (re.match(r" +([0-9]+\.[0-9][0-9]) s  (.+)$", line) for line in lines) if m]


def facts(lines):
    return dict(line.split(": ", 1) for line in lines[1:] if line[0].isalpha())


def read(esp):
    """The log on a partition for mtools, or None."""
    out = subprocess.run(["mcopy", "-n", "-i", esp, PLACE, "-"], capture_output=True)
    return out.stdout if out.returncode == 0 else None


if __name__ == "__main__":
    lines = blocks(read(sys.argv[1]))[int(sys.argv[2])]
    print("\n".join(lines))
    good = steps(lines)[-1].startswith(sys.argv[-1]) and all(line in lines for line in sys.argv[3:-1])
    sys.exit(not good)
