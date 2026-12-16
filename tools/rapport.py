"""Report on one or more HighFleet logs for hf_behavior (answers in French, like the rest of the workflow).

    python rapport.py <log> [<log> ...]            all logs together (one version)
    python rapport.py --rows rows.json <log> ...   reuse a rows file made by shells.py (much faster)

Prints, in this order:
  1. failures of the allies: per battle (between two "ALLY battle start" lines of hf_ally), every ally seen in the
     STRACK lines counts once; a failure = a "LEAVING 0x..." line of hf_behavior for it in that battle (it was
     ordered out: damage, fire...) or a loss counted by hf_ally's "ALLY SUMMARY ... lost N". Reasons are tallied.
  2. enemy shells near each side (pass < 150 units): hit rate (impact and pass < 50) for the player (P) and for the
     allies in combat (before their LEAVING), by flight time since firing.
  3. how predictable each side was: share of near shells where the ship's sideways speed (across the shell's path)
     changed by less than 20 u/s between the gun's aim (1.25 s before firing) and mid-flight. The higher, the easier
     to hit.
Needs numpy (pip install numpy) for the shell part (shells.py).
"""
import collections
import json
import math
import os
import re
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
sys.dont_write_bytecode = True  # no __pycache__ folder next to the tools


_DAYS = {}


def wall(line):
    """Seconds from the first day of the log (2026-12-01T15:15:06 ...), or None. A log that runs past midnight keeps
    counting up (the next day adds 86400), so battles after 00:00 stay in order."""
    m = re.match(r'(\d{4}-\d\d-\d\d)T(\d\d):(\d\d):(\d\d)', line)
    if not m:
        return None
    day = _DAYS.setdefault(m[1], len(_DAYS))
    return day * 86400 + int(m[2]) * 3600 + int(m[3]) * 60 + int(m[4])


def read_log(path):
    _DAYS.clear()
    info = {'version': None, 'starts': [], 'leave': {}, 'lost': {}, 'summary': set(), 'allies': {}, 'w2t': {}}
    for line in open(path, encoding='utf-8', errors='replace'):
        w = wall(line)
        if w is None:
            continue
        if info['version'] is None:
            m = re.search(r'(?:hf_behavior|hf_elite_pilots?) (v[0-9.]+)', line)
            if m:
                info['version'] = m[1]
        if 'ALLY battle start' in line:
            info['starts'].append(w)
            continue
        b = sum(1 for s in info['starts'] if w >= s)
        if 'ALLY SUMMARY' in line:
            info['summary'].add(b)
            m = re.search(r'lost (\d+)', line)
            if m:
                info['lost'][b] = int(m[1])
        m = re.search(r'LEAVING (0x\w+): (.*?), ordered', line)
        if m:
            info['leave'][(b, m[1])] = (w, m[2])
        if 'STRACK t ' in line:
            t = float(line.split('STRACK t ')[1].split()[0])
            info['w2t'].setdefault(w, t)
            for tok in line.split('| ships')[1].split('|')[0].split():
                if tok[0] == 'A':
                    info['allies'].setdefault((b, '0x' + tok[1:].split(',')[0]), t)
    return info


def reason_kind(text):
    if 'fire' in text:
        return 'feu'
    if 'parts left' in text:
        return 'dégâts'
    return 'autre'


def failures(infos):
    n = fail = 0
    kinds = collections.Counter()
    for info in infos:
        for (b, ship) in info['allies']:
            n += 1
            if (b, ship) in info['leave']:
                fail += 1
                kinds[reason_kind(info['leave'][(b, ship)][1])] += 1
        lost = sum(info['lost'].values())
        fail += lost
        kinds['détruits'] += lost
    return n, fail, kinds


def leave_times(info):
    """Game time (STRACK t) of each LEAVING, by ship address."""
    out = {}
    for (b, ship), (w, _) in info['leave'].items():
        for d in range(3):
            if w + d in info['w2t']:
                out[ship] = info['w2t'][w + d]
                break
    return out


def side_rows(rows, leave_t):
    """Near rows split into the player's and the allies' (in combat, i.e. before their own LEAVING)."""
    near = [r for r in rows if r['real'] < 150]
    player = [r for r in near if r['kind'] == 'P']
    allies = []
    for r in near:
        if r['kind'] != 'A':
            continue
        lv = leave_t.get(r['ship'])
        if lv is not None and 0 <= r['t0'] - lv < 200:
            continue
        allies.append(r)
    return player, allies


def hit(r):
    return bool(r['impact'] and r['real'] < 50)


def pct(rows):
    return f"{100 * sum(hit(r) for r in rows) / len(rows):3.0f} % ({len(rows)})" if rows else '   - '


def steady(r):
    """Sideways speed change between the gun's aim and mid-flight, or None."""
    if r['fly'] is None or r['vo'] is None or r['vn'] is None:
        return None
    sv = math.hypot(r['svx'], r['svy'])
    if sv < 1:
        return None
    px, py = -r['svy'] / sv, r['svx'] / sv
    return abs((r['vn'][0] - r['vo'][0]) * px + (r['vn'][1] - r['vo'][1]) * py)


def report(paths, rows):
    infos = [read_log(p) for p in paths]
    versions = sorted({i['version'] for i in infos if i['version']})
    print(f"Logs : {', '.join(os.path.basename(p) for p in paths)}  (Elite Pilot / hf_behavior {', '.join(versions) or '?'})")
    n, fail, kinds = failures(infos)
    detail = ', '.join(f"{k} {v}" for k, v in kinds.most_common() if v)
    print(f"1. Échecs des alliés : {fail} / {n}" + (f" ({100 * fail / n:.0f} %)" if n else '') + (f" — {detail}" if detail else ''))

    leave_t = {}
    for i in infos:
        leave_t.update(leave_times(i))
    player, allies = side_rows(rows, leave_t)
    bands = (('< 0,4 s', 0, 0.4), ('0,4-0,7', 0.4, 0.7), ('0,7-1,2', 0.7, 1.2), ('> 1,2 s', 1.2, 99))
    print("2. Obus ennemis passés à moins de 150 : part qui touche (nombre d'obus)")
    for name, side in (('toi', player), ('alliés', allies)):
        line = f"   {name:7}: tous {pct(side)}"
        for label, a, b in bands:
            line += f" | {label} {pct([r for r in side if r['fly'] is not None and a <= r['fly'] < b])}"
        print(line)
    print("3. Prévisibilité : part des obus où la vitesse en travers a changé de moins de 20 u/s entre la visée et mi-vol")
    for name, side in (('toi', player), ('alliés', allies)):
        d = [x for x in (steady(r) for r in side) if x is not None]
        if d:
            print(f"   {name:7}: {100 * sum(x < 20 for x in d) / len(d):3.0f} % ({len(d)})")


def main(argv):
    rows_file = None
    if len(argv) >= 2 and argv[0] == '--rows':
        rows_file, argv = argv[1], argv[2:]
    if not argv:
        print(__doc__)
        return
    rows = []
    if rows_file:
        data = json.load(open(rows_file))
        for p in argv:
            d = data.get(p) or next((v for k, v in data.items() if os.path.basename(k) == os.path.basename(p)), None)
            if d:
                rows += d['rows']
    else:
        import shells
        for p in argv:
            rows += shells.analyse(p)[4]
    report(argv, rows)


if __name__ == '__main__':
    main(sys.argv[1:])
