"""Pictures of battle moments from an autotest log (v1.27.2+): ally hits and close dodges of the AI-flown player.

    py -3 tools\\scenes.py <log> <out dir> [n]

Each picture: the ship (blue: ally, green: player) and its path over the last seconds, the enemies (red) with the
shooter in orange, the shell's path from the gun to the ship, the other enemy shells near it at firing (grey, with
their velocity), and the COURSE rules the mod used meanwhile. Game units, y down as in the game, 1 px = 2 u.
"""
import sys, os, math, collections
from PIL import Image, ImageDraw, ImageFont
import shells, deep

W = H = 900
SCALE = 0.5  # px per game unit


def pick(rows, n):
    if len(rows) <= n:
        return rows
    step = len(rows) / n
    return [rows[int(i * step)] for i in range(n)]


def render(r, ctx, path):
    frames, T, kinds, course, anti = ctx
    b, me = r['b'], r['ship']
    t1, tf = r['t_real'], r['fire_t']
    ta = tf - 2.0
    import numpy as np
    a = T[(b, me)]
    cen = None
    for row in a:
        if row[0] >= t1:
            cen = row[1:3]
            break
    if cen is None:
        cen = a[-1, 1:3]
    cx, cy = float(cen[0]), float(cen[1])

    def px(x, y):
        return (W / 2 + (x - cx) * SCALE, H / 2 + (y - cy) * SCALE)

    img = Image.new('RGB', (W, H), (14, 18, 26))
    d = ImageDraw.Draw(img)
    font = ImageFont.load_default(size=14)
    small = ImageFont.load_default(size=12)
    # grid every 200 u
    for g in range(-2000, 2001, 200):
        x0, _ = px(cx - (cx % 200) + g, 0)
        _, y0 = px(0, cy - (cy % 200) + g)
        d.line([(x0, 0), (x0, H)], fill=(28, 34, 46))
        d.line([(0, y0), (W, y0)], fill=(28, 34, 46))
    shooter = r.get('shooter')
    for key, arr in T.items():
        if key[0] != b:
            continue
        seg = arr[(arr[:, 0] >= ta) & (arr[:, 0] <= t1 + 0.5)]
        if len(seg) == 0:
            continue
        k = kinds[key]
        if key[1] == me:
            col = (90, 170, 255) if k == 'A' else (110, 220, 120)
        elif key[1] == shooter:
            col = (255, 160, 40)
        elif k == 'E':
            col = (220, 70, 70)
        else:
            col = (90, 120, 150)
        pts = [px(x, y) for x, y in seg[:, 1:3]]
        if len(pts) > 1:
            d.line(pts, fill=col, width=3 if key[1] in (me, shooter) else 2)
        for i, p in enumerate(pts):
            d.ellipse([p[0] - 2, p[1] - 2, p[0] + 2, p[1] + 2], fill=col)
        # position at firing (hollow) and at the hit (filled)
        for t, fill in ((tf, None), (t1, col)):
            j = int(np.argmin(abs(arr[:, 0] - t)))
            if abs(arr[j, 0] - t) < 0.4:
                p = px(arr[j, 1], arr[j, 2])
                rad = 9 if key[1] in (me, shooter) else 6
                d.ellipse([p[0] - rad, p[1] - rad, p[0] + rad, p[1] + rad], outline=col, fill=fill, width=2)
        lab = {'A': 'ally', 'P': 'player', 'E': 'enemy'}[k] + (' (SHOOTER)' if key[1] == shooter else '')
        d.text((pts[-1][0] + 10, pts[-1][1] - 8), lab, fill=col, font=small)
    # the shell: from the gun (at firing) to the ship
    pts = []
    t = tf - r['t0']
    while t <= t1 - r['t0'] + 0.05:
        pts.append(px(*shells.shell_at(r['sx0'], r['sy0'], r['svx'], r['svy'], t)))
        t += 0.02
    if len(pts) > 1:
        d.line(pts, fill=(255, 230, 90), width=2)
    # other enemy shells near the ship at firing
    fr = min((f for f in frames if f['b'] == b), key=lambda f: abs(f['t'] - tf), default=None)
    if fr:
        for s in fr['shells']:
            p = px(s[0], s[1])
            if 0 <= p[0] < W and 0 <= p[1] < H:
                q = px(s[0] + s[2] * 0.15, s[1] + s[3] * 0.15)
                d.line([p, q], fill=(150, 150, 150), width=1)
                d.ellipse([p[0] - 1.5, p[1] - 1.5, p[0] + 1.5, p[1] + 1.5], fill=(190, 190, 190))
    # text
    rules = [(t, v) for t, v in course.get((b, me), []) if ta <= t <= t1 + 0.1]
    seq, last = [], None
    for t, v in rules:
        if v != last:
            seq.append(f"{t - t1:+.1f}s {v}")
            last = v
    sp = math.hypot(r['vx'], r['vy'])
    verdict = 'HIT' if deep.hit(r) else f"missed by {r['real']:.0f} u"
    lines = [
        f"{os.path.basename(r['log'])}  battle {b}  t {t1:.1f}  {r['kind']} {me}  {verdict}",
        f"shooter {shooter}: {r['dist']:.0f} u away, {'above' if r['dy'] > 0 else 'below'} by {abs(r['dy']):.0f} u, "
        f"flight {t1 - tf:.2f} s, nearest enemy: {'yes' if r.get('nearest') else 'no'}, enemies alive {r.get('alive')}",
        f"ship speed at first sight {sp:.0f} u/s, ANTI on the shooter: {r['anti_on_shooter']}",
        "rules: " + ', '.join(seq[-8:]),
    ]
    for i, l in enumerate(lines):
        d.text((10, 8 + 18 * i), l, fill=(230, 230, 230), font=font)
    d.text((10, H - 22), "hollow ring = at firing, filled = at the hit; yellow = the shell; grey = other shells at "
                         "firing (tick = 0.15 s of flight); 1 grid square = 200 u", fill=(150, 150, 150), font=small)
    img.save(path)


def main(log, out, n=10):
    os.makedirs(out, exist_ok=True)
    data = deep.analyse([log])
    ctx = next(x['_ctx'] for x in data if '_ctx' in x)
    rows = [x for x in data if '_src' not in x and x.get('fire_t') is not None]
    hits = sorted([r for r in rows if r['kind'] == 'A' and deep.hit(r)], key=lambda r: (r['b'], r['t_real']))
    dodges = sorted([r for r in rows if r['kind'] == 'P' and not deep.hit(r) and r['real'] < 80],
                    key=lambda r: (r['b'], r['t_real']))
    files = []
    for tag, sel in (('ally_hit', pick(hits, n)), ('player_dodge', pick(dodges, max(1, n // 2)))):
        for i, r in enumerate(sel):
            f = os.path.join(out, f"{tag}_{i:02d}_b{r['b']}_t{r['t_real']:.0f}.png")
            render(r, ctx, f)
            files.append(f)
    print('\n'.join(files))


if __name__ == '__main__':
    main(sys.argv[1], sys.argv[2], int(sys.argv[3]) if len(sys.argv) > 3 else 10)
