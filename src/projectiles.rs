//! Missiles, shells and rockets in flight: the per-tick lists the steering rules read, and the stray missile sides.
//! Split out of lib.rs in v1.38.0.

use crate::*;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;

/// Slower bodies with the bullet flag (spent, falling) are not worth dodging.
pub(crate) const MIN_SHELL_SPEED: f32 = 150.0;
/// v1.33.0: a rocket (a bullet body fired by an enemy carrying rocket launchers, foes.rs) counts from this speed: the
/// RSZO 220's rockets leave at 150 u/s (the game's ammo table), under MIN_SHELL_SPEED.
pub(crate) const MIN_ROCKET_SPEED: f32 = 40.0;
/// v1.33.0: rocket bodies already logged (ROCKET line, debug_log).
pub(crate) static ROCKETS_SEEN: Mutex<Option<HashMap<usize, f64>>> = Mutex::new(None);
/// v1.0 (loose missiles): a missile that targeted a friendly ship (the player's or an ally) in the last this many
/// seconds is still a threat when it no longer targets anyone. The game's missiles let go of their target 0.3-1 s
/// before contact (100 u from the ship's centre in the median, MEND lines of the 28/11 16:25 log: 24 ends out of 29)
/// and fly on straight; the allies forgot them at once (one turned and boosted along the missile's line after it
/// let go 191 u away: -17 %). The stray rule above never saw them either: the side flag it tested is 0 on missiles.
pub(crate) const MISSILE_MEMORY_SECONDS: f64 = 2.0;
/// v1.35.2: last side reason logged per (ship, missile body).
pub(crate) static STRAY_SIDES: Mutex<Option<HashMap<(usize, usize), &'static str>>> = Mutex::new(None);

/// v1.35.2: logs the side taken for a missile not locked on the ship, once per reason change (debug_log).
pub(crate) fn note_stray_side(creature: usize, body: usize, why: &'static str, now_off: f32, pred: f32, t: f32, allied: bool) {
    if !DEBUG_LOG.load(Ordering::Relaxed) {
        return;
    }
    let Ok(mut g) = STRAY_SIDES.try_lock() else {
        return;
    };
    let m = g.get_or_insert_with(HashMap::new);
    if m.len() > 256 {
        m.clear();
    }
    if m.get(&(creature, body)) == Some(&why) {
        return;
    }
    m.insert((creature, body), why);
    let now = unsafe { read::<f64>(CLOCK) };
    log::info!("hf_elite_pilots: STRAY {creature:#x} t {now:.2} | missile {body:#x} in {t:.2} s | offset {now_off:+.0} u, at impact {pred:+.0} u | {why}{}", if allied { " | allied missile" } else { "" });
}
// ---- Guided missiles (refreshed ten times a second, shared by every Artillerie ship) ----
pub(crate) struct Missiles {
    pub(crate) next_scan: f64,
    pub(crate) last_scan: f64,
    /// (missile target node, x, y, vx, vy, fired by the enemy)
    pub(crate) list: Vec<(usize, f32, f32, f32, f32, bool)>,
    /// v0.99: the missile body of each entry of `list` (same index), to follow one missile from scan to scan.
    pub(crate) bodies: Vec<usize>,
    /// v1.0: (missile body, friendly ship it targeted, clock of the last scan it did) for MISSILE_MEMORY_SECONDS.
    pub(crate) recent: Vec<(usize, usize, f64)>,
}
pub(crate) static MISSILES: Mutex<Missiles> = Mutex::new(Missiles {
    next_scan: 0.0,
    last_scan: 0.0,
    list: Vec::new(),
    bodies: Vec::new(),
    recent: Vec::new(),
});

/// Categories of fast enemy projectiles already reported (v0.58): to find the rockets' category in the log.
pub(crate) static SEEN_CATEGORIES: Mutex<Vec<(u32, u8)>> = Mutex::new(Vec::new());

/// Logs once per category a fast enemy projectile that is not a missile (debug log only).
pub(crate) unsafe fn note_unknown_projectile(body: usize, category: u32) {
    if !DEBUG_LOG.load(Ordering::Relaxed) || !(read::<f32>(body + OFF_BODY_ALIGNMENT) < 0.0) {
        return;
    }
    let b2: usize = read(body + OFF_BODY_B2);
    if !plausible(b2) {
        return;
    }
    let speed = (read::<f32>(b2 + OFF_B2_VEL_X) * B2_TO_GAME).hypot(read::<f32>(b2 + OFF_B2_VEL_Y) * B2_TO_GAME);
    if !(speed > 100.0) {
        return;
    }
    let bullet = read::<u8>(body + OFF_BODY_BULLET);
    if let Ok(mut seen) = SEEN_CATEGORIES.try_lock() {
        if seen.len() < 32 && !seen.contains(&(category, bullet)) {
            seen.push((category, bullet));
            log::info!(
                "hf_elite_pilots: enemy projectile category {category:#x} (bullet flag {bullet}, speed {speed:.0}) seen for the first time"
            );
        }
    }
}

pub(crate) unsafe fn refresh_missiles(missiles: &mut Missiles, now: f64) {
    if now < missiles.last_scan {
        missiles.next_scan = 0.0; // the game clock restarted: a new battle
        missiles.recent.clear();
    }
    if now < missiles.next_scan {
        return;
    }
    missiles.next_scan = now + 0.1;
    missiles.last_scan = now;
    missiles.list.clear();
    missiles.bodies.clear();
    missiles.recent.retain(|e| now - e.2 <= MISSILE_MEMORY_SECONDS && e.2 <= now);
    let count = read::<u32>(BODY_COUNT) as usize;
    let stats: StatsFn = std::mem::transmute(STATS_LOOKUP);
    for index in 0..count.min(MAX_BODIES) {
        let body: usize = read(BODIES + index * 8);
        if !plausible(body) || read::<i32>(body + OFF_STATE) == 0 {
            continue;
        }
        let record = stats(read::<i32>(body + OFF_BODY_STATS_ID));
        if record.is_null() {
            continue;
        }
        let category = read::<u32>(record as usize + OFF_STATS_CATEGORY);
        if category != CATEGORY_TACTICAL_MISSILE && category != CATEGORY_STRATEGIC_MISSILE {
            note_unknown_projectile(body, category);
            continue;
        }
        let (x, y) = (read::<f32>(body + OFF_BODY_POS_X), read::<f32>(body + OFF_BODY_POS_Y));
        if x.is_finite() && y.is_finite() {
            let b2: usize = read(body + OFF_BODY_B2);
            let (mut vx, mut vy) = (0.0f32, 0.0f32);
            if plausible(b2) {
                vx = read::<f32>(b2 + OFF_B2_VEL_X) * B2_TO_GAME;
                vy = read::<f32>(b2 + OFF_B2_VEL_Y) * B2_TO_GAME;
                if !vx.is_finite() || !vy.is_finite() {
                    (vx, vy) = (0.0, 0.0);
                }
            }
            let enemy = read::<f32>(body + OFF_BODY_ALIGNMENT) < 0.0;
            let target = read::<usize>(body + OFF_BODY_TARGET);
            missiles.list.push((target, x, y, vx, vy, enemy));
            missiles.bodies.push(body);
            // v1.0: remember the missiles targeting a friendly ship
            if plausible(target) {
                let owner = if live_ship(target) { target } else { read::<usize>(target + OFF_NODE_OWNER) };
                if live_ship(owner) && read::<f32>(owner + OFF_SIDE) > 0.0 {
                    if let Some(e) = missiles.recent.iter_mut().find(|e| e.0 == body) {
                        *e = (body, owner, now);
                    } else if missiles.recent.len() < 256 {
                        missiles.recent.push((body, owner, now));
                    }
                }
            }
            if missiles.list.len() >= 256 {
                break;
            }
        }
    }
}

// ---- Enemy projectiles in flight (refreshed twenty times a second, shared by every allied ship) ----
pub(crate) struct Shells {
    pub(crate) next_scan: f64,
    pub(crate) last_scan: f64,
    /// (x, y, vx, vy) of every live projectile fired by the enemy side
    pub(crate) list: Vec<(f32, f32, f32, f32)>,
    /// v1.27.2: the ship that fired each shell of `list` (same index; 0 = unknown). Body_InitializeCannonShell
    /// 0x140052a80 links the firing creature as the shell's owner (Node +0xb8).
    pub(crate) owners: Vec<usize>,
    /// v1.33.0: whether each shell of `list` is a rocket (same index).
    pub(crate) rockets: Vec<bool>,
}
pub(crate) static SHELLS: Mutex<Shells> =
    Mutex::new(Shells { next_scan: 0.0, last_scan: 0.0, list: Vec::new(), owners: Vec::new(), rockets: Vec::new() });

/// v1.33.0: logs each rocket once (ROCKET, debug_log): its launcher, speed and the nearest allied AI ship.
pub(crate) unsafe fn note_rocket(body: usize, owner: usize, x: f32, y: f32, vx: f32, vy: f32, now: f64) {
    if !DEBUG_LOG.load(Ordering::Relaxed) {
        return;
    }
    let Ok(mut g) = ROCKETS_SEEN.try_lock() else { return };
    let m = g.get_or_insert_with(HashMap::new);
    if m.len() > 256 {
        m.retain(|_, t| (now - *t).abs() < 30.0);
    }
    if m.contains_key(&body) {
        m.insert(body, now);
        return;
    }
    m.insert(body, now);
    log::info!(
        "hf_elite_pilots: ROCKET t {now:.2} | from {owner:#x} | at {x:.0} {y:.0} v {vx:+.0} {vy:+.0} ({:.0} u/s)",
        vx.hypot(vy)
    );
}

/// Every body FireShell created (`bullet` flag) whose firing side is hostile to the player's (alignment < 0), with
/// its Box2D velocity (stored x 0.05, as Body_SetLinearVelocity writes it).
pub(crate) unsafe fn refresh_shells(shells: &mut Shells, now: f64) {
    if now < shells.last_scan {
        shells.next_scan = 0.0; // a new battle
    }
    if now < shells.next_scan {
        return;
    }
    shells.next_scan = now + 0.05;
    shells.last_scan = now;
    shells.list.clear();
    shells.owners.clear();
    shells.rockets.clear();
    let (mut speed_sum, mut speed_n) = (0.0f32, 0u32);
    let count = read::<u32>(BODY_COUNT) as usize;
    for index in 0..count.min(MAX_BODIES) {
        let body: usize = read(BODIES + index * 8);
        if !plausible(body) || read::<i32>(body + OFF_STATE) == 0 || read::<u8>(body + OFF_BODY_BULLET) != 1 {
            continue;
        }
        if !(read::<f32>(body + OFF_BODY_ALIGNMENT) < 0.0) {
            continue; // fired by the player's side (or unknown)
        }
        let b2: usize = read(body + OFF_BODY_B2);
        if !plausible(b2) {
            continue;
        }
        let (vx, vy) = (read::<f32>(b2 + OFF_B2_VEL_X) * B2_TO_GAME, read::<f32>(b2 + OFF_B2_VEL_Y) * B2_TO_GAME);
        let (x, y) = (read::<f32>(body + OFF_BODY_POS_X), read::<f32>(body + OFF_BODY_POS_Y));
        if !(x.is_finite() && y.is_finite() && vx.is_finite() && vy.is_finite()) {
            continue;
        }
        let speed = vx.hypot(vy);
        let owner = read::<usize>(body + OFF_NODE_OWNER);
        let owner = if live_ship(owner) { owner } else { 0 };
        // v1.33.0: a slow bullet from a ship carrying rocket launchers is one of its rockets
        let rocket = owner != 0 && speed > MIN_ROCKET_SPEED && foes::info(owner, now).rockets && {
            let ov = body_velocity(owner).unwrap_or((0.0, 0.0));
            (vx - ov.0).hypot(vy - ov.1) > MIN_ROCKET_SPEED
        };
        if speed > MIN_SHELL_SPEED || rocket {
            shells.list.push((x, y, vx, vy));
            shells.owners.push(owner);
            shells.rockets.push(rocket);
            if rocket {
                note_rocket(body, owner, x, y, vx, vy, now);
            } else {
                speed_sum += speed;
                speed_n += 1;
            }
            if shells.list.len() >= 1024 {
                break;
            }
        }
    }
    if speed_n > 0 {
        let mean = speed_sum / speed_n as f32;
        let old = fload(&SHELL_SPEED);
        if mean.is_finite() {
            SHELL_SPEED.store((0.8 * old + 0.2 * mean).clamp(300.0, 5000.0).to_bits(), Ordering::Relaxed);
        }
    }
}

/// Enemy shell speed (u/s), measured on the shells in flight (smoothed), and its default.
pub(crate) static SHELL_SPEED: AtomicU32 = AtomicU32::new(0x447a_0000); // 1000.0