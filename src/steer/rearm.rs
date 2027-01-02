//! REARM (v1.38.80, Stereosourcil, 31/12: "les alliés restent beaucoup trop loin après leur tir. Les roquettes mettent du
//! temps à se recharger. Pour le Gladiator MRL, il faudrait se mettre en dessous car il n'y a pas d'armure là"; "pareil
//! par le dessus si le dessus est à découvert"). 4 logs of 31/12: a launcher fires again 19 s after the end of its salvo;
//! 5 to 15 s after it the allies are 1000 to 1500 u away, he is at 650 to 950.
//! While every launcher of a rocket-only enemy reloads, an ally goes in: PLACE_GAP under it when its bottom is bare,
//! above it when its top is (the barer side, the nearer one when both are), else straight at it down to STOP. It turns
//! out OUT_SECONDS before the next salvo. No boost, no sprint. Not past a 180 mm enemy with proximity
//! shells; missiles, shells and shots due are dodged as before.
//! v1.38.83 (22:48 log, t 1109: in 5.9 s before the salvo, out 4 s before it from 33 u/s, still 610 u away: hit, on fire,
//! lost; t 1186: at one launcher while another one fired): out 7 s before, in only with START_SECONDS left, and out or
//! not in while another launcher in reach is about to fire.
//! v1.38.90 (Stereosourcil, 01/01 20:19 log: "pourquoi les alliés étaient aussi loin de l'ennemi qui a fini de tirer ses
//! roquettes. Il était seul en plus"; one came back at 90 u/s, turned out at 594 u; the other was a slow ship, left out;
//! he was at 190 to 250 u and left 6 s before the salvo): slow ships too, at SPEED for real (sprint.rs `cruise`), 250 u.
//! v1.38.93 (Stereosourcil's correction, 01/01 20:39 log, battle 4 +68.6 s: "E2 vient de finir de tirer. Il aurait du
//! l'attaquer"; two launchers in turn, a salvo every 10 s, 7 s left at 467 u): within QUICK_RANGE, QUICK_START s before
//! the next salvo are enough, and it turns out QUICK_OUT before it.

use super::*;

static ENABLED: AtomicBool = AtomicBool::new(true);

const RANGE: f32 = 1800.0;
/// Without a bare side it stops this far from the enemy (u).
const STOP: f32 = 250.0;
/// Height between the enemy and the place under or above it, and the least of it near the ground or the ceiling (u).
const PLACE_GAP: f32 = 250.0;
const PLACE_MIN: f32 = 150.0;
/// A side is bare under this share of armour (foes.rs), and as good as the other within BARE_SAME.
const BARE: f32 = 0.25;
const BARE_SAME: f32 = 0.1;
/// The way to the place keeps this far from the enemy: else it goes round by WAY_ASIDE (u).
const WAY_CLEAR: f32 = 200.0;
const WAY_ASIDE: f32 = 350.0;
/// A friendly ship this close to the place: the place moves aside by as much (u).
const FRIEND_GAP: f32 = 250.0;
/// Out this long before the next salvo (s), up to OUT_RANGE from the enemy.
const OUT_SECONDS: f32 = 7.0;
const START_SECONDS: f32 = 9.0;
const OUT_RANGE: f32 = 800.0;
const QUICK_RANGE: f32 = 600.0;
const QUICK_START: f32 = 5.0;
const QUICK_OUT: f32 = 3.0;
/// Speed on the way (u/s), and the braking it is slowed down with before the place (u/s2).
const SPEED: f32 = 130.0;
const BRAKE: f32 = 25.0;
const NEAR_PLACE: f32 = 400.0;
/// At the place (u): the course is left to the other rules.
const ARRIVED: f32 = 60.0;
const FORGET: f64 = 1.0;

struct Visit {
    seen: f64,
    since: f64,
    enemy: usize,
    /// turning out before the next salvo
    out: bool,
    /// near already, with a short time between two salvos
    quick: bool,
    nearest: f32,
}

static VISITS: Mutex<Option<HashMap<usize, Visit>>> = Mutex::new(None);

pub(crate) fn configure(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
    log::info!("hf_elite_pilots: REARM allies go in while an enemy's rocket launchers reload, on its bare side: {on}");
}

/// The place on the enemy's bare side: `top` / `bottom` its armour shares, `s` the ship.
fn place(s: (f32, f32), e: (f32, f32), top: f32, bottom: f32) -> Option<(f32, f32)> {
    let bare = |share: f32| share.is_finite() && share < BARE;
    let below = (e.1 + PLACE_GAP).min(UNDER_FLOOR_Y);
    let above = (e.1 - PLACE_GAP).max(OVER_CEIL_Y);
    let under = (bare(bottom) && below - e.1 >= PLACE_MIN).then_some((e.0, below));
    let over = (bare(top) && e.1 - above >= PLACE_MIN).then_some((e.0, above));
    match (under, over) {
        (Some(u), Some(o)) => {
            let nearer_under = (s.1 - u.1).abs() <= (s.1 - o.1).abs();
            let pick_under = if (top - bottom).abs() < BARE_SAME { nearer_under } else { bottom < top };
            Some(if pick_under { u } else { o })
        }
        (u, o) => u.or(o),
    }
}

/// Which side of the enemy the ship is on (-1 left, +1 right), its motion when it is right above or below.
fn side(dx: f32, vx: f32) -> f32 {
    if dx.abs() > 30.0 || !vx.is_finite() || vx.abs() < 1.0 { dx.signum() } else { vx.signum() }
}

/// Where to head for `p`: straight, or round the enemy `e` when the straight way passes too close to it.
fn way(s: (f32, f32), e: (f32, f32), p: (f32, f32), side: f32) -> (f32, f32) {
    let (dx, dy) = (p.0 - s.0, p.1 - s.1);
    let l2 = dx * dx + dy * dy;
    if !(l2 > 1.0) {
        return p;
    }
    let t = (((e.0 - s.0) * dx + (e.1 - s.1) * dy) / l2).clamp(0.0, 1.0);
    let near = (s.0 + dx * t - e.0).hypot(s.1 + dy * t - e.1);
    if t > 0.0 && t < 1.0 && near < WAY_CLEAR { (e.0 + side * WAY_ASIDE, p.1) } else { p }
}

/// Enough time to get there, or within NEAR_PLACE of it, and shoot before turning out: `tau` until the next salvo, `left` u to go.
fn worth_it(tau: f32, left: f32) -> bool {
    tau.is_finite() && tau >= START_SECONDS && tau - OUT_SECONDS >= (left - NEAR_PLACE).max(0.0) / SPEED + 1.0
}

/// Near enough to shoot between two salvos close together.
fn quick(tau: f32, d: f32) -> bool {
    tau.is_finite() && tau >= QUICK_START && d <= QUICK_RANGE
}

/// Time to turn out: `tau` to its own next salvo, `other` to another launcher's.
fn turn_out(tau: f32, other: f32, quick: bool) -> bool {
    tau <= if quick { QUICK_OUT } else { OUT_SECONDS } || other <= OUT_SECONDS
}

/// Seconds to the next salvo of the launchers other than `e`.
fn other_salvo(salvos: &[(usize, f32)], e: usize) -> f32 {
    salvos.iter().filter(|v| v.0 != e).map(|v| v.1).fold(f32::INFINITY, f32::min)
}

fn pace(left: f32) -> f32 {
    (2.0 * BRAKE * left.max(0.0)).sqrt().min(SPEED)
}

/// A slow ship does not keep its distance from `e` (placement.rs, motion.rs): a rocket launcher that reloads, with the
/// time to go in, or the one it visits.
pub(super) unsafe fn open(ship: usize, e: usize, now: f64) -> bool {
    if !ENABLED.load(Ordering::Relaxed) || !foes::info(e, now).rockets_only {
        return false;
    }
    let visited = VISITS.try_lock().is_ok_and(|g| g.as_ref().and_then(|m| m.get(&ship)).is_some_and(|v| v.enemy == e && now >= v.seen && now - v.seen < 0.5));
    visited || opens_fire_in(e, |_| true).is_some_and(|t| t >= START_SECONDS)
}

/// After rule_decoy, before rule_isolated.
pub(super) unsafe fn rule_rearm(ctx: &mut Steer) {
    (ctx.rearm, ctx.rearm_left) = (false, 0.0);
    let ship = ctx.creature;
    let now = read::<f64>(CLOCK);
    let s = (ctx.sx, ctx.sy);
    let able = ENABLED.load(Ordering::Relaxed)
        && !ctx.leaving
        && !ctx.retreat
        && ctx.dodges
        && sheet(ctx.profile).goes_close
        && !ctx.heavy_hold
        // v1.38.96: a light ally that draws the rockets goes in all the same while they reload
        && (ctx.decoy.is_none() || ctx.decoy_rockets)
        && !leave::fire(ship).0;
    let Ok(mut g) = VISITS.try_lock() else { return };
    let m = g.get_or_insert_with(HashMap::new);
    if m.len() > 64 {
        m.retain(|_, v| (now - v.seen).abs() < 10.0);
    }
    if m.get(&ship).is_some_and(|v| !(now >= v.seen && now - v.seen < FORGET)) {
        m.remove(&ship);
    }
    let was = m.get(&ship).map(|v| (v.enemy, v.out));
    // (enemy, position, place, seconds to its next salvo, u to go)
    let mut best: Option<(usize, (f32, f32), Option<(f32, f32)>, (f32, f32), f32)> = None;
    // the rocket launchers in reach: (ship, seconds to its next salvo)
    let mut salvos: Vec<(usize, f32)> = Vec::new();
    if able {
        for (&e, &(x, y)) in ctx.enemy_ships.iter().zip(&ctx.enemy_pos) {
            if (x - s.0).hypot(y - s.1) < RANGE && foes::info(e, now).rockets_only {
                salvos.extend(opens_fire_in(e, |_| true).map(|t| (e, t)));
            }
        }
        for (&e, &(x, y)) in ctx.enemy_ships.iter().zip(&ctx.enemy_pos) {
            let d = (x - s.0).hypot(y - s.1);
            let i = foes::info(e, now);
            if !i.rockets_only || !(d.is_finite() && d > 1.0 && d < RANGE) || target::burning(e) {
                continue;
            }
            let Some(tau) = salvos.iter().find(|v| v.0 == e).map(|v| v.1) else { continue };
            let other = other_salvo(&salvos, e);
            let mut p = place(s, (x, y), i.top_cover, i.bottom_cover);
            if let Some(q) = p.as_mut() {
                if ctx.friends.iter().any(|f| (f.1 - q.0).hypot(f.2 - q.1) < FRIEND_GAP) {
                    q.0 += side(s.0 - x, ctx.vel_x) * FRIEND_GAP;
                }
            }
            let left = p.map_or((d - STOP).max(0.0), |q| (q.0 - s.0).hypot(q.1 - s.1));
            let current = was.is_some_and(|w| w.0 == e);
            let (goal, stop) = p.map_or(((x, y), STOP), |q| (q, 0.0));
            if (!current && (!(worth_it(tau, left) || quick(tau, d)) || other <= OUT_SECONDS)) || heavy::way_too_close(&ctx.heavies, s, goal, stop) {
                continue;
            }
            let score = left - if current { 400.0 } else { 0.0 };
            if best.is_none_or(|b| score < b.4 - if was.is_some_and(|w| w.0 == b.0) { 400.0 } else { 0.0 }) {
                best = Some((e, (x, y), p, (tau, other), left));
            }
        }
    }
    let debug = DEBUG_LOG.load(Ordering::Relaxed);
    if let Some(v) = m.get(&ship) {
        if best.is_none_or(|b| b.0 != v.enemy) {
            if debug {
                log::info!("hf_elite_pilots: REARM end {ship:#x} t {now:.2} | {:#x}, {:.1} s, nearest {:.0} u", v.enemy, now - v.since, v.nearest);
            }
            m.remove(&ship);
        }
    }
    let Some((e, (x, y), p, (tau, other), left)) = best else { return };
    let d = (x - s.0).hypot(y - s.1);
    let v = m.entry(ship).or_insert_with(|| {
        if debug {
            let where_to = p.map_or("straight", |q| if q.1 > y { "under" } else { "above" });
            log::info!("hf_elite_pilots: REARM start {ship:#x} t {now:.2} | {e:#x} at {d:.0} u, {where_to} | next salvo in {tau:.1} s");
        }
        Visit { seen: now, since: now, enemy: e, out: false, quick: false, nearest: d }
    });
    v.seen = now;
    v.nearest = v.nearest.min(d);
    // going out already, it comes back in only for a new pause between salvos
    v.quick = d <= QUICK_RANGE && (quick(tau, d) || v.quick);
    v.out = turn_out(tau, other, v.quick);
    if v.out && d >= OUT_RANGE {
        return;
    }
    let dodging = ctx.missiles_on_us > 0 || !ctx.shots.is_empty() || ctx.anti.is_some() || ctx.volley.is_some() || ctx.volley_in.is_some() || ctx.rocket_aim.is_some();
    if dodging || ctx.strike_on || boost::engine_locked(ship) {
        return;
    }
    let sd = side(s.0 - x, ctx.vel_x);
    let (to, left) = if v.out {
        // sideways, the other way when a wall is near, up when low
        let sd = if s.0 * sd > ARENA_X - WAY_ASIDE { -sd } else { sd };
        ((s.0 + sd * 500.0, s.1 - if s.1 > -450.0 { 150.0 } else { 0.0 }), OUT_RANGE)
    } else if let Some(q) = p {
        if left < ARRIVED {
            return;
        }
        (way(s, (x, y), q, sd), left)
    } else if left > 0.0 {
        ((x, y), left)
    } else {
        return;
    };
    let (dx, dy) = (to.0 - s.0, to.1 - s.1);
    let l = dx.hypot(dy);
    if l.is_finite() && l > 1.0 {
        let n = ctx.nx.hypot(ctx.ny);
        let n = if n.is_finite() && n > 1.0e-3 { n } else { 1.0 };
        (ctx.nx, ctx.ny) = (dx / l * n, dy / l * n);
        (ctx.rearm, ctx.rearm_left) = (true, left);
        ctx.ctrace.push(("rearm", ctx.nx, ctx.ny));
    }
}

/// Once the thrust is capped at 1.0 (rule_easy_thrust): the speed of the way.
pub(super) unsafe fn rule_rearm_pace(ctx: &mut Steer) {
    if ctx.easy && ctx.rearm {
        crate::sprint::pace(ctx.creature, read::<f64>(CLOCK), crate::sprint::cruise(pace(ctx.rearm_left)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn between_two_salvos() {
        // t 444.7: 467 u, 6.3 s left
        assert!(quick(6.3, 467.0) && !quick(4.0, 467.0) && !quick(6.3, 700.0));
        assert!(!turn_out(6.3, f32::INFINITY, true) && turn_out(2.9, f32::INFINITY, true) && turn_out(6.3, f32::INFINITY, false));
        // another launcher about to fire: out
        assert!(turn_out(6.3, 5.0, true));
    }

    #[test]
    fn the_bare_side() {
        let e = (0.0, -900.0);
        // Gladiator MRL: armoured roof, bare bottom, wherever the ship is
        assert_eq!(place((800.0, -1300.0), e, 0.45, 0.02), Some((0.0, -650.0)));
        // the other way round
        assert_eq!(place((800.0, -500.0), e, 0.05, 0.6), Some((0.0, -1150.0)));
        // both bare: the nearer one; none
        assert_eq!(place((800.0, -1300.0), e, 0.0, 0.0), Some((0.0, -1150.0)));
        assert_eq!(place((800.0, -500.0), e, 0.0, 0.0), Some((0.0, -650.0)));
        assert_eq!(place((800.0, -500.0), e, 0.5, 0.5), None);
        // no room under it near the ground
        assert_eq!(place((800.0, -500.0), (0.0, -250.0), 0.5, 0.0), None);
    }

    #[test]
    fn round_the_enemy() {
        let (e, p) = ((0.0, -900.0), (0.0, -600.0));
        // from above it goes round, from the side straight
        assert_eq!(way((50.0, -1500.0), e, p, 1.0), (350.0, -600.0));
        assert_eq!(way((900.0, -700.0), e, p, 1.0), p);
        assert_eq!(side(-200.0, 100.0), -1.0);
        assert_eq!(side(10.0, -100.0), -1.0);
    }

    #[test]
    fn time_to_get_there() {
        assert!(worth_it(19.0, 1500.0) && !worth_it(8.0, 1500.0) && !worth_it(4.0, 0.0));
        // t 1109 of the 22:48 log: 5.9 s left, 62 u to go
        assert!(!worth_it(5.9, 62.0) && !worth_it(8.5, 0.0) && worth_it(9.5, 62.0));
        assert_eq!(other_salvo(&[(1, 19.0), (2, 0.5)], 1), 0.5);
        assert_eq!(other_salvo(&[(1, 19.0)], 1), f32::INFINITY);
        assert!(pace(1000.0) == SPEED && pace(50.0) < 60.0);
    }
}
