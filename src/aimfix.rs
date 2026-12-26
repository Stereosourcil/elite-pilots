//! v1.31.0 (Stereosourcil, 17/12: "plus l'allié tir, plus il est précis. Comme un humain qui ajuste sa visée entre
//! chaque tir"): an allied AI ship corrects its aim from where its last shells passed its target.
//!
//! AiWeaponController (0x14007a8d0) aims at a lead point: the target's velocity blended with the one about 1.25 s
//! earlier, through an intercept solver (0x1402333c0 / 0x140233490). The point comes back in xmm6 / xmm7 at
//! 0x14007b8a4 (every branch meets at 0x14007b8ad), the shooter's centre is subtracted at 0x14007b8ad / 0x14007b8b5,
//! then atan2 gives the one angle sent to every gun (command 200) and +0xbf8 / +0xbfc. The game learns nothing from
//! the shells that missed.
//!
//! This module follows every shell of an allied AI ship (body list, bullet flag, owner +0xb8) relative to the target
//! its ship had when the shell appeared, and notes its miss across the line of fire at its closest approach (or where
//! it was heading when it vanished near the target: a hit). For each ship and target the raw miss (the miss the shell
//! would have had without correction) is averaged over the last AIM_KEEP shells, the recent ones weighing more, and
//! the next aim point is moved against it by gain x the mean: no correction before the first observed shell, then
//! AIM_GAIN_START + AIM_GAIN_STEP per observed shell up to `aim_learning_max`. Never more than AIM_MAX_SHIFT. The
//! series restarts when the ship changes target or has not seen a shell of its pass for AIM_RESET_SECONDS; when the
//! target's heading turned more than AIM_TURN_DEG since the last observed shell the gain is halved (the old misses
//! say less about the next one).
//!
//! Hook at 0x14007b8ad (`subss xmm6, [rbp+0x80]`, 8 bytes): fix_aim(creature = rdi) writes the shift into OFFSET,
//! the trampoline adds it to xmm6 / xmm7 and runs the stolen instruction. Enemies and the player get a zero shift.
//! Nothing of hf_ai or hf_ally is touched (neither hooks AiWeaponController).

use std::collections::HashMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Mutex;

use patchy::{PatchSession, ReturnType, Trampoline};

use super::*;

/// `subss xmm6, dword ptr [rbp + 0x80]`: the aim point minus the shooter's centre x.
const SITE: usize = 0x1_4007_b8ad;
const SITE_BYTES: [u8; 8] = [0xf3, 0x0f, 0x5c, 0xb5, 0x80, 0x00, 0x00, 0x00];
const RESUME: usize = 0x1_4007_b8b5;
/// AiWeaponController's first bytes: push rbp; push rbx; push rdi; push r12; push r13; push r14; push r15.
const FUNCTION: usize = 0x1_4007_a8d0;
const FUNCTION_BYTES: [u8; 12] = [0x40, 0x55, 0x53, 0x57, 0x41, 0x54, 0x41, 0x55, 0x41, 0x56, 0x41, 0x57];

/// Shells kept per ship and target for the mean.
const AIM_KEEP: usize = 6;
/// Gain after the first observed shell, and per further one (up to `aim_learning_max`).
const AIM_GAIN_START: f32 = 0.4;
const AIM_GAIN_STEP: f32 = 0.1;
/// Largest shift of the aim point (u).
const AIM_MAX_SHIFT: f32 = 150.0;
/// A series without a new observed shell for this long (s) starts over.
const AIM_RESET_SECONDS: f64 = 3.0;
/// Target heading change (deg, both speeds at least AIM_TURN_SPEED) that halves the gain.
const AIM_TURN_DEG: f32 = 60.0;
const AIM_TURN_SPEED: f32 = 50.0;
/// A shell passing farther than this (u) from the target was not a shot at it.
const AIM_TRACK_MISS: f32 = 400.0;
/// A shell that vanished while about to pass (s) within the target's radius + AIM_HIT_MARGIN hit it.
const AIM_VANISH_SECONDS: f32 = 0.3;
const AIM_HIT_MARGIN: f32 = 100.0;
/// Shell scan period (s) and the oldest shell followed (s).
const AIM_SCAN: f64 = 0.05;
const AIM_SHELL_LIFE: f64 = 6.0;

static ENABLED: AtomicBool = AtomicBool::new(true);
static MAX_GAIN: AtomicU32 = AtomicU32::new(0x3f4c_cccd); // 0.8
static LOGGED_PANIC: AtomicBool = AtomicBool::new(false);
/// The shift the trampoline adds to the aim point (x, y), as f32 bits.
static OFFSET: [AtomicU32; 2] = [AtomicU32::new(0), AtomicU32::new(0)];

#[derive(Clone, Copy)]
struct Track {
    owner: usize,
    target: usize,
    /// The correction in force when the shell appeared (u, across the line).
    applied: f32,
    seen: f64,
    /// Shell relative to the target: position and velocity at the last scan.
    rel: (f32, f32, f32, f32),
    /// Shell direction (unit) at the last scan.
    dir: (f32, f32),
    done: bool,
}

#[derive(Default)]
struct Series {
    /// (clock, raw miss across the line, u)
    misses: Vec<(f64, f32)>,
    /// Shells observed since the series started (log).
    count: u32,
    /// The correction in force (u, across the line; the aim moves by -correction x normal).
    correction: f32,
    /// The target's velocity at the last observed shell.
    tvel: (f32, f32),
    /// When a shell last hit (clock).
    last_hit: f64,
    /// v1.37.0: the last shells' results, wild misses included: (clock, |miss| u, hit, target velocity then).
    shots: Vec<(f64, f32, bool, (f32, f32))>,
}

/// v1.37.0 (Stereosourcil, 18/12: "vider son chargeur que s'il sait qu'il va toucher"): the dump starts only after
/// SURE_SHOTS shells in a row hit or passed within SURE_MISS u, the target flying as it did then (SURE_TURN_DEG,
/// SURE_SPEED_CHANGE); it stops on a shell missing by more than LOST_MISS u.
const SURE_SHOTS: usize = 2;
const SURE_MISS: f32 = 30.0;
pub const SURE_TURN_DEG: f32 = 30.0;
pub const SURE_SPEED_CHANGE: f32 = 40.0;
const LOST_MISS: f32 = 60.0;
const SHOTS_KEEP: usize = 4;

struct State {
    next_scan: f64,
    last_scan: f64,
    tracks: HashMap<usize, Track>,
    series: HashMap<(usize, usize), Series>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

pub fn configure(enabled: bool, max_gain: f32) {
    ENABLED.store(enabled, Ordering::Relaxed);
    let g = if max_gain.is_finite() { max_gain.clamp(0.0, 1.0) } else { 0.8 };
    MAX_GAIN.store(g.to_bits(), Ordering::Relaxed);
}

pub fn max_gain() -> f32 {
    f32::from_bits(MAX_GAIN.load(Ordering::Relaxed))
}

unsafe fn allied_ai(ship: usize) -> bool {
    live_ship(ship) && read::<f32>(ship + OFF_SIDE) > 0.0 && read::<u8>(ship + OFF_AI_FLAG) != 0
}

unsafe fn enemy(ship: usize) -> bool {
    live_ship(ship) && read::<f32>(ship + OFF_SIDE) < 0.0
}

/// v1.37.0: keeps the last SHOTS_KEEP results of a series.
fn note_shot(s: &mut Series, now: f64, miss: f32, hit: bool, target: usize) {
    s.shots.retain(|e| now >= e.0 && now - e.0 < AIM_RESET_SECONDS);
    let v = unsafe { body_velocity(target) }.unwrap_or((0.0, 0.0));
    s.shots.push((now, miss, hit, v));
    if s.shots.len() > SHOTS_KEEP {
        s.shots.remove(0);
    }
}

/// Whether the target flies as it did with velocity `then` (same heading within SURE_TURN_DEG when moving, same speed
/// within SURE_SPEED_CHANGE).
pub fn steady(then: (f32, f32), now: (f32, f32)) -> bool {
    let (a, b) = (then.0.hypot(then.1), now.0.hypot(now.1));
    if (a - b).abs() > SURE_SPEED_CHANGE || (now.0 - then.0).hypot(now.1 - then.1) > SURE_SPEED_CHANGE * 2.0 {
        return false;
    }
    if a >= AIM_TURN_SPEED && b >= AIM_TURN_SPEED {
        return (then.0 * now.0 + then.1 * now.1) / (a * b) >= SURE_TURN_DEG.to_radians().cos();
    }
    true
}

/// v1.37.0: the dump is sure: the last SURE_SHOTS shells of `owner` on `target` hit or passed within SURE_MISS, the
/// newest within `within` s, and the target still flies as it did at the first of them. Returns its velocity now.
pub fn sure(owner: usize, target: usize, now: f64, within: f64) -> Option<(f32, f32)> {
    let Ok(g) = STATE.try_lock() else { return None };
    let s = g.as_ref()?.series.get(&(owner, target))?;
    if s.shots.len() < SURE_SHOTS {
        return None;
    }
    let last = &s.shots[s.shots.len() - SURE_SHOTS..];
    let newest = last[SURE_SHOTS - 1].0;
    if !(now >= newest && now - newest <= within) || !last.iter().all(|e| e.2 || e.1 <= SURE_MISS) {
        return None;
    }
    let v = unsafe { body_velocity(target) }?;
    if steady(last[0].3, v) { Some(v) } else { None }
}

/// v1.37.0: a shell of `owner` on `target` observed after `since` missed by more than LOST_MISS.
pub fn missed_since(owner: usize, target: usize, since: f64) -> bool {
    let Ok(g) = STATE.try_lock() else { return false };
    g.as_ref()
        .and_then(|st| st.series.get(&(owner, target)))
        .is_some_and(|s| s.shots.iter().any(|e| e.0 > since && !e.2 && e.1 > LOST_MISS))
}

/// The gain for a series with `n` observed shells.
fn gain(n: usize) -> f32 {
    if n == 0 {
        0.0
    } else {
        (AIM_GAIN_START + AIM_GAIN_STEP * n as f32).min(max_gain())
    }
}

/// The weighted mean raw miss (recent shells weigh more).
fn mean(misses: &[(f64, f32)]) -> f32 {
    let (mut sum, mut w) = (0.0f32, 0.0f32);
    for (i, &(_, raw)) in misses.iter().enumerate() {
        let k = (i + 1) as f32;
        sum += raw * k;
        w += k;
    }
    if w > 0.0 { sum / w } else { 0.0 }
}

/// Notes one shell's miss (`miss`: shell minus target at the closest approach, across `dir`'s normal).
fn record(state: &mut State, t: &Track, miss: f32, now: f64, hit: bool) {
    if !miss.is_finite() {
        return;
    }
    if miss.abs() > AIM_TRACK_MISS {
        // v1.37.0: a wild miss still counts against the dump (not for the aim correction)
        if let Some(s) = state.series.get_mut(&(t.owner, t.target)) {
            note_shot(s, now, miss.abs(), false, t.target);
        }
        return;
    }
    let raw = miss + t.applied;
    if state.series.len() > 128 && !state.series.contains_key(&(t.owner, t.target)) {
        state.series.retain(|_, s| s.misses.last().is_some_and(|e| now - e.0 < AIM_RESET_SECONDS && now >= e.0));
    }
    let s = state.series.entry((t.owner, t.target)).or_default();
    if s.misses.last().is_some_and(|e| now - e.0 > AIM_RESET_SECONDS || now < e.0) {
        *s = Series::default();
    }
    s.misses.push((now, raw));
    if s.misses.len() > AIM_KEEP {
        s.misses.remove(0);
    }
    s.count += 1;
    if hit {
        s.last_hit = now;
    }
    note_shot(s, now, miss.abs(), hit, t.target);
    s.tvel = unsafe { body_velocity(t.target) }.unwrap_or((0.0, 0.0));
    if DEBUG_LOG.load(Ordering::Relaxed) {
        let next = (gain(s.misses.len()) * mean(&s.misses)).clamp(-AIM_MAX_SHIFT, AIM_MAX_SHIFT);
        log::info!(
            "hf_elite_pilots: AIMFIX {:#x} -> {:#x} | shell {} {} {:+.0} u across (corrected {:+.0}, raw {:+.0}) | next correction {:+.0} u (gain {:.2})",
            t.owner,
            t.target,
            s.count,
            if hit { "hit at" } else { "missed by" },
            miss,
            t.applied,
            raw,
            next,
            gain(s.misses.len())
        );
    }
}

/// Follows the allied AI ships' shells (every AIM_SCAN s).
unsafe fn scan(state: &mut State, now: f64) {
    if now < state.last_scan {
        state.tracks.clear();
        state.series.clear();
        state.next_scan = 0.0; // a new battle
    }
    if now < state.next_scan {
        return;
    }
    state.next_scan = now + AIM_SCAN;
    state.last_scan = now;
    let mut seen: Vec<usize> = Vec::new();
    let count = read::<u32>(BODY_COUNT) as usize;
    for index in 0..count.min(MAX_BODIES) {
        let body: usize = read(BODIES + index * 8);
        if !plausible(body) || read::<i32>(body + OFF_STATE) == 0 || read::<u8>(body + OFF_BODY_BULLET) != 1 {
            continue;
        }
        if !(read::<f32>(body + OFF_BODY_ALIGNMENT) > 0.0) {
            continue;
        }
        let owner = read::<usize>(body + OFF_NODE_OWNER);
        if !allied_ai(owner) {
            continue;
        }
        let b2: usize = read(body + OFF_BODY_B2);
        if !plausible(b2) {
            continue;
        }
        let (vx, vy) = (read::<f32>(b2 + OFF_B2_VEL_X) * B2_TO_GAME, read::<f32>(b2 + OFF_B2_VEL_Y) * B2_TO_GAME);
        let (x, y) = (read::<f32>(body + OFF_BODY_POS_X), read::<f32>(body + OFF_BODY_POS_Y));
        let speed = vx.hypot(vy);
        if !(x.is_finite() && y.is_finite() && speed.is_finite() && speed > MIN_SHELL_SPEED) {
            continue;
        }
        if seen.len() >= 512 {
            break;
        }
        seen.push(body);
        let fresh = state.tracks.get(&body).map_or(true, |t| t.owner != owner || now - t.seen > 0.5);
        if fresh {
            if state.tracks.len() > 1024 {
                state.tracks.retain(|_, t| now - t.seen < AIM_SHELL_LIFE && now >= t.seen);
            }
            let target = read::<usize>(owner + OFF_TARGET);
            let ok = enemy(target);
            let applied = if ok {
                state.series.get(&(owner, target)).map_or(0.0, |s| s.correction)
            } else {
                0.0
            };
            state.tracks.insert(
                body,
                Track { owner, target, applied, seen: now, rel: (0.0, 0.0, 0.0, 0.0), dir: (0.0, 0.0), done: !ok },
            );
        }
        let Some(t) = state.tracks.get(&body) else { continue };
        if t.done {
            state.tracks.get_mut(&body).unwrap().seen = now;
            continue;
        }
        let target = t.target;
        if !live_ship(target) {
            let t = state.tracks.get_mut(&body).unwrap();
            t.done = true;
            continue;
        }
        let (tvx, tvy) = body_velocity(target).unwrap_or((0.0, 0.0));
        let (rx, ry) = (x - read::<f32>(target + OFF_POS_X), y - read::<f32>(target + OFF_POS_Y));
        let (rvx, rvy) = (vx - tvx, vy - tvy);
        let dir = (vx / speed, vy / speed);
        let closing = rx * rvx + ry * rvy < 0.0;
        if !closing {
            // past the closest approach: note it once (a shell first seen already moving away is not counted)
            let t = state.tracks.get_mut(&body).unwrap();
            t.done = true;
            if !fresh {
                let v2 = rvx * rvx + rvy * rvy;
                if v2 > 1.0 {
                    let k = -(rx * rvx + ry * rvy) / v2;
                    let (mx, my) = (rx + rvx * k, ry + rvy * k);
                    let miss = mx * -dir.1 + my * dir.0;
                    let t = *state.tracks.get(&body).unwrap();
                    record(state, &t, miss, now, false);
                }
            }
            continue;
        }
        let t = state.tracks.get_mut(&body).unwrap();
        t.seen = now;
        t.rel = (rx, ry, rvx, rvy);
        t.dir = dir;
    }
    // shells gone while about to pass the target: hits
    let gone: Vec<usize> = state
        .tracks
        .iter()
        .filter(|(b, t)| !t.done && !seen.contains(b))
        .map(|(b, _)| *b)
        .collect();
    for body in gone {
        let Some(t) = state.tracks.remove(&body) else { continue };
        let (rx, ry, rvx, rvy) = t.rel;
        let v2 = rvx * rvx + rvy * rvy;
        if v2 <= 1.0 || !live_ship(t.target) {
            continue;
        }
        let k = -(rx * rvx + ry * rvy) / v2;
        let (mx, my) = (rx + rvx * k, ry + rvy * k);
        let radius = read::<f32>(t.target + OFF_RADIUS);
        let radius = if radius.is_finite() && radius > 0.0 && radius < 2000.0 { radius } else { 100.0 };
        if k >= 0.0 && k < AIM_VANISH_SECONDS && mx.hypot(my) < radius + AIM_HIT_MARGIN {
            let miss = mx * -t.dir.1 + my * t.dir.0;
            record(state, &t, miss, now, true);
        }
    }
    state.tracks.retain(|_, t| now - t.seen < AIM_SHELL_LIFE && now >= t.seen);
}

/// The shift of this ship's aim point (x, y).
unsafe fn shift(creature: usize) -> (f32, f32) {
    if !ENABLED.load(Ordering::Relaxed) || !allied_ai(creature) {
        return (0.0, 0.0);
    }
    let now = read::<f64>(CLOCK);
    let Ok(mut g) = STATE.try_lock() else { return (0.0, 0.0) };
    let state = g.get_or_insert_with(|| State {
        next_scan: 0.0,
        last_scan: 0.0,
        tracks: HashMap::new(),
        series: HashMap::new(),
    });
    scan(state, now);
    let target = read::<usize>(creature + OFF_TARGET);
    if !enemy(target) {
        return (0.0, 0.0);
    }
    let Some(s) = state.series.get_mut(&(creature, target)) else { return (0.0, 0.0) };
    if s.misses.last().map_or(true, |e| now - e.0 > AIM_RESET_SECONDS || now < e.0) {
        *s = Series::default();
        return (0.0, 0.0);
    }
    let mut k = gain(s.misses.len());
    let (tvx, tvy) = body_velocity(target).unwrap_or((0.0, 0.0));
    let (a, b) = (s.tvel.0.hypot(s.tvel.1), tvx.hypot(tvy));
    if a >= AIM_TURN_SPEED && b >= AIM_TURN_SPEED && (s.tvel.0 * tvx + s.tvel.1 * tvy) / (a * b) < AIM_TURN_DEG.to_radians().cos() {
        k *= 0.5;
    }
    let c = (k * mean(&s.misses)).clamp(-AIM_MAX_SHIFT, AIM_MAX_SHIFT);
    s.correction = c;
    let (sx, sy) = (read::<f32>(creature + OFF_POS_X), read::<f32>(creature + OFF_POS_Y));
    let (dx, dy) = (read::<f32>(target + OFF_POS_X) - sx, read::<f32>(target + OFF_POS_Y) - sy);
    let d = dx.hypot(dy);
    if !(d.is_finite() && d > 1.0 && c.is_finite()) {
        return (0.0, 0.0);
    }
    // the shells passed on the +normal side by `raw`: aim that much toward -normal
    let (nx, ny) = (-dy / d, dx / d);
    (-c * nx, -c * ny)
}

/// Called by the trampoline for every AI ship's aim (rdi = the creature).
unsafe extern "C" fn fix_aim(creature: usize) {
    OFFSET[0].store(0, Ordering::Relaxed);
    OFFSET[1].store(0, Ordering::Relaxed);
    // v1.38.30: the guns aim at a missile or an aircraft (threat link, node +0xb18): the correction learnt on the ship's
    // target does not apply
    if live_ship(creature) && read::<usize>(creature + 0xb18) != 0 {
        return;
    }
    let result = catch_unwind(AssertUnwindSafe(|| shift(creature)));
    match result {
        Ok((x, y)) if x.is_finite() && y.is_finite() => {
            OFFSET[0].store(x.to_bits(), Ordering::Relaxed);
            OFFSET[1].store(y.to_bits(), Ordering::Relaxed);
        }
        Ok(_) => {}
        Err(_) => {
            if !LOGGED_PANIC.swap(true, Ordering::Relaxed) {
                log::error!("hf_elite_pilots: a panic was caught in the aim correction hook and ignored");
            }
        }
    }
}

/// Installs the hook in its own session, so a clash with another mod only disables this feature.
pub unsafe fn install() -> Result<bool, String> {
    if !ENABLED.load(Ordering::Relaxed) {
        return Ok(false);
    }
    let start = std::slice::from_raw_parts(FUNCTION as *const u8, FUNCTION_BYTES.len());
    if start != &FUNCTION_BYTES[..] {
        return Err(format!("AiWeaponController at {FUNCTION:#x}: unexpected bytes {start:02x?} (another mod?)"));
    }
    let found = std::slice::from_raw_parts(SITE as *const u8, SITE_BYTES.len());
    if found != &SITE_BYTES[..] {
        return Err(format!("aim site {SITE:#x}: unexpected bytes {found:02x?} (another mod?)"));
    }
    // The stack is 16-byte aligned here (7 pushes + sub rsp, 0x130 after the return address), as preserved_call
    // needs. xmm6 / xmm7 (the aim point) are callee-saved, so fix_aim leaves them as they were.
    let offset = OFFSET.as_ptr() as usize as u64;
    let mut t = Trampoline::new();
    t.preserved_call(
        fix_aim as *const (),
        &[0x48, 0x89, 0xf9], // mov rcx, rdi (the creature)
        &[],
        ReturnType::None,
    );
    t.bytes(&[0x50]); // push rax
    t.bytes(&[0x48, 0xb8]); // mov rax, imm64
    t.bytes(&offset.to_le_bytes());
    t.bytes(&[0xf3, 0x0f, 0x58, 0x30]); // addss xmm6, [rax]
    t.bytes(&[0xf3, 0x0f, 0x58, 0x78, 0x04]); // addss xmm7, [rax + 4]
    t.bytes(&[0x58]); // pop rax
    t.bytes(&SITE_BYTES); // the stolen subss xmm6, [rbp + 0x80]
    t.absolute_jump(RESUME);

    let mut session = PatchSession::new();
    session.detour_trampoline(SITE, SITE_BYTES.len(), t).map_err(|e| e.to_string())?;
    session.install_permanently().map_err(|e| e.to_string())?;
    Ok(true)
}
