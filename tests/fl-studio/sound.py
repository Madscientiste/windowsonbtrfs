#!/usr/bin/env python3
# Checks the recording of what Windows played: sound.py FILE.wav SECONDS. It needs that many seconds with music.
# Prints the breaks too: 5 ms or more of silence between loud parts. A busy computer makes some.
import array, sys

RATE = 44100
with open(sys.argv[1], 'rb') as f:
    f.seek(44)  # QEMU only fills in the header when it stops
    raw = f.read()
samples = array.array('h', raw[:len(raw) // 4 * 4])[::2]
seconds = [samples[i:i + RATE] for i in range(0, len(samples) - RATE, RATE)]
loud = [s for s in seconds if (sum(x * x for x in s[::7]) / len(s[::7])) ** 0.5 > 200]
breaks = 0
for second in loud:
    silent = 0
    for x in second:
        silent = silent + 1 if x == 0 else 0
        breaks += silent == RATE // 200
print(f'{len(loud)} seconds of music, {breaks} breaks')
sys.exit(len(loud) < int(sys.argv[2]))
