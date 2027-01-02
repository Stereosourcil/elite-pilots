//! v1.38.48 (Stereosourcil, 27/12: "l'allié doit utiliser sa munition spéciale choisie seulement contre la cible
//! appropriée"): an allied AI ship keeps the ONE special shell it was given for the battle (hf_ally's draw, Creature
//! +0xc7c armour piercing / +0xc7d proximity, read only here) and fires it only at the right target: armour piercing at a
//! heavy one (`special_ammo_armor` plates or more), proximity at a lighter one. Any other target gets plain shells.
//!
//! AiWeaponController (0x14007a8d0) picks the shell of the 100 to 230 mm guns of group 0 on every tick: armour piercing
//! when +0xc7c and +0xc74 are set and the target is within 1000 u, else proximity when +0xc7d and one of +0xc75 / +0xc76
//! are set, else plain. AiRerollAmmoFlags (0x140079810) draws +0xc74..+0xc76 for the current target when its 30 s timer
//! +0xc78 runs out. On the wrong target those three are kept at 0 and the timer full; back on a right one the timer is
//! emptied, so the game draws again at once for that target. Data only, no code of the game or of hf_ally is changed.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;

use super::*;

const OFF_USE_AP: usize = 0xc74;
const OFF_USE_PROXY: [usize; 2] = [0xc75, 0xc76];
const OFF_REROLL: usize = 0xc78;
const OFF_HAS_AP: usize = 0xc7c;
pub(crate) const OFF_HAS_PROXY: usize = 0xc7d;
const REROLL_TIME: f32 = 30.0;

/// Plates from which a target is heavy; 0 = off (the game's own choice).
static HEAVY: AtomicU32 = AtomicU32::new(10);
/// Per ally: (target, special shell held back).
static LAST: Mutex<Option<HashMap<usize, (usize, bool)>>> = Mutex::new(None);

pub fn configure(plates: u32) {
    HEAVY.store(plates, Ordering::Relaxed);
}

pub fn enabled() -> bool {
    HEAVY.load(Ordering::Relaxed) > 0
}

/// The special shell must stay unused on a target with `plates` armour plates (`ap`: armour piercing, else proximity).
fn wrong_target(ap: bool, plates: u32, heavy: u32) -> bool {
    ap != (plates >= heavy)
}

/// v1.38.92 (missilegun.rs): proximity shells at a missile, whatever the ship's target.
pub unsafe fn proximity_now(ship: usize) {
    ((ship + OFF_USE_AP) as *mut u8).write(0);
    ((ship + OFF_USE_PROXY[0]) as *mut u8).write(1);
    ((ship + OFF_REROLL) as *mut f32).write_unaligned(REROLL_TIME);
}

/// The game draws the shell again for the ship's target.
pub unsafe fn draw_again(ship: usize) {
    ((ship + OFF_REROLL) as *mut f32).write_unaligned(0.0);
}

/// Every tick of an allied AI ship, before its weapon controller and after the rules that choose its target.
pub unsafe fn tick(ship: usize, now: f64) {
    let heavy = HEAVY.load(Ordering::Relaxed);
    let (ap, proxy) = (read::<u8>(ship + OFF_HAS_AP) != 0, read::<u8>(ship + OFF_HAS_PROXY) != 0);
    if missilegun::at_missile(ship, now) {
        return; // proximity shells at the missile
    }
    let target = read::<usize>(ship + OFF_TARGET);
    if heavy == 0 || ap == proxy || !live_ship(target) {
        return; // no special shell, or nothing to fire it at
    }
    let plates = missiles::plates(target, now);
    let hold = wrong_target(ap, plates, heavy);
    if hold {
        for off in [OFF_USE_AP, OFF_USE_PROXY[0], OFF_USE_PROXY[1]] {
            ((ship + off) as *mut u8).write(0);
        }
        ((ship + OFF_REROLL) as *mut f32).write_unaligned(REROLL_TIME);
    }
    let Ok(mut g) = LAST.try_lock() else { return };
    let m = g.get_or_insert_with(HashMap::new);
    if m.len() > 64 {
        m.clear();
    }
    let last = m.insert(ship, (target, hold));
    if !hold && last.map_or(false, |l| l.1) {
        ((ship + OFF_REROLL) as *mut f32).write_unaligned(0.0);
    }
    if last != Some((target, hold)) && DEBUG_LOG.load(Ordering::Relaxed) {
        log::info!(
            "hf_elite_pilots: SHELL {ship:#x} t {now:.2}: special {}, target {target:#x} with {plates} plates: {}",
            if ap { "armour piercing" } else { "proximity" },
            if hold { "plain shells" } else { "special allowed" }
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn special_shell_only_at_its_target() {
        assert!(wrong_target(false, 24, 10)); // proximity at a heavy target
        assert!(wrong_target(false, 10, 10));
        assert!(!wrong_target(false, 9, 10));
        assert!(!wrong_target(true, 24, 10)); // armour piercing at a heavy target
        assert!(wrong_target(true, 2, 10));
    }
}
