"""Usage: verify.py WINDOWS-LOG LINUX-LOG ROUND    Linux must find every file that Windows called safe."""
import hashlib
import re
import sys

windows, linux = (open(path, encoding="latin-1").read().replace("\r", "") for path in sys.argv[1:3])
safe = [int(n) for n in re.findall(r"^SAFE (\d+)$", windows, re.M)]
found = {int(n): md5 for md5, n in re.findall(rf"^([0-9a-f]{{32}})  \S*saved-{sys.argv[3]}/(\d+)\.bin", linux, re.M)}
bad = [n for n in safe if found.get(n) != hashlib.md5(bytes([n % 251 + 1]) * 65536).hexdigest()]
if not safe or bad:
    sys.exit(f"FAIL: {len(bad)} of {len(safe)} safe files are missing or damaged: {bad[:10]}")
print(f"round {sys.argv[3]}: Linux finds all {len(safe)} safe files")
