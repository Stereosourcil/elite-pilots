//! v1.16.0 (Stereosourcil): an allied AI ship launches its interceptors (R-9 Sprint) only at a missile chasing it.
//!
//! AiShipTick (0x140062f90), after the Zenith launch decision: at 0x140065f22 it takes the first entry of the ship's
//! threat list (Creature +0xca0 begin / +0xca8 end, rebuilt every tick by AiShip_BuildThreatList 0x1400625a0 before
//! AiShipTick runs; the threat object at entry +0x10), then, only when the interceptor cooldown (Creature +0xd64, f32 s)
//! is exactly 0 (0x140065f43), walks the interceptor launchers (Creature +0x13f0 / +0x13f8, 0x18-byte links) calling
//! 0x14002e3a0(launcher, threat); a launch sets the cooldown to 0.5 (0x14006589b).
//!
//! Nothing is hooked (hf_ally's threat-list hook at 0x14006280a is not touched): from the steering hook, earlier in the
//! same tick, the cooldown is kept at HOLD while that first threat is a missile whose target (body +0x498) is neither
//! this ship nor one of its parts. A threat that is not a missile (an aircraft) is left to the game.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use super::*;

static ENABLED: AtomicBool = AtomicBool::new(true);
const OFF_THREATS: usize = 0xca0;
const THREAT_OBJECT: usize = 0x10;
const OFF_INTERCEPT_CD: usize = 0xd64;
const OFF_INTERCEPTORS: usize = 0x13f0;
/// Short: once the missile ahead in the list is ours, the launch comes within this time.
const HOLD: f32 = 0.1;
/// The game code this rule relies on: the cooldown test and the cooldown set after a launch.
const CHECK_SITE: usize = 0x1_4006_5f43;
const CHECK_BYTES: [u8; 9] = [0xf3, 0x41, 0x0f, 0x10, 0x86, 0x64, 0x0d, 0x00, 0x00];
const SET_SITE: usize = 0x1_4006_589b;
const SET_BYTES: [u8; 11] = [0x41, 0xc7, 0x86, 0x64, 0x0d, 0x00, 0x00, 0x00, 0x00, 0x00, 0x3f];
/// Per ship: (holding, threat, cooldown last tick).
static STATE: Mutex<Option<HashMap<usize, (bool, usize, f32)>>> = Mutex::new(None);
static NOT_MISSILE_LOGGED: AtomicBool = AtomicBool::new(false);

pub unsafe fn configure(on: bool) {
    let ok = std::slice::from_raw_parts(CHECK_SITE as *const u8, CHECK_BYTES.len()) == &CHECK_BYTES[..]
        && std::slice::from_raw_parts(SET_SITE as *const u8, SET_BYTES.len()) == &SET_BYTES[..]
        && std::slice::from_raw_parts(STATS_LOOKUP as *const u8, STATS_LOOKUP_PROLOGUE.len()) == &STATS_LOOKUP_PROLOGUE[..];
    if on && !ok {
        log::warn!("hf_elite_pilots: SPRINTHOLD off: the interceptor launch code at {CHECK_SITE:#x} / {SET_SITE:#x} differs");
    }
    ENABLED.store(on && ok, Ordering::Relaxed);
    log::info!(
        "hf_elite_pilots: interceptors (Sprint) {}",
        if on && ok { "launched only at a missile chasing the ship (SPRINTHOLD)" } else { "as the game decides" }
    );
}

pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// Called on each steering tick of an allied AI ship.
pub unsafe fn tick(ship: usize) {
    let (lb, le) = (read::<usize>(ship + OFF_INTERCEPTORS), read::<usize>(ship + OFF_INTERCEPTORS + 8));
    if !plausible(lb) || le <= lb {
        return; // no interceptor launcher
    }
    let cd = read::<f32>(ship + OFF_INTERCEPT_CD);
    let (tb, te) = (read::<usize>(ship + OFF_THREATS), read::<usize>(ship + OFF_THREATS + 8));
    let threat = if plausible(tb) && te > tb { read::<usize>(tb + THREAT_OBJECT) } else { 0 };
    let mut hold = false;
    let mut chased_ship = 0usize;
    if plausible(threat) && read::<i32>(threat + OFF_STATE) != 0 {
        let stats: StatsFn = std::mem::transmute(STATS_LOOKUP);
        let record = stats(read::<i32>(threat + OFF_BODY_STATS_ID));
        let category = if record.is_null() { 0 } else { read::<u32>(record as usize + OFF_STATS_CATEGORY) };
        if category == CATEGORY_TACTICAL_MISSILE || category == CATEGORY_STRATEGIC_MISSILE {
            let target: usize = read(threat + OFF_BODY_TARGET);
            let owner = if !plausible(target) {
                0
            } else if live_ship(target) {
                target
            } else {
                read::<usize>(target + OFF_NODE_OWNER)
            };
            chased_ship = owner;
            hold = owner != ship;
        } else if !NOT_MISSILE_LOGGED.swap(true, Ordering::Relaxed) {
            log::info!("hf_elite_pilots: SPRINTHOLD {ship:#x} | first threat {threat:#x} is not a missile (category {category:#x}): left to the game");
        }
    }
    if hold && cd.is_finite() && cd < HOLD {
        ((ship + OFF_INTERCEPT_CD) as *mut f32).write_unaligned(HOLD);
    }
    let Ok(mut g) = STATE.try_lock() else { return };
    let m = g.get_or_insert_with(HashMap::new);
    if m.len() > 64 && !m.contains_key(&ship) {
        m.clear();
    }
    let before = m.get(&ship).copied();
    // the cooldown jumped up to 0.5: the game has just launched an interceptor at the first threat
    if let Some((_, _, prev)) = before {
        if cd.is_finite() && prev.is_finite() && cd > prev + 0.2 && cd > HOLD + 0.1 {
            log::info!("hf_elite_pilots: SPRINT {ship:#x} launched at missile {threat:#x} (chasing {chased_ship:#x})");
        }
    }
    if before.map_or(true, |b| b.0 != hold || (hold && b.1 != threat)) {
        if hold {
            log::info!("hf_elite_pilots: SPRINTHOLD {ship:#x} | first threat missile {threat:#x} chases {chased_ship:#x} (not us): no interceptor");
        } else if before.is_some_and(|b| b.0) {
            log::info!("hf_elite_pilots: SPRINTHOLD {ship:#x} | released");
        }
    }
    let after = read::<f32>(ship + OFF_INTERCEPT_CD);
    m.insert(ship, (hold, threat, after));
}
