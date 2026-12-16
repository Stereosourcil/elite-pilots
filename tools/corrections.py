"""Read Stereosourcil's corrections from the simulator (tab 4) and compare them with what the mod did.

Usage: py -3 tools\\corrections.py [log or corrections .json ...]
With no argument: every file in Modloader\\logs\\corrections.

For each correction: the moment, the ally, the rule that decided the mod's course (COURSE line, v1.13.0+),
the angle between the mod's course and Stereosourcil's, then what really happened in the next 3 s (direction the
ally actually took, hp lost, shells within 400 u). At the end: the rules Stereosourcil corrects most and the
mean angle gap per rule.
"""
import json, math, pathlib, re, sys
from collections import defaultdict

LOGS = pathlib.Path(r'E:\SteamLibrary\steamapps\common\HighFleet\Modloader\logs')
RE_ST = re.compile(r'STRACK t (\S+) \| ships(.*?) \| shells(.*)$')


def ang(ax, ay, bx, by):
    return abs(math.degrees(math.atan2(ax * by - ay * bx, ax * bx + ay * by)))


def track(log, ally, t0, t1):
    """STRACK samples (t, x, y, vx, vy, hp, near shells) of one ship between t0 and t1."""
    key = ally[2:].lower()
    out = []
    for l in open(log, encoding='utf-8', errors='replace'):
        if 'STRACK' not in l or key not in l:
            continue
        m = RE_ST.search(l)
        if not m:
            continue
        t = float(m.group(1))
        if t < t0 or t > t1:
            continue
        for s in m.group(2).split():
            p = s[1:].split(',')
            if p[0].lower() == key and len(p) >= 6:
                x, y = float(p[1]), float(p[2])
                near = 0
                for sh in m.group(3).split():
                    q = sh.split(',')
                    try:
                        if math.hypot(float(q[0]) - x, float(q[1]) - y) < 400:
                            near += 1
                    except (ValueError, IndexError):
                        pass
                out.append((t, x, y, float(p[3]), float(p[4]), float(p[5]), near))
    return out


def files(args):
    if not args:
        return sorted((LOGS / 'corrections').glob('*.json'))
    out = []
    for a in args:
        p = pathlib.Path(a)
        if p.suffix == '.log':
            p = p.parent / 'corrections' / (p.stem + '.json')
        out.append(p)
    return out


def main():
    per_rule = defaultdict(list)
    for jf in files(sys.argv[1:]):
        if not jf.exists():
            print(f'{jf}: introuvable')
            continue
        corr = json.loads(jf.read_text(encoding='utf-8'))
        log = jf.parent.parent / (jf.stem + '.log')
        print(f'\n=== {jf.name}: {len(corr)} correction(s)' + ('' if log.exists() else ' (log introuvable)'))
        for c in sorted(corr, key=lambda c: (c['battle'], c['t'])):
            mod = c.get('mod')
            rule = mod['rule'] if mod else '?'
            head = f"combat {c['battle']} +{c['rel']:.1f} s ({c['wall']}) {c['label']} {c['ally']} hp {c['hp']:.0f} %, pos {c['pos']}, vit {c['vel']}"
            print(head)
            if mod:
                top = ', '.join(f"{r['name']} {r['w']:.1f}" for r in mod.get('top', []))
                print(f"  mod: {rule} (anti {mod.get('anti') or '-'}) dir {mod['dir']} | poussées {top or '-'} | tags {' '.join(mod.get('tags', [])) or '-'}")
            print(f"  Stereosourcil: dir {c['dir']} sur {c['dist']} u, écart {c['gap'] if c.get('gap') is not None else '?'}°" + (f" : « {c['comment']} »" if c.get('comment') else ''))
            if log.exists():
                tr = track(log, c['ally'], c['t'], c['t'] + 3.0)
                if len(tr) >= 2:
                    a, z = tr[0], tr[-1]
                    dx, dy = z[1] - a[1], z[2] - a[2]
                    d = math.hypot(dx, dy) or 1.0
                    went = ang(dx / d, dy / d, c['dir'][0], c['dir'][1])
                    wm = f"{ang(dx / d, dy / d, mod['dir'][0], mod['dir'][1]):.0f}° du cap du mod" if mod else 'pas de ligne COURSE'
                    print(f"  3 s après: parti dir [{dx / d:+.2f} {dy / d:+.2f}] ({d:.0f} u), {wm}, {went:.0f}° du tien | hp {a[5]:.0f} → {z[5]:.0f} %, obus < 400 u max {max(q[6] for q in tr)}")
            if c.get('gap') is not None:
                per_rule[rule].append(c['gap'])
    if per_rule:
        print('\n=== par règle (celle qui décidait le cap du mod)')
        for r, g in sorted(per_rule.items(), key=lambda kv: -len(kv[1])):
            print(f'  {r:10s} {len(g):3d} correction(s), écart moyen {sum(g) / len(g):.0f}°')


if __name__ == '__main__':
    main()
