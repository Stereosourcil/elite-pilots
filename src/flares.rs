//! v1.5 (FLARES): an allied AI ship under several locked missiles drops its own flares.
//!
//! The game's AI ships carry flare launchers, but only the player's input fires them; hf_ai's ai_flares calls the
//! release routine for an AI ship from its creature-update hook (0x14007f864), once per missile with a reaction roll
//! (0.6 in the user's hf_ai.json) followed by 1.5 s of quiet. This module calls the same routine itself, from this
//! mod's own steering tick (AiShipTick, run by aiShipDriver from the frame function, on the game thread), while the
//! ship is in its wide turn under two missiles or more (MWIDE). hf_ai, its hook sites and its settings are untouched.
//!
//! In the logs (8 logs, 371 missiles on allies), a missile with hf_ai's flares out in the 2 s before it arrived hit
//! 5.6 % of the time, 11.4 % without; the player drops flares 8 % of the time with three missiles or more on him,
//! 1-2 % with one or two.
//!
//! Release routine `(launcher) -> fired` at 0x14002eed0: it fires only when the launcher's own gates allow it
//! (+0x848 cooldown 0, +0x860 flares left >= 1, +0x86c rate timer 0), then takes one flare and sets the rate timer,
//! so calling it every tick drops flares at the launcher's own rate. Launchers: the creature's vector at
//! +0x1408..+0x1410, 0x18-byte entries, launcher at +8 (as hf_ai reads them).
use std::sync::atomic::{AtomicBool, Ordering};

const RELEASE: usize = 0x1_4002_eed0;
const RELEASE_PROLOGUE: [u8; 8] = [0x48, 0x8b, 0xc4, 0x53, 0x55, 0x56, 0x57, 0x48];
type ReleaseFn = unsafe extern "win64" fn(usize) -> u8;
const OFF_LAUNCHERS: usize = 0x1408;
const ENTRY: usize = 0x18;
const OFF_ENTRY_LAUNCHER: usize = 8;
const OFF_LAUNCHER_LEFT: usize = 0x860;
/// The launcher's rate timer: the release routine fires only at 0 (see above).
const OFF_LAUNCHER_RATE: usize = 0x86c;
/// v1.17.1: value the rate timer is held at (it counts down by the frame time; set again every tick).
const HOLD_RATE: f32 = 0.3;
const MAX_LAUNCHERS: usize = 16;

static CONFIGURED: AtomicBool = AtomicBool::new(true);
static READY: AtomicBool = AtomicBool::new(false);
static FIRST: AtomicBool = AtomicBool::new(false);
static FIRST_HOLD: AtomicBool = AtomicBool::new(false);

pub fn configure(on: bool) {
    CONFIGURED.store(on, Ordering::Relaxed);
}

pub fn enabled() -> bool {
    CONFIGURED.load(Ordering::Relaxed) && READY.load(Ordering::Relaxed)
}

fn plausible(p: usize) -> bool {
    p >= 0x10000 && p < 0x7fff_ffff_0000 && p % 8 == 0
}

/// Checks the release routine's first bytes once at start-up (another game version or a patch there: off).
pub unsafe fn check() -> Result<(), String> {
    if !CONFIGURED.load(Ordering::Relaxed) {
        return Ok(());
    }
    let found = std::slice::from_raw_parts(RELEASE as *const u8, RELEASE_PROLOGUE.len());
    if found != &RELEASE_PROLOGUE[..] {
        return Err(format!("flare release routine {RELEASE:#x}: unexpected bytes {found:02x?}"));
    }
    READY.store(true, Ordering::Relaxed);
    Ok(())
}

/// Tries every flare launcher of `ship` once (each fires only if its own rate and ammunition allow). Returns
/// (launchers tried, flares fired, flares left).
pub unsafe fn release(ship: usize) -> (u32, u32, f32) {
    release_up_to(ship, u32::MAX)
}

/// v1.38.38: the same, at most `most` flares.
pub unsafe fn release_up_to(ship: usize, most: u32) -> (u32, u32, f32) {
    if !enabled() || !plausible(ship) {
        return (0, 0, 0.0);
    }
    let begin = std::ptr::read_unaligned((ship + OFF_LAUNCHERS) as *const usize);
    let end = std::ptr::read_unaligned((ship + OFF_LAUNCHERS + 8) as *const usize);
    if !plausible(begin) || end <= begin || (end - begin) % ENTRY != 0 || (end - begin) / ENTRY > MAX_LAUNCHERS {
        return (0, 0, 0.0);
    }
    let release: ReleaseFn = std::mem::transmute(RELEASE);
    let (mut tried, mut fired, mut left) = (0u32, 0u32, 0.0f32);
    for entry in (begin..end).step_by(ENTRY) {
        let launcher = std::ptr::read_unaligned((entry + OFF_ENTRY_LAUNCHER) as *const usize);
        if !plausible(launcher) {
            continue;
        }
        let before = std::ptr::read_unaligned((launcher + OFF_LAUNCHER_LEFT) as *const f32);
        if !before.is_finite() || before < 1.0 {
            if before.is_finite() {
                left += before.max(0.0);
            }
            continue;
        }
        tried += 1;
        if fired < most && release(launcher) != 0 {
            fired += 1;
        }
        let after = std::ptr::read_unaligned((launcher + OFF_LAUNCHER_LEFT) as *const f32);
        if after.is_finite() {
            left += after.max(0.0);
        }
    }
    if fired > 0 && !FIRST.swap(true, Ordering::Relaxed) {
        log::info!("hf_elite_pilots: first flares dropped by this mod (ship {ship:#x}, {fired} launcher(s), {left:.0} flare(s) left)");
    }
    (tried, fired, left)
}

/// v1.17.1: keeps every flare launcher of `ship` from firing this tick, whoever asks (this mod or hf_ai's ai_flares,
/// whose creature-update hook calls the same release routine): the rate timer +0x86c is held at HOLD_RATE, the gate
/// the routine checks. Data only, no hook; hf_ai and its settings are untouched. Returns the launchers held.
pub unsafe fn hold(ship: usize) -> u32 {
    hold_for(ship, HOLD_RATE)
}

/// v1.38.38: the same for `seconds` (at most HOLD_RATE): the launchers can fire again right after them.
pub unsafe fn hold_for(ship: usize, seconds: f32) -> u32 {
    let rate = if seconds.is_finite() { seconds.clamp(0.0, HOLD_RATE) } else { HOLD_RATE };
    if !enabled() || !plausible(ship) {
        return 0;
    }
    let begin = std::ptr::read_unaligned((ship + OFF_LAUNCHERS) as *const usize);
    let end = std::ptr::read_unaligned((ship + OFF_LAUNCHERS + 8) as *const usize);
    if !plausible(begin) || end <= begin || (end - begin) % ENTRY != 0 || (end - begin) / ENTRY > MAX_LAUNCHERS {
        return 0;
    }
    let mut held = 0u32;
    for entry in (begin..end).step_by(ENTRY) {
        let launcher = std::ptr::read_unaligned((entry + OFF_ENTRY_LAUNCHER) as *const usize);
        if !plausible(launcher) {
            continue;
        }
        let p = (launcher + OFF_LAUNCHER_RATE) as *mut f32;
        let t = std::ptr::read_unaligned(p);
        if !(t.is_finite() && t >= rate) {
            std::ptr::write_unaligned(p, rate);
        }
        held += 1;
    }
    if held > 0 && !FIRST_HOLD.swap(true, Ordering::Relaxed) {
        log::info!("hf_elite_pilots: first late flares held on an ally (ship {ship:#x}, {held} launcher(s)): no flare in the last 1.5 s before a missile");
    }
    held
}
