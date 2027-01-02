//! DECOY (v1.38.73, Stereosourcil, 31/12: "si l'allié a au moins 4 AK-100 et qu'il a de l'armure, qu'il s'approche des
//! ennemis ayant seulement 57mm ou 37mm pour attirer leur feu"; "pour les alliés lents ayant beaucoup d'armure : si
//! l'ennemi a du 180mm mais a comme munition spéciale du proximity fuse, qu'il s'approche pour attirer le feu").
//! 8 logs of 30-31/12, 7328 enemy shells with a clear target: 85 % at the nearest ship, 91 % when it is nearest by
//! 200-500 u, 97 % beyond.
//! - an ally with PLATES armour plates, toward an enemy with 37 / 57 mm guns only (v1.38.78, Stereosourcil: "finalement je
//!   voudrais l'appliquer pour tes alliés ayant beaucoup d'armure. Le vaisseau Paladin Mk2 a pour moi suffisamment
//!   d'armure": 24 plates in its design file; 4 AK-100 and 10 plates before);
//! - a slow ally (slow.rs) with SLOW_PLATES plates, first of all toward an enemy with 180 mm guns and proximity shells.
//! It closes in until it is the nearest of the friendly ships by LEAD, never under STOP (SLOW_STOP for a slow ally when
//! another friendly ship is that near). No boost, no sprint; missiles,
//! shells and shots due are dodged as before. Over when it burns, has lost half of its plates, or when another enemy with
//! bigger guns stands too close to the place.
//!
//! v1.38.75 (31/12 19:00 log: a slow ally with 29 plates and 99 % of its parts drew the fire 13 s out of 60): it fell back
//! on pressure alone (missiles, enemies aiming), a rocket ship stood within 700 u of the place, and Stereosourcil was
//! nearer to the enemy than its 450 u.
//! v1.38.76 (31/12 19:40 log): the role goes on while that enemy reloads. It ended after each of its salvoes (a 180 mm
//! magazine is 1 or 2 rounds), and the ally backed off or went for another enemy 1000 u away. A slow decoy no longer falls back on pressure (rule_brave; leave.rs unchanged).
//! v1.38.96 (Stereosourcil, 01/01: "il serait mieux que les vaisseaux légers attirent le feu des lanceurs de roquettes"):
//! - a light ally (light.rs, a Stereo or lighter on its engines) toward an enemy with rocket launchers only, one ally per
//!   launcher. 40 logs: a rocket goes for the nearest ship 60 % of the time when it is nearest by less than 250 u, 75 %
//!   by 250-500, 87 % beyond: ROCKET_LEAD. Rockets passing within 150 u of an ally hit 49 % of the time at 200-400 u from
//!   the launcher, 21 % at 400-600, 9 % at 600-800, 11 % further out: ROCKET_STOP. It slides as before when they come
//!   (glide.rs), and goes in while they reload (rearm.rs).

use super::*;

static ENABLED: AtomicBool = AtomicBool::new(true);

/// Plates at the start of the battle, against 37 / 57 mm (v1.38.79, Stereosourcil: "met 17", his Stereo Mk3), and for a
/// slow ally against 180 mm. The plates lost since only count by half of them (see `fit`).
const PLATES: u32 = 17;
const SLOW_PLATES: u32 = 20;
/// A 180 mm enemy with proximity shells comes before the 37 / 57 mm ones, whatever the distances (u).
const PROXIMITY_FIRST: f32 = 10000.0;
/// Closest to the enemy (u).
pub(super) const STOP: f32 = 450.0;
/// The same for a slow ally on a 180 mm enemy, when another friendly ship is nearer than STOP + LEAD.
const SLOW_STOP: f32 = 300.0;
/// Nearer than every other friendly ship by this much (u); once there, the way in starts again under LEAD_AGAIN.
const LEAD: f32 = 250.0;
const LEAD_AGAIN: f32 = 200.0;
/// The same for a light ally on a rocket launcher.
const ROCKET_STOP: f32 = 650.0;
const ROCKET_LEAD: f32 = 400.0;
const ROCKET_LEAD_AGAIN: f32 = 300.0;
/// No enemy with bigger guns, decoyed neither way, within this of the place it goes to (u).
const DANGER: f32 = 700.0;
/// The same for a slow ally on a 180 mm enemy: to begin, and once begun.
const SLOW_DANGER: f32 = 500.0;
const SLOW_DANGER_ON: f32 = 450.0;
/// The enemy chosen is kept until another one is nearer by this (u).
const SWITCH: f32 = 200.0;
/// Not seen for this long, or the clock went back: another battle.
const FORGET: f64 = 5.0;

/// Way in of a slow ally: fastest (u/s), and the braking it is slowed down with before the place it stops at (u/s2).
const PACE_MAX: f32 = 140.0;
const PACE_BRAKE: f32 = 20.0;

struct Role {
    seen: f64,
    /// the enemy it draws the fire of, 0 = none
    enemy: usize,
    since: f64,
    going_in: bool,
    /// a slow ally drawing 180 mm fire: no fall-back on pressure alone
    brave: bool,
    /// most armour plates seen in this battle, plates and parts when the role began
    most: u32,
    plates0: u32,
    parts0: usize,
}

static ROLES: Mutex<Option<HashMap<usize, Role>>> = Mutex::new(None);

pub(crate) fn configure(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
    log::info!("hf_elite_pilots: DECOY armoured allies draw the fire of 37 / 57 mm enemies ({PLATES} plates) and of 180 mm enemies with proximity shells (slow, {SLOW_PLATES} plates): {on}");
}

/// What the ship can draw the fire of: (37 / 57 mm enemies, 180 mm enemies with proximity shells).
fn fit(plates: u32, most: u32, slow: bool) -> (bool, bool) {
    let sound = plates * 2 > most;
    (sound && most >= PLATES, sound && most >= SLOW_PLATES && slow)
}

/// How close it goes: `others` the nearest other friendly ship's distance to the enemy.
fn stop_at(slow: bool, others: f32) -> f32 {
    if slow { (others - LEAD).clamp(SLOW_STOP, STOP) } else { STOP }
}

/// No enemy with bigger guns within this of the place: `on` the role is already under way with this enemy.
fn danger(slow: bool, on: bool) -> f32 {
    match (slow, on) {
        (false, _) => DANGER,
        (true, false) => SLOW_DANGER,
        (true, true) => SLOW_DANGER_ON,
    }
}

/// A fall-back on pressure alone, not on the parts lost.
fn pressure_only(retreat: bool, hp: f32) -> bool {
    retreat && hp >= fload(&RETREAT_HEALTH)
}

/// A slow ally drawing 180 mm fire does not fall back on pressure alone (also asked by lib.rs for the stand-off).
pub(crate) unsafe fn stays(ship: usize, retreat: bool, hp: f32) -> bool {
    if !pressure_only(retreat, hp) {
        return false;
    }
    let now = read::<f64>(CLOCK);
    let Ok(g) = ROLES.try_lock() else { return false };
    g.as_ref().and_then(|m| m.get(&ship)).is_some_and(|r| r.brave && r.enemy != 0 && now >= r.seen && now - r.seen < 0.5)
}

/// After rule_critical_damage.
pub(super) unsafe fn rule_brave(ctx: &mut Steer) {
    ctx.brave = !ctx.leaving && stays(ctx.creature, ctx.retreat, ctx.hp);
    if ctx.brave {
        ctx.retreat = false;
        ctx.care /= RETREAT_CARE;
    }
}

/// Whether it still has to close in: `d` its distance to the enemy, `others` the nearest other friendly ship's.
fn closes_in(was: bool, d: f32, others: f32, stop: f32, rockets: bool) -> bool {
    let (lead, again) = if rockets { (ROCKET_LEAD, ROCKET_LEAD_AGAIN) } else { (LEAD, LEAD_AGAIN) };
    d > stop && others.is_finite() && d > others - if was { lead } else { again }
}

/// The speed of a slow ally's way in, `left` u before the place it stops at.
fn pace(left: f32) -> f32 {
    (2.0 * PACE_BRAKE * left.max(0.0)).sqrt().min(PACE_MAX)
}

/// v1.38.77 (31/12 19:40 log: 63 u/s on the way in, the governor holding it back), once the thrust is capped at 1.0
/// (rule_easy_thrust): faster in, without any boost.
pub(super) unsafe fn rule_decoy_pace(ctx: &mut Steer) {
    // v1.38.89, ELIMINATION: the speed that holds it at its place, as long as no other rule turned the course
    if let Some((x, y, speed)) = ctx.brawl_hold.filter(|_| ctx.easy && ctx.brawl_in) {
        let n = ctx.nx.hypot(ctx.ny);
        if n > 1.0e-3 && (ctx.nx * x + ctx.ny * y) / n > 0.99 {
            crate::sprint::exact(ctx.creature, read::<f64>(CLOCK), speed);
            return;
        }
    }
    if ctx.easy && ctx.brawl_in && ctx.brawl_speed > 0.0 {
        crate::sprint::pace(ctx.creature, read::<f64>(CLOCK), crate::sprint::cruise(ctx.brawl_speed));
    } else if ctx.easy && (ctx.decoy_in || ctx.brawl_in) && ctx.decoy_left > 0.0 {
        crate::sprint::pace(ctx.creature, read::<f64>(CLOCK), pace(ctx.decoy_left));
    }
}

/// Fills ctx.decoy (before rule_heavy_watch, which leaves that enemy out).
pub(super) unsafe fn rule_decoy_watch(ctx: &mut Steer) {
    ctx.decoy = None;
    ctx.decoy_rockets = false;
    ctx.decoy_stop = STOP;
    ctx.decoy_left = 0.0;
    // v1.38.88: a brawler's target, left out of the same rules (brawl.rs)
    if let Some((e, x, y)) = ctx.brawl {
        ctx.decoy = Some((e, x, y, false));
        ctx.decoy_stop = ctx.brawl_stop;
        return;
    }
    let ship = ctx.creature;
    if !ENABLED.load(Ordering::Relaxed) || !sheet(ctx.profile).goes_close {
        return;
    }
    let now = read::<f64>(CLOCK);
    let (sx, sy) = (ctx.sx, ctx.sy);
    let plates = missiles::plates(ship, now);
    let Ok(mut g) = ROLES.try_lock() else { return };
    let m = g.get_or_insert_with(HashMap::new);
    if m.len() > 64 {
        m.retain(|_, r| (now - r.seen).abs() < FORGET);
    }
    // the friendly ships that draw an enemy's fire themselves
    let decoys: Vec<(usize, usize)> = m.iter().filter(|(_, o)| o.enemy != 0 && now >= o.seen && now - o.seen < 0.5).map(|(&s, o)| (s, o.enemy)).collect();
    // the nearest of the other friendly ships to (x, y) that draw no fire of `e`
    let friends = ctx.friends.clone();
    let nearest = |e: usize, x: f32, y: f32| {
        friends
            .iter()
            .filter(|f| !decoys.contains(&(f.0, e)))
            .map(|f| (f.1 - x).hypot(f.2 - y))
            .filter(|d| d.is_finite())
            .fold(f32::INFINITY, f32::min)
    };
    let new = || Role { seen: now, enemy: 0, since: now, going_in: false, brave: false, most: 0, plates0: 0, parts0: 0 };
    let r = m.entry(ship).or_insert_with(new);
    if !(now >= r.seen && now - r.seen < FORGET) {
        *r = new();
    }
    r.seen = now;
    r.most = r.most.max(plates);
    let pressed = pressure_only(ctx.retreat, ctx.hp);
    let able = !(ctx.leaving || (ctx.retreat && !pressed) || ctx.friends.is_empty() || leave::fire(ship).0);
    let (small, proxy) = if r.most < PLATES || !able { (false, false) } else { fit(plates, r.most, slow::is_slow(ship, now)) };
    let rockets = able && !ctx.retreat && !ctx.brave && light::is_light(ship);
    // the fall-back on pressure still holds against the 37 / 57 mm enemies
    let small = small && !ctx.retreat && !ctx.brave;
    let mut best: Option<(usize, f32, f32, f32)> = None;
    let mut best_score: Option<f32> = None;
    if small || proxy || rockets {
        let taken = |e: usize| decoys.iter().any(|&(s, x)| x == e && s != ship);
        let lures = |e: usize, i: &foes::Info| rockets && i.rockets_only && !taken(e) && !target::burning(e);
        let draws = |e: usize, i: &foes::Info| lures(e, i) || (small && i.small_only) || (proxy && i.heavy && has_proximity(e));
        let all: Vec<(usize, f32, f32, foes::Info)> =
            ctx.enemy_ships.iter().zip(&ctx.enemy_pos).map(|(&e, &(x, y))| (e, x, y, foes::info(e, now))).collect();
        for &(e, x, y, ref i) in &all {
            let d = (x - sx).hypot(y - sy);
            if !draws(e, i) || !(d.is_finite() && d > 1.0) {
                continue;
            }
            // the place it goes to
            let lure = lures(e, i);
            let slow = !i.small_only && !lure;
            let stop = if lure { ROCKET_STOP } else { stop_at(slow, nearest(e, x, y)) };
            let k = (1.0 - stop / d).max(0.0);
            let danger = danger(slow, e == r.enemy);
            let (px, py) = (sx + (x - sx) * k, sy + (y - sy) * k);
            if all.iter().any(|&(o, ox, oy, ref j)| o != e && !j.small_only && !draws(o, j) && !disarmed(o) && (ox - px).hypot(oy - py) < danger) {
                continue;
            }
            let score = d - if e == r.enemy { SWITCH } else { 0.0 } - if slow { PROXIMITY_FIRST } else { 0.0 };
            if best_score.is_none_or(|b| score < b) {
                best_score = Some(score);
                best = Some((e, x, y, d));
            }
        }
    }
    let e = best.map_or(0, |b| b.0);
    if e != r.enemy {
        if DEBUG_LOG.load(Ordering::Relaxed) {
            let parts = biggun::parts(ship);
            if r.enemy != 0 {
                log::info!(
                    "hf_elite_pilots: DECOY end {ship:#x} t {now:.2} | for {:#x}, {:.1} s | plates {} -> {plates}, parts {} -> {parts}",
                    r.enemy,
                    now - r.since,
                    r.plates0,
                    r.parts0
                );
            }
            if let Some(b) = best {
                log::info!(
                    "hf_elite_pilots: DECOY start {ship:#x} t {now:.2} | {} enemy {e:#x} at {:.0} u | plates {plates}, parts {parts}",
                    match foes::info(e, now) {
                        i if i.small_only => "37 / 57 mm",
                        i if i.rockets_only => "light ally, rocket launcher",
                        _ => "180 mm proximity",
                    },
                    b.3
                );
            }
        }
        (r.enemy, r.since, r.going_in, r.plates0, r.parts0) = (e, now, false, plates, biggun::parts(ship));
    }
    if let Some((e, x, y, d)) = best {
        let others = nearest(e, x, y);
        let i = foes::info(e, now);
        ctx.decoy_rockets = i.rockets_only;
        r.brave = !i.small_only && !i.rockets_only;
        ctx.decoy_stop = if i.rockets_only { ROCKET_STOP } else { stop_at(r.brave, others) };
        r.going_in = closes_in(r.going_in, d, others, ctx.decoy_stop, i.rockets_only);
        ctx.decoy = Some((e, x, y, r.going_in));
        if r.brave && r.going_in {
            ctx.decoy_left = d - ctx.decoy_stop.max(others - LEAD);
        }
    }
}

/// The way in, after rule_press.
pub(super) unsafe fn rule_decoy(ctx: &mut Steer) {
    ctx.decoy_in = false;
    let dodging = ctx.missiles_on_us > 0 || !ctx.shots.is_empty() || ctx.anti.is_some() || ctx.volley.is_some() || ctx.volley_in.is_some() || ctx.rocket_aim.is_some();
    if let Some((_, x, y, true)) = ctx.decoy {
        let (dx, dy) = (x - ctx.sx, y - ctx.sy);
        let d = dx.hypot(dy);
        // not to the rockets past a 180 mm enemy with proximity shells (heavy.rs)
        let barred = ctx.decoy_rockets && heavy::way_too_close(&ctx.heavies, (ctx.sx, ctx.sy), (x, y), ROCKET_STOP);
        if !dodging && !barred && ctx.dodges && !ctx.strike_on && !ctx.press && d.is_finite() && d > 1.0 && !boost::engine_locked(ctx.creature) {
            let n = ctx.nx.hypot(ctx.ny);
            let n = if n.is_finite() && n > 1.0e-3 { n } else { 1.0 };
            (ctx.nx, ctx.ny) = (dx / d * n, dy / d * n);
            ctx.decoy_in = true;
        }
    }
    ctx.ctrace.push(("decoy", ctx.nx, ctx.ny));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn who_draws_the_fire() {
        // a Paladin Mk2 has 24 plates
        assert_eq!(fit(24, 24, false), (true, false));
        assert_eq!(fit(24, 24, true), (true, true));
        assert_eq!(fit(17, 17, true), (true, false));
        assert_eq!(fit(16, 16, true), (false, false));
        // a plate lost in the battle does not end it
        assert_eq!(fit(12, 17, false), (true, false));
        // half of the plates gone
        assert_eq!(fit(20, 40, true), (false, false));
        assert_eq!(fit(21, 40, true), (true, true));
    }

    #[test]
    fn nearest_by_far_enough() {
        // further out than the others, or not clearly nearest: goes in, then holds until the lead shrinks
        assert!(closes_in(false, 1200.0, 900.0, STOP, false) && closes_in(false, 850.0, 900.0, STOP, false));
        assert!(closes_in(true, 680.0, 900.0, STOP, false) && !closes_in(true, 640.0, 900.0, STOP, false));
        assert!(!closes_in(false, 680.0, 900.0, STOP, false));
        // never too close, nor alone
        assert!(!closes_in(true, 440.0, 300.0, STOP, false) && !closes_in(false, 900.0, f32::INFINITY, STOP, false));
        // slow: nearer than a friendly ship at 580 u, down to 300 u
        let near = stop_at(true, 580.0);
        assert!(near == 330.0 && closes_in(true, 440.0, 580.0, near, false) && !closes_in(true, 325.0, 580.0, near, false));
        assert!(stop_at(true, 380.0) == 300.0 && stop_at(true, 1200.0) == 450.0 && stop_at(true, f32::INFINITY) == 450.0);
        assert!(stop_at(false, 380.0) == 450.0);
    }

    #[test]
    fn nearest_to_the_rockets() {
        // the others at 1200 u: in to 800, again over 900; never under 650
        assert!(closes_in(false, 950.0, 1200.0, ROCKET_STOP, true) && closes_in(true, 820.0, 1200.0, ROCKET_STOP, true));
        assert!(!closes_in(true, 790.0, 1200.0, ROCKET_STOP, true) && !closes_in(false, 880.0, 1200.0, ROCKET_STOP, true));
        assert!(!closes_in(true, 640.0, 500.0, ROCKET_STOP, true));
    }

    #[test]
    fn slows_down_before_the_place() {
        assert!(pace(2000.0) == PACE_MAX && pace(200.0) < 90.0 && pace(50.0) < 45.0 && pace(-10.0) == 0.0);
    }

    #[test]
    fn other_dangerous_enemy() {
        assert!(danger(false, true) == 700.0 && danger(true, false) == 500.0 && danger(true, true) == 450.0);
    }
}
