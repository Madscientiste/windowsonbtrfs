#!/usr/bin/env python3
"""Checks that Windows programs still match the signature inside them.

Usage: check-signatures.py FILE...
Files without a signature inside are skipped: Windows signs many through separate catalogs.
Exits 1 if a file does not match, or if there was nothing to check.
"""
import hashlib
import os
import struct
import sys


def matches(data):
    """True or False, or None when the file holds no signature."""
    if data[:2] != b"MZ":
        return None
    opt = struct.unpack_from("<I", data, 0x3C)[0] + 24
    wide = struct.unpack_from("<H", data, opt)[0] == 0x20B
    entry = opt + (112 if wide else 96) + 4 * 8
    start, size = struct.unpack_from("<II", data, entry)
    if not start or start + size > len(data):
        return None
    # The signed hash covers all but the checksum, the signature and the entry pointing to it.
    body = data[:opt + 64] + data[opt + 68:entry] + data[entry + 8:start] + data[start + size:]
    signature = data[start:start + size]
    return any(hashlib.new(kind, body).digest() in signature for kind in ("sha256", "sha1", "sha384"))


def main():
    good, bad = 0, []
    for path in filter(os.path.isfile, sys.argv[1:]):
        with open(path, "rb") as f:
            result = matches(f.read())
        if result:
            good += 1
        elif result is False:
            bad.append(path)
    print(f"{good} files match their signature, {len(bad)} do not")
    for path in bad[:20]:
        print(f"  damaged: {path}")
    sys.exit(1 if bad or not good else 0)


main()
