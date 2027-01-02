//! PRESS (v1.38.69, Stereosourcil, 31/12: "je manoeuvre pendant que je recharge [...] et quand je suis plein je cherche a
//! m'approcher de l'ennemi pour lacher une salve qui fait mal", "les allies restent trop loin de leur cible"): the
//! ally's distance follows its own magazines and the enemies' next shots. Logs of 29-31/12: median distance to the
//! nearest enemy 657 u for him, 890 for the allies; before a salvo he goes from 684 u (6 s before) to 518, then back out
//! to 606. ISOLATED stops at 900 u and STRIKE needs an enemy aiming elsewhere: nothing led the allies in between.
//! - magazines about to be full by the time it gets there, nobody about to fire at it: straight at its target, down to
//!   PRESS_STOP, until the salvo has left (PRESS_EMPTY);
//! - then, reloading closer than REFILL_DISTANCE: the course no longer goes in, and leans out.
//! - v1.38.70 (31/12 16:44 log: 32 approaches of 75 began with a quarter of the magazines, median distance unchanged):
//!   beyond REFILL_DISTANCE its 100 mm guns fire a round only when full (firecontrol.rs, `saves`), so that they stay
//!   nearly full on the way in; the approach itself begins from PRESS_FULL.
//! - v1.38.84: a 180 mm enemy with proximity shells and no small guns, while it reloads: down to heavy::OPEN_DISTANCE.
//! No boost and no sprint. Missiles, shells, an enemy shot due, 180 mm enemies, slow ships and Artillerie: as before.

use super::*;

static ENABLED: AtomicBool = AtomicBool::new(true);

/// The target is approached from this far at most (u), down to PRESS_STOP.
const PRESS_RANGE: f32 = 1600.0;
const PRESS_STOP: f32 = 450.0;
/// The speed the way in is reckoned with (u/s), and the longest wait for the magazines at the start (s).
const PRESS_SPEED: f32 = 120.0;
const PRESS_READY: f32 = 4.0;
/// The salvo has left: share of the rounds still loaded.
const PRESS_EMPTY: f32 = 0.35;
/// v1.38.70: the 100 mm guns' share of rounds loaded to start.
const PRESS_FULL: f32 = 0.7;
/// Calibre key of the AK-100.
const AK100_KEY: i32 = 15;
/// No enemy targeting the ship fires within this many seconds, to start and to go on.
const PRESS_SAFE_START: f32 = 2.5;
const PRESS_SAFE: f32 = 1.3;
/// v1.38.84: the way in to a reloading 180 mm enemy starts with this much more than heavy::READY_SECONDS left (s), and
/// ends where the ship will be this long after (s).
const HEAVY_SPARE: f32 = 1.5;
const HEAVY_COAST: f32 = 1.0;
/// Reloading, the ship stays this far out (u); the part of its course turned away.
pub(crate) const REFILL_DISTANCE: f32 = 700.0;
const REFILL_LEAN: f32 = 0.3;

/// ship -> (approaching, last tick)
static STATE: Mutex<Option<HashMap<usize, (bool, f64)>>> = Mutex::new(None);

/// v1.38.70: ship -> last tick at which it keeps its rounds for a salvo from close by.
static SAVES: Mutex<Option<HashMap<usize, f64>>> = Mutex::new(None);

/// Whether the ship keeps its 100 mm rounds for its next salvo (beyond REFILL_DISTANCE, see firecontrol.rs).
pub(crate) fn saves(ship: usize, now: f64) -> bool {
    SAVES.try_lock().ok().and_then(|g| g.as_ref().and_then(|m| m.get(&ship).copied())).is_some_and(|t| now >= t && now - t < 0.5)
}

fn save(ship: usize, now: f64) {
    if let Ok(mut g) = SAVES.try_lock() {
        let m = g.get_or_insert_with(HashMap::new);
        if m.len() > 64 {
            m.retain(|_, t| (now - *t).abs() < 10.0);
        }
        m.insert(ship, now);
    }
}

pub(crate) fn configure(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
    log::info!("hf_elite_pilots: PRESS allies close in to {PRESS_STOP:.0} u with full magazines and reload beyond {REFILL_DISTANCE:.0} u: {on}");
}

/// The ship's own guns: seconds until half of them have a full magazine, share of the rounds loaded (rockets left out).
/// v1.38.70: with 100 mm guns, these alone, and true.
unsafe fn magazines(ship: usize) -> Option<(f32, f32, bool)> {
    let ak = firecontrol::ak100_on();
    [ak, false].into_iter().find_map(|only| magazines_of(ship, only).map(|(ready, fill)| (ready, fill, only)))
}

unsafe fn magazines_of(ship: usize, only_ak: bool) -> Option<(f32, f32)> {
    let mut waits: Vec<f32> = Vec::new();
    let (mut loaded, mut full) = (0.0f32, 0.0f32);
    for group in OFF_GUN_GROUPS {
        let (begin, end) = (read::<usize>(ship + group), read::<usize>(ship + group + 8));
        if !plausible(begin) || end <= begin || (end - begin) % LINK_SIZE != 0 || (end - begin) / LINK_SIZE > MAX_GUNS {
            continue;
        }
        for link in (begin..end).step_by(LINK_SIZE) {
            let gun: usize = read(link + OFF_LINK_TARGET);
            if !plausible(gun) || read::<usize>(gun + OFF_NODE_OWNER_PART) != ship || read::<i32>(gun + OFF_STATE) == 0 {
                continue;
            }
            let Some((key, size, time)) = foes::gun_stats(gun) else { continue };
            let (have, timer) = (read::<f32>(gun + OFF_GUN_LOADED), read::<f32>(gun + OFF_GUN_LOAD_TIMER));
            if (only_ak && key != AK100_KEY) || key > *BIG_KEYS.end() || size < 1.0 || !have.is_finite() || !timer.is_finite() {
                continue;
            }
            let have = have.clamp(0.0, size);
            let each = time / size;
            let first = if timer > 0.0 { timer } else { each };
            waits.push(if have >= size { 0.0 } else { first + (size - have - 1.0).max(0.0) * each });
            loaded += have;
            full += size;
        }
    }
    waits.sort_by(f32::total_cmp);
    (!waits.is_empty()).then(|| (waits[(waits.len() - 1) / 2], loaded / full))
}

/// Whether the ship goes in: `ready` / `fill` its magazines (`saved`: 100 mm guns, kept full), `d` the distance (down to `stop`), `due`
/// the next enemy shot at it (s).
fn goes_in(on: bool, (ready, fill, saved): (f32, f32, bool), (d, stop): (f32, f32), due: f32) -> bool {
    let arrival = ((d - stop) / PRESS_SPEED).clamp(0.0, PRESS_READY);
    let loaded = match (on, saved) {
        (true, true) => fill >= PRESS_EMPTY,
        (true, false) => fill >= PRESS_EMPTY || ready <= arrival,
        (false, true) => fill >= PRESS_FULL && ready <= arrival.max(PRESS_READY),
        (false, false) => ready <= arrival,
    };
    d > stop && d < PRESS_RANGE && loaded && due >= if on { PRESS_SAFE } else { PRESS_SAFE_START }
}

/// The unit course (cx, cy) with its part toward the enemy (unit (ux, uy)) turned into a lean away from it.
fn lean_out((cx, cy): (f32, f32), (ux, uy): (f32, f32)) -> (f32, f32) {
    let toward = cx * ux + cy * uy;
    if toward <= -REFILL_LEAN {
        return (cx, cy);
    }
    let (mut ax, mut ay) = (cx - ux * toward, cy - uy * toward);
    let a = ax.hypot(ay);
    if a > 0.05 {
        (ax, ay) = (ax / a, ay / a);
    } else {
        // straight at it: the level-most side
        (ax, ay) = if uy > 0.0 { (uy, -ux) } else { (-uy, ux) };
    }
    let (x, y) = (ax - ux * REFILL_LEAN, ay - uy * REFILL_LEAN);
    let l = x.hypot(y).max(1.0e-3);
    (x / l, y / l)
}

pub(super) unsafe fn rule_press(ctx: &mut Steer) {
    ctx.press = false;
    ctx.refilling = false;
    ctx.weakside = false;
    let creature = ctx.creature;
    let now = read::<f64>(CLOCK);
    let was = STATE
        .try_lock()
        .ok()
        .and_then(|g| g.as_ref().and_then(|m| m.get(&creature).copied()))
        .is_some_and(|s| s.0 && now >= s.1 && now - s.1 < 0.5);
    let (sx, sy) = (ctx.sx, ctx.sy);
    let n = ctx.nx.hypot(ctx.ny);
    let mut note: Option<(usize, f32, f32, f32, f32)> = None;
    let mut why = "dodging";
    let mut reloads: Option<f32> = None;
    let dodging = ctx.missiles_on_us > 0 || !ctx.shots.is_empty() || ctx.anti.is_some() || ctx.volley.is_some() || ctx.volley_in.is_some() || ctx.rocket_aim.is_some();
    if ENABLED.load(Ordering::Relaxed) && !ctx.leaving && !ctx.retreat && ctx.dodges && sheet(ctx.profile).goes_close && ctx.brawl.is_none() {
        // its target, else the nearest enemy
        let target: usize = read(creature + OFF_TARGET);
        let at = |i: usize| (ctx.enemy_pos[i].0 - sx).hypot(ctx.enemy_pos[i].1 - sy);
        let count = ctx.enemy_pos.len().min(ctx.enemy_ships.len());
        let nearest = (0..count).filter(|&i| at(i).is_finite()).min_by(|&a, &b| at(a).total_cmp(&at(b)));
        let aim = (0..count).find(|&i| ctx.enemy_ships[i] == target && at(i).is_finite()).or(nearest);
        // v1.38.84: a 180 mm enemy that reloads
        let open = aim.and_then(|i| ctx.heavies.iter().copied().find(|h| h.open && (h.x - ctx.enemy_pos[i].0).hypot(h.y - ctx.enemy_pos[i].1) < 1.0));
        let stop = if open.is_some() { heavy::OPEN_DISTANCE } else { PRESS_STOP };
        // against loaded 180 mm enemies the ship stays out: its rounds are not kept
        let heavy = aim.is_some_and(|i| {
            let (ex, ey) = ctx.enemy_pos[i];
            (ctx.heavy_hold && open.is_none())
                || ctx.heavy_loaded
                || ctx.slow_hold > 0.0
                || ctx.heavies.iter().any(|h| !h.open && (h.x - ex).hypot(h.y - ey) < HEAVY_DISTANCE)
                || ((ctx.heavy_light || open.is_some()) && way_too_close(&ctx.heavies, (sx, sy), (ex, ey), stop))
        });
        if aim.is_some() && !heavy {
            save(creature, now);
        }
        let own = if ctx.strike_on || dodging { None } else { magazines(creature) };
        if let (Some(i), Some(k), Some((ready, fill, saved))) = (aim, nearest, own) {
            let (e, (ex, ey), d) = (ctx.enemy_ships[i], ctx.enemy_pos[i], at(i));
            // the next shot of the enemies targeting the ship
            let due = (0..count)
                .filter(|&j| read::<usize>(ctx.enemy_ships[j] + OFF_TARGET) == creature)
                .map(|j| next_fire(ctx.enemy_ships[j], at(j), true, false).0)
                .fold(f32::INFINITY, f32::min);
            // toward a 180 mm enemy the ship brakes in time
            let ahead = if open.is_some() {
                let closing = (ctx.vel_x * (ex - sx) + ctx.vel_y * (ey - sy)) / d.max(1.0);
                if closing.is_finite() { d - closing.max(0.0) * HEAVY_COAST } else { d }
            } else {
                d
            };
            let soon = |h: &heavy::Heavy| h.fires_in < heavy::READY_SECONDS + HEAVY_SPARE;
            // v1.38.86: nor toward another enemy when that leads close to a 180 mm one about to fire
            let late = !was && (open.is_some_and(|h| soon(&h)) || (ctx.heavy_light && heavy::near_soon(&ctx.heavies, (sx, sy), (ex, ey), stop, soon)));
            // never past another enemy on the way
            let blocked = at(k) < PRESS_STOP;
            why = if heavy {
                "heavy or slow"
            } else if blocked || ahead <= stop {
                "close enough"
            } else if late || due < PRESS_SAFE {
                "shot due"
            } else {
                "salvo gone"
            };
            let scale = if n.is_finite() && n > 1.0e-3 { n } else { 1.0 };
            if !heavy && !blocked && !late && goes_in(was, (ready, fill, saved), (ahead, stop), due) {
                // v1.38.81: on its least armoured side (weakside.rs)
                let (tx, ty) = weakside::goal(ctx, e, (ex, ey), stop, now).unwrap_or((ex, ey));
                let l = (tx - sx).hypot(ty - sy).max(1.0);
                ctx.nx = (tx - sx) / l * scale;
                ctx.ny = (ty - sy) / l * scale;
                ctx.press = true;
            } else if ctx.decoy.is_none() && ready > PRESS_READY && at(k) < REFILL_DISTANCE && at(k) > 1.0 && n.is_finite() && n > 1.0e-3 {
                let u = ((ctx.enemy_pos[k].0 - sx) / at(k), (ctx.enemy_pos[k].1 - sy) / at(k));
                let (x, y) = lean_out((ctx.nx / n, ctx.ny / n), u);
                (ctx.nx, ctx.ny) = (x * n, y * n);
                ctx.refilling = true;
            }
            note = Some((e, d, ready, fill, due));
            reloads = open.map(|h| h.fires_in);
        }
    }
    if let Ok(mut g) = STATE.try_lock() {
        let m = g.get_or_insert_with(HashMap::new);
        if m.len() > 64 {
            m.retain(|_, s| (now - s.1).abs() < 10.0);
        }
        m.insert(creature, (ctx.press, now));
    }
    if was != ctx.press && DEBUG_LOG.load(Ordering::Relaxed) {
        let state = note.map_or(String::new(), |(e, d, ready, fill, due)| {
            format!(" | {e:#x} at {d:.0} u | magazines {:.0} %, full in {ready:.1} s | next enemy shot {due:.1} s", fill * 100.0)
        });
        let what = if ctx.press { "start".to_string() } else { format!("end ({why})") };
        let big = reloads.map_or(String::new(), |t| format!(" | its 180 mm guns reload, {t:.1} s"));
        log::info!("hf_elite_pilots: PRESS {what} {creature:#x} t {now:.2}{state}{big}");
    }
    ctx.ctrace.push(("press", ctx.nx, ctx.ny));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn in_with_full_magazines_out_when_empty() {
        let never = f32::INFINITY;
        // full, or full by the time it is there
        assert!(goes_in(false, (0.0, 1.0, false), (900.0, PRESS_STOP), never));
        assert!(goes_in(false, (3.0, 0.7, false), (900.0, PRESS_STOP), never));
        // still long to reload, too close, too far, a shot due
        assert!(!goes_in(false, (6.0, 0.4, false), (900.0, PRESS_STOP), never));
        assert!(!goes_in(false, (0.0, 1.0, false), (400.0, PRESS_STOP), never) && !goes_in(false, (0.0, 1.0, false), (1700.0, PRESS_STOP), never));
        assert!(!goes_in(false, (0.0, 1.0, false), (900.0, PRESS_STOP), 2.0));
        // on the way: until the salvo has left, or an enemy is about to fire
        assert!(goes_in(true, (9.0, 0.6, false), (700.0, PRESS_STOP), 2.0));
        assert!(!goes_in(true, (9.0, 0.3, false), (700.0, PRESS_STOP), never) && !goes_in(true, (0.0, 1.0, false), (700.0, PRESS_STOP), 1.0));
    }

    #[test]
    fn stops_further_from_a_heavy() {
        let never = f32::INFINITY;
        assert!(goes_in(false, (0.0, 1.0, false), (900.0, heavy::OPEN_DISTANCE), never));
        assert!(!goes_in(true, (0.0, 1.0, false), (590.0, heavy::OPEN_DISTANCE), never));
    }

    #[test]
    fn saved_magazines_go_in_nearly_full() {
        let never = f32::INFINITY;
        // 31/12 16:44 log: 25 % loaded, full in 4.0 s at 1194 u went in; now it waits for three rounds of four
        assert!(!goes_in(false, (4.0, 0.25, true), (1194.0, PRESS_STOP), never));
        assert!(goes_in(false, (1.3, 0.75, true), (1194.0, PRESS_STOP), never) && goes_in(false, (1.3, 0.75, true), (720.0, PRESS_STOP), never));
        // on the way: until the salvo has left, whatever the next rounds
        assert!(goes_in(true, (2.6, 0.5, true), (600.0, PRESS_STOP), never) && !goes_in(true, (4.0, 0.25, true), (1194.0, PRESS_STOP), never));
    }

    #[test]
    fn reloading_leans_out() {
        for c in [(1.0, 0.0), (0.7, 0.714), (0.0, -1.0), (-0.1, 0.995)] {
            let (x, y) = lean_out(c, (1.0, 0.0));
            assert!(x < -0.2 && (x.hypot(y) - 1.0).abs() < 1.0e-3, "{c:?} -> {x} {y}");
            // the side it was going to is kept
            assert!(c.1 == 0.0 || y * c.1 > 0.0);
        }
        // already going away: untouched
        assert_eq!(lean_out((-1.0, 0.0), (1.0, 0.0)), (-1.0, 0.0));
    }
}
