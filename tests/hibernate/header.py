#!/usr/bin/env python3
"""Print the first 4 bytes of C:\\hiberfil.sys, read from a btrfs partition image that is not mounted.

Usage: tools/lab/check-disk.sh DISK.qcow2 python3 -I tests/hibernate/header.py BTRFS {}
BTRFS is the btrfs program to use. Windows writes HIBR there when the file holds a saved session.
"""
import re
import subprocess
import sys

btrfs, image = sys.argv[1:3]


def dump(tree):
    return subprocess.Popen([btrfs, "inspect-internal", "dump-tree", "-t", tree, image],
                            stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, errors="replace")


# The root folder is inode 256. Its entries come before the file's own items, so one pass is enough.
inode = location = extent = offset = None
key = ("", "", "")
tree = dump("5")
for line in tree.stdout:
    m = re.match(r"\s+item \d+ key \((\S+) (\S+) (\S+)\)", line)
    if m:
        key = m.groups()
    elif inode is None and key[:2] == ("256", "DIR_ITEM"):
        m = re.match(r"\s+location key \((\d+) INODE_ITEM 0\) type FILE", line)
        if m:
            location = m[1]
        elif line.strip().lower() == "name: hiberfil.sys":
            inode = location
    elif key == (inode, "EXTENT_DATA", "0"):
        m = re.match(r"\s+extent data (disk byte|offset) (\d+)", line)
        if m and m[1] == "disk byte":
            extent = int(m[2])
        elif m:
            offset = int(m[2])
            break
tree.kill()
if not extent:
    sys.exit("hiberfil.sys has no data on this disk")

# One device: a chunk maps a range of btrfs addresses to a place on the partition.
logical = extent + offset
chunks = dump("chunk")
for line in chunks.stdout:
    m = re.match(r"\s+item \d+ key \(FIRST_CHUNK_TREE CHUNK_ITEM (\d+)\)", line)
    if m:
        start = int(m[1])
    m = re.match(r"\s+length (\d+)", line)
    if m:
        inside = start <= logical < start + int(m[1])
    m = re.match(r"\s+stripe 0 devid \d+ offset (\d+)", line)
    if m and inside:
        with open(image, "rb") as f:
            f.seek(int(m[1]) + logical - start)
            head = f.read(4)
        print(head.decode() if head.isalpha() else head.hex())
        sys.exit(0)
sys.exit("no chunk holds the start of hiberfil.sys")
