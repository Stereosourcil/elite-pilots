//! Game memory: addresses and offsets of HighFleet Steam 1.163, and the readers (ships, bodies, velocities, health).
//! Split out of lib.rs in v1.38.0.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

/// Global creature list (Steam 1.163, same as hf_ai): stride 0x18, creature pointer at +8.
pub(crate) const CREATURES_BEGIN: usize = 0x1_43fa_a5d8;
pub(crate) const CREATURES_END: usize = 0x1_43fa_a5e0;
pub(crate) const MAX_CREATURES: usize = 128;
/// Body pointer array / count (`u32`), stats lookup `(id) -> record` (category at +0xb0), game clock (same as hf_ai).
pub(crate) const BODIES: usize = 0x1_43a3_3c90;
pub(crate) const BODY_COUNT: usize = 0x1_43a5_1150;
pub(crate) const MAX_BODIES: usize = 65_536;
pub(crate) const STATS_LOOKUP: usize = 0x1_4028_1e00;
pub(crate) const STATS_LOOKUP_PROLOGUE: [u8; 5] = [0x83, 0xf9, 0xff, 0x74, 0x22];
pub(crate) const CLOCK: usize = 0x1_43a1_19c0;
pub(crate) const CATEGORY_TACTICAL_MISSILE: u32 = 0x4000;
pub(crate) const CATEGORY_STRATEGIC_MISSILE: u32 = 0x800_0000;
pub(crate) type StatsFn = unsafe extern "C" fn(i32) -> *const u8;
pub(crate) const OFF_BODY_BULLET: usize = 0x1fc; // u8: 1 on every projectile FireShell creates
pub(crate) const OFF_BODY_ALIGNMENT: usize = 0x248; // f32: side of whoever fired it (< 0 = the enemy)
pub(crate) const OFF_BODY_B2: usize = 0x178; // b2Body*
pub(crate) const OFF_B2_VEL_X: usize = 0x40; // b2Body::m_linearVelocity (game velocity x 0.05)
pub(crate) const OFF_B2_VEL_Y: usize = 0x44;
pub(crate) const B2_TO_GAME: f32 = 20.0;
#[allow(dead_code)]
pub(crate) const OFF_TARGET: usize = 0xb00; // Creature*: the ship's current target

// ---- Creature offsets (same values as hf_ai's native_layout) ----
pub(crate) const OFF_SIDE: usize = 0xad4; // f32: > 0 = player's side
pub(crate) const OFF_AI_FLAG: usize = 0xbd4; // u8: 0 = flown by a player
pub(crate) const OFF_ORDER_ROLE: usize = 0xd70; // i32: 2 = bombing / strike-retreat
pub(crate) const OFF_REACH_0: usize = 0x1838; // f32: weapon reach, group 0
pub(crate) const OFF_REACH_1: usize = 0x183c; // f32: weapon reach, group 1
pub(crate) const OFF_CODE: usize = 0x28; // u8 class bits: & 0x2f == 0x2f for a ship
pub(crate) const OFF_STATE: usize = 0x48; // i32: 0 = not in the level
pub(crate) const OFF_DRIVER_STATE: usize = 0xbdc; // i32: 6 / 7 = dead or gone
pub(crate) const OFF_MODE: usize = 0xb48; // i32: 1 = airborne combat
pub(crate) const OFF_POS_X: usize = 0x1840; // f32 bounding-box centre
pub(crate) const OFF_POS_Y: usize = 0x1844;
pub(crate) const OFF_RADIUS: usize = 0x1850; // f32 bounding radius
pub(crate) const OFF_AI_AIM: usize = 0xbf8; // [f32; 2] aim direction of an AI ship's guns
pub(crate) const OFF_PARTS_NOW: usize = 0x16a0; // i32 parts left (AiShipTick divides it by +0x1984)
pub(crate) const OFF_PARTS_START: usize = 0x1984; // i32 parts at the start
pub(crate) const OFF_NODE_OWNER: usize = 0xb8; // owner node of a part
pub(crate) const OFF_BODY_STATS_ID: usize = 0x188; // i32 part definition index
pub(crate) const OFF_BODY_TARGET: usize = 0x498; // missile target node
pub(crate) const OFF_BODY_POS_X: usize = 0x128;
pub(crate) const OFF_BODY_POS_Y: usize = 0x12c;
pub(crate) const OFF_STATS_CATEGORY: usize = 0xb0;

// ---- The stand-off hook ----
pub(crate) unsafe fn read<T: Copy>(address: usize) -> T {
    (address as *const T).read_unaligned()
}

// ---- The keep-away hook (Artillerie: stay away from every enemy, not only the target) ----
/// Whether `creature` is an AI-run allied ship, not a bomber on a strike run (hf_ally's bomber logic owns those).
pub(crate) unsafe fn allied_ai(creature: usize) -> bool {
    creature >= 0x10000
        && read::<f32>(creature + OFF_SIDE) > 0.0
        && read::<u8>(creature + OFF_AI_FLAG) != 0
        && read::<i32>(creature + OFF_ORDER_ROLE) != 2
}

pub(crate) fn plausible(p: usize) -> bool {
    p >= 0x10000 && p < 0x7fff_ffff_0000 && p % 8 == 0
}

pub(crate) unsafe fn live_ship(p: usize) -> bool {
    plausible(p)
        && read::<u8>(p + OFF_CODE) & 0x2f == 0x2f
        && read::<i32>(p + OFF_STATE) != 0
        && !matches!(read::<i32>(p + OFF_DRIVER_STATE), 6 | 7)
}

/// Fraction of its parts the ship still has (`+0x16a0 / +0x1984`, the ratio AiShipTick itself computes), 0..1.
pub(crate) unsafe fn health(creature: usize) -> f32 {
    let (now, start) = (read::<i32>(creature + OFF_PARTS_NOW), read::<i32>(creature + OFF_PARTS_START));
    if start <= 0 {
        return 1.0;
    }
    (now as f32 / start as f32).clamp(0.0, 1.0)
}

/// Velocity per ship (reference clock, reference x, y, smoothed vx, vy), sampled every CLIMB_SAMPLE seconds.
pub(crate) static CLIMB: Mutex<Option<HashMap<usize, (f64, f32, f32, f32, f32)>>> = Mutex::new(None);
pub(crate) const CLIMB_SAMPLE: f64 = 0.25;

/// The ship's smoothed velocity (units/s, y negative = up), NaN until known (v0.63: x too).
pub(crate) fn ship_velocity(creature: usize, now: f64, sx: f32, sy: f32) -> (f32, f32) {
    let Ok(mut g) = CLIMB.try_lock() else {
        return (f32::NAN, f32::NAN);
    };
    let m = g.get_or_insert_with(HashMap::new);
    if m.len() > 64 {
        m.retain(|_, v| (now - v.0).abs() < 30.0);
    }
    let e = m.entry(creature).or_insert((now, sx, sy, f32::NAN, f32::NAN));
    let dt = now - e.0;
    if !(0.0..=2.0).contains(&dt) {
        *e = (now, sx, sy, f32::NAN, f32::NAN);
    } else if dt >= CLIMB_SAMPLE {
        let (vx, vy) = ((sx - e.1) / dt as f32, (sy - e.2) / dt as f32);
        if vx.is_finite() && vy.is_finite() {
            e.3 = if e.3.is_finite() { 0.5 * e.3 + 0.5 * vx } else { vx };
            e.4 = if e.4.is_finite() { 0.5 * e.4 + 0.5 * vy } else { vy };
        }
        e.0 = now;
        e.1 = sx;
        e.2 = sy;
    }
    let sampled = (e.3, e.4);
    drop(g);
    // v0.76: the physics body's own velocity (read the way hf_ally does), right now instead of averaged over the
    // last half second; the sampled value stays the check and the fallback.
    // SAFETY: only plausible pointers of the game's live creature list are followed, read-only.
    if let Some((bvx, bvy)) = unsafe { body_velocity(creature) } {
        let fine = if sampled.0.is_finite() && sampled.1.is_finite() {
            // a reading wildly off the measured motion means the offsets do not fit: keep the measure
            (bvx - sampled.0).hypot(bvy - sampled.1) <= 100.0 + 2.0 * sampled.0.hypot(sampled.1)
        } else {
            true
        };
        if fine {
            if !BODY_VELOCITY_SEEN.swap(true, Ordering::Relaxed) {
                log::info!("hf_elite_pilots: ship velocity read from the physics body ({bvx:+.0} {bvy:+.0}, measured {:+.0} {:+.0})", sampled.0, sampled.1);
            }
            return (bvx, bvy);
        }
        if !BODY_VELOCITY_OFF.swap(true, Ordering::Relaxed) {
            log::warn!("hf_elite_pilots: physics body velocity {bvx:+.0} {bvy:+.0} far from the measured {:+.0} {:+.0}; using the measure", sampled.0, sampled.1);
        }
    }
    sampled
}

pub(crate) static BODY_VELOCITY_SEEN: AtomicBool = AtomicBool::new(false);
pub(crate) static BODY_VELOCITY_OFF: AtomicBool = AtomicBool::new(false);
/// Node master link target (the part a part hangs from), and a body's velocity (hf_ally's native layout, 1.163).
pub(crate) const OFF_MASTER: usize = 0x88;
pub(crate) const OFF_BODY_VEL: usize = 0x130;

/// The ship's root physics body: up the master links while the parent is still a part of a ship (as hf_ally).
pub(crate) unsafe fn root_body(mut node: usize) -> Option<usize> {
    for _ in 0..64 {
        if !plausible(node) {
            return None;
        }
        let parent = read::<usize>(node + OFF_MASTER);
        if parent == 0 {
            return Some(node);
        }
        if !plausible(parent) {
            return None;
        }
        if read::<u8>(parent + OFF_CODE) & 0xf != 0xf {
            return Some(node);
        }
        node = parent;
    }
    None
}

/// The velocity of the ship's root body (units/s, y negative = up), if it reads as a sane value.
pub(crate) unsafe fn body_velocity(ship: usize) -> Option<(f32, f32)> {
    if !live_ship(ship) {
        return None;
    }
    let root = root_body(ship)?;
    let (vx, vy) = (read::<f32>(root + OFF_BODY_VEL), read::<f32>(root + OFF_BODY_VEL + 4));
    (vx.is_finite() && vy.is_finite() && vx.hypot(vy) < 3000.0).then_some((vx, vy))
}

pub(crate) const OFF_GUN_RATE_TIMER: usize = 0x86c;
pub(crate) const OFF_GUN_BLOCK_TIMER: usize = 0x870;
/// v1.38.67: the trigger was pulled (u8), the AI empties the magazine (u8), the barrel's angle (rad, -atan2(x, y)).
pub(crate) const OFF_GUN_PULLED: usize = 0x874;
pub(crate) const OFF_GUN_LATCH: usize = 0x875;
pub(crate) const OFF_GUN_ANGLE: usize = 0x138;

pub(crate) const OFF_GUN_GROUPS: [usize; 2] = [0x13a8, 0x13c0];
pub(crate) const OFF_LINK_TARGET: usize = 8;
pub(crate) const LINK_SIZE: usize = 0x18;
pub(crate) const OFF_NODE_OWNER_PART: usize = 0xb8;
/// Rounds loaded in a gun's magazine (f32, whole rounds; Part_Tick adds one per load step).
pub(crate) const OFF_GUN_LOADED: usize = 0x860;
/// Time left before the next round is loaded (f32; Part_Tick).
pub(crate) const OFF_GUN_LOAD_TIMER: usize = 0x864;
pub(crate) const MAX_GUNS: usize = 64;
