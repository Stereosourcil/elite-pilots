//! Fire suppression reflex (v0.99).
//!
//! The game's AI spends a fire suppression charge (Creature_AiAutoExtinguish 0x1400812a0) only when more than 20 % of
//! the ship's parts burn (float 0.2 at 0x140352798), or a part flagged 0x10 does, and only after 3 s of it (double at
//! 0x1403527f0): a fire on one or two engines never qualifies. In the logs of 27-28 November, 144 of 149 allied fires
//! went out on their own with charges left; while burning, the hottest engine was over the 500 degree lockout 66 % of
//! the time (5 % otherwise), and two of the three big missile hits of the v0.98 log came on ships a fire had slowed
//! to 24-60 u/s, their charges unused.
//!
//! Creature_UseExtinguisher (0x140081520, rcx = the ship) is what the player's key does (Input_KeyUp tail-jumps to
//! it at 0x14018a8f4): it empties one charged module (+0x800 = 0) and calls Part_ExtinguishNearbyParts (0x140033800)
//! for every module, which puts each part within 30 units of a module back at 100 degrees with its force lock cleared
//! (+0x2ec, +0x810): the engines near a module thrust again at once. It checks nothing itself (a charge is spent even
//! when nothing burns), so it is only called here on a burning ship, at most once per COOLDOWN.
//!
//! The retreat rules are left as they are (leave.rs): a ship still leaves when it burns with no charge left. v1.0: the
//! last charge is never used here (v0.99 kept it for an emergency: one ally spent it on engines over the lockout, burnt
//! again 2 min later with none left and left the battle with 92 % of its parts), so that rule fires exactly as before.
//!
//! v1.12.0: the only trigger left is a burning fuel tank within 30 units of a charged module (see below).
//!
//! v1.38.57 (Stereosourcil, 30/12: "avant d'utiliser le fss, il faut que l'allie soit sur de ne pas etre sous le feu"):
//! in 5 logs of 28-30/12, 29 of the 35 charges were used with rounds coming at the ship; 13 of those ships lost parts
//! in the next 3 s and 7 spent a second charge within 6 s. Two quiet seconds came a median 3 s later (at most 20).
//! So a charge now waits for them (`Quiet`).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

const USE_EXTINGUISHER: usize = 0x1_4008_1520;
type UseExtinguisherFn = unsafe extern "win64" fn(usize);

// v1.12.0 (Stereosourcil, 10/12/2026): a charge only for a burning fuel tank. In the 10/12 20:20 log 8 of the 9 charges
// went on "engines over the lockout" the moment the ship's fire flag rose; the ship then had none for the fire
// that mattered. Body_BurnUpdate (0x140054850): a burning part with fuel (+0x7f8 != 0) adds 200 deg/s to itself
// (Stats m_burn_heat): it never goes out on its own and the tank is lost with its fuel (capacity drops of
// 40000-120000 in the logs, 3000-11000 fuel/s instead of 400-1200).
/// The ship's whole part list: CVec<Link> (begin, end) at Creature +0x1330, 0x18-byte links, the part at +8.
const OFF_PARTS: usize = 0x1330;
/// The ship's fire suppression modules: CVec<Link> at Creature +0x1468 / +0x1470 (Creature_UseExtinguisher
/// 0x140081520 reads them there).
const OFF_FSS_PARTS: usize = 0x1468;
const LINK_STRIDE: usize = 0x18;
const LINK_TARGET: usize = 0x8;
/// Part: temperature (f32, Body_BurnUpdate compares it with Stats m_burn_ignite +0xbc).
const PART_TEMPERATURE: usize = 0x2ec;
/// Part: flame timers (f32 x8; Body_BurnUpdate 0x14005489f: non-zero = the part burns).
const PART_FLAMES: usize = 0x2f4;
/// Part: hp left to burn (f32; 0 = burnt out).
const PART_BURN_HP: usize = 0x334;
/// Part: fuel in this tank (f64; 0 for any part that is not a tank, Creature_BurnFuel 0x14007a220).
const PART_FUEL: usize = 0x7f8;
/// FSS module: charge (f32; Creature_UseExtinguisher empties the first non-zero one).
const MODULE_CHARGE: usize = 0x800;
/// Part: master-relative position saved at creation (f32 x, y), what Part_ExtinguishNearbyParts 0x140033800 measures.
const PART_POS: usize = 0x964;
/// Part_ExtinguishNearbyParts cools only the parts within this distance of a module (float at 0x1403524dc).
const REACH: f32 = 30.0;
/// Seconds between two charges on the same ship (the game's own AI waits 3 s too).
const COOLDOWN: f64 = 3.0;
/// Charges left at or under this: the last one, never used here (v1.0).
const LAST_CHARGE: f32 = 1.5;
const MAX_PARTS: usize = 4096;
const MAX_SHIPS: usize = 64;

/// A shell passing by within this many seconds, or a missile this close, is fire.
pub(crate) const SHELL_SECONDS: f32 = 1.5;
pub(crate) const MISSILE_SECONDS: f32 = 4.0;
/// A charge waits until nothing has come at the ship for this long (s).
const QUIET_SECONDS: f64 = 1.5;
/// ... and no gun is about to fire at it, unless the guns on it have kept silent for this long (s).
const AIMED_SECONDS: f64 = 4.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Threat {
    None,
    /// A gun or launcher is about to fire at the ship.
    Aimed,
    /// Shells, rockets or a missile are coming at it.
    Fire,
}

/// The wait of a burning ship: burning since, last time under fire, last tick seen.
#[derive(Clone, Copy)]
struct Quiet {
    since: f64,
    fire: f64,
    seen: f64,
}

impl Quiet {
    /// A fire starts with a hit: the wait begins as if under fire.
    fn new(now: f64) -> Self {
        Quiet { since: now, fire: now, seen: now }
    }

    /// Whether the ship is safe now.
    fn safe(&mut self, now: f64, threat: Threat) -> bool {
        // another fire, or another battle
        if !(now >= self.seen && now - self.seen < 1.0) {
            *self = Quiet::new(now);
        }
        self.seen = now;
        if threat == Threat::Fire {
            self.fire = now;
        }
        let quiet = now - self.fire;
        quiet >= if threat == Threat::Aimed { AIMED_SECONDS } else { QUIET_SECONDS }
    }
}

static ENABLED: AtomicBool = AtomicBool::new(true);
/// Per ship: clock of the last charge used, and the wait for a quiet moment.
static STATE: Mutex<Vec<(usize, f64, Quiet)>> = Mutex::new(Vec::new());

/// Creature_UseExtinguisher's first bytes in Steam 1.163 (mov [rsp+10],rbx; mov [rsp+18],rbp).
const USE_EXTINGUISHER_BYTES: [u8; 10] = [0x48, 0x89, 0x5c, 0x24, 0x10, 0x48, 0x89, 0x6c, 0x24, 0x18];

pub fn configure(on: bool) {
    let found = unsafe { (USE_EXTINGUISHER as *const [u8; 10]).read_unaligned() };
    let on = if on && found != USE_EXTINGUISHER_BYTES {
        log::warn!("hf_elite_pilots: Creature_UseExtinguisher bytes differ ({found:02x?}): fire suppression reflex off");
        false
    } else {
        on
    };
    ENABLED.store(on, Ordering::Relaxed);
    log::info!(
        "hf_elite_pilots: allied AI ships use a fire suppression charge only on a burning fuel tank within {REACH} units of a module (never the last charge), once nothing has come at the ship for {QUIET_SECONDS} s: {on}"
    );
}

unsafe fn read<T: Copy>(address: usize) -> T {
    (address as *const T).read_unaligned()
}

unsafe fn links(ship: usize, off: usize) -> Vec<usize> {
    let (begin, end) = (read::<usize>(ship + off), read::<usize>(ship + off + 8));
    if !crate::plausible(begin) || end < begin || (end - begin) / LINK_STRIDE > MAX_PARTS {
        return Vec::new();
    }
    (begin..end)
        .step_by(LINK_STRIDE)
        .map(|l| read::<usize>(l + LINK_TARGET))
        .filter(|&p| crate::plausible(p))
        .collect()
}

/// The burning fuel tank closest to a charged module, within REACH: (temperature, fuel, distance).
unsafe fn burning_tank(ship: usize) -> Option<(f32, f64, f32)> {
    let modules: Vec<(f32, f32)> = links(ship, OFF_FSS_PARTS)
        .into_iter()
        .filter(|&m| read::<f32>(m + MODULE_CHARGE) != 0.0)
        .map(|m| (read::<f32>(m + PART_POS), read::<f32>(m + PART_POS + 4)))
        .collect();
    if modules.is_empty() {
        return None;
    }
    let mut best: Option<(f32, f64, f32)> = None;
    for part in links(ship, OFF_PARTS) {
        let fuel = read::<f64>(part + PART_FUEL);
        let flames = read::<f32>(part + PART_FLAMES);
        if !(fuel > 0.0) || !(flames != 0.0) || flames.is_nan() || !(read::<f32>(part + PART_BURN_HP) > 0.0) {
            continue;
        }
        let (x, y) = (read::<f32>(part + PART_POS), read::<f32>(part + PART_POS + 4));
        let d = modules.iter().map(|m| ((m.0 - x).powi(2) + (m.1 - y).powi(2)).sqrt()).fold(f32::INFINITY, f32::min);
        if d <= REACH && best.map_or(true, |b| d < b.2) {
            best = Some((read::<f32>(part + PART_TEMPERATURE), fuel, d));
        }
    }
    best
}

/// Called every steering tick of an allied AI ship; `threat`: what threatens it now, asked only while it burns. Returns
/// why a charge was used this tick, if one was.
pub(crate) unsafe fn maybe_use(ship: usize, now: f64, threat: impl FnOnce() -> Threat) -> Option<&'static str> {
    if !ENABLED.load(Ordering::Relaxed) || ship < 0x10000 || !now.is_finite() {
        return None;
    }
    let (burning, charges) = crate::leave::fire(ship);
    if !burning || !(charges.is_finite() && charges > LAST_CHARGE) {
        return None;
    }
    let Ok(mut state) = STATE.try_lock() else { return None };
    let i = match state.iter().position(|e| e.0 == ship) {
        Some(i) => i,
        None => {
            if state.len() >= MAX_SHIPS {
                state.remove(0);
            }
            state.push((ship, f64::NEG_INFINITY, Quiet::new(now)));
            state.len() - 1
        }
    };
    // a new battle restarts the clock
    if now < state[i].1 {
        state[i].1 = f64::NEG_INFINITY;
    }
    let safe = state[i].2.safe(now, threat());
    if !safe || now - state[i].1 < COOLDOWN {
        return None;
    }
    let (temperature, fuel, d) = burning_tank(ship)?;
    state[i].1 = now;
    let waited = now - state[i].2.since;
    drop(state);
    let use_extinguisher: UseExtinguisherFn = std::mem::transmute(USE_EXTINGUISHER);
    use_extinguisher(ship);
    log::info!(
        "hf_elite_pilots: FSS {ship:#x} used a fire suppression charge (tank burning): t {now:.2}, {waited:.1} s after the fire began, {charges:.0} left before, tank T {temperature:.0}, fuel {fuel:.0}, module {d:.0} u"
    );
    Some("tank burning")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waits_for_a_quiet_moment() {
        let mut q = Quiet::new(10.0);
        let mut run = |from: f64, to: f64, threat: Threat| {
            let mut safe = false;
            for i in 0..=((to - from) * 10.0).round() as i32 {
                safe = q.safe(from + i as f64 * 0.1, threat);
            }
            safe
        };
        assert!(!run(10.0, 11.0, Threat::None));
        assert!(!run(11.1, 13.0, Threat::Fire));
        assert!(!run(13.1, 14.3, Threat::None));
        // a gun about to fire at it: longer
        assert!(!run(14.4, 16.8, Threat::Aimed));
        assert!(run(16.9, 17.1, Threat::Aimed));
        assert!(run(17.2, 17.3, Threat::None));
        // another fire later, or another battle: the wait begins again
        assert!(!run(30.0, 31.0, Threat::None) && run(31.1, 31.6, Threat::None));
        assert!(!run(2.0, 3.0, Threat::None));
    }
}
