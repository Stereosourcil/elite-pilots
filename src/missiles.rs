//! v1.9.0: allied AI ships keep their ship missiles (Zenith) for armoured targets.
//!
//! AiShipTick (0x140062f90) launches at the ship's target (+0xb00) only when the ship's launch cooldown (+0xd60, f32,
//! set to 2 s after a launch and counted down with game time) is exactly 0: at 0x140065dac it reads +0xd60 and clears
//! the launch decision (DIL) when it is not 0, before the loop over the launchers that calls the launch function
//! 0x14002ff60 at 0x140065edb. hf_ai's missile burst rolls happen before that check and go through the same loop, so
//! they are held too. Nothing is hooked: like the fire control's held guns (firecontrol.rs), the cooldown is kept at
//! HOLD seconds from the steering hook (0x140064a1c, earlier in the same tick) while the target is not armoured. The
//! launch function itself (hooked by hf_ally's missile guard) is not touched.
//!
//! Armour: the target's part list (Creature +0x1330, a CVec<Link> of 0x18-byte links, the part at link +8) is
//! scanned for parts whose OID (part +0x190, an MSVC std::string) starts with "MDL_ARMOR" (the game's armour plates
//! MDL_ARMOR1X1_01..04 and MDL_ARMOR2X1_01). A target with fewer than `missile_armor_min` plates gets no missile.
//!
//! Speed (Stereosourcil): never a launch while the ship flies faster than `missile_max_speed_x` horizontally (the physics
//! body's velocity, `body_velocity`, as the steering reads it).

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;

use super::*;

/// Fewest armour plates on the target for a launch; 0 = off (stock launches).
static MIN_ARMOR: AtomicU32 = AtomicU32::new(10);
/// Fastest horizontal speed (u/s, f32 bits) at which a launch is allowed; 0 = no limit.
static MAX_VX: AtomicU32 = AtomicU32::new(0x42c8_0000); // 100.0
/// The ship's launch cooldown (f32 s); AiShipTick launches only when it is 0.
const OFF_LAUNCH_CD: usize = 0xd60;
/// The ship's part list: CVec<Link> (begin, end) at Creature +0x1330 (highfleet-rs v1_163 `Creature::parts`).
const OFF_PARTS: usize = 0x1330;
const LINK_STRIDE: usize = 0x18;
const LINK_TARGET: usize = 0x8;
/// Part OID (`Body::oid`, an MSVC std::string: inline up to 15 bytes, else a pointer at +0; length +0x10, capacity +0x18).
const OFF_OID: usize = 0x190;
const ARMOR_PREFIX: &[u8] = b"MDL_ARMOR";
/// Kept on the cooldown while held (s): once the target is armoured it launches within this time.
const HOLD: f32 = 0.5;
/// The plates of a target are counted again after this long (s).
const RECOUNT: f64 = 1.0;
const MAX_PARTS: usize = 4096;

/// Per target: (when counted, plates).
static COUNTS: Mutex<Option<HashMap<usize, (f64, u32)>>> = Mutex::new(None);
/// Per allied ship: the last (target, held) logged.
/// Per allied ship: the last (target, kept for armour, kept for speed) logged, and when.
static LOGGED: Mutex<Option<HashMap<usize, (usize, bool, bool, f64)>>> = Mutex::new(None);
/// A change of the speed hold alone is logged at most this often per ship (s).
const SPEED_LOG_GAP: f64 = 3.0;

/// v1.21.5: per allied ship, (last launch cooldown read, last launch time, its target then).
static LAUNCHES: Mutex<Option<HashMap<usize, (f32, f64, usize)>>> = Mutex::new(None);
/// A launch is seen when the cooldown +0xd60 jumps above this (the game sets 2 s after a launch; HOLD writes 0.5).
const LAUNCH_SEEN_CD: f32 = 1.0;

/// v1.21.5 (Stereosourcil: an ally flew into its own missile): every tick of an allied AI ship, before the hold, notes a
/// launch made in the previous tick (the cooldown jumped above LAUNCH_SEEN_CD) and the ship's target (+0xb00) then.
pub unsafe fn watch_launch(ship: usize, now: f64) {
    if !now.is_finite() {
        return;
    }
    let cd = read::<f32>(ship + OFF_LAUNCH_CD);
    if !cd.is_finite() {
        return;
    }
    let Ok(mut g) = LAUNCHES.try_lock() else { return };
    let m = g.get_or_insert_with(HashMap::new);
    if m.len() > 64 && !m.contains_key(&ship) {
        m.retain(|_, e| (now - e.1).abs() < 30.0);
    }
    let (prev, at, tgt) = m.get(&ship).copied().unwrap_or((cd, f64::NEG_INFINITY, 0));
    if cd > LAUNCH_SEEN_CD && prev <= LAUNCH_SEEN_CD {
        let target = read::<usize>(ship + OFF_TARGET);
        m.insert(ship, (cd, now, target));
        log::info!("hf_elite_pilots: OWNM {ship:#x} t {now:.2}: missile launched at {target:#x} (cooldown {cd:.2})");
    } else {
        // a new battle restarts the clock
        let at = if now < at { f64::NEG_INFINITY } else { at };
        m.insert(ship, (cd, at, tgt));
    }
}

/// v1.21.5: the target of `ship`'s launch made within `seconds`, if any.
pub fn recent_launch(ship: usize, now: f64, seconds: f64) -> Option<usize> {
    let g = LAUNCHES.try_lock().ok()?;
    let &(_, at, target) = g.as_ref()?.get(&ship)?;
    (now >= at && now - at <= seconds && target != 0).then_some(target)
}

/// v1.38.40 (Stereosourcil, 26/12: "ces missiles stockés sont pointés vers le haut, donc s'il lance un missile vers un
/// ennemi qui est en dessous de lui, il y a des risques"): no launch while the target is more than this many degrees
/// below the ship's horizontal (f32 bits; 0 = no limit). 18:44 log, t 233.02: target 666 u aside and 1595 u below, the
/// missile turned back over its own ship and hit it 1.9 s later (-24 %, fire).
static MAX_BELOW: AtomicU32 = AtomicU32::new(0x4234_0000); // 45.0
/// Per allied ship: the last "too far below" line.
static BELOW_LOGGED: Mutex<Option<HashMap<usize, f64>>> = Mutex::new(None);

pub fn configure_below(deg: f32) {
    MAX_BELOW.store(deg.to_bits(), Ordering::Relaxed);
    log::info!("hf_elite_pilots: allied AI missiles: never at a target more than {deg:.0} degrees below the ship (0 = no limit)");
}

/// Degrees of `target` below the horizontal of `ship` (y grows downward), when over the limit.
unsafe fn too_far_below(ship: usize, target: usize) -> Option<f32> {
    let limit = f32::from_bits(MAX_BELOW.load(Ordering::Relaxed));
    let dx = read::<f32>(target + OFF_POS_X) - read::<f32>(ship + OFF_POS_X);
    let dy = read::<f32>(target + OFF_POS_Y) - read::<f32>(ship + OFF_POS_Y);
    let deg = dy.atan2(dx.abs()).to_degrees();
    (limit > 0.0 && deg.is_finite() && deg > limit).then_some(deg)
}

pub fn configure(min: u32, max_vx: f32) {
    MIN_ARMOR.store(min, Ordering::Relaxed);
    MAX_VX.store(max_vx.to_bits(), Ordering::Relaxed);
    log::info!(
        "hf_elite_pilots: allied AI missiles: only at a target with {min} armour plates or more (0 = any), never faster than {max_vx:.0} u/s horizontally (0 = no limit)"
    );
}

pub fn enabled() -> bool {
    MIN_ARMOR.load(Ordering::Relaxed) > 0 || f32::from_bits(MAX_VX.load(Ordering::Relaxed)) > 0.0
}

/// True when the part's OID starts with "MDL_ARMOR".
pub(crate) unsafe fn is_armor(part: usize) -> bool {
    let s = part + OFF_OID;
    let len = read::<u64>(s + 0x10) as usize;
    let cap = read::<u64>(s + 0x18) as usize;
    if len < ARMOR_PREFIX.len() || len > 64 {
        return false;
    }
    let data = if cap > 15 { read::<usize>(s) } else { s };
    if !plausible(data & !7) {
        return false;
    }
    ARMOR_PREFIX.iter().enumerate().all(|(i, &b)| read::<u8>(data + i) == b)
}

/// Armour plates still on `ship`.
unsafe fn count_plates(ship: usize) -> u32 {
    let (begin, end) = (read::<usize>(ship + OFF_PARTS), read::<usize>(ship + OFF_PARTS + 8));
    if !plausible(begin) || end < begin || (end - begin) / LINK_STRIDE > MAX_PARTS {
        return 0;
    }
    let mut n = 0;
    for link in (begin..end).step_by(LINK_STRIDE) {
        let part = read::<usize>(link + LINK_TARGET);
        if plausible(part) && is_armor(part) {
            n += 1;
        }
    }
    n
}

pub(crate) unsafe fn plates(target: usize, now: f64) -> u32 {
    let Ok(mut g) = COUNTS.try_lock() else { return count_plates(target) };
    let m = g.get_or_insert_with(HashMap::new);
    if m.len() > 128 {
        m.retain(|_, e| (now - e.0).abs() < 30.0);
    }
    if let Some(&(t, n)) = m.get(&target) {
        if now >= t && now - t < RECOUNT {
            return n;
        }
    }
    let n = count_plates(target);
    m.insert(target, (now, n));
    n
}

/// Every tick of an allied AI ship: hold its launches while its target has too few armour plates or while it flies
/// too fast horizontally.
/// v1.35.3 (Stereosourcil, 18/12 17:14 log combat 2 +105.9 s: A1 lost 18 % to the missile A2 had launched 3 s before,
/// A1 about 120 u off A2's line to its target): no launch while the player's ship or another ally is within
/// FRIEND_LINE u (+ half its size) of the straight line from the ship to its target.
/// v1.38.47 (Stereosourcil, 27/12 11:47 log, last battle: A1 lost 17 % and burned, hit by A2's missile 4 s after its launch;
/// A1 was 237 u off the line, 22 u over the limit, and moving): 200 -> 300, now and where the friend will be when the
/// missile gets level with it.
const FRIEND_LINE: f32 = 300.0;
/// The missile reaches a friend `along` u down the line after about FRIEND_START + along / FRIEND_SPEED s; the friend's
/// motion is followed for that long, up to FRIEND_AHEAD_MAX s.
const FRIEND_START: f32 = 0.8;
const FRIEND_SPEED: f32 = 300.0;
const FRIEND_AHEAD_MAX: f32 = 3.0;
/// Seconds between two "friend in the line" MSAVE lines per ship.
const FRIEND_LOG_GAP: f64 = 3.0;
static FRIEND_LOGGED: Mutex<Option<HashMap<usize, f64>>> = Mutex::new(None);

/// Smallest distance (u) to the line of fire (unit `u`) of a friend at `d` from the launcher, `along` u down that line,
/// moving at `v`, until the missile is level with it. 0 when it crosses the line meanwhile.
fn line_gap(d: (f32, f32), v: (f32, f32), u: (f32, f32), along: f32) -> f32 {
    let ahead = (FRIEND_START + along.max(0.0) / FRIEND_SPEED).min(FRIEND_AHEAD_MAX);
    let now = d.0 * u.1 - d.1 * u.0;
    let then = now + (v.0 * u.1 - v.1 * u.0) * ahead;
    if now * then < 0.0 {
        0.0
    } else {
        now.abs().min(then.abs())
    }
}

/// The player's ship or another ally near the segment from `ship` to `target`, if any.
unsafe fn friend_on_path(ship: usize, target: usize) -> Option<usize> {
    let (sx, sy) = (read::<f32>(ship + OFF_POS_X), read::<f32>(ship + OFF_POS_Y));
    let (tx, ty) = (read::<f32>(target + OFF_POS_X), read::<f32>(target + OFF_POS_Y));
    let (lx, ly) = (tx - sx, ty - sy);
    let len = lx.hypot(ly);
    if !(len.is_finite() && len > 1.0) {
        return None;
    }
    let (ux, uy) = (lx / len, ly / len);
    let (begin, end) = (read::<usize>(CREATURES_BEGIN), read::<usize>(CREATURES_END));
    if !plausible(begin) || end <= begin {
        return None;
    }
    for slot in (begin..end).step_by(0x18).take(MAX_CREATURES) {
        let f: usize = read(slot + 8);
        if f == ship || !live_ship(f) || !(read::<f32>(f + OFF_SIDE) > 0.0) {
            continue;
        }
        let (dx, dy) = (read::<f32>(f + OFF_POS_X) - sx, read::<f32>(f + OFF_POS_Y) - sy);
        let along = dx * ux + dy * uy;
        if !(along > 0.0 && along < len) {
            continue;
        }
        let r = read::<f32>(f + OFF_RADIUS).clamp(0.0, 600.0);
        let r = if r.is_finite() { r } else { 0.0 };
        let v = body_velocity(f).unwrap_or((0.0, 0.0));
        if line_gap((dx, dy), v, (ux, uy), along) < FRIEND_LINE + 0.5 * r {
            return Some(f);
        }
    }
    None
}

pub unsafe fn tick(ship: usize, now: f64) {
    let min = MIN_ARMOR.load(Ordering::Relaxed);
    let max_vx = f32::from_bits(MAX_VX.load(Ordering::Relaxed));
    if !now.is_finite() {
        return;
    }
    let target = read::<usize>(ship + OFF_TARGET);
    if !live_ship(target) {
        return; // no launch without a target
    }
    let n = if min > 0 { plates(target, now) } else { 0 };
    let armour = min > 0 && n < min;
    let vx = body_velocity(ship).map_or(f32::NAN, |v| v.0);
    let speed = max_vx > 0.0 && vx.is_finite() && vx.abs() > max_vx;
    let friend = friend_on_path(ship, target);
    if let Some(f) = friend {
        if DEBUG_LOG.load(Ordering::Relaxed) {
            if let Ok(mut g) = FRIEND_LOGGED.try_lock() {
                let m = g.get_or_insert_with(HashMap::new);
                if m.len() > 64 {
                    m.clear();
                }
                let last = m.get(&ship).copied().unwrap_or(f64::NEG_INFINITY);
                if !(now >= last && now - last < FRIEND_LOG_GAP) {
                    m.insert(ship, now);
                    log::info!(
                        "hf_elite_pilots: MSAVE {ship:#x} t {now:.2}: target {target:#x}, {} {f:#x} in the line: missile held",
                        if read::<u8>(f + OFF_AI_FLAG) == 0 { "the player" } else { "ally" }
                    );
                }
            }
        }
    }
    let below = too_far_below(ship, target);
    if let (Some(deg), true) = (below, DEBUG_LOG.load(Ordering::Relaxed)) {
        if let Ok(mut g) = BELOW_LOGGED.try_lock() {
            let m = g.get_or_insert_with(HashMap::new);
            if m.len() > 64 {
                m.clear();
            }
            let last = m.get(&ship).copied().unwrap_or(f64::NEG_INFINITY);
            if !(now >= last && now - last < FRIEND_LOG_GAP) {
                m.insert(ship, now);
                log::info!("hf_elite_pilots: MSAVE {ship:#x} t {now:.2}: target {target:#x} is {deg:.0} deg below: missile held");
            }
        }
    }
    if armour || speed || friend.is_some() || below.is_some() {
        let cd = read::<f32>(ship + OFF_LAUNCH_CD);
        if !(cd.is_finite() && cd >= HOLD) {
            ((ship + OFF_LAUNCH_CD) as *mut f32).write_unaligned(HOLD);
        }
    }
    if !enabled() {
        return;
    }
    if let Ok(mut g) = LOGGED.try_lock() {
        let m = g.get_or_insert_with(HashMap::new);
        if m.len() > 64 && !m.contains_key(&ship) {
            m.clear();
        }
        let last = m.get(&ship).copied();
        let changed = match last {
            None => true,
            Some((t, a, sp, at)) => t != target || a != armour || (sp != speed && !(now >= at && now - at < SPEED_LOG_GAP)),
        };
        if changed {
            m.insert(ship, (target, armour, speed, now));
            log::info!(
                "hf_elite_pilots: MSAVE {ship:#x} t {now:.2}: target {target:#x} has {n} armour plate(s) (min {min}), speed x {vx:.0} u/s (max {max_vx:.0}): missiles {}",
                match (armour, speed) {
                    (true, true) => "kept (armour, speed)",
                    (true, false) => "kept (armour)",
                    (false, true) => "kept (speed)",
                    (false, false) => "allowed",
                }
            );
        }
    }
}

// ---- v1.38.24: missiles in flight at one ally ----

/// Most missiles that may follow one allied AI ship; 0 = no limit.
static PER_ALLY: AtomicU32 = AtomicU32::new(2);
/// Seconds between two CAP lines per enemy ship (debug_log).
const CAP_LOG_GAP: f64 = 3.0;
static CAP_LOGGED: Mutex<Option<HashMap<usize, f64>>> = Mutex::new(None);

pub fn configure_cap(per_ally: u32) {
    PER_ALLY.store(per_ally, Ordering::Relaxed);
}

/// The ship a target link points at: the ship itself, or the owner of the part.
pub(crate) unsafe fn target_ship(target: usize) -> Option<usize> {
    if !plausible(target) {
        return None;
    }
    let ship = if live_ship(target) { target } else { read::<usize>(target + OFF_NODE_OWNER) };
    live_ship(ship).then_some(ship)
}

/// v1.38.33: `body` is in the game's body array now. MISSILES is up to 0.1 s old: a missile that exploded since is
/// freed memory that still looks alive, and linking a ship to it froze the game (26/12 21:19 log, endless loop in
/// RemoveNodeLink 0x140194fb0). Checked before a body goes into a link.
pub(crate) unsafe fn in_level(body: usize) -> bool {
    let count = (read::<u32>(BODY_COUNT) as usize).min(MAX_BODIES);
    plausible(body) && (0..count).any(|i| read::<usize>(BODIES + i * 8) == body) && read::<i32>(body + OFF_STATE) != 0
}

/// `body` is a live missile.
pub(crate) unsafe fn is_missile(body: usize) -> bool {
    plausible(body) && read::<i32>(body + OFF_STATE) != 0 && missile_category(body)
}

/// `body` (not null) is a missile by its part record, whatever its state (one that is exploding included).
pub(crate) unsafe fn missile_category(body: usize) -> bool {
    let stats: StatsFn = std::mem::transmute(STATS_LOOKUP);
    let record = stats(read::<i32>(body + OFF_BODY_STATS_ID));
    !record.is_null() && {
        let category = read::<u32>(record as usize + OFF_STATS_CATEGORY);
        category == CATEGORY_TACTICAL_MISSILE || category == CATEGORY_STRATEGIC_MISSILE
    }
}

/// `body` is a live missile whose target is `ship` or one of its parts. An interceptor chasing the ship's own missile
/// (owner = the ship) does not follow the ship.
pub(crate) unsafe fn follows(body: usize, ship: usize) -> bool {
    if !is_missile(body) {
        return false;
    }
    let target = read::<usize>(body + OFF_BODY_TARGET);
    target_ship(target) == Some(ship) && (target == ship || !is_missile(target))
}

/// `body` (a live missile) follows a friendly ship (side > 0, the player's included).
pub(crate) unsafe fn follows_friend(body: usize) -> bool {
    target_ship(read::<usize>(body + OFF_BODY_TARGET)).is_some_and(|s| read::<f32>(s + OFF_SIDE) > 0.0 && follows(body, s))
}

/// Missiles whose target link is `ship` or one of its parts, stopping at `limit`. Read afresh: the launch function
/// (0x14002ff60) sets the link (+0x490, node +0x498) at once, so a launch made earlier in the same tick counts. A
/// missile still in its rack has no target, one that lost its lock neither.
unsafe fn following(ship: usize, limit: u32) -> u32 {
    let count = read::<u32>(BODY_COUNT) as usize;
    let mut n = 0;
    for index in 0..count.min(MAX_BODIES) {
        let body: usize = read(BODIES + index * 8);
        if !plausible(body) || read::<i32>(body + OFF_STATE) == 0 {
            continue;
        }
        let target = read::<usize>(body + OFF_BODY_TARGET);
        if !plausible(target) {
            continue;
        }
        if follows(body, ship) {
            n += 1;
            if n >= limit {
                break;
            }
        }
    }
    n
}

/// Every tick of an enemy ship, before its launch check: no launch at an allied AI ship already followed by PER_ALLY
/// missiles (cooldown held, as in `tick`). The player's ship (AI flag 0) has no limit.
pub unsafe fn cap_tick(ship: usize, now: f64) {
    let limit = PER_ALLY.load(Ordering::Relaxed);
    if limit == 0 || !now.is_finite() || !live_ship(ship) || !(read::<f32>(ship + OFF_SIDE) < 0.0) {
        return;
    }
    let cd = read::<f32>(ship + OFF_LAUNCH_CD);
    if cd.is_finite() && cd >= HOLD {
        return; // no launch in this tick anyway
    }
    let Some(target) = target_ship(read::<usize>(ship + OFF_TARGET)) else { return };
    if !(read::<f32>(target + OFF_SIDE) > 0.0) || read::<u8>(target + OFF_AI_FLAG) == 0 {
        return;
    }
    if following(target, limit) < limit {
        return;
    }
    ((ship + OFF_LAUNCH_CD) as *mut f32).write_unaligned(HOLD);
    if DEBUG_LOG.load(Ordering::Relaxed) {
        if let Ok(mut g) = CAP_LOGGED.try_lock() {
            let m = g.get_or_insert_with(HashMap::new);
            if m.len() > 64 {
                m.clear();
            }
            let last = m.get(&ship).copied().unwrap_or(f64::NEG_INFINITY);
            if !(now >= last && now - last < CAP_LOG_GAP) {
                m.insert(ship, now);
                log::info!("hf_elite_pilots: CAP {ship:#x} t {now:.2}: ally {target:#x} already followed by {limit} missiles: held");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 27/12 11:47 log, t 438.58: A2 at 900,-1616 fires at -928,-1895 with A1 at 619,-1899 moving at -24,-8.
    #[test]
    fn friend_of_27_12_holds_the_launch() {
        let (lx, ly) = (-928.0f32 - 900.0, -1895.0f32 + 1616.0);
        let len = lx.hypot(ly);
        let u = (lx / len, ly / len);
        let d = (619.0 - 900.0, -1899.0 + 1616.0);
        let along = d.0 * u.0 + d.1 * u.1;
        let gap = line_gap(d, (-24.0, -8.0), u, along);
        assert!(gap > 215.0 && gap < FRIEND_LINE, "{gap}");
    }

    #[test]
    fn a_friend_moving_onto_the_line_counts() {
        let u = (1.0, 0.0);
        assert!(line_gap((600.0, 500.0), (0.0, 0.0), u, 600.0) > 499.0);
        assert!(line_gap((600.0, 500.0), (0.0, -100.0), u, 600.0) < 230.0);
        assert_eq!(line_gap((600.0, 200.0), (0.0, -100.0), u, 600.0), 0.0);
        assert!(line_gap((600.0, 500.0), (0.0, 100.0), u, 600.0) > 499.0);
    }
}
