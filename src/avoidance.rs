//! v1.38.64 (Stereosourcil's yes, 30/12): during a missile dodge, the game's obstacle avoidance no longer cancels the
//! course, except in front of a real collision.
//!
//! AiShipTick lists the bodies around the ship (AiShip_ScanObstacles 0x14024cc20, called at 0x140064e6f; list head at
//! ship+0xd78, range 4 x speed within 200..800), then adds to our unit course, for each one the ship gets closer to
//! within 10 s, a push away from it of (1 - t / 10)^2 (0x140064ea0..0x140064f40). Measured on 919 samples of 14 logs, a
//! nearby ship weighs 2 to 4 times our course; the missiles nothing. Missile ends on allies: 5 of 83 hit without a push
//! against the course in the last 1.2 s, 6 of 19 with one (A2, 30/12 21:46 log: 184 -> 117 u/s before the impact).
//!
//! While a dodge is asked (`ask`, from the steering, same tick), this hook, right after the scan, zeroes the direction
//! of the listed bodies the ship is not about to run into: the game then gives them a push of 0. The list itself is
//! left alone (the game frees it on the next tick), nothing else in the tick reads it.
//!
//!     0x140064e74  49 8b 8e 78 0d 00 00   mov rcx, [r14+0xd78]
//!
//! r14 = the ship. Only reached from the scan's return. Not a site of hf_ai (0x140064a8d, 0x140065744) nor hf_ally
//! (0x140064a96, 0x140064f58, 0x140065734, 0x140065750); hf_perf only times the call just before.

use std::collections::HashMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use patchy::{PatchSession, ReturnType, Trampoline};

use crate::game::{body_velocity, read, root_body, CLOCK};

const SITE: usize = 0x1_4006_4e74;
const SITE_BYTES: [u8; 7] = [0x49, 0x8b, 0x8e, 0x78, 0x0d, 0x00, 0x00];
/// Ship: head of the obstacle list (a ring: next at +0, the obstacle at +0x10).
const OFF_LIST: usize = 0xd78;
const OFF_LINK_OBSTACLE: usize = 0x10;
/// Obstacle: velocity, radius, unit direction from the ship, distance between the two hulls' circles.
const OFF_VEL: usize = 0x10;
const OFF_OBSTACLE_RADIUS: usize = 0x18;
const OFF_DIR: usize = 0x1c;
const OFF_GAP: usize = 0x24;
/// Body: the radius the scan uses.
const OFF_BODY_RADIUS: usize = 0x20c;
const MAX_OBSTACLES: usize = 256;

/// An obstacle keeps its push when the two circles come this close (u)...
const COLLISION_MARGIN: f32 = 60.0;
/// ...within this many seconds, at the present speed or with the engines pushing along the course.
const COLLISION_SECONDS: f32 = 2.0;
/// What an ally holds along its course (median of 542 reversals, u/s2).
const COURSE_ACCEL: f32 = 80.0;
/// A dodge asked lasts this long unless asked again (the steering asks every tick).
const ASK_SECONDS: f64 = 0.1;
const MAX_SHIPS: usize = 64;

static CONFIGURED: AtomicBool = AtomicBool::new(true);
static INSTALLED: AtomicBool = AtomicBool::new(false);
static LOGGED_PANIC: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy)]
struct Run {
    since: f64,
    until: f64,
    /// our unit course
    course: (f32, f32),
    /// strongest push against the course taken away
    removed: f32,
    /// ticks with a push taken away / with an obstacle kept (collision)
    ticks: u32,
    kept: u32,
}

static RUNS: Mutex<Option<HashMap<usize, Run>>> = Mutex::new(None);

#[derive(Clone, Copy)]
struct Obstacle {
    vel: (f32, f32),
    radius: f32,
    dir: (f32, f32),
    gap: f32,
}

pub fn configure(on: bool) {
    CONFIGURED.store(on, Ordering::Relaxed);
}

/// Asks for the course (any length) to be kept whole for `creature`, this tick and for ASK_SECONDS.
pub fn ask(creature: usize, now: f64, nx: f32, ny: f32) {
    let n = nx.hypot(ny);
    if !INSTALLED.load(Ordering::Relaxed) || !now.is_finite() || creature < 0x10000 || !(n.is_finite() && n > 1.0e-3) {
        return;
    }
    let course = (nx / n, ny / n);
    let Ok(mut g) = RUNS.try_lock() else { return };
    let m = g.get_or_insert_with(HashMap::new);
    if m.len() > MAX_SHIPS && !m.contains_key(&creature) {
        m.retain(|_, r| (now - r.until).abs() < 30.0);
    }
    if let Some(r) = m.get_mut(&creature) {
        if now >= r.since && now <= r.until {
            r.until = now + ASK_SECONDS;
            r.course = course;
            return;
        }
    }
    m.insert(creature, Run { since: now, until: now + ASK_SECONDS, course, removed: 0.0, ticks: 0, kept: 0 });
}

/// Called every tick from the steering: the line to log once a dodge has ended (None when no push was taken away nor
/// kept).
pub fn note(creature: usize, now: f64) -> Option<String> {
    let Ok(mut g) = RUNS.try_lock() else { return None };
    let m = g.as_mut()?;
    let r = m.get(&creature).copied()?;
    if now >= r.since && now <= r.until {
        return None;
    }
    m.remove(&creature);
    if now < r.since || (r.ticks == 0 && r.kept == 0) {
        return None;
    }
    Some(format!(
        "AVOID {creature:#x} t {:.2} | dodge {:.2} s | push of the neighbours ignored {} ticks, up to {:.2} against the course | kept (collision) {} ticks",
        r.since,
        r.until - ASK_SECONDS - r.since,
        r.ticks,
        r.removed,
        r.kept
    ))
}

/// The game's push away from this obstacle, for a ship moving at `vel` (0x140064ea4..0x140064f2c).
fn push(o: &Obstacle, vel: (f32, f32)) -> (f32, f32) {
    let closing = (vel.0 - o.vel.0) * o.dir.0 + (vel.1 - o.vel.1) * o.dir.1;
    let t = if o.gap > 0.0 { o.gap } else { 0.1 } / closing;
    if !(t > 0.0 && t <= 10.0) {
        return (0.0, 0.0);
    }
    let w = (1.0 - t / 10.0) * (1.0 - t / 10.0);
    (-o.dir.0 * w, -o.dir.1 * w)
}

/// Whether the ship is about to run into the obstacle: at its present speed, or pushed along its course.
fn collides(o: &Obstacle, own_radius: f32, vel: (f32, f32), course: (f32, f32)) -> bool {
    let reach = own_radius + o.radius;
    let distance = o.gap + reach;
    let values = [o.vel.0, o.vel.1, o.dir.0, o.dir.1, distance, reach, vel.0, vel.1];
    if values.iter().any(|v| !v.is_finite()) {
        return true; // unknown: the game's push stays
    }
    let steps = (COLLISION_SECONDS / 0.1).round() as i32;
    [0.0, COURSE_ACCEL].iter().any(|accel| {
        (0..=steps).any(|i| {
            let t = i as f32 * 0.1;
            let gained = 0.5 * accel * t * t;
            let x = o.dir.0 * distance + (o.vel.0 - vel.0) * t - course.0 * gained;
            let y = o.dir.1 * distance + (o.vel.1 - vel.1) * t - course.1 * gained;
            x.hypot(y) - reach < COLLISION_MARGIN
        })
    })
}

unsafe fn after_scan(creature: usize) {
    if creature < 0x10000 {
        return;
    }
    let now = read::<f64>(CLOCK);
    // only ships asked by the steering (allied AI ships dodging a missile); enemies are never in the map
    let Ok(mut g) = RUNS.try_lock() else { return };
    let Some(r) = g.as_mut().and_then(|m| m.get_mut(&creature)) else { return };
    if !(now >= r.since && now <= r.until) {
        return;
    }
    let (Some(vel), Some(root)) = (body_velocity(creature), root_body(creature)) else { return };
    let own_radius = read::<f32>(root + OFF_BODY_RADIUS);
    let head = read::<usize>(creature + OFF_LIST);
    if head < 0x10000 {
        return;
    }
    let (mut px, mut py, mut kept) = (0.0f32, 0.0f32, false);
    let mut link = read::<usize>(head);
    for _ in 0..MAX_OBSTACLES {
        if link == head || link < 0x10000 {
            break;
        }
        let node = read::<usize>(link + OFF_LINK_OBSTACLE);
        link = read::<usize>(link);
        if node < 0x10000 {
            continue;
        }
        let pair = |offset: usize| (read::<f32>(node + offset), read::<f32>(node + offset + 4));
        let o = Obstacle {
            vel: pair(OFF_VEL),
            radius: read::<f32>(node + OFF_OBSTACLE_RADIUS),
            dir: pair(OFF_DIR),
            gap: read::<f32>(node + OFF_GAP),
        };
        let p = push(&o, vel);
        if p == (0.0, 0.0) {
            continue;
        }
        if collides(&o, own_radius, vel, r.course) {
            kept = true;
            continue;
        }
        px += p.0;
        py += p.1;
        ((node + OFF_DIR) as *mut f32).write_unaligned(0.0);
        ((node + OFF_DIR + 4) as *mut f32).write_unaligned(0.0);
    }
    if px != 0.0 || py != 0.0 {
        r.ticks = r.ticks.saturating_add(1);
        r.removed = r.removed.max(-(px * r.course.0 + py * r.course.1));
    }
    if kept {
        r.kept = r.kept.saturating_add(1);
    }
}

unsafe extern "C" fn on_scanned(creature: usize) {
    if catch_unwind(AssertUnwindSafe(|| after_scan(creature))).is_err() && !LOGGED_PANIC.swap(true, Ordering::Relaxed) {
        log::error!("hf_elite_pilots: a panic was caught in the obstacle hook and ignored");
    }
}

/// Installs the hook in its own session: a clash with another mod only turns this rule off.
pub unsafe fn install() -> Result<(), String> {
    if !CONFIGURED.load(Ordering::Relaxed) {
        return Ok(());
    }
    let found = std::slice::from_raw_parts(SITE as *const u8, SITE_BYTES.len());
    if found != &SITE_BYTES[..] {
        return Err(format!("obstacle site {SITE:#x}: unexpected bytes {found:02x?} (another mod?)"));
    }
    let mut t = Trampoline::new();
    t.preserved_call(on_scanned as *const (), &[0x4c, 0x89, 0xf1], &[], ReturnType::None); // mov rcx, r14
    t.bytes(&SITE_BYTES); // replay: mov rcx, [r14+0xd78]
    t.absolute_jump(SITE + SITE_BYTES.len());
    let mut session = PatchSession::new();
    session.detour_trampoline(SITE, SITE_BYTES.len(), t).map_err(|e| e.to_string())?;
    session.install_permanently().map_err(|e| e.to_string())?;
    INSTALLED.store(true, Ordering::Relaxed);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn obstacle(x: f32, y: f32, vel: (f32, f32)) -> Obstacle {
        let d = x.hypot(y);
        Obstacle { vel, radius: 60.0, dir: (x / d, y / d), gap: d - 120.0 }
    }

    /// A2, 30/12 21:46 log, t 157.38: the player ahead and below, A1 above right, both far enough.
    #[test]
    fn neighbours_that_will_not_be_hit_are_ignored() {
        let (vel, course) = ((130.0, 131.0), (0.76, 0.64));
        for o in [obstacle(190.0, 425.0, (30.0, 91.0)), obstacle(401.0, -416.0, (-57.0, 106.0))] {
            let p = push(&o, vel);
            assert!(p.0 * course.0 + p.1 * course.1 < 0.0 || p.0 < 0.0);
            assert!(!collides(&o, 60.0, vel, course));
        }
    }

    #[test]
    fn a_real_collision_keeps_the_push() {
        let course = (1.0, 0.0);
        // straight ahead, closing at 200 u/s
        assert!(collides(&obstacle(400.0, 0.0, (0.0, 0.0)), 60.0, (200.0, 0.0), course));
        // the ship is still slow: its engines would take it there
        assert!(collides(&obstacle(300.0, 0.0, (0.0, 0.0)), 60.0, (20.0, 0.0), course));
        // side by side at the same speed
        assert!(!collides(&obstacle(0.0, 300.0, (200.0, 0.0)), 60.0, (200.0, 0.0), course));
        // unreadable values: the game keeps its push
        assert!(collides(&obstacle(400.0, 0.0, (f32::NAN, 0.0)), 60.0, (0.0, 0.0), course));
    }

    #[test]
    fn no_push_from_what_moves_away() {
        assert_eq!(push(&obstacle(300.0, 0.0, (100.0, 0.0)), (50.0, 0.0)), (0.0, 0.0));
        assert!(push(&obstacle(300.0, 0.0, (0.0, 0.0)), (100.0, 0.0)).0 < -0.6);
    }
}
