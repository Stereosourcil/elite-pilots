"""Missiles on friendly ships, allies (A) against the player (P): which ones hit, and what the ship was doing.

    py -3 tools/missiles.py <log> [<log> ...]

MTRACK lines (every enemy missile flying at a friendly ship, ~4 per second) are linked into tracks (same target, the
next point near the predicted one). A track hits when its target loses parts between 0.3 s before and 0.8 s after
its last point with the missile then within 150 u of it, or when hf_ally reports it destroyed then (30/12: a ship
killed at once leaves the STRACK lines at full health, and its missiles counted as dodged). Ships come from the STRACK lines (shells.py).
"""
import collections
import math
import re
import sys

import numpy as np

import shells

RE_M = re.compile(r'MTRACK t (\S+) m \d+ x (\S+) y (\S+) v (\S+) (\S+) target (0x[0-9a-f]+) at (\S+) (\S+) r (\S+)')
RE_COURSE = re.compile(r'COURSE t (\S+) \| (0x[0-9a-f]+) .*? rule (\S+)')
RE_T = re.compile(r'STRACK t (\S+) \|')
RE_LOST = re.compile(r'ALLY lost: c=(0x[0-9a-f]+) destroyed')
RE_SPRINT = re.compile(r'SPRINT (0x[0-9a-f]+) t (\S+) (\S+) \| (\S+) s asked(, cut \((\w[\w ]*)\))?')


def load(path, starts):
    pts = collections.defaultdict(list)  # (b, target) -> [(t, x, y, vx, vy, tx, ty)]
    course = collections.defaultdict(list)
    sprints = collections.defaultdict(list)
    for l in open(path, encoding='utf-8', errors='replace'):
        if 'hf_elite_pilot' not in l:
            continue
        b = shells.battle_of(shells.secs(l[11:19]), starts)
        m = RE_M.search(l)
        if m:
            t, x, y, vx, vy = (float(m.group(i)) for i in range(1, 6))
            pts[(b, m.group(6))].append((t, x, y, vx, vy, float(m.group(7)), float(m.group(8))))
            continue
        m = RE_COURSE.search(l)
        if m:
            course[(b, m.group(2))].append((float(m.group(1)), m.group(3)))
            continue
        m = RE_SPRINT.search(l)
        if m:
            t0 = float(m.group(2))
            sprints[(b, m.group(1))].append((t0, t0 + float(m.group(4)), m.group(3), m.group(6)))
    return pts, course, sprints


def destroyed(path, starts):
    """(battle, ship) -> battle time of hf_ally's "ALLY lost: c=0x.. destroyed" line."""
    out, t = {}, None
    for l in open(path, encoding='utf-8', errors='replace'):
        m = RE_T.search(l)
        if m:
            t = float(m.group(1))
            continue
        m = RE_LOST.search(l)
        if m and t is not None:
            out[(shells.battle_of(shells.secs(l[11:19]), starts), m.group(1))] = t
    return out


def link(points):
    """One target's MTRACK points (time order) -> missile tracks."""
    tracks = []
    open_ = []
    for p in sorted(points):
        best, bd = None, 90.0
        for tr in open_:
            q = tr[-1]
            dt = p[0] - q[0]
            if dt <= 0 or dt > 0.6:
                continue
            d = math.hypot(q[1] + q[3] * dt - p[1], q[2] + q[4] * dt - p[2])
            if d < bd:
                best, bd = tr, d
        if best is None:
            best = []
            tracks.append(best)
            open_.append(best)
        best.append(p)
        open_ = [tr for tr in open_ if p[0] - tr[-1][0] <= 0.6]
    return tracks


def last_before(seq, t, horizon):
    best = None
    for tt, v in seq:
        if tt <= t and t - tt <= horizon:
            best = v
        elif tt > t:
            break
    return best


def analyse(path):
    frames, T, kinds, drops, rows = shells.analyse(path)
    starts = [shells.secs(l[11:19]) for l in open(path, encoding='utf-8', errors='replace') if 'ALLY battle start' in l]
    pts, course, sprints = load(path, starts)
    dead = destroyed(path, starts)

    def ship(key, t):
        a = T.get(key)
        if a is None or t < a[0, 0] - 0.3 or t > a[-1, 0] + 0.3:
            return None
        i = int(np.clip(np.searchsorted(a[:, 0], t), 1, len(a) - 1))
        t0, t1 = a[i - 1, 0], a[i, 0]
        u = 0.0 if t1 - t0 < 1e-6 else min(max((t - t0) / (t1 - t0), 0.0), 1.0)
        return a[i - 1, 1:6] * (1 - u) + a[i, 1:6] * u

    out = []
    for key, p in pts.items():
        k = kinds.get(key)
        if k not in ('A', 'P'):
            continue
        for tr in link(p):
            if len(tr) < 3:
                continue
            te = tr[-1][0]
            s_end = ship(key, te)
            if s_end is None:
                continue
            d_end = math.hypot(tr[-1][1] - s_end[0], tr[-1][2] - s_end[1])
            before, after = ship(key, te - 0.3), ship(key, te + 0.8)
            loss = 0.0 if before is None or after is None else max(0.0, before[4] - after[4])
            killed = d_end < 150 and key in dead and -0.3 <= dead[key] - te <= 0.8
            if killed and before is not None:
                loss = before[4]
            hit = killed or (loss > 0 and d_end < 150)
            r = {'k': k, 'key': key, 'hit': hit, 'loss': loss if hit else 0.0, 'te': te, 'n': len(tr),
                 'd0': math.hypot(tr[0][1] - tr[0][5], tr[0][2] - tr[0][6])}
            # the ship and the missile about 1.5 s and 0.75 s before the end
            for tag, back in (('15', 1.5), ('07', 0.75)):
                q = min(tr, key=lambda z: abs(z[0] - (te - back)))
                s = ship(key, q[0])
                if s is None:
                    continue
                dx, dy = s[0] - q[1], s[1] - q[2]
                d = math.hypot(dx, dy)
                ux, uy = dx / max(d, 1), dy / max(d, 1)
                r['dist' + tag] = d
                r['speed' + tag] = math.hypot(s[2], s[3])
                # ship velocity across the missile's line of sight (abs), and along it (+ = away from the missile)
                r['across' + tag] = abs(-s[2] * uy + s[3] * ux)
                r['away' + tag] = s[2] * ux + s[3] * uy
                r['rule' + tag] = last_before(course.get(key, []), q[0], 0.6) or '-'
                r['y' + tag] = s[1]
            # how much the ship turned and slowed from 1.5 s to 0.4 s before the end
            v0, v1 = ship(key, te - 1.5), ship(key, te - 0.4)
            if v0 is not None and v1 is not None:
                s0, s1 = math.hypot(v0[2], v0[3]), math.hypot(v1[2], v1[3])
                if s0 > 20 and s1 > 20:
                    c = (v0[2] * v1[2] + v0[3] * v1[3]) / (s0 * s1)
                    r['turn'] = math.degrees(math.acos(max(-1.0, min(1.0, c))))
                r['dv'] = s1 - s0
            # the missiles flying at the same ship at the end
            r['salvo'] = sum(1 for tr2 in link(p) if tr2 is not tr and tr2[0][0] <= te <= tr2[-1][0] + 0.3)
            sp = [x for x in sprints.get((key[0], key[1]), []) if x[0] - 0.3 <= te - 1.0 <= x[1] + 0.3]
            r['sprint'] = 'none' if not sp else ('cut ' + sp[-1][3] if sp[-1][3] else 'on')
            out.append(r)
    return out


def pct(rs):
    n = len(rs)
    return f"{100 * sum(r['hit'] for r in rs) / n:4.1f} % ({n:4d})" if n else '      -      '


def table(title, rows, field, edges):
    print(title)
    for lo, hi in zip(edges, edges[1:]):
        sel = [r for r in rows if field in r and lo <= r[field] < hi]
        print(f"  {lo:>5}-{hi:<6}  A {pct([r for r in sel if r['k'] == 'A'])}   P {pct([r for r in sel if r['k'] == 'P'])}")


def cat(title, rows, field, top=8):
    print(title)
    c = collections.Counter(r.get(field, '-') for r in rows if r['k'] == 'A')
    for v, _ in c.most_common(top):
        sel = [r for r in rows if r.get(field, '-') == v]
        print(f"  {v:14}  A {pct([r for r in sel if r['k'] == 'A'])}   P {pct([r for r in sel if r['k'] == 'P'])}")


def main():
    rows = []
    for p in sys.argv[1:]:
        rows += analyse(p)
    A = [r for r in rows if r['k'] == 'A']
    P = [r for r in rows if r['k'] == 'P']
    print(f"missile tracks: A {pct(A)}  P {pct(P)}")
    print(f"parts lost per hit: A {np.mean([r['loss'] for r in A if r['hit']] or [0]):.1f}  P {np.mean([r['loss'] for r in P if r['hit']] or [0]):.1f}")
    table('ship speed 1.5 s before the end', rows, 'speed15', (0, 50, 100, 150, 200, 999))
    table('ship speed 0.75 s before', rows, 'speed07', (0, 50, 100, 150, 200, 999))
    table('speed across the line of sight 0.75 s before', rows, 'across07', (0, 40, 80, 120, 170, 999))
    table('speed away from the missile 0.75 s before (- = toward it)', rows, 'away07', (-999, -50, 0, 50, 100, 999))
    table('missile distance 1.5 s before', rows, 'dist15', (0, 200, 300, 400, 600, 9999))
    table('ship height 0.75 s before (y)', rows, 'y07', (-9999, -1500, -1000, -600, -300, 9999))
    table('other missiles on the same ship', rows, 'salvo', (0, 1, 2, 4, 99))
    near = [r for r in rows if r.get('dist15', 9e9) < 600]
    table('missile within 600 u at -1.5 s: turn of the velocity from -1.5 s to -0.4 s (deg)', near, 'turn', (0, 20, 45, 90, 135, 181))
    table('  same: speed change (u/s)', near, 'dv', (-999, -80, -40, 0, 40, 999))
    cat('COURSE rule 0.75 s before', rows, 'rule07')
    cat('sprint 1 s before the end', rows, 'sprint')


if __name__ == '__main__':
    main()
