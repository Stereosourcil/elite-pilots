"""Enemy shells near friendly ships, from hf_behavior's STRACK lines (one line per 0.25 s of battle).

For every friendly ship (P = player, A = ally) and every enemy shell seen near it:
  - the shell's path as the game flies it (damping 0.05/s, gravity 9.82 down, y grows downward);
  - the pass distance against the ship's real path (interpolated between frames): `real`;
  - whether the shell ended there (`impact`): closest approach after its last sample, gone the next frame;
  - its flight time since it left an enemy ship (`fly`, None when no shooter found within 3 s);
  - the ship's velocity at several moments: `vo` (1.25 s before firing = when the gun aimed), `vo05`, `vo25`,
    `vf` (at firing), `vn` (mid-flight), `vi` (at the closest approach).
A hit = impact and real < 50. "Near" = real < 150.
Used by rapport.py; can also be run alone: python shells.py <log> [<log> ...] > rows.json
"""

import re, sys, math, json, collections
import numpy as np

DAMP, G = 0.05, 9.82


def shell_at(x, y, vx, vy, t):
    f = (1 - math.exp(-DAMP * t)) / DAMP
    g = G / DAMP * (t - f)
    return x + vx * f, y + vy * f + g


def shell_vel(vx, vy, t):
    e = math.exp(-DAMP * t)
    return vx * e, vy * e + G / DAMP * (1 - e)


def secs(w):
    h, m, s = w.split(':')
    return int(h) * 3600 + int(m) * 60 + int(s)


RE = re.compile(r'STRACK t (\S+) \| ships(.*?) \| shells(.*)$')


def load(path):
    frames = []
    battles = []  # wall starts from hf_ally
    for l in open(path, encoding='utf-8', errors='replace'):
        if 'ALLY battle start' in l:
            battles.append(secs(l[11:19]))
        if 'STRACK' not in l:
            continue
        m = RE.search(l)
        if not m:
            continue
        ships = []
        for tok in m.group(2).split():
            p = tok[1:].split(',')
            ships.append((tok[0], '0x' + p[0], float(p[1]), float(p[2]), float(p[3]), float(p[4]), float(p[5])))
        # x, y, vx, vy (floats), then (v1.27.2 logs) the ship that fired it as '0x..' or None
        shells = []
        for tok in m.group(3).split():
            p = tok.split(',')
            owner = '0x' + p[4] if len(p) > 4 and p[4] not in ('', '0') else None
            shells.append(tuple(float(v) for v in p[:4]) + (owner,))
        frames.append({'t': float(m.group(1)), 'w': secs(l[11:19]), 'ships': ships, 'shells': shells})
    return frames, battles


def battle_of(w, starts):
    b = 0
    for i, s in enumerate(starts):
        if w >= s:
            b = i + 1
    return b


def analyse(path):
    frames, starts = load(path)
    # ship tracks per battle
    tracks = collections.defaultdict(list)  # (battle, id) -> [(t, x, y, vx, vy, hp, kind)]
    for f in frames:
        b = battle_of(f['w'], starts)
        f['b'] = b
        for k, i, x, y, vx, vy, hp in f['ships']:
            tracks[(b, i)].append((f['t'], x, y, vx, vy, hp, k))
    T = {key: np.array([r[:6] for r in v]) for key, v in tracks.items()}
    kinds = {key: collections.Counter(r[6] for r in v).most_common(1)[0][0] for key, v in tracks.items()}

    def ship_at(key, t):
        a = T[key]
        if t < a[0, 0] - 0.3 or t > a[-1, 0] + 0.3:
            return None
        i = np.searchsorted(a[:, 0], t)
        if i <= 0:
            return a[0, 1:5]
        if i >= len(a):
            return a[-1, 1:5]
        t0, t1 = a[i - 1, 0], a[i, 0]
        if t1 - t0 > 1.0:
            return a[i - 1, 1:5] if t - t0 < t1 - t else a[i, 1:5]
        u = (t - t0) / max(t1 - t0, 1e-6)
        return a[i - 1, 1:5] * (1 - u) + a[i, 1:5] * u

    def vel_at(key, t):
        p = ship_at(key, t)
        return None if p is None else [float(p[2]), float(p[3])]

    # link shells across frames
    shell_tracks = []
    active = []
    for fi, f in enumerate(frames):
        used = set()
        nxt = []
        for tr in active:
            lf, s = tr[-1]
            if frames[lf]['b'] != f['b']:
                shell_tracks.append(tr)
                continue
            dt = f['t'] - frames[lf]['t']
            if dt <= 0 or dt > 0.6:
                shell_tracks.append(tr)
                continue
            px, py = shell_at(s[0], s[1], s[2], s[3], dt)
            best = None
            for j, c in enumerate(f['shells']):
                if j in used:
                    continue
                d = math.hypot(c[0] - px, c[1] - py)
                if d < 60 and (best is None or d < best[0]):
                    best = (d, j)
            if best:
                used.add(best[1])
                tr.append((fi, f['shells'][best[1]]))
                nxt.append(tr)
            else:
                shell_tracks.append(tr)
        for j, c in enumerate(f['shells']):
            if j not in used:
                nxt.append([(fi, c)])
        active = nxt
    shell_tracks += active

    # hp drops per friendly ship
    drops = []
    for key, a in T.items():
        if kinds[key] == 'E':
            continue
        for i in range(1, len(a)):
            d = a[i - 1, 5] - a[i, 5]
            if d >= 0.5 and a[i, 0] - a[i - 1, 0] < 1.0:
                drops.append((key, a[i - 1, 0], a[i, 0], d))

    # for each shell track and each friendly ship of its battle: pass distances
    friends = [k for k in T if kinds[k] != 'E']
    enemies_of = collections.defaultdict(list)
    for k in T:
        enemies_of[k[0]].append(k)
    rows = []
    last_frame_of_battle = {}
    for fi, f in enumerate(frames):
        last_frame_of_battle[f['b']] = fi
    for tr in shell_tracks:
        fi0, s0 = tr[0]
        fiL, sL = tr[-1]
        b = frames[fi0]['b']
        t0, tL = frames[fi0]['t'], frames[fiL]['t']
        ended = fiL < last_frame_of_battle[b]  # the next frame of the battle exists and no longer has it
        tr_info = {}
        for key in friends:
            if key[0] != b:
                continue
            # real pass over the whole track: each sample flown until the next one (the last one up to 1.2 s)
            best_real, t_real, seg = 1e9, None, None
            for i, (fi, s) in enumerate(tr):
                ti = frames[fi]['t']
                span = (frames[tr[i + 1][0]]['t'] - ti) if i + 1 < len(tr) else 1.2
                for k in range(0, int(span / 0.02) + 1):
                    dt = k * 0.02
                    sp = ship_at(key, ti + dt)
                    if sp is None:
                        continue
                    x, y = shell_at(s[0], s[1], s[2], s[3], dt)
                    d = math.hypot(x - sp[0], y - sp[1])
                    if d < best_real:
                        best_real, t_real, seg = d, ti + dt, i
            if best_real > 400:
                continue
            # impact: the closest approach comes after the last sample, within 0.3 s, and the shell is gone next frame
            impact = ended and seg == len(tr) - 1 and t_real - tL <= 0.3
            # first sight: pass if the ship had gone on at its velocity, and the time to it
            sp0 = ship_at(key, t0)
            if sp0 is None:
                continue
            best_on, t_on = 1e9, None
            for k in range(0, 151):
                dt = k * 0.02
                x, y = shell_at(s0[0], s0[1], s0[2], s0[3], dt)
                d = math.hypot(x - (sp0[0] + sp0[2] * dt), y - (sp0[1] + sp0[3] * dt))
                if d < best_on:
                    best_on, t_on = d, dt
            # the mod's shells_in test at each sample: ship standing still, shell in a straight line, horizon 2.5 s
            seen = []
            for fi, s in tr:
                sp = ship_at(key, frames[fi]['t'])
                if sp is None:
                    continue
                rx, ry = sp[0] - s[0], sp[1] - s[1]
                v2 = s[2] ** 2 + s[3] ** 2
                tc = (rx * s[2] + ry * s[3]) / v2 if v2 > 1 else -1
                seen.append(math.hypot(rx - s[2] * tc, ry - s[3] * tc) if 0 < tc < 2.5 else 1e9)
            # time since it was fired: the shell flown backward until it meets an enemy ship (within 80 u), up to 3 s
            if True:
                fly, shooter = None, None
                for k in range(0, 151):
                    dt = -k * 0.02
                    x, y = shell_at(s0[0], s0[1], s0[2], s0[3], dt)
                    for ek in enemies_of.get(b, []):
                        if ek == key:
                            continue
                        ep = ship_at(ek, t0 + dt)
                        if ep is not None and math.hypot(x - ep[0], y - ep[1]) < 80:
                            fly, shooter = -dt, ek[1]
                            break
                    if fly is not None:
                        break
                # v1.27.2 logs name the shooter: it replaces the guess (the flight time stays the guess)
                logged = next((x[1][4] for x in tr if x[1][4]), None)
                tr_info['fly'], tr_info['shooter'] = fly, logged or shooter
                tr_info['shooter_logged'] = logged is not None
            rows.append({'b': b, 'ship': key[1], 'kind': kinds[key], 't0': t0, 'tL': tL, 'real': best_real, 't_real': t_real,
                         'fly': tr_info['fly'], 'shooter': tr_info['shooter'], 'shooter_logged': tr_info['shooter_logged'],
                         'vf': vel_at(key, t0 - (tr_info['fly'] or 0)), 'vo': vel_at(key, t0 - (tr_info['fly'] or 0) - 1.25),
                         'vo05': vel_at(key, t0 - (tr_info['fly'] or 0) - 0.5), 'vo25': vel_at(key, t0 - (tr_info['fly'] or 0) - 2.5),
                         'vn': vel_at(key, t0 - (tr_info['fly'] or 0) + 0.5 * ((tr_info['fly'] or 0) + max(0.0, t_real - t0))),
                         'vi': vel_at(key, t_real),
                         'impact': impact, 'on': best_on, 't_on': t_on, 'still0': seen[0] if seen else 1e9,
                         'still_min': min(seen) if seen else 1e9, 'speed': math.hypot(sp0[2], sp0[3]),
                         'vx': float(sp0[2]), 'vy': float(sp0[3]), 'svx': s0[2], 'svy': s0[3],
                         'sx0': s0[0], 'sy0': s0[1], 'shx': float(sp0[0]), 'shy': float(sp0[1]),
                         'shell_speed': math.hypot(s0[2], s0[3]), 'n': len(tr)})
    return frames, T, kinds, drops, rows


if __name__ == '__main__':
    out = {}
    for p in sys.argv[1:]:
        frames, T, kinds, drops, rows = analyse(p)
        out[p] = {'drops': [(k[0], k[1], a, b, d) for (k, a, b, d) in drops], 'rows': rows,
                  'kinds': {f'{k[0]}|{k[1]}': v for k, v in kinds.items()}}
        print(p, 'frames', len(frames), 'drops', len(drops), 'rows', len(rows), file=sys.stderr)
    json.dump(out, sys.stdout)
