"""Makes a file on a FAT32 disk unreadable after its first part. usage: unreadable.py IMAGE PARTITION_START FIRST_CLUSTER"""
import struct
import sys

image, start, cluster = sys.argv[1], int(sys.argv[2]), int(sys.argv[3])
with open(image, "r+b") as disk:
    disk.seek(start)
    boot = disk.read(512)
    sector, reserved, tables = struct.unpack_from("<H", boot, 11)[0], struct.unpack_from("<H", boot, 14)[0], boot[16]
    size = struct.unpack_from("<I", boot, 36)[0]
    for table in range(tables):
        disk.seek(start + (reserved + table * size) * sector + cluster * 4)
        disk.write(struct.pack("<I", 0x0FFFFFF7))  # "bad cluster"
