"""Prints the sector in the middle of a file on a FAT32 disk. usage: unreadable.py IMAGE PARTITION_START FIRST_CLUSTER LAST_CLUSTER"""
import struct
import sys

image, start, first, last = sys.argv[1], *map(int, sys.argv[2:])
with open(image, "rb") as disk:
    disk.seek(start)
    boot = disk.read(512)
size, per_cluster, reserved, tables = struct.unpack_from("<HBHB", boot, 11)
table = struct.unpack_from("<I", boot, 36)[0]
print((start + (reserved + tables * table + ((first + last) // 2 - 2) * per_cluster) * size) // 512)
