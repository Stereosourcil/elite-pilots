//! CLEARGUN (v1.38.97, Stereosourcil, 01/01: "pourquoi le Sebastopol se retient de tirer par moment? Surtout à la fin"). 21:55
//! log: its magazines full, an enemy 550 to 750 u under it, 0 to 3 degrees off the vertical, not a shot for 20 s: both its
//! 305 mm turrets have its own hull below them, and the game does not let a gun fire through it (enemy_guns.rs).
//! When none of a ship's biggest guns has a clear line to its target and one of them is full, the ship slides across the
//! line to the target, the shorter way, until one is clear. No boost and no sprint; the dodges go first.

use super::*;

static ENABLED: AtomicBool = AtomicBool::new(true);

const RANGE: f32 = 1400.0;
/// Blocked for this long before it moves (s).
const BLOCKED_SECONDS: f64 = 0.5;
/// Clear once the sector is open this far on each side (deg): the hull rolls.
const CLEAR_MARGIN: i32 = 4;
/// The places looked at, across the line to the target (u).
const STEP: f32 = 50.0;
const STEPS: i32 = 16;
/// Each more gun cleared is worth this much more way; the other side than the one under way costs this much (u).
const GUN_WORTH: f32 = 100.0;
const TURN_COST: f32 = 200.0;
/// The places stay this far from the edges and from friendly ships (u).
const EDGE: f32 = 150.0;
const LOWEST_Y: f32 = GROUND_FLOOR_Y - 150.0;
const FRIEND_GAP: f32 = 200.0;
const SPEED: f32 = 130.0;
const BRAKE: f32 = 25.0;
const FORGET: f64 = 0.5;

struct Slide {
    seen: f64,
    /// blocked since
    since: f64,
    on: bool,
    side: f32,
    told_none: bool,
}

static SLIDES: Mutex<Option<HashMap<usize, Slide>>> = Mutex::new(None);

pub(crate) fn configure(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
    log::info!("hf_elite_pilots: CLEARGUN allies slide aside when their own hull blocks their biggest guns: {on}");
}

/// The ship's biggest guns (rockets left out): (calibre key, full, firing sectors and hull angle; None = never blocked).
unsafe fn biggest(ship: usize) -> Vec<(i32, bool, Option<(usize, f32)>)> {
    let mut guns = Vec::new();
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
            let Some((key, size, _)) = foes::gun_stats(gun) else { continue };
            if key > *BIG_KEYS.end() || size < 1.0 {
                continue;
            }
            guns.push((key, read::<f32>(gun + OFF_GUN_LOADED) >= size, own_hull_sectors(gun)));
        }
    }
    let top = guns.iter().map(|g| g.0).max().unwrap_or(0);
    guns.retain(|g| g.0 == top);
    guns
}

/// The sector (deg) of a gun aimed along (dx, dy), its hull at angle `hull` (same angles as enemy_guns.rs `next_fire`).
fn sector((dx, dy): (f32, f32), hull: f32) -> i32 {
    let rel = -dx.atan2(dy) - hull;
    if rel.is_finite() { (rel.rem_euclid(std::f32::consts::TAU).to_degrees() as i32).clamp(0, 359) } else { 0 }
}

/// Where to slide: (side, u to go). `clear`: how many of the guns are clear from a place; `free`: the ship can go there;
/// `across`: unit vector across the line to the target; `side`: the one under way, 0 = none.
fn place(s: (f32, f32), across: (f32, f32), side: f32, clear: impl Fn((f32, f32)) -> u32, free: impl Fn((f32, f32)) -> bool) -> Option<(f32, f32)> {
    let mut best: Option<(f32, f32, f32)> = None;
    for sd in [1.0f32, -1.0] {
        for i in 1..=STEPS {
            let go = i as f32 * STEP;
            let p = (s.0 + across.0 * sd * go, s.1 + across.1 * sd * go);
            if !free(p) {
                break;
            }
            let n = clear(p);
            let cost = go - GUN_WORTH * n as f32 + if side != 0.0 && sd != side { TURN_COST } else { 0.0 };
            if n > 0 && best.is_none_or(|b| cost < b.2) {
                best = Some((sd, go, cost));
            }
        }
    }
    best.map(|b| (b.0, b.1))
}

fn pace(left: f32) -> f32 {
    (2.0 * BRAKE * left.max(0.0)).sqrt().min(SPEED)
}

/// After rule_target, before the shell and missile rules.
pub(super) unsafe fn rule_clear_guns(ctx: &mut Steer) {
    ctx.clear_guns = 0.0;
    let ship = ctx.creature;
    let now = read::<f64>(CLOCK);
    let dodging = ctx.missiles_on_us > 0 || !ctx.shots.is_empty() || ctx.anti.is_some() || ctx.volley.is_some() || ctx.volley_in.is_some() || ctx.rocket_aim.is_some();
    if !ENABLED.load(Ordering::Relaxed)
        || dodging
        || ctx.leaving
        || ctx.retreat
        || !ctx.dodges
        || ctx.strike_on
        || ctx.rearm
        || ctx.brawl.is_some()
        || ctx.heavy_loaded
        || (ctx.heavy_hold && ctx.slow_hold <= 0.0)
        || !allied_ai(ship)
        || leave::fire(ship).0
        || boost::engine_locked(ship)
    {
        return;
    }
    let target = read::<usize>(ship + OFF_TARGET);
    let Some((ex, ey)) = ctx.enemy_ships.iter().zip(&ctx.enemy_pos).find(|e| *e.0 == target).map(|e| *e.1) else { return };
    let s = (ctx.sx, ctx.sy);
    let (dx, dy) = (ex - s.0, ey - s.1);
    let d = dx.hypot(dy);
    if !(d.is_finite() && d > 50.0 && d < RANGE) {
        return;
    }
    let guns = biggest(ship);
    let clear = |from: (f32, f32), margin: i32| {
        let to = (ex - from.0, ey - from.1);
        guns.iter()
            .filter(|g| {
                g.2.is_none_or(|(sectors, hull)| {
                    let deg = sector(to, hull);
                    (-margin..=margin).all(|k| read::<f32>(sectors + (deg + k).rem_euclid(360) as usize * 4) != 0.0)
                })
            })
            .count() as u32
    };
    let Ok(mut g) = SLIDES.try_lock() else { return };
    let m = g.get_or_insert_with(HashMap::new);
    if m.len() > 64 {
        m.retain(|_, v| (now - v.seen).abs() < 10.0);
    }
    let debug = DEBUG_LOG.load(Ordering::Relaxed);
    let was = m.get(&ship).is_some_and(|v| v.on && now >= v.seen && now - v.seen < FORGET);
    if !guns.iter().any(|g| g.1) || clear(s, if was { CLEAR_MARGIN } else { 0 }) > 0 {
        if m.remove(&ship).is_some_and(|v| v.on) && debug {
            log::info!("hf_elite_pilots: CLEARGUN end {ship:#x} t {now:.2} | {} of its {} biggest guns clear of its hull", clear(s, 0), guns.len());
        }
        return;
    }
    let new = || Slide { seen: now, since: now, on: false, side: 0.0, told_none: false };
    let v = m.entry(ship).or_insert_with(new);
    if !(now >= v.seen && now - v.seen < FORGET) {
        *v = new();
    }
    v.seen = now;
    if now - v.since < BLOCKED_SECONDS {
        return;
    }
    let across = (-dy / d, dx / d);
    // not onto a friendly ship; away from one already there is fine
    let crowded = |p: (f32, f32)| ctx.friends.iter().any(|f| (f.1 - p.0).hypot(f.2 - p.1) < FRIEND_GAP.min((f.1 - s.0).hypot(f.2 - s.1)));
    let free = |p: (f32, f32)| {
        p.0.abs() < (ARENA_X - EDGE).max(s.0.abs()) && p.1 > (CEILING_Y + EDGE).min(s.1) && p.1 < LOWEST_Y.max(s.1) && !crowded(p) && !heavy::way_too_close(&ctx.heavies, s, p, 0.0)
    };
    let Some((side, left)) = place(s, across, v.side, |p| clear(p, CLEAR_MARGIN), free) else {
        if debug && !v.told_none {
            log::info!("hf_elite_pilots: CLEARGUN {ship:#x} t {now:.2} | its hull blocks its {} biggest guns toward {target:#x}, no free place aside", guns.len());
        }
        (v.told_none, v.on) = (true, false);
        return;
    };
    if !v.on && debug {
        log::info!(
            "hf_elite_pilots: CLEARGUN start {ship:#x} t {now:.2} | its hull blocks its {} biggest guns (calibre {}) toward {target:#x} at {d:.0} u, {:.0} deg off straight down | {left:.0} u to the {}",
            guns.len(),
            guns.first().map_or(0, |g| g.0),
            dx.abs().atan2(dy).to_degrees(),
            if across.0 * side > 0.0 { "right" } else { "left" }
        );
    }
    (v.on, v.side) = (true, side);
    let n = ctx.nx.hypot(ctx.ny);
    let n = if n.is_finite() && n > 1.0e-3 { n } else { 1.0 };
    (ctx.nx, ctx.ny) = (across.0 * side * n, across.1 * side * n);
    ctx.clear_guns = left;
    ctx.ctrace.push(("cleargun", ctx.nx, ctx.ny));
}

/// Once the thrust is capped at 1.0 (rule_easy_thrust): the speed of the slide.
pub(super) unsafe fn rule_clear_guns_pace(ctx: &mut Steer) {
    if ctx.easy && ctx.clear_guns > 0.0 {
        crate::sprint::pace(ctx.creature, read::<f64>(CLOCK), crate::sprint::cruise(pace(ctx.clear_guns)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Guns blocked within 20 degrees of straight down, target 700 u under the ship.
    fn blocked_below(p: (f32, f32)) -> u32 {
        (((0.0 - p.0).abs()).atan2(-300.0 - p.1).to_degrees() > 20.0) as u32
    }

    #[test]
    fn slides_the_shorter_way() {
        let s = (30.0, -1000.0);
        let across = (-1.0, 0.0);
        // right is nearer (30 u already), 255 u are needed
        assert_eq!(place(s, across, 0.0, blocked_below, |_| true), Some((-1.0, 250.0)));
        // the side under way is kept
        assert_eq!(place(s, across, 1.0, blocked_below, |_| true), Some((1.0, 300.0)));
        // a wall on that side
        assert_eq!(place(s, across, 0.0, blocked_below, |p| p.0 < 200.0), Some((1.0, 300.0)));
        assert_eq!(place(s, across, 0.0, |_| 0, |_| true), None);
    }

    #[test]
    fn a_little_further_for_two_guns() {
        let two = |p: (f32, f32)| (p.0 >= 100.0) as u32 + (p.0 >= 150.0) as u32;
        assert_eq!(place((0.0, -1000.0), (1.0, 0.0), 0.0, two, |_| true), Some((1.0, 150.0)));
        let far = |p: (f32, f32)| (p.0 >= 100.0) as u32 + (p.0 >= 400.0) as u32;
        assert_eq!(place((0.0, -1000.0), (1.0, 0.0), 0.0, far, |_| true), Some((1.0, 100.0)));
    }

    #[test]
    fn sectors_follow_the_aim_and_the_hull() {
        // a gun angle and an aim agree when angle + atan2(x, y) is 0 (next_fire)
        assert_eq!(sector((0.0, 1.0), 0.0), 0);
        assert!((269..=270).contains(&sector((1.0, 0.0), 0.0)) && (89..=90).contains(&sector((-1.0, 0.0), 0.0)));
        assert!((349..=350).contains(&sector((0.0, 1.0), 10.0f32.to_radians())));
        assert!(pace(1000.0) == SPEED && pace(50.0) < 60.0);
    }
}
