#!/usr/bin/env python3
"""Turns certificates (PEM) into the C++ table of what the boot loader trusts.

Usage: embed.py CERT.pem... >sigkeys.cpp
"""
import base64
import re
import sys

certs = []
for path in sys.argv[1:]:
    with open(path) as f:
        found = re.findall(r"-----BEGIN CERTIFICATE-----(.*?)-----END CERTIFICATE-----", f.read(), re.S)
    if len(found) != 1:
        sys.exit(f"{path}: expected one certificate, found {len(found)}")
    certs.append((path, base64.b64decode(found[0])))

print('#include "signatures/sigcheck.h"\n')
for i, (path, der) in enumerate(certs):
    print(f"// {path.rsplit('/', 1)[-1]}")
    print(f"static const uint8_t root{i}[] = {{{', '.join(str(b) for b in der)}}};")
rows = ", ".join(f"{{root{i}, sizeof(root{i})}}" for i in range(len(certs)))
print(f"\nextern const sig_cert sig_roots[] = {{{rows}}};")
print(f"extern const size_t sig_root_count = {len(certs)};")
