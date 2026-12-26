#!/usr/bin/env python3
"""Write the seed files that Linux puts on the btrfs test disk, from a fixed random seed.
Usage: make-seed.py DIR. Prints a sha256sum-style manifest of DIR on stdout."""
import hashlib
import os
import random
import sys

root = sys.argv[1]
rng = random.Random(7)


def put(rel, data):
    path = os.path.join(root, rel)
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "wb") as f:
        f.write(data)


for i in range(200):
    put(f"small/note-{i:03}.txt", f"small file {i}\n".encode() * rng.randint(1, 50))
for size in (0, 1, 4095, 4096, 4097, 131072, 1048576 + 3):
    put(f"sizes/rand-{size}.bin", rng.randbytes(size))
put("big/random-200MiB.bin", rng.randbytes(200 * 1024 * 1024))
put("big/text-64MiB.txt", b"linux wrote this line, and it compresses well.\n" * (64 * 1024 * 1024 // 48))
put("deep/a/b/c/d/e/f/g/h/leaf.txt", b"deep leaf\n")
put("names/caf\u00e9 \u6f22\u5b57 (1).txt".encode().decode(), b"unicode name\n")
put("names/UPPER.txt", b"upper\n")

for dirpath, _, files in sorted(os.walk(root)):
    for name in sorted(files):
        path = os.path.join(dirpath, name)
        digest = hashlib.sha256(open(path, "rb").read()).hexdigest()
        print(f"{digest}  {os.path.relpath(path, root)}")
