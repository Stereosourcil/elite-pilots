//! v1.38.7 (Stereosourcil, 19/12: "je souhaite qu'un allié tire, qu'importe sa portée effective", "sauf pour le petit
//! calibre"): an allied AI ship's guns above 57 mm fire at any distance; the game's own range limit stays for the
//! 37 / 57 mm guns, the enemies and the player's ship.
//!
//! AiWeaponController (0x14007a8d0), per gun, in each gun group's loop (rbx = the gun, rdi = the creature):
//!     movss xmm1, [rdi + 0x1838 / 0x183c]   the ship's weapon reach for that group (x 2 when zoomed out)
//!     0x14007ba84 / 0x14007bd55  comiss xmm8, xmm1   (xmm8 = distance to the predicted aim point)
//!     0x14007ba88 / 0x14007bd59  ja skip (0x14007bc3b / 0x14007bf05)
//! These 10 bytes are replaced: lift(creature, gun) true -> straight on to the next gate (angle, friend in the line,
//! full magazine, all stock); false -> the stock compare. The fire control (AK-100 / D-80 spacing, reserve, volleys,
//! firecontrol.rs) is untouched. The game's own small-calibre key limit is used: calibre key > 10 (as its zoom gate).
//! Neither site is hf_ai's or hf_ally's.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};

use patchy::{Condition, PatchSession, ReturnType, Trampoline};

use super::*;

const FUNCTION: usize = 0x1_4007_a8d0;
const FUNCTION_BYTES: [u8; 12] = [0x40, 0x55, 0x53, 0x57, 0x41, 0x54, 0x41, 0x55, 0x41, 0x56, 0x41, 0x57];
/// comiss xmm8, xmm1; ja rel32
const SITES: [(usize, [u8; 10], usize, usize); 2] = [
    (0x1_4007_ba84, [0x44, 0x0f, 0x2f, 0xc1, 0x0f, 0x87, 0xad, 0x01, 0x00, 0x00], 0x1_4007_ba8e, 0x1_4007_bc3b),
    (0x1_4007_bd55, [0x44, 0x0f, 0x2f, 0xc1, 0x0f, 0x87, 0xa6, 0x01, 0x00, 0x00], 0x1_4007_bd5f, 0x1_4007_bf05),
];
/// The game's small-calibre limit (calibre key <= 10: 37 / 57 mm).
const SMALL_CALIBRE_KEY: i32 = 10;

static ENABLED: AtomicBool = AtomicBool::new(true);
static LOGGED_PANIC: AtomicBool = AtomicBool::new(false);

pub fn configure(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

/// True = this gun fires whatever the distance.
extern "C" fn lift(creature: usize, gun: usize) -> bool {
    catch_unwind(AssertUnwindSafe(|| unsafe {
        creature >= 0x10000
            && gun >= 0x10000
            && read::<f32>(creature + OFF_SIDE) > 0.0
            && read::<u8>(creature + OFF_AI_FLAG) != 0
            && foes::calibre(gun).is_some_and(|k| k > SMALL_CALIBRE_KEY)
    }))
    .unwrap_or_else(|_| {
        if !LOGGED_PANIC.swap(true, Ordering::Relaxed) {
            log::error!("hf_elite_pilots: a panic was caught in the long range hook and ignored");
        }
        false
    })
}

pub unsafe fn install() -> Result<bool, String> {
    if !ENABLED.load(Ordering::Relaxed) {
        return Ok(false);
    }
    let start = std::slice::from_raw_parts(FUNCTION as *const u8, FUNCTION_BYTES.len());
    if start != &FUNCTION_BYTES[..] {
        return Err(format!("AiWeaponController at {FUNCTION:#x}: unexpected bytes {start:02x?} (another mod?)"));
    }
    for (site, bytes, _, _) in SITES {
        let found = std::slice::from_raw_parts(site as *const u8, bytes.len());
        if found != &bytes[..] {
            return Err(format!("range gate {site:#x}: unexpected bytes {found:02x?} (another mod?)"));
        }
    }
    let mut session = PatchSession::new();
    for (site, bytes, resume, skip) in SITES {
        // The stack is 16-byte aligned in AiWeaponController's body (as aimfix.rs). Flags survive the register
        // restore (LEA and POP); xmm1 / xmm8 too (volatile xmm saved, xmm8 callee-saved).
        let mut t = Trampoline::new();
        let fire = t.new_label();
        let stock_skip = t.new_label();
        t.preserved_call(
            lift as *const (),
            &[0x48, 0x89, 0xf9, 0x48, 0x89, 0xda], // mov rcx, rdi (creature); mov rdx, rbx (gun)
            &[0x84, 0xc0],                         // test al, al
            ReturnType::None,
        );
        t.jump_if(Condition::NotEqual, fire);
        t.bytes(&bytes[..4]); // comiss xmm8, xmm1
        t.jump_if(Condition::Above, stock_skip);
        t.bind(fire).map_err(|e| e.to_string())?;
        t.absolute_jump(resume);
        t.bind(stock_skip).map_err(|e| e.to_string())?;
        t.absolute_jump(skip);
        session.detour_trampoline(site, bytes.len(), t).map_err(|e| e.to_string())?;
    }
    session.install_permanently().map_err(|e| e.to_string())?;
    Ok(true)
}
