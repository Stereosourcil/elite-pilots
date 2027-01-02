//! v1.38.50 (Stereosourcil, 27/12: "des alliés légers s'approchent dangereusement des grosses cibles qui ont beaucoup de
//! 37mm et de gros canons [...] s'éloigner de ces ennemis surtout si leurs canons sont bientôt chargés"): the distance an
//! ally keeps from each enemy with 180 mm guns, and the way out from the nearest one, for the rules that pick a side.
//!
//! An ally without 180 mm guns of its own (Standard, not a light bomber, which has to reach its target) keeps
//! `heavy_loaded_distance` while one of that enemy's 180 mm guns is loaded or will be within READY_SECONDS, and the
//! usual distance (placement::heavy_wanted) while they reload: it comes back to fire, then leaves before the salvo.
//! The usual distance is no longer cut to its own reach when it has a gun above 57 mm (they fire at any range,
//! longrange.rs). 45 logs of 24-27/12, those allies against 180 + 37 mm enemies: 8 % of damage a minute at 800-1000 u,
//! 3 % at 1000-1300. Every other ally keeps the distance it had.

//! v1.38.84 (Stereosourcil, 31/12: "les alliés qui sont censés se rapprocher des ennemis après qu'ils aient tiré (même les
//! 180mm) ne le font pas"; 23:27 log: a salvo every 11.7 s, the allies at 1010-1110 u all along, him at 690-790): a gun
//! counted as loaded from its first round, 3-4 s after the salvo, but the AI fires with a full magazine only. Loaded =
//! about to open fire; and while every big gun of such an enemy reloads, OPEN_DISTANCE is enough (press.rs goes in),
//! unless it has 37 / 57 mm guns too.

//! v1.38.86 (Stereosourcil, 01/01: "les alliés légers s'éloignent trop tard et reviennent trop tard"; 11:21 log, a salvo
//! every 11.7 s: nearest 2-3 s before the shot, furthest 2-3 s after it, 6 passages of 16 under 900 u at the shot): a
//! light ally leaves when it still has the time to be at heavy_loaded_distance ARRIVE_BEFORE s before the shot, from its
//! distance, its way in and the enemy's own (`leave_seconds`), and keeps leaving until the salvo. Once out, and after
//! the salvo, it slides across instead of drifting further out (rule_heavy_slide), then leans back in.

use super::*;

/// A 180 mm gun that opens fire within this long (s) counts as loaded: the time to get from the short distance to the
/// long one. v1.38.84: 4.5 (was 2.0, from the first round loaded).
pub(super) const READY_SECONDS: f32 = 4.5;
/// v1.38.86, `leave_seconds`: the allies' measured thrust (u/s2) and cruise speed (u/s), the time to spare at the long
/// distance, and the bounds of the result (s).
const LEAVE_ACCEL: f32 = 65.0;
const LEAVE_SPEED: f32 = 125.0;
const ARRIVE_BEFORE: f32 = 1.0;
const LEAVE_MIN: f32 = 3.0;
const LEAVE_MAX: f32 = 8.0;
/// A salvo is over when the time to the next one grows by this much (s).
const SALVO_JUMP: f32 = 1.0;
/// rule_heavy_slide: further out than this (u) while the guns reload, the slide leans in, by this share.
const SLIDE_BACK: f32 = 900.0;
const SLIDE_LEAN: f32 = 0.7;
/// Out and waiting for the salvo: a slight lean in that stops the drift.
const SLIDE_HOLD: f32 = 0.2;
/// The slide goes the other way only below this speed across (u/s), and never toward an enemy this close (u).
const SLIDE_TURN: f32 = 60.0;
const SLIDE_NEAR: f32 = 700.0;
/// (ally, enemy) -> (seconds to the shot at the last tick, last tick), while the ally leaves.
static LEAVING: Mutex<Option<HashMap<(usize, usize), (f32, f64)>>> = Mutex::new(None);
/// The distance to an enemy whose big guns all reload (u).
pub(super) const OPEN_DISTANCE: f32 = 600.0;
/// The largest calibre key whose guns only fire within the ship's reach (57 mm).
const SHORT_KEY: i32 = 10;
/// heavy_loaded_distance (f32 bits), 0 = off.
static LOADED_DISTANCE: AtomicU32 = AtomicU32::new(0x447a_0000); // 1000

pub(crate) fn configure(distance: f32) {
    let d = if distance.is_finite() { distance.clamp(0.0, 2000.0) } else { 0.0 };
    LOADED_DISTANCE.store(d.to_bits(), Ordering::Relaxed);
}

/// A 180 mm enemy: where it is and how far the ship stays from it.
#[derive(Clone, Copy)]
pub(crate) struct Heavy {
    pub(super) x: f32,
    pub(super) y: f32,
    pub(super) wanted: f32,
    /// v1.38.84: its big guns all reload and it has no small ones; seconds until the first one opens fire
    pub(super) open: bool,
    pub(super) fires_in: f32,
    /// v1.38.86: a light ally is on its way out, or out, before its salvo
    pub(super) ready: bool,
}

/// How long before the shot the ship must turn round to be `out` u away ARRIVE_BEFORE s before it: at `d`, getting nearer
/// at `closing` u/s of which the enemy's own way is `enemy`.
fn leave_seconds(d: f32, closing: f32, enemy: f32, out: f32) -> f32 {
    if !(d.is_finite() && closing.is_finite() && enemy.is_finite()) {
        return READY_SECONDS;
    }
    let c = closing.max(0.0);
    let top = (LEAVE_SPEED - enemy.max(0.0)).max(50.0);
    // stop, then from the nearest point back out
    let gap = out - (d - c * c / (2.0 * LEAVE_ACCEL));
    let ramp = top * top / (2.0 * LEAVE_ACCEL);
    let back = if gap <= 0.0 {
        0.0
    } else if gap < ramp {
        (2.0 * gap / LEAVE_ACCEL).sqrt()
    } else {
        top / LEAVE_ACCEL + (gap - ramp) / top
    };
    (ARRIVE_BEFORE + c / LEAVE_ACCEL + back).clamp(LEAVE_MIN, LEAVE_MAX)
}

/// Whether the ship leaves now: `left` s to the shot, `need` (leave_seconds), `last` the time left at the last tick
/// while it was leaving.
fn leaves(left: f32, need: f32, last: Option<f32>) -> bool {
    left <= need || last.is_some_and(|l| left < l + SALVO_JUMP)
}

/// The working guns of `ship` matching `pick` (calibre key).
pub(super) unsafe fn any_gun(ship: usize, pick: &dyn Fn(usize, i32) -> bool) -> bool {
    for group in OFF_GUN_GROUPS {
        let (begin, end) = (read::<usize>(ship + group), read::<usize>(ship + group + 8));
        if !plausible(begin) || end <= begin || (end - begin) % LINK_SIZE != 0 || (end - begin) / LINK_SIZE > MAX_GUNS {
            continue;
        }
        for link in (begin..end).step_by(LINK_SIZE) {
            let gun: usize = read(link + OFF_LINK_TARGET);
            if plausible(gun)
                && read::<usize>(gun + OFF_NODE_OWNER_PART) == ship
                && read::<i32>(gun + OFF_STATE) != 0
                && foes::calibre(gun).is_some_and(|k| pick(gun, k))
            {
                return true;
            }
        }
    }
    false
}

/// The distance to keep: `usual` (heavy_wanted), `uncut` (the same without the reach limit), `loaded` (0 = off).
fn distance(usual: f32, uncut: f32, loaded: f32, light: bool, long_gun: bool, ready: bool) -> f32 {
    if !light || loaded <= 0.0 {
        return usual;
    }
    let short = if long_gun { uncut } else { usual };
    if ready { loaded.max(short) } else { short }
}

/// Fills ctx.heavies and ctx.heavy_away, once the enemies are known (rule_aim_lines).
pub(super) unsafe fn rule_heavy_watch(ctx: &mut Steer) {
    ctx.heavies.clear();
    ctx.heavy_away = None;
    ctx.heavy_loaded = false;
    let key = foes::heavy_key();
    if key <= 0 || ctx.leaving || !sheet(ctx.profile).goes_close {
        return;
    }
    let creature = ctx.creature;
    let (sx, sy) = (ctx.sx, ctx.sy);
    let now = read::<f64>(CLOCK);
    let loaded = f32::from_bits(LOADED_DISTANCE.load(Ordering::Relaxed));
    let light = loaded > 0.0 && !bombers::chooses(creature) && !any_gun(creature, &|_, k| k == key);
    let long_gun = light && any_gun(creature, &|_, k| k > SHORT_KEY);
    let usual = heavy_wanted(ctx.own_reach_2);
    let mut near = f32::INFINITY;
    for (&(x, y), &e) in ctx.enemy_pos.iter().zip(&ctx.enemy_ships) {
        if !foes::info(e, now).heavy {
            continue;
        }
        // v1.38.73: the ship draws this one's fire (decoy.rs)
        if ctx.decoy.is_some_and(|c| c.0 == e) {
            ctx.heavies.push(Heavy { x, y, wanted: ctx.decoy_stop, open: false, fires_in: 0.0, ready: false });
            continue;
        }
        let (dx, dy) = (sx - x, sy - y);
        let d = dx.hypot(dy);
        let ready = light && opens_fire_in(e, |k| k == key).is_some_and(|t| leaving_now((creature, e), t, (dx, dy), (ctx.vel_x, ctx.vel_y), loaded, now));
        let fires_in = opens_fire_in(e, |k| BIG_KEYS.contains(&k)).unwrap_or(0.0);
        let open = !ready && fires_in > if light { LEAVE_MIN } else { READY_SECONDS } && !any_gun(e, &|_, k| k <= SHORT_KEY);
        let wanted = distance(usual, HEAVY_DISTANCE, loaded, light, long_gun, ready);
        let wanted = if open { wanted.min(OPEN_DISTANCE) } else { wanted };
        ctx.heavies.push(Heavy { x, y, wanted, open, fires_in, ready });
        if light && d.is_finite() && d > 1.0 && d < wanted + RANGE_RAMP && d < near {
            near = d;
            ctx.heavy_away = Some((dx / d, dy / d));
            ctx.heavy_loaded = ready;
        }
    }
    ctx.heavy_light = light;
}

/// `leaves` for the ship and the enemy `pair`, (dx, dy) from the enemy to the ship, kept from one tick to the next.
unsafe fn leaving_now(pair: (usize, usize), left: f32, (dx, dy): (f32, f32), (vx, vy): (f32, f32), out: f32, now: f64) -> bool {
    let d = dx.hypot(dy);
    let (ex, ey) = body_velocity(pair.1).unwrap_or((0.0, 0.0));
    let along = |x: f32, y: f32| if d > 1.0 { (x * dx + y * dy) / d } else { 0.0 };
    let enemy = along(ex, ey);
    let closing = enemy - along(vx, vy);
    let need = leave_seconds(d, closing, enemy, out);
    let Ok(mut g) = LEAVING.try_lock() else { return left <= need };
    let m = g.get_or_insert_with(HashMap::new);
    if m.len() > 64 {
        m.retain(|_, v| (now - v.1).abs() < 5.0);
    }
    let last = m.get(&pair).filter(|v| now >= v.1 && now - v.1 < 0.5).map(|v| v.0);
    let on = leaves(left, need, last);
    if on {
        if last.is_none() && d < out + RANGE_RAMP && DEBUG_LOG.load(Ordering::Relaxed) {
            log::info!(
                "hf_elite_pilots: HEAVYLEAVE {:#x} t {now:.2} | {:#x} fires in {left:.1} s | at {d:.0} u, closing {closing:.0} u/s (the enemy {enemy:.0}) | {need:.1} s to get out",
                pair.0,
                pair.1
            );
        }
        m.insert(pair, (left, now));
    } else {
        m.remove(&pair);
    }
    on
}

/// A course across the line to the enemy (`u`: unit, away from it), leaning in by `lean`: the way the ship slides, the
/// other one only when it hardly slides.
fn across((ux, uy): (f32, f32), (vx, vy): (f32, f32), lean: f32, free: impl Fn(f32, f32) -> bool) -> Option<(f32, f32)> {
    let slide = vy * ux - vx * uy;
    let side = if slide >= 0.0 { 1.0 } else { -1.0 };
    let n = 1.0f32.hypot(lean);
    let way = |s: f32| ((-uy * s - ux * lean) / n, (ux * s - uy * lean) / n);
    let (a, b) = (way(side), way(-side));
    if free(a.0, a.1) {
        Some(a)
    } else if slide.abs() < SLIDE_TURN && free(b.0, b.1) {
        Some(b)
    } else {
        None
    }
}

/// After rule_isolated. v1.38.86: a light ally that is far enough from the nearest 180 mm enemy stops going further out:
/// across its line while it waits for the salvo, leaning back in once the guns reload. Never while it dodges; no boost.
pub(super) unsafe fn rule_heavy_slide(ctx: &mut Steer) {
    ctx.heavy_slide = false;
    let dodging = ctx.missiles_on_us > 0 || !ctx.shots.is_empty() || ctx.anti.is_some() || ctx.volley.is_some() || ctx.volley_in.is_some() || ctx.rocket_aim.is_some();
    if !ctx.heavy_light || dodging || ctx.leaving || ctx.retreat || !ctx.dodges || ctx.slow_hold > 0.0 {
        return;
    }
    if ctx.press || ctx.rearm || ctx.strike_on || ctx.decoy.is_some() || ctx.under_target.is_some() {
        return;
    }
    let (sx, sy) = (ctx.sx, ctx.sy);
    let away = |h: &Heavy| (sx - h.x).hypot(sy - h.y);
    let Some(h) = ctx.heavies.iter().copied().filter(|h| away(h).is_finite()).min_by(|a, b| away(a).total_cmp(&away(b))) else {
        return;
    };
    let d = away(&h);
    if d < 1.0 || d > h.wanted.max(HEAVY_DISTANCE) + 2.0 * RANGE_RAMP || !(h.ready || h.open) {
        return;
    }
    let u = ((sx - h.x) / d, (sy - h.y) / d);
    let (vx, vy) = (ctx.vel_x, ctx.vel_y);
    let out = (vx * u.0 + vy * u.1).max(0.0);
    let n = ctx.nx.hypot(ctx.ny);
    if !(out.is_finite() && n.is_finite() && n > 1.0e-3) {
        return;
    }
    let course = (ctx.nx * u.0 + ctx.ny * u.1) / n;
    // where the ship stops if it brakes now
    let stops = d + out * out / (2.0 * LEAVE_ACCEL);
    let lean = if h.ready {
        if stops < h.wanted || course <= 0.0 {
            return;
        }
        SLIDE_HOLD
    } else {
        if stops < SLIDE_BACK || course <= -SLIDE_LEAN * 0.5 {
            return;
        }
        SLIDE_LEAN
    };
    let free = |x: f32, y: f32| {
        room_along(sx, sy, x, y) >= BEAM_MIN_ROOM
            && !(y > 0.3 && down_blocked(sy, vy))
            && ctx.enemy_pos.iter().all(|&(ex, ey)| {
                let (dx, dy) = (ex - sx, ey - sy);
                let e = dx.hypot(dy);
                !(e < SLIDE_NEAR && dx * x + dy * y > 0.5 * e)
            })
            && !ctx.heavies.iter().any(|o| {
                let (dx, dy) = (o.x - sx, o.y - sy);
                let e = dx.hypot(dy);
                o.ready && e < o.wanted + RANGE_RAMP && dx * x + dy * y > 0.5 * e
            })
    };
    if let Some((x, y)) = across(u, (vx, vy), lean, free) {
        (ctx.nx, ctx.ny) = (x * n, y * n);
        ctx.heavy_slide = true;
        ctx.ctrace.push(("hslide", ctx.nx, ctx.ny));
    }
}

/// The straight way from (sx, sy) to `stop` u before (ex, ey) gets closer to a heavy enemy than it should.
pub(super) fn way_too_close(heavies: &[Heavy], (sx, sy): (f32, f32), (ex, ey): (f32, f32), stop: f32) -> bool {
    let (dx, dy) = (ex - sx, ey - sy);
    let d = dx.hypot(dy);
    if !(d.is_finite() && d > 1.0) {
        return false;
    }
    let (ux, uy, len) = (dx / d, dy / d, (d - stop).max(0.0));
    heavies.iter().any(|h| {
        let t = ((h.x - sx) * ux + (h.y - sy) * uy).clamp(0.0, len);
        t > 0.0 && (sx + ux * t - h.x).hypot(sy + uy * t - h.y) < h.wanted - 1.0
    })
}

/// v1.38.86: that way comes within HEAVY_DISTANCE of a reloading heavy enemy that fires `soon`.
pub(super) fn near_soon(heavies: &[Heavy], from: (f32, f32), to: (f32, f32), stop: f32, soon: impl Fn(&Heavy) -> bool) -> bool {
    let near: Vec<Heavy> = heavies.iter().filter(|h| h.open && soon(h)).map(|h| Heavy { wanted: HEAVY_DISTANCE, ..*h }).collect();
    way_too_close(&near, from, to, stop)
}

/// v1.38.70 (31/12 16:44 log, t 46-50: dodging one 180 mm enemy's shot, an ally sped up straight toward the other one,
/// 1150 -> 400 u, 66 hits of its 37 mm guns): a dodge to the side (x, y) takes the ship closer to a 180 mm enemy than it
/// should be. Its path over WAY_SECONDS, at WAY_ACCEL along that side from its velocity; at least WAY_CLOSER nearer than
/// now, so a slide around the enemy that fires does not count.
const WAY_SECONDS: f32 = 3.0;
const WAY_ACCEL: f32 = 80.0;
const WAY_CLOSER: f32 = 150.0;

pub(super) fn dodge_leads_to(heavies: &[Heavy], (sx, sy): (f32, f32), (vx, vy): (f32, f32), (x, y): (f32, f32)) -> bool {
    let (vx, vy) = if vx.is_finite() && vy.is_finite() { (vx, vy) } else { (0.0, 0.0) };
    heavies.iter().any(|h| {
        // it may be loaded by the end of the dodge
        let wanted = if h.open { h.wanted.max(HEAVY_DISTANCE) } else { h.wanted };
        let now = (h.x - sx).hypot(h.y - sy);
        (1..=6).any(|k| {
            let t = WAY_SECONDS * k as f32 / 6.0;
            let a = 0.5 * WAY_ACCEL * t * t;
            let d = (h.x - sx - vx * t - x * a).hypot(h.y - sy - vy * t - y * a);
            d < wanted && d < now - WAY_CLOSER
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaves_in_time_to_be_out() {
        // 01/01 11:21 log: flying in at 125 u/s, 930 u from it: more than the former 4.5 s
        assert!(leave_seconds(930.0, 125.0, 0.0, 1000.0) > 5.0);
        // nearer, faster or an enemy that follows: earlier
        let n = leave_seconds(800.0, 80.0, 0.0, 1000.0);
        assert!(leave_seconds(700.0, 80.0, 0.0, 1000.0) > n && leave_seconds(800.0, 120.0, 0.0, 1000.0) > n && leave_seconds(800.0, 80.0, 40.0, 1000.0) > n);
        // already out, or unreadable
        assert_eq!(leave_seconds(1200.0, 0.0, 0.0, 1000.0), LEAVE_MIN);
        assert_eq!(leave_seconds(900.0, f32::NAN, 0.0, 1000.0), READY_SECONDS);
        assert_eq!(leave_seconds(300.0, 150.0, 60.0, 1000.0), LEAVE_MAX);
        // once leaving, it goes on until the salvo, even when less time is enough
        assert!(!leaves(6.0, 5.0, None) && leaves(6.0, 6.5, None) && leaves(5.9, 4.0, Some(6.0)));
        assert!(!leaves(11.0, 4.0, Some(0.0)));
    }

    #[test]
    fn slides_across_instead_of_out() {
        let any = |_: f32, _: f32| true;
        // the enemy on the left, the ship going out and a little up: up, hardly in
        let (x, y) = across((1.0, 0.0), (90.0, -30.0), SLIDE_HOLD, any).unwrap();
        assert!(x < 0.0 && x > -0.3 && y < -0.9);
        // back in, still on the side it slides to
        let (x, y) = across((1.0, 0.0), (90.0, -30.0), SLIDE_LEAN, any).unwrap();
        assert!(x < -0.5 && y < -0.7);
        // that side closed: the other one when slow across, else nothing
        let down = |_: f32, y: f32| y > 0.0;
        assert!(across((1.0, 0.0), (90.0, -30.0), SLIDE_HOLD, down).unwrap().1 > 0.9);
        assert!(across((1.0, 0.0), (20.0, -100.0), SLIDE_HOLD, down).is_none());
    }

    #[test]
    fn distance_follows_the_reload() {
        // a light ally with a 100 mm gun: 800 while they reload, 1000 once loaded, whatever its reach
        assert_eq!(distance(650.0, 800.0, 1000.0, true, true, false), 800.0);
        assert_eq!(distance(650.0, 800.0, 1000.0, true, true, true), 1000.0);
        // 37 mm only: comes back within its reach
        assert_eq!(distance(650.0, 800.0, 1000.0, true, false, false), 650.0);
        // a 180 mm ally, or the setting at 0: as before
        assert_eq!(distance(800.0, 800.0, 1000.0, false, true, true), 800.0);
        assert_eq!(distance(650.0, 800.0, 0.0, true, true, true), 650.0);
    }

    #[test]
    fn no_dodge_into_the_other_heavy() {
        // 31/12 16:44 log, t 46.06: the shot from below, the other 180 mm enemy on the left
        let h = [Heavy { x: 1078.0, y: 5.0, wanted: 1000.0, open: false, fires_in: 0.0, ready: false }, Heavy { x: -239.0, y: -1165.0, wanted: 600.0, open: true, fires_in: 9.0, ready: false }];
        let (at, v) = ((1029.0, -1195.0), (-38.0, 114.0));
        assert!(dodge_leads_to(&h, at, v, (-1.0, 0.0)));
        assert!(!dodge_leads_to(&h[1..], at, v, (1.0, 0.0)));
        // a slide around the one that fires is free both ways
        let v = (30.0, 0.0);
        assert!(!dodge_leads_to(&h[..1], at, v, (-1.0, 0.0)) && !dodge_leads_to(&h[..1], at, v, (1.0, 0.0)));
    }

    #[test]
    fn way_past_a_heavy_enemy() {
        let h = [Heavy { x: 0.0, y: -1000.0, wanted: 1000.0, open: false, fires_in: 0.0, ready: false }];
        // at it, and past it to another enemy behind
        assert!(way_too_close(&h, (-1400.0, -1000.0), (0.0, -1000.0), 900.0));
        assert!(way_too_close(&h, (-1400.0, -1000.0), (1400.0, -1000.0), 900.0));
        // away from it, even from inside
        assert!(!way_too_close(&h, (-800.0, -1000.0), (-1500.0, -1000.0), 100.0));
        // while it reloads: down to OPEN_DISTANCE, no further
        let o = [Heavy { wanted: OPEN_DISTANCE, open: true, fires_in: 9.0, ..h[0] }];
        assert!(!way_too_close(&o, (-1100.0, -1300.0), (0.0, -1000.0), OPEN_DISTANCE));
        assert!(way_too_close(&o, (-1100.0, -1300.0), (0.0, -1000.0), 450.0));
        // it stops far enough
        assert!(!way_too_close(&h, (-2400.0, -1000.0), (-300.0, -1000.0), 900.0));
    }
}
