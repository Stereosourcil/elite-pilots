//! v1.38.23 (Stereosourcil, 24/12: "enlève les lignes de visée pour l'allié"): no pre-fire aim lines on friendly ships.
//!
//! `BattleHud_DrawCombatMarkers` (0x14029c5c0) draws a line out of each gun about to fire, for every AI ship of both
//! sides: one `call Gfx_DrawWorldLine` (0x140248ba0) per gun group (rsi = the ship, r14 = the gun). Both calls are
//! replaced by "side (+0xad4) above 0: no line, else the game's call". The enemies' lines, their alarm sound and the
//! warning flag set right after the call are untouched. These are the two calls highfleet_qol removes for both sides
//! with `enemy_laser_warning` false: the bytes then differ and nothing is installed here.

use std::sync::atomic::{AtomicBool, Ordering};

use patchy::{Condition, PatchSession, Trampoline};

const DRAW_LINE: usize = 0x1_4024_8ba0;
/// The call, and what follows it (mov ecx, 1; movzx eax, [rsp + 0x70]; movss xmm0, [rsi + 0xad4]): it shows that rsi
/// is the ship and that the call's result and volatile registers are not used.
const SITES: [(usize, [u8; 5]); 2] =
    [(0x1_4029_d664, [0xe8, 0x37, 0xb5, 0xfa, 0xff]), (0x1_4029_d956, [0xe8, 0x45, 0xb2, 0xfa, 0xff])];
const AFTER: [u8; 18] =
    [0xb9, 0x01, 0x00, 0x00, 0x00, 0x0f, 0xb6, 0x44, 0x24, 0x70, 0xf3, 0x0f, 0x10, 0x86, 0xd4, 0x0a, 0x00, 0x00];

/// True = keep the game's lines on friendly ships.
static KEEP: AtomicBool = AtomicBool::new(false);

pub fn configure(keep: bool) {
    KEEP.store(keep, Ordering::Relaxed);
}

/// Installs both detours in their own session, so a clash with another mod only leaves the lines.
pub unsafe fn install() -> Result<bool, String> {
    if KEEP.load(Ordering::Relaxed) {
        return Ok(false);
    }
    for (site, bytes) in SITES {
        let found = std::slice::from_raw_parts(site as *const u8, bytes.len() + AFTER.len());
        if found[..bytes.len()] != bytes || found[bytes.len()..] != AFTER {
            return Err(format!("aim line draw {site:#x}: unexpected bytes {found:02x?} (another mod?)"));
        }
    }
    let mut session = PatchSession::new();
    for (site, bytes) in SITES {
        let resume = site + bytes.len();
        let mut t = Trampoline::new();
        let skip = t.new_label();
        // mov eax, [rsi + 0xad4]; test eax, eax: a float above 0 is a positive integer. eax is no argument of the call.
        t.bytes(&[0x8b, 0x86, 0xd4, 0x0a, 0x00, 0x00, 0x85, 0xc0]);
        t.jump_if(Condition::Greater, skip);
        // Same stack as the game's own call: its stack arguments are where the callee expects them.
        t.absolute_call(DRAW_LINE as *const ());
        t.bind(skip).map_err(|e| e.to_string())?;
        t.absolute_jump(resume);
        session.detour_trampoline(site, bytes.len(), t).map_err(|e| e.to_string())?;
    }
    session.install_permanently().map_err(|e| e.to_string())?;
    Ok(true)
}
