//! v1.21.0 (Stereosourcil, 12/12): allied AI ships take `ally_damage_taken` times the damage, as the game does for the
//! player's own ship (x 0.6).
//!
//! Body_ApplyDamage (0x1400519d0, the Body damage slot; args damage xmm1, direct-hit flag r8b ...) first drops
//! damage below the part's armour (Stats +0xc4, direct hits) or below a mass threshold (hull contact), then scales
//! it by 0.6 ([0x1403546d8]) for a part of the player's ship (Profile_IsPlayerShip 0x140293920) under its
//! difficulty conditions (flags 0x147fc6f80 / 0x147fc6f81, Profile +0x164 / +0x165). Every path then meets at:
//!     0x140051b32  movss xmm0, [rbx+0x2c8]   (part hp)       <- this hook (8 bytes)
//!     0x140051b3a  subss xmm0, xmm6           (xmm6 = the damage)
//! So the hook sees the damage after the armour test, like the game's own player factor: a shell that would pierce
//! still pierces. rbx = the part; its owner node is at +0xb8.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use patchy::{PatchSession, ReturnType, Trampoline};

const SITE: usize = 0x1_4005_1b32;
const SITE_BYTES: [u8; 8] = [0xf3, 0x0f, 0x10, 0x83, 0xc8, 0x02, 0x00, 0x00];
/// Body_ApplyDamage's first bytes: mov [rsp+8], rbx; push rdi; sub rsp, 0x50.
const FUNCTION: usize = 0x1_4005_19d0;
const FUNCTION_BYTES: [u8; 10] = [0x48, 0x89, 0x5c, 0x24, 0x08, 0x57, 0x48, 0x83, 0xec, 0x50];

const OFF_OWNER: usize = 0xb8;
const OFF_CODE: usize = 0x28;
const CODE_CREATURE: u8 = 0x2f;
const OFF_SIDE: usize = 0xad4;
const OFF_AI_FLAG: usize = 0xbd4;

static FACTOR: AtomicU32 = AtomicU32::new(0x3f80_0000);
/// Scratch slot shared with the trampoline: the damage in, the (possibly scaled) damage out.
static DAMAGE: AtomicU32 = AtomicU32::new(0);
static LOGGED_FIRST: AtomicBool = AtomicBool::new(false);
static LOGGED_PANIC: AtomicBool = AtomicBool::new(false);

pub fn configure(factor: f32) {
    let factor = if factor.is_finite() && factor >= 0.0 { factor.min(10.0) } else { 1.0 };
    FACTOR.store(factor.to_bits(), Ordering::Relaxed);
}

pub fn factor() -> f32 {
    f32::from_bits(FACTOR.load(Ordering::Relaxed))
}

fn plausible(p: usize) -> bool {
    p >= 0x10000 && p < 0x7fff_ffff_0000 && p % 8 == 0
}

unsafe fn read<T: Copy>(address: usize) -> T {
    std::ptr::read_unaligned(address as *const T)
}

unsafe extern "C" fn on_damage(part: usize) {
    let result = catch_unwind(AssertUnwindSafe(|| {
        if !plausible(part) {
            return;
        }
        let owner = read::<usize>(part + OFF_OWNER);
        if !plausible(owner) || read::<u8>(owner + OFF_CODE) & CODE_CREATURE != CODE_CREATURE {
            return;
        }
        // An allied ship flown by the AI (the player's own ship has AI flag 0 and keeps the game's factor).
        if !(read::<f32>(owner + OFF_SIDE) > 0.0) || read::<u8>(owner + OFF_AI_FLAG) == 0 {
            return;
        }
        let damage = f32::from_bits(DAMAGE.load(Ordering::Relaxed));
        let scaled = damage * factor();
        if !damage.is_finite() || damage <= 0.0 || !scaled.is_finite() {
            return;
        }
        DAMAGE.store(scaled.to_bits(), Ordering::Relaxed);
        if !LOGGED_FIRST.swap(true, Ordering::Relaxed) {
            log::info!("hf_elite_pilots: ALLYDMG first hit on ally {owner:#x}: {damage:.1} -> {scaled:.1}");
        }
    }));
    if result.is_err() && !LOGGED_PANIC.swap(true, Ordering::Relaxed) {
        log::error!("hf_elite_pilots: a panic was caught in the ally damage hook and ignored");
    }
}

/// `mov rax, imm64` with the address of `DAMAGE`.
fn load_slot_address(code: &mut Vec<u8>) {
    code.extend_from_slice(&[0x48, 0xb8]);
    code.extend_from_slice(&(std::ptr::addr_of!(DAMAGE) as u64).to_le_bytes());
}

/// Installs the hook in its own session, so a clash with another mod only disables this feature.
pub unsafe fn install() -> Result<bool, String> {
    if factor() == 1.0 {
        return Ok(false);
    }
    let start = std::slice::from_raw_parts(FUNCTION as *const u8, FUNCTION_BYTES.len());
    if start != &FUNCTION_BYTES[..] {
        return Err(format!("Body_ApplyDamage at {FUNCTION:#x}: unexpected bytes {start:02x?} (another mod?)"));
    }
    let found = std::slice::from_raw_parts(SITE as *const u8, SITE_BYTES.len());
    if found != &SITE_BYTES[..] {
        return Err(format!("damage site {SITE:#x}: unexpected bytes {found:02x?} (another mod?)"));
    }
    // Arguments: xmm6 -> DAMAGE, rcx = rbx (the part).
    let mut setup = Vec::new();
    load_slot_address(&mut setup);
    setup.extend_from_slice(&[0xf3, 0x0f, 0x11, 0x30]); // movss [rax], xmm6
    setup.extend_from_slice(&[0x48, 0x89, 0xd9]); // mov rcx, rbx
    // Result: DAMAGE -> xmm6 (rax saved around it).
    let mut reload = vec![0x50]; // push rax
    load_slot_address(&mut reload);
    reload.extend_from_slice(&[0xf3, 0x0f, 0x10, 0x30]); // movss xmm6, [rax]
    reload.push(0x58); // pop rax

    let mut t = Trampoline::new();
    t.bytes(&[0x9c]); // pushfq
    t.bytes(&[0x48, 0x83, 0xec, 0x08]); // sub rsp, 8: keep the stack 16-byte aligned
    t.preserved_call(on_damage as *const (), &setup, &[], ReturnType::None);
    t.bytes(&[0x48, 0x83, 0xc4, 0x08]); // add rsp, 8
    t.bytes(&reload);
    t.bytes(&[0x9d]); // popfq
    t.bytes(&SITE_BYTES); // replay: movss xmm0, [rbx+0x2c8] (rbx-relative, safe to move)
    t.absolute_jump(SITE + SITE_BYTES.len());

    let mut session = PatchSession::new();
    session.detour_trampoline(SITE, SITE_BYTES.len(), t).map_err(|e| e.to_string())?;
    session.install_permanently().map_err(|e| e.to_string())?;
    Ok(true)
}
