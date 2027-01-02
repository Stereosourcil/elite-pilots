//! v1.38.52 (Stereosourcil, 27/12: "diminuer la consommation de fuel pendant les combats vu que ça sera plus long"):
//! in a battle every ship, the player's included, burns `combat_fuel_use` times the fuel.
//!
//! Creature_BurnFuel (0x14007a220: rcx = the ship, xmm1 = the amount, f64, r8b = a flag) is the one function that takes
//! fuel off a ship: engine thrust (player 0x1400287b9, AI ships 0x140055703) and the engines' turbines (0x140055169).
//! The amount is scaled at its entry, only while the game's battle flag is set (0x147fc6fb7): the map and the landings
//! burn as before. Its callers only ask whether some fuel was burned, so the thrust does not change.

use std::sync::atomic::{AtomicU64, Ordering};

use patchy::{Condition, PatchSession, Trampoline};

const ENTRY: usize = 0x1_4007_a220;
/// push rbx; sub rsp, 0x70; movaps [rsp+0x60], xmm6. The first two (6 bytes) are moved.
const ENTRY_BYTES: [u8; 11] = [0x40, 0x53, 0x48, 0x83, 0xec, 0x70, 0x0f, 0x29, 0x74, 0x24, 0x60];
const MOVED: usize = 6;
/// Not 0 during a battle (0 on the map, at landings and in the shipworks).
pub(crate) const IN_BATTLE: usize = 0x1_47fc_6fb7;

/// f64 bits, read by the trampoline.
static FACTOR: AtomicU64 = AtomicU64::new(0x3ff0_0000_0000_0000);

/// The factor used for a config value: 0 to 10, anything else = 1 (stock).
fn valid(factor: f32) -> f64 {
    if factor.is_finite() && factor >= 0.0 {
        // Through the text form: 0.8 stays 0.8 in f64.
        format!("{}", factor.min(10.0)).parse().unwrap_or(1.0)
    } else {
        1.0
    }
}

pub fn configure(factor: f32) {
    FACTOR.store(valid(factor).to_bits(), Ordering::Relaxed);
}

pub fn factor() -> f64 {
    f64::from_bits(FACTOR.load(Ordering::Relaxed))
}

/// Installs the hook in its own session. Ok(false) = factor 1, nothing installed.
pub unsafe fn install() -> Result<bool, String> {
    if factor() == 1.0 {
        return Ok(false);
    }
    let found = std::slice::from_raw_parts(ENTRY as *const u8, ENTRY_BYTES.len());
    if found != &ENTRY_BYTES[..] {
        return Err(format!("Creature_BurnFuel {ENTRY:#x}: unexpected bytes {found:02x?} (another mod?)"));
    }
    // rax is free at the entry of a function; the flags are not read by the moved instructions.
    let mut t = Trampoline::new();
    let skip = t.new_label();
    t.bytes(&[0x48, 0xb8]); // mov rax, IN_BATTLE
    t.bytes(&(IN_BATTLE as u64).to_le_bytes());
    t.bytes(&[0x80, 0x38, 0x00]); // cmp byte [rax], 0
    t.jump_if(Condition::Equal, skip);
    t.bytes(&[0x48, 0xb8]); // mov rax, &FACTOR
    t.bytes(&(std::ptr::addr_of!(FACTOR) as u64).to_le_bytes());
    t.bytes(&[0xf2, 0x0f, 0x59, 0x08]); // mulsd xmm1, [rax]
    t.bind(skip).map_err(|e| e.to_string())?;
    t.bytes(&ENTRY_BYTES[..MOVED]);
    t.absolute_jump(ENTRY + MOVED);
    let mut session = PatchSession::new();
    session.detour_trampoline(ENTRY, MOVED, t).map_err(|e| e.to_string())?;
    session.install_permanently().map_err(|e| e.to_string())?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bad_values_leave_the_game_alone() {
        assert_eq!(valid(0.8), 0.8);
        assert_eq!(valid(0.0), 0.0);
        assert_eq!(valid(50.0), 10.0);
        assert_eq!(valid(-1.0), 1.0);
        assert_eq!(valid(f32::NAN), 1.0);
    }
}
