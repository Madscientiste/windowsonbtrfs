#!/usr/bin/env python3
"""Draws the speed of btrfs against NTFS, one picture for each computer in results.toml. Usage: chart.py [FOLDER]"""
import pathlib
import sys
import tomllib
from html import escape

HERE = pathlib.Path(__file__).resolve().parent
FOLDER = pathlib.Path(sys.argv[1]) if len(sys.argv) > 1 else HERE.parents[1] / "docs/images"
LEFT, TOP, ROW, BAR, WIDTH = 230, 104, 34, 18, 760
FULL = 3.0  # the end of the axis, the same in each picture: 3 times as fast as NTFS


def percent(name, ntfs, btrfs):
    return 100 * (ntfs / btrfs if "(s)" in name else btrfs / ntfs)


def draw(computer):
    rows = [(name.rsplit(" (", 1)[0], percent(name, *values)) for name, values in computer["results"].items()]
    scale = (WIDTH - LEFT - 70) / FULL / 100
    bottom = TOP + ROW * len(rows)
    line = LEFT + 100 * scale
    out = [
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {WIDTH} {bottom + 20}" font-family="Segoe UI, Helvetica, Arial, sans-serif" font-size="14" fill="#191919">',
        f'<rect width="{WIDTH}" height="{bottom + 20}" rx="8" fill="#ffffff"/>',
        f'<text x="24" y="34" font-size="19" font-weight="600">{escape(computer["title"])}</text>',
        f'<text x="24" y="56" fill="#666666">{escape(computer["subtitle"])}</text>',
        f'<text x="{line}" y="{TOP - 12}" text-anchor="middle" fill="#666666">As fast as NTFS: 100 %</text>',
    ]
    numbers = []
    for n, (name, value) in enumerate(rows):
        y = TOP + ROW * n + (ROW - BAR) / 2
        end = LEFT + value * scale
        out += [
            f'<text x="{LEFT - 12}" y="{y + 14}" text-anchor="end">{escape(name)}</text>',
            f'<path d="M{LEFT} {y}H{end - 4:.1f}q4 0 4 4v{BAR - 8}q0 4 -4 4H{LEFT}z" fill="#257de0"/>',
        ]
        numbers.append(f'<text x="{end + 8:.1f}" y="{y + 14}" font-weight="600" stroke="#ffffff" stroke-width="5" paint-order="stroke">{value:.0f} %</text>')
    out += [
        f'<path d="M{LEFT} {TOP}V{bottom}" stroke="#c8c8c8"/>',
        f'<path d="M{line} {TOP - 4}V{bottom}" stroke="#666666" stroke-width="1.5" stroke-dasharray="6 4"/>',
        *numbers,
        "</svg>",
    ]
    return "\n".join(out) + "\n"


for key, computer in tomllib.loads((HERE / "results.toml").read_text()).items():
    (FOLDER / f"speed-{key}.svg").write_text(draw(computer))
