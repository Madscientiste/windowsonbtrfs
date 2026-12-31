#!/usr/bin/env python3
"""Makes a driver that gives an error as soon as Windows starts it. Usage: break.py IN.sys OUT.sys"""
import struct, sys

data = bytearray(open(sys.argv[1], 'rb').read())
pe = struct.unpack_from('<I', data, 60)[0]
sections, optional = struct.unpack_from('<H', data, pe + 6)[0], struct.unpack_from('<H', data, pe + 20)[0]
entry = struct.unpack_from('<I', data, pe + 40)[0]
for n in range(sections):
    size, start, _, at = struct.unpack_from('<4I', data, pe + 24 + optional + 40 * n + 8)
    if start <= entry < start + size:
        # mov eax, 0xC0000001; ret
        struct.pack_into('6s', data, at + entry - start, b'\xb8\x01\x00\x00\xc0\xc3')
        open(sys.argv[2], 'wb').write(data)
        break
else:
    sys.exit('the driver has no start')
