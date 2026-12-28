#!/usr/bin/env python3
"""Write src/icons.blood from Microsoft's Fluent System Icons.
Usage: apps/installer/screens/icons.py FOLDER, where FOLDER holds the .svg files of the npm package @fluentui/svg-icons."""
import math, pathlib, re, sys

VERSION = '1.1.348'
ICONS = [('CLOCK', 'history', 24), ('LOCK', 'lock_closed', 24), ('LOCK_SMALL', 'lock_closed', 16),
         ('FREE', 'square_hint', 24), ('FREE_SMALL', 'square_hint', 16), ('FIX', 'wrench', 24),
         ('FOLDER', 'folder', 24), ('DISK', 'hard_drive', 24), ('CHEVRON', 'chevron_right', 20),
         ('TICK', 'checkmark', 20), ('DELETE', 'delete', 20), ('UNDO', 'arrow_undo', 20),
         ('REFRESH', 'arrow_sync', 20), ('STICK', 'usb_stick', 20), ('DOWN', 'chevron_down', 16)]


def arc(x1, y1, rx, ry, turn, large, sweep, x2, y2):
    """An SVG arc as Bezier curves, from the conversion in the SVG specification."""
    if (x1, y1) == (x2, y2): return []
    t = math.radians(turn); c, s = math.cos(t), math.sin(t)
    dx, dy = (x1 - x2) / 2, (y1 - y2) / 2
    px, py = c * dx + s * dy, c * dy - s * dx
    grow = math.sqrt(max(1, (px / rx) ** 2 + (py / ry) ** 2)); rx *= grow; ry *= grow
    k = max(0, (rx * ry) ** 2 - (rx * py) ** 2 - (ry * px) ** 2) / ((rx * py) ** 2 + (ry * px) ** 2)
    k = math.sqrt(k) * (-1 if large == sweep else 1)
    ox, oy = k * rx * py / ry, -k * ry * px / rx
    cx, cy = c * ox - s * oy + (x1 + x2) / 2, s * ox + c * oy + (y1 + y2) / 2
    a = math.atan2((py - oy) / ry, (px - ox) / rx)
    d = math.atan2((-py - oy) / ry, (-px - ox) / rx) - a
    if sweep and d < 0: d += 2 * math.pi
    if not sweep and d > 0: d -= 2 * math.pi
    n = max(1, math.ceil(abs(d) / (math.pi / 2) - 1e-6)); d /= n; h = 4 / 3 * math.tan(d / 4)
    at = lambda u, v: (cx + c * rx * u - s * ry * v, cy + s * rx * u + c * ry * v)
    out = []
    for i in range(n):
        p, q = a + i * d, a + (i + 1) * d
        out.append((*at(math.cos(p) - h * math.sin(p), math.sin(p) + h * math.cos(p)),
                    *at(math.cos(q) + h * math.sin(q), math.sin(q) - h * math.cos(q)), *at(math.cos(q), math.sin(q))))
    return out


def shape(d):
    """0 x y starts a line, 1 x y goes on, 2 and three points is a curve, 3 closes."""
    s, i, out = d, 0, []
    x = y = sx = sy = 0.0; ctrl = None; cmd = ''
    def num(flag=False):
        nonlocal i
        m = re.compile(r'[\s,]*([01])' if flag else r'[\s,]*([-+]?(?:\d+\.?\d*|\.\d+)(?:e[-+]?\d+)?)').match(s, i)
        i = m.end(); return float(m[1])
    while m := re.compile(r'[\s,]*(\S)').match(s, i):
        if m[1].isalpha(): cmd = m[1]; i = m.end()
        elif cmd in 'Mm': cmd = 'L' if cmd == 'M' else 'l'
        up = cmd.upper(); bx, by = (x, y) if cmd.islower() else (0.0, 0.0); old, ctrl = ctrl, None
        if up == 'Z': out.append(3); x, y = sx, sy; continue
        if up == 'H': x = bx + num(); out += [1, x, y]
        elif up == 'V': y = by + num(); out += [1, x, y]
        elif up in 'ML':
            x, y = bx + num(), by + num(); out += [0 if up == 'M' else 1, x, y]
            if up == 'M': sx, sy = x, y
        elif up == 'A':
            rx, ry, turn, large, sweep = num(), num(), num(), num(True), num(True); nx, ny = bx + num(), by + num()
            for c in arc(x, y, rx, ry, turn, large, sweep, nx, ny): out += [2, *c]
            x, y = nx, ny
        elif up in 'CS':
            if up == 'C': a = (bx + num(), by + num())
            else: a = (2 * x - old[1], 2 * y - old[2]) if old and old[0] == 'C' else (x, y)
            b = (bx + num(), by + num()); x, y = bx + num(), by + num(); out += [2, *a, *b, x, y]; ctrl = ('C', *b)
        elif up in 'QT':
            if up == 'Q': q = (bx + num(), by + num())
            else: q = (2 * x - old[1], 2 * y - old[2]) if old and old[0] == 'Q' else (x, y)
            nx, ny = bx + num(), by + num()
            out += [2, x + (q[0] - x) * 2 / 3, y + (q[1] - y) * 2 / 3, nx + (q[0] - nx) * 2 / 3, ny + (q[1] - ny) * 2 / 3, nx, ny]
            x, y = nx, ny; ctrl = ('Q', *q)
        else: raise SystemExit(f'unknown path command {cmd}')
    return out


folder = pathlib.Path(sys.argv[1])
text = f'''/// Fluent System Icons {VERSION}, Copyright (c) Microsoft Corporation, MIT license.
/// Written by icons.py. The first number is the width of the square the icon is drawn in.
namespace stick

'''
for name, icon, size in ICONS:
    svg = (folder / f'{icon}_{size}_regular.svg').read_text()
    ops = [size] + [n for d in re.findall(r' d="([^"]*)"', svg) for n in shape(d)]
    body = ', '.join(f'{round(n, 3) + 0.0:.3f}'.rstrip('0') + ('0' if round(n, 3) == int(round(n, 3)) else '') for n in ops)
    text += f'const {name}: [f32; {len(ops)}] = [{body}]\n'
(pathlib.Path(__file__).parent / 'src/icons.blood').write_text(text)
