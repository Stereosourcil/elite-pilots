//! v1.4, sprint: lets an allied ship gain speed for a shot or a missile, as the player does.
//!
//! AiShipTick flies with a cruise governor: the engine force is about mass x (wanted speed x course - velocity),
//! plus the weight, clamped per engine bank. The wanted speed is XMM12, `25 x [rbp-0x4c]` (or `35 x [rbp-0x64]`
//! for some ships), about the ship's cruise speed, set at 0x140064b00..0x140064b7e and used at 0x140064f95
//! (hf_ally raises the same value for its bombers at 0x140064f58). Once a ship moves at that speed along its
//! course, its engines only hold it: in the 28-29/11 logs an ally already moving the way the anticipation pushed
//! gained 18 u/s in a second, the player in the same case 59 u/s (97 with a boost), and the player was over
//! 200 u/s 27 % of the time under close fire (allies 2 %), hit 5 % of the time flying straight across the line of
//! fire over 200 u/s (allies at 120-200 u/s: 34 %).
//!
//! This hook sits where both paths that compute XMM12 meet (0x140064b82, only reached by the conditional jump at
//! 0x140064b3e besides the fall-through), on two plain instructions:
//!
//!     0x140064b82  49 8d 86 8c 0d 00 00   lea rax, [r14+0xd8c]
//!     0x140064b89  b9 04 00 00 00         mov ecx, 4
//!
//! r14 = the ship. Not a site of hf_ai (0x140064a8d, 0x140065744) nor hf_ally (0x140064a96, 0x140064f58,
//! 0x140065734, 0x140065750). Flags are dead there (the loop's `sub rcx, 1` sets them before they are read).
use std::collections::HashMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Mutex;

use patchy::{PatchSession, ReturnType, Trampoline};

const SITE: usize = 0x1_4006_4b82;
const SITE_BYTES: [u8; 12] = [0x49, 0x8d, 0x86, 0x8c, 0x0d, 0x00, 0x00, 0xb9, 0x04, 0x00, 0x00, 0x00];

const CLOCK: usize = 0x1_43a1_19c0;
const OFF_SIDE: usize = 0xad4;
const OFF_AI_FLAG: usize = 0xbd4;

/// Wanted speed during a sprint (never lower than the ship's own). v1.4.1: 320 (was 260: the allies' own was already
/// about 220 in the v1.4 log, so it added little; the engines stay held at full power, so no more heat).
pub const SPRINT_SPEED: f32 = 320.0;
/// A sprint asked lasts this long unless asked again (the steering asks every tick while it holds).
const ASK_SECONDS: f64 = 0.25;
/// `pace` lasts this long: less than the thrust cap that goes with it (0.2 s).
const PACE_SECONDS: f64 = 0.15;
/// After the last ask, the wanted speed comes back to the ship's own over this long. v1.38.82: 0.3 (was 1.0:
/// ships went on speeding up with nothing left to dodge; the braking is at normal power, rule_easy_thrust).
const RELEASE_SECONDS: f64 = 0.3;
/// Released this fast when the way ahead got blocked (an edge, the ground, the enemy group).
const RELEASE_BLOCKED_SECONDS: f64 = 0.3;
/// No new sprint from this engine temperature (an engine catches fire at 400, locks at 500).
pub const START_TEMPERATURE: f32 = 350.0;
/// A sprint under way stops here.
pub const STOP_TEMPERATURE: f32 = 400.0;
const MAX_SHIPS: usize = 64;

static CONFIGURED: AtomicBool = AtomicBool::new(true);
static INSTALLED: AtomicBool = AtomicBool::new(false);
static LOGGED_PANIC: AtomicBool = AtomicBool::new(false);
/// XMM12 in and out of the hook (the game runs every ship's tick on one thread).
static SPEED: AtomicU32 = AtomicU32::new(0);

#[derive(Clone, Copy)]
struct Run {
    since: f64,
    /// asked until (then released)
    until: f64,
    release: f64,
    why: &'static str,
    /// the ship's own wanted speed, last seen by the hook
    stock: f32,
    speed0: f32,
    peak: f32,
    temp0: f32,
    temp_max: f32,
    /// the wanted speed written at the hook (max over the run)
    asked: f32,
    blocked: bool,
    /// v1.14.2: why it was cut (foes, room, ground, high, hot, locked, leaving, no dodge, no course)
    cut: &'static str,
}

static RUNS: Mutex<Option<HashMap<usize, Run>>> = Mutex::new(None);
/// ship -> its own wanted speed at the last tick (for the log)
static STOCK: Mutex<Option<HashMap<usize, f32>>> = Mutex::new(None);

/// v1.38.71: ship -> (wanted speed at least, until): see `hold`.
static HOLDS: Mutex<Option<HashMap<usize, (f32, f64)>>> = Mutex::new(None);

/// The governor does not brake `creature` below its present speed for this tick (the speed of the first tick is kept
/// while it is asked again). No acceleration. Returns whether it has just begun.
pub fn hold(creature: usize, now: f64, speed: f32) -> bool {
    if !enabled() || !now.is_finite() || !speed.is_finite() {
        return false;
    }
    let Ok(mut g) = HOLDS.try_lock() else { return false };
    let m = g.get_or_insert_with(HashMap::new);
    if m.len() > MAX_SHIPS && !m.contains_key(&creature) {
        m.retain(|_, h| (now - h.1).abs() < 30.0);
    }
    let kept = m.get(&creature).filter(|h| now <= h.1 && h.1 - now <= ASK_SECONDS).map(|h| h.0);
    m.insert(creature, (kept.unwrap_or(speed.min(SPRINT_SPEED)), now + ASK_SECONDS));
    kept.is_none()
}

/// v1.38.77: ship -> (wanted speed at least, until): see `pace`.
static PACES: Mutex<Option<HashMap<usize, (f32, f64)>>> = Mutex::new(None);

/// The governor wants at least `speed` on `creature` for this tick (the way in of decoy.rs). It is no sprint: the thrust
/// stays capped by boost.rs EASY, so only ask where that cap holds.
pub fn pace(creature: usize, now: f64, speed: f32) {
    if !enabled() || !now.is_finite() || !speed.is_finite() {
        return;
    }
    if let Ok(mut g) = PACES.try_lock() {
        let m = g.get_or_insert_with(HashMap::new);
        if m.len() > MAX_SHIPS && !m.contains_key(&creature) {
            m.retain(|_, h| (now - h.1).abs() < 30.0);
        }
        m.insert(creature, (speed.min(SPRINT_SPEED), now + PACE_SECONDS));
    }
}

/// v1.38.89: ship -> (wanted speed, until): see `exact`.
static EXACTS: Mutex<Option<HashMap<usize, (f32, f64)>>> = Mutex::new(None);

/// The governor wants just `speed` on `creature` for this tick, lower or higher than its own (ELIMINATION, brawl.rs).
pub fn exact(creature: usize, now: f64, speed: f32) {
    if !enabled() || !now.is_finite() || !speed.is_finite() {
        return;
    }
    if let Ok(mut g) = EXACTS.try_lock() {
        let m = g.get_or_insert_with(HashMap::new);
        if m.len() > MAX_SHIPS && !m.contains_key(&creature) {
            m.retain(|_, h| (now - h.1).abs() < 30.0);
        }
        m.insert(creature, (speed.max(0.0), now + 0.05));
    }
}

fn exact_speed(creature: usize, now: f64) -> Option<f32> {
    let g = EXACTS.try_lock().ok()?;
    g.as_ref()?.get(&creature).filter(|h| now <= h.1 && h.1 - now <= PACE_SECONDS).map(|h| h.0)
}

/// v1.38.90 (01/01 logs: asked for 140 and 160 u/s, ships flew 82 and 91 with a thrust of 0.1 to 0.3): the drag takes the
/// rest, a ship settles at this share of the speed its governor wants.
const CRUISE_SHARE: f32 = 0.58;

/// What to ask `pace` for, to fly at `speed`.
pub fn cruise(speed: f32) -> f32 {
    speed / CRUISE_SHARE
}

fn paced_speed(creature: usize, now: f64) -> Option<f32> {
    let g = PACES.try_lock().ok()?;
    g.as_ref()?.get(&creature).filter(|h| now <= h.1 && h.1 - now <= PACE_SECONDS).map(|h| h.0)
}

fn held_speed(creature: usize, now: f64) -> Option<f32> {
    let g = HOLDS.try_lock().ok()?;
    g.as_ref()?.get(&creature).filter(|h| now <= h.1 && h.1 - now <= ASK_SECONDS).map(|h| h.0)
}

pub fn configure(on: bool) {
    CONFIGURED.store(on, Ordering::Relaxed);
}

/// Whether the sprint is wanted in the config (before the hooks are installed).
pub fn wanted() -> bool {
    CONFIGURED.load(Ordering::Relaxed)
}

pub fn enabled() -> bool {
    CONFIGURED.load(Ordering::Relaxed) && INSTALLED.load(Ordering::Relaxed)
}

unsafe fn read<T: Copy>(address: usize) -> T {
    std::ptr::read_unaligned(address as *const T)
}

/// Asks for a sprint on `creature` for this tick (`why`: "shot" or "missile"). `speed` and `temp` (hottest engine)
/// are only kept for the log. Returns whether a new sprint started.
pub fn ask(creature: usize, now: f64, why: &'static str, speed: f32, temp: Option<f32>) -> bool {
    if !enabled() || !now.is_finite() {
        return false;
    }
    let Ok(mut g) = RUNS.try_lock() else { return false };
    let m = g.get_or_insert_with(HashMap::new);
    if m.len() > MAX_SHIPS && !m.contains_key(&creature) {
        m.retain(|_, r| (now - r.until).abs() < 30.0);
    }
    let t = temp.unwrap_or(f32::NAN);
    if let Some(r) = m.get_mut(&creature) {
        // still asked or released: carried on (the clock never goes back within a battle); a sprint cut short
        // ends its release first (then logged by `note`)
        if now >= r.since && now < r.until + r.release {
            if r.blocked {
                return false;
            }
            r.until = now + ASK_SECONDS;
            r.release = RELEASE_SECONDS;
            if r.why != why && why == "missile" {
                r.why = "shot+missile";
            }
            return false;
        }
    }
    if temp.is_some_and(|t| t >= START_TEMPERATURE) {
        return false;
    }
    m.insert(
        creature,
        Run {
            since: now,
            until: now + ASK_SECONDS,
            release: RELEASE_SECONDS,
            why,
            stock: f32::NAN,
            speed0: speed,
            peak: speed,
            temp0: t,
            temp_max: t,
            asked: f32::NAN,
            blocked: false,
            cut: "",
        },
    );
    true
}

/// Ends the sprint of `creature` quickly: the way ahead is blocked or the engines got too hot.
pub fn block(creature: usize, now: f64, why: &'static str) {
    if let Ok(mut g) = RUNS.try_lock() {
        if let Some(r) = g.as_mut().and_then(|m| m.get_mut(&creature)) {
            if now >= r.since && now < r.until + r.release {
                if now < r.until {
                    r.until = now;
                    r.release = RELEASE_BLOCKED_SECONDS;
                    r.blocked = true;
                    r.cut = why;
                } else {
                    // already released: faster
                    r.release = r.release.min(now - r.until + RELEASE_BLOCKED_SECONDS);
                }
            }
        }
    }
}

/// Whether `creature` is sprinting (asked or being released) at `now`.
pub fn active(creature: usize, now: f64) -> bool {
    RUNS.try_lock()
        .ok()
        .and_then(|g| g.as_ref().and_then(|m| m.get(&creature).copied()))
        .is_some_and(|r| now >= r.since && now < r.until + r.release)
}

/// The wanted speed this ship's own governor had at its last tick, if seen.
pub fn stock(creature: usize) -> Option<f32> {
    STOCK.try_lock().ok().and_then(|g| g.as_ref().and_then(|m| m.get(&creature).copied()))
}

/// Called every tick from the steering: keeps the peak speed and temperature, and returns the line to log once a
/// sprint has fully ended.
pub fn note(creature: usize, now: f64, speed: f32, temp: Option<f32>) -> Option<String> {
    let Ok(mut g) = RUNS.try_lock() else { return None };
    let m = g.as_mut()?;
    let r = m.get_mut(&creature)?;
    if now < r.since - 1.0 {
        m.remove(&creature); // a new battle
        return None;
    }
    if speed.is_finite() && !(r.peak >= speed) {
        r.peak = speed;
    }
    if let Some(t) = temp {
        if !(r.temp_max >= t) {
            r.temp_max = t;
        }
    }
    if now < r.until + r.release {
        return None;
    }
    let r = m.remove(&creature)?;
    Some(format!(
        "SPRINT {creature:#x} t {:.2} {} | {:.2} s asked{} | wanted {:.0} u/s (own {:.0}) | speed {:.0} -> peak {:.0} | engines {:.0} -> max {:.0} deg",
        r.since,
        r.why,
        r.until - r.since,
        if r.blocked { format!(", cut ({})", r.cut) } else { String::new() },
        r.asked,
        r.stock,
        r.speed0,
        r.peak,
        r.temp0,
        r.temp_max
    ))
}

/// The wanted speed for `creature` at `now`, given its own (`stock`); None when no sprint, no speed held and no pace.
fn wanted_speed(creature: usize, now: f64, stock: f32) -> Option<f32> {
    let run = run_speed(creature, now, stock);
    let least = match (held_speed(creature, now), paced_speed(creature, now)) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (a, b) => a.or(b),
    };
    match least {
        Some(h) => Some(run.unwrap_or(stock).max(h)),
        None => run,
    }
}

fn run_speed(creature: usize, now: f64, stock: f32) -> Option<f32> {
    let Ok(mut g) = RUNS.try_lock() else { return None };
    let r = g.as_mut()?.get_mut(&creature)?;
    if !(now >= r.since) || now >= r.until + r.release {
        return None;
    }
    r.stock = stock;
    let top = SPRINT_SPEED.max(stock);
    let w = if now < r.until {
        top
    } else {
        let k = ((now - r.until) / r.release.max(1.0e-3)).clamp(0.0, 1.0) as f32;
        top + (stock - top) * k
    };
    if !(r.asked >= w) {
        r.asked = w;
    }
    Some(w)
}

unsafe extern "C" fn on_speed(creature: usize) {
    let result = catch_unwind(AssertUnwindSafe(|| {
        if creature < 0x10000 {
            return;
        }
        // allied AI ships only (enemies keep their own governor)
        if !(read::<f32>(creature + OFF_SIDE) > 0.0) || read::<u8>(creature + OFF_AI_FLAG) == 0 {
            return;
        }
        let stock = f32::from_bits(SPEED.load(Ordering::Relaxed));
        if !stock.is_finite() || stock < 0.0 {
            return;
        }
        if let Ok(mut g) = STOCK.try_lock() {
            let m = g.get_or_insert_with(HashMap::new);
            if m.len() > MAX_SHIPS && !m.contains_key(&creature) {
                m.clear();
            }
            m.insert(creature, stock);
        }
        let now = read::<f64>(CLOCK);
        if !now.is_finite() {
            return;
        }
        // v1.38.55: the slow slide against rockets sets the speed itself, lower or higher (glide.rs)
        if let Some(w) = crate::glide::speed(creature, now).or_else(|| exact_speed(creature, now)) {
            SPEED.store(w.to_bits(), Ordering::Relaxed);
            return;
        }
        if let Some(w) = wanted_speed(creature, now, stock) {
            if w.is_finite() && w > stock {
                SPEED.store(w.to_bits(), Ordering::Relaxed);
            }
        }
    }));
    if result.is_err() && !LOGGED_PANIC.swap(true, Ordering::Relaxed) {
        log::error!("hf_elite_pilots: a panic was caught in the sprint hook and ignored");
    }
}

fn load_speed_address(code: &mut Vec<u8>) {
    code.extend_from_slice(&[0x48, 0xb8]); // mov rax, imm64
    code.extend_from_slice(&(SPEED.as_ptr() as u64).to_le_bytes());
}

/// Installs the hook in its own session: a clash with another mod only turns the sprint off.
pub unsafe fn install() -> Result<(), String> {
    if !CONFIGURED.load(Ordering::Relaxed) {
        return Ok(());
    }
    let found = std::slice::from_raw_parts(SITE as *const u8, SITE_BYTES.len());
    if found != &SITE_BYTES[..] {
        return Err(format!("cruise speed site {SITE:#x}: unexpected bytes {found:02x?} (another mod?)"));
    }
    // xmm12 -> SPEED, rcx = r14; afterwards SPEED -> xmm12 (xmm12 is callee-saved: the call keeps it otherwise)
    let mut setup = Vec::new();
    load_speed_address(&mut setup);
    setup.extend_from_slice(&[
        0xf3, 0x44, 0x0f, 0x11, 0x20, // movss [rax], xmm12
        0x4c, 0x89, 0xf1, // mov rcx, r14
    ]);
    let mut result = Vec::new();
    load_speed_address(&mut result);
    result.extend_from_slice(&[
        0xf3, 0x44, 0x0f, 0x10, 0x20, // movss xmm12, [rax]
    ]);
    let mut t = Trampoline::new();
    t.preserved_call(on_speed as *const (), &setup, &result, ReturnType::None);
    t.bytes(&SITE_BYTES); // replay: lea rax, [r14+0xd8c] ; mov ecx, 4
    t.absolute_jump(SITE + SITE_BYTES.len());

    let mut session = PatchSession::new();
    session.detour_trampoline(SITE, SITE_BYTES.len(), t).map_err(|e| e.to_string())?;
    session.install_permanently().map_err(|e| e.to_string())?;
    INSTALLED.store(true, Ordering::Relaxed);
    Ok(())
}
