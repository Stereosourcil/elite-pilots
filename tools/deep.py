"""Deep analysis of one or more autotest logs (v1.27.2+, STRACK shells carry their shooter).

    py -3 tools\\deep.py <log> [<log> ...]

1. Where the allies' damage comes from: every hp drop of a friendly ship is put down to shells (a hit within the
   drop's 0.25 s window), a missile (MEND line with an hp loss) or other (fire, collision, splash).
2. Near shells (pass < 150) on allies (A) and on the AI-flown player (P), split by the shooter:
   distance and height of the shooter at firing, flight time, whether it was the ship's nearest enemy, whether the
   ally's ANTI rule was watching that very gun, the COURSE rule at firing, the ship's speed.
3. Hits per shooter rank (the enemy that hits most in each battle) and per number of enemies alive.
A hit = impact and pass < 50 (as rapport.py).
"""
import sys, re, math, collections
import shells

RE_COURSE = re.compile(r'COURSE t (\S+) \| (0x[0-9a-f]+) .*? rule (\S+)')
RE_ANTI = re.compile(r'ANTI (0x[0-9a-f]+) t (\S+) \| gun (0x[0-9a-f]+)')
RE_FIRES = re.compile(r'FIRES t (\S+) \|(.*)')
RE_MEND = re.compile(r'MEND [AP]([0-9a-f]+) t (\S+) (\S+).*hp (\S+) -> (\S+)')


def hit(r):
    return bool(r['impact'] and r['real'] < 50)


def pct(rows):
    n = len(rows)
    return f"{100 * sum(hit(r) for r in rows) / n:4.1f} % ({n:5d})" if n else '     -      '


def side_lines(path, starts):
    """Per (battle, ship): sorted [(t, rule)] and [(t, gun)], and missile hp losses [(t, loss)]."""
    course = collections.defaultdict(list)
    anti = collections.defaultdict(list)
    mend = collections.defaultdict(list)
    fires = collections.defaultdict(list)  # (b, '0x..') -> [(t, burning)] (1.27.4+ logs)
    burning = set()
    for l in open(path, encoding='utf-8', errors='replace'):
        if 'hf_elite_pilot' not in l and 'hf_behavior:' not in l:
            continue
        w = shells.secs(l[11:19])
        b = shells.battle_of(w, starts)
        m = RE_COURSE.search(l)
        if m:
            course[(b, m.group(2))].append((float(m.group(1)), m.group(3)))
            continue
        m = RE_ANTI.search(l)
        if m:
            anti[(b, m.group(1))].append((float(m.group(2)), m.group(3)))
            continue
        m = RE_FIRES.search(l)
        if m:
            t = float(m.group(1))
            now = {(b, '0x' + w[1:]) for w in m.group(2).split()}
            for k in burning | now:
                if (k in now) != (k in burning):
                    fires[k].append((t, k in now))
            burning = now
            continue
        m = RE_MEND.search(l)
        if m:
            try:
                a, c = float(m.group(4)), float(m.group(5))
            except ValueError:
                continue
            if c < a:
                mend[(b, '0x' + m.group(1))].append((float(m.group(2)), a - c))
    side_lines.fires = fires
    return course, anti, mend


def last_before(seq, t, horizon):
    best = None
    for tt, v in seq:
        if tt <= t and t - tt <= horizon:
            best = v
        elif tt > t:
            break
    return best


def analyse(paths):
    out = []
    for p in paths:
        frames, T, kinds, drops, rows = shells.analyse(p)
        starts = [shells.secs(l[11:19]) for l in open(p, encoding='utf-8', errors='replace') if 'ALLY battle start' in l]
        course, anti, mend = side_lines(p, starts)
        enemies = collections.defaultdict(list)
        for k in T:
            if kinds[k] == 'E':
                enemies[k[0]].append(k)

        def at(key, t):
            a = T.get(key)
            if a is None or t < a[0, 0] - 0.3 or t > a[-1, 0] + 0.3:
                return None
            import numpy as np
            i = min(max(int(np.searchsorted(a[:, 0], t)), 1), len(a) - 1)
            t0, t1 = a[i - 1, 0], a[i, 0]
            u = min(max((t - t0) / max(t1 - t0, 1e-6), 0), 1)
            return a[i - 1, 1:6] * (1 - u) + a[i, 1:6] * u

        for r in rows:
            if r['real'] >= 150:
                continue
            b, key = r['b'], (r['b'], r['ship'])
            r['log'] = p
            # firing time and place from the logged shooter: fly the first sample back until it meets the shooter
            sh = r.get('shooter') if r.get('shooter_logged') else None
            r['fire_t'] = r['dist'] = r['dy'] = None
            if sh:
                best = None
                for k in range(0, 251):
                    dt = -k * 0.02
                    x, y = shells.shell_at(r['sx0'], r['sy0'], r['svx'], r['svy'], dt)
                    e = at((b, sh), r['t0'] + dt)
                    if e is None:
                        continue
                    d = math.hypot(x - e[0], y - e[1])
                    if best is None or d < best[0]:
                        best = (d, dt)
                if best and best[0] < 120:
                    tf = r['t0'] + best[1]
                    e, s = at((b, sh), tf), at(key, tf)
                    if e is not None and s is not None:
                        r['fire_t'] = tf
                        r['dist'] = math.hypot(e[0] - s[0], e[1] - s[1])
                        r['dy'] = s[1] - e[1]  # > 0: the shooter is above the ship (y grows downward)
                        near = None
                        for ek in enemies[b]:
                            q = at(ek, tf)
                            if q is not None and q[4] > 0:
                                d = math.hypot(q[0] - s[0], q[1] - s[1])
                                if near is None or d < near[0]:
                                    near = (d, ek[1])
                        r['nearest'] = near is not None and near[1] == sh
                        # v1.27.3 loop: motion vs the line of fire at firing: |cos| of the ship's velocity with the
                        # shooter->ship direction (1 = flying along the line, 0 = across), and the speed then
                        ux, uy = (s[0] - e[0]) / max(r['dist'], 1), (s[1] - e[1]) / max(r['dist'], 1)
                        v = math.hypot(s[2], s[3])
                        r['radial'] = abs(s[2] * ux + s[3] * uy) / v if v > 20 else None
                        r['vfire'] = v
                        r['away'] = bool((s[2] * ux + s[3] * uy) > 0) if v > 20 else None  # moving away from the shooter
                        r['alive'] = sum(1 for ek in enemies[b] if (lambda q: q is not None and q[4] > 0)(at(ek, tf)))
            t_ref = r['fire_t'] if r['fire_t'] is not None else r['t0']
            r['rule'] = last_before(course.get(key, []), t_ref, 0.6) or '-'
            g = last_before(anti.get(key, []), t_ref, 1.0)
            r['anti_on_shooter'] = None if (g is None or not sh) else (g == sh)
            out.append(r)

        # damage sources
        src = collections.Counter()
        unseen = []
        hits_t = collections.defaultdict(list)
        for r in rows:
            if hit(r):
                hits_t[(r['b'], r['ship'])].append(r['t_real'])
        for key, ta, tb, d in drops:
            if kinds[key] != 'A':
                continue
            if any(ta - 0.15 <= t <= tb + 0.15 for t in hits_t[key]):
                src['shell'] += d
            # MEND's t is when the missile was first locked onto, up to ~3 s before it hits
            elif any(ta - 3.5 <= t <= tb + 0.3 for t, _ in mend.get(key, [])):
                src['missile'] += d
            else:
                # other: a ship (any side) within 160 u = collision; a shell passing within 150 u then = splash;
                # else fire (or something unseen)
                t = 0.5 * (ta + tb)
                me = at(key, t)
                bump = me is not None and any(
                    (lambda q: q is not None and math.hypot(q[0] - me[0], q[1] - me[1]) < 160)(at(k2, t))
                    for k2 in T if k2[0] == key[0] and k2 != key)
                splash = any(r['b'] == key[0] and r['ship'] == key[1] and r['real'] < 150 and r['t_real'] is not None
                             and ta - 0.15 <= r['t_real'] <= tb + 0.15 for r in rows)
                fl = side_lines.fires.get(key)
                if fl is not None or side_lines.fires:
                    on = last_before(fl or [], t, 1e9)
                    if on:
                        src['other: fire'] += d
                        continue
                src['other: collision' if bump else 'other: shell splash' if splash else 'other: fire / unseen'] += d
                if not bump and not splash:
                    unseen.append((key, ta, tb, d))
        # time and parts lost by distance to the nearest live enemy (per friendly kind)
        band = collections.defaultdict(lambda: [0.0, 0.0])  # (kind, band) -> [seconds, parts lost]
        edges = (0, 300, 450, 600, 750, 1000, 1300, 99999)
        for key, a in T.items():
            k = kinds[key]
            if k == 'E':
                continue
            for i in range(1, len(a)):
                dt = a[i, 0] - a[i - 1, 0]
                if not (0 < dt < 1.0) or a[i - 1, 5] <= 0:
                    continue
                t = a[i - 1, 0]
                near = min((math.hypot(q[0] - a[i - 1, 1], q[1] - a[i - 1, 2])
                            for q in (at(ek, t) for ek in enemies[key[0]]) if q is not None and q[4] > 0), default=None)
                if near is None:
                    continue
                bi = next(j for j in range(len(edges) - 1) if edges[j] <= near < edges[j + 1])
                band[(k, bi)][0] += dt
                band[(k, bi)][1] += max(0.0, a[i - 1, 5] - a[i, 5])
        out.append({'_src': src, 'log': p, '_ctx': (frames, T, kinds, course, anti), '_band': (band, edges), '_unseen': unseen})
    return out


def table(title, groups):
    print(f"\n{title}")
    for name, rs in groups:
        a = [r for r in rs if r['kind'] == 'A']
        pl = [r for r in rs if r['kind'] == 'P']
        print(f"  {name:28s} A {pct(a)}   P {pct(pl)}")


def main(paths):
    data = analyse(paths)
    src = collections.Counter()
    for d in data:
        if '_src' in d:
            src.update(d['_src'])
    rows = [d for d in data if '_src' not in d]
    band, edges = collections.defaultdict(lambda: [0.0, 0.0]), None
    for d in data:
        if '_band' in d:
            b_, edges = d['_band']
            for k, v in b_.items():
                band[k][0] += v[0]
                band[k][1] += v[1]
    if edges:
        print("\nDistance to the nearest enemy: share of time | parts lost per minute")
        for kind in ('A', 'P'):
            tot_t = sum(v[0] for (k, _), v in band.items() if k == kind) or 1
            cells = []
            for j in range(len(edges) - 1):
                t_, l_ = band.get((kind, j), [0, 0])
                cells.append(f"{edges[j]}-{edges[j + 1] if edges[j + 1] < 99999 else ''}: {100 * t_ / tot_t:4.1f} % | {60 * l_ / t_ if t_ > 5 else 0:4.1f}")
            print(f"  {kind}  " + '   '.join(cells))
    tot = sum(src.values()) or 1
    print("Allies' parts lost (% points summed), by source:")
    for k, v in src.most_common():
        print(f"  {k:34s} {v:7.0f}  ({100 * v / tot:4.1f} %)")
    logged = [r for r in rows if r.get('fire_t') is not None]
    print(f"\nnear shells {len(rows)}, with the logged shooter placed at firing {len(logged)}")
    table('All near shells', [('all', rows)])
    table('Shooter distance at firing', [(f'{lo}-{hi} u', [r for r in logged if lo <= r['dist'] < hi])
                                          for lo, hi in ((0, 450), (450, 750), (750, 1000), (1000, 1300), (1300, 9999))])
    table('Shooter height vs ship (dy > 0: shooter above)', [(f'{lo}..{hi}', [r for r in logged if lo <= r['dy'] < hi])
                                                         for lo, hi in ((-9999, -400), (-400, -150), (-150, 150), (150, 400), (400, 9999))])
    table('Flight time', [(f'{lo}-{hi} s', [r for r in logged if lo <= r['t_real'] - r['fire_t'] < hi])
                          for lo, hi in ((0, 0.6), (0.6, 1.0), (1.0, 1.5), (1.5, 2.5), (2.5, 99))])
    table('Shooter = nearest enemy?', [('nearest', [r for r in logged if r.get('nearest')]),
                                       ('another one', [r for r in logged if r.get('nearest') is False])])
    table('ANTI watching this shooter at firing?', [('yes', [r for r in rows if r['anti_on_shooter'] is True]),
                                                    ('another gun', [r for r in rows if r['anti_on_shooter'] is False]),
                                                    ('no ANTI line', [r for r in rows if r['anti_on_shooter'] is None])])
    table('Enemies alive at firing', [(f'{n}', [r for r in logged if r.get('alive') == n]) for n in range(1, 6)])
    table('Motion vs the line of fire at firing (|cos|, speed > 20)', [(f'{lo:.1f}-{hi:.1f}', [r for r in logged if r.get('radial') is not None and lo <= r['radial'] < hi]) for lo, hi in ((0, 0.3), (0.3, 0.6), (0.6, 0.85), (0.85, 1.01))] + [('speed <= 20', [r for r in logged if r.get('radial') is None and r.get('vfire') is not None])])
    near = [r for r in logged if r['dist'] < 750]
    table('  same, shooter < 750 u', [(f'{lo:.1f}-{hi:.1f}', [r for r in near if r.get('radial') is not None and lo <= r['radial'] < hi]) for lo, hi in ((0, 0.3), (0.3, 0.6), (0.6, 0.85), (0.85, 1.01))])
    table('  along the line (|cos| >= 0.6): away from / toward the shooter', [('away', [r for r in logged if (r.get('radial') or 0) >= 0.6 and r.get('away')]), ('toward', [r for r in logged if (r.get('radial') or 0) >= 0.6 and r.get('away') is False])])
    table('Ship speed at first sight', [(f'{lo}-{hi} u/s', [r for r in rows if lo <= r['speed'] < hi])
                                        for lo, hi in ((0, 50), (50, 100), (100, 150), (150, 200), (200, 9999))])
    rules = collections.Counter(r['rule'] for r in rows if r['kind'] == 'A')
    table('COURSE rule at firing (allies, top 10)', [(k, [r for r in rows if r['rule'] == k]) for k, _ in rules.most_common(10)])
    # who hits: per battle, the shooters ranked by hits on allies
    per = collections.defaultdict(collections.Counter)
    for r in rows:
        if r['kind'] == 'A' and hit(r) and r.get('shooter_logged'):
            per[(r['log'], r['b'])][r['shooter']] += 1
    tops = [c.most_common(1)[0][1] / sum(c.values()) for c in per.values() if sum(c.values()) >= 3]
    if tops:
        print(f"\nShare of an ally's shell hits from the battle's top shooter: {100 * sum(tops) / len(tops):.0f} % "
              f"(battles with >= 3 hits: {len(tops)})")


if __name__ == '__main__':
    main(sys.argv[1:])
