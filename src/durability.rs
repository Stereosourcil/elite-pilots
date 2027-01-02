//! v1.38.24 (Stereosourcil, 25/12: "il faut que tous les IA (allié et ennemi) aient la même durabilité que le joueur"):
//! the two places where the game spares the player's ship now spare every ship.
//!
//! Both sit behind the game's difficulty test (flags 0x147fc6f80 / 0x147fc6f81, Profile +0x164 / +0x165), then ask
//! Profile_IsPlayerShip (0x140293920: a creature whose AI flag +0xbd4 is 0) about the hit part's owner (+0xb8):
//!   * Body_ApplyDamage (0x1400519d0), after the armour test: damage x 0.6.
//!         0x140051b26  test al, al; jz 0x140051b32; mulss xmm6, [0x1403546d8]      (rdi = the owner, not null)
//!   * Body_AreaDamageFromBlast (0x14002cdc0): the heat a blast leaves in the part x 0.5 (fires, engine lockouts).
//!         0x14002d0ba  test al, al; jz 0x14002d0c7; movss xmm8, [0x1403527a4]      (rbx = the part)
//! The answer is replaced by "the owner is a creature" (code +0x28 & 0x2f == 0x2f, the game's own test without the AI
//! flag). The difficulty test stays: where the player gets no bonus, nobody does. Body_Explode also tells the player
//! apart, by whose explosion it is (a weapon strength, not durability): untouched.
//!
//! v1.38.54 (Stereosourcil, 27/12, missiles "trop faible"): with `missile_full_damage` a missile's explosion
//! (damage::MISSILE_BLAST) skips the x 0.6 for every ship, the player's included. The heat keeps its x 0.5.

use std::sync::atomic::{AtomicBool, Ordering};

use patchy::{Condition, PatchSession, Trampoline};

/// call Profile_IsPlayerShip; test al, al; jz; mulss xmm6, [rip + ..]
const DAMAGE_CALL: usize = 0x1_4005_1b21;
const DAMAGE_BYTES: [u8; 17] = [
    0xe8, 0xfa, 0x1d, 0x24, 0x00, 0x84, 0xc0, 0x74, 0x08, 0xf3, 0x0f, 0x59, 0x35, 0xa6, 0x2b, 0x30, 0x00,
];
const DAMAGE_FACTOR: u64 = 0x1_4035_46d8;
/// call Profile_IsPlayerShip; test al, al; jz; movss xmm8, [rip + ..]
const HEAT_CALL: usize = 0x1_4002_d0b5;
const HEAT_BYTES: [u8; 18] = [
    0xe8, 0x66, 0x68, 0x26, 0x00, 0x84, 0xc0, 0x74, 0x09, 0xf3, 0x44, 0x0f, 0x10, 0x05, 0xdd, 0x56, 0x32, 0x00,
];
const HEAT_FACTOR: u64 = 0x1_4035_27a4;
/// The detour starts after the 5-byte call.
const CALL_LEN: usize = 5;

static ENABLED: AtomicBool = AtomicBool::new(true);
static MISSILES_FULL: AtomicBool = AtomicBool::new(true);

pub fn configure(on: bool, missiles_full: bool) {
    ENABLED.store(on, Ordering::Relaxed);
    MISSILES_FULL.store(missiles_full, Ordering::Relaxed);
}

/// `owner` loads the owner node into rax; `apply` uses the factor at [rax]. rax is free at both sites (the game only
/// reads al there) and the flags are not read after either. `unless`: a byte that skips the factor while it is not 0.
fn trampoline(unless: Option<u64>, owner: &[u8], factor: u64, apply: &[u8], resume: usize) -> Result<Trampoline, String> {
    let mut t = Trampoline::new();
    let skip = t.new_label();
    if let Some(flag) = unless {
        t.bytes(&[0x48, 0xb8]); // mov rax, flag
        t.bytes(&flag.to_le_bytes());
        t.bytes(&[0x80, 0x38, 0x00]); // cmp byte [rax], 0
        t.jump_if(Condition::NotEqual, skip);
    }
    t.bytes(owner);
    t.bytes(&[0x48, 0x85, 0xc0]); // test rax, rax
    t.jump_if(Condition::Equal, skip);
    t.bytes(&[0x8a, 0x40, 0x28]); // mov al, [rax + 0x28]
    t.bytes(&[0x24, 0x2f]); // and al, 0x2f
    t.bytes(&[0x3c, 0x2f]); // cmp al, 0x2f
    t.jump_if(Condition::NotEqual, skip);
    t.bytes(&[0x48, 0xb8]); // mov rax, imm64
    t.bytes(&factor.to_le_bytes());
    t.bytes(apply);
    t.bind(skip).map_err(|e| e.to_string())?;
    t.absolute_jump(resume);
    Ok(t)
}

/// Installs both detours in their own session: both or none.
pub unsafe fn install() -> Result<bool, String> {
    if !ENABLED.load(Ordering::Relaxed) {
        return Ok(false);
    }
    let checks: [(&str, usize, &[u8]); 2] =
        [("damage factor", DAMAGE_CALL, &DAMAGE_BYTES), ("blast heat factor", HEAT_CALL, &HEAT_BYTES)];
    for (name, site, bytes) in checks {
        let found = std::slice::from_raw_parts(site as *const u8, bytes.len());
        if found != bytes {
            return Err(format!("{name} {site:#x}: unexpected bytes {found:02x?} (another mod?)"));
        }
    }
    let missile = std::ptr::addr_of!(crate::damage::MISSILE_BLAST) as u64;
    let damage = trampoline(
        MISSILES_FULL.load(Ordering::Relaxed).then_some(missile),
        &[0x48, 0x89, 0xf8], // mov rax, rdi
        DAMAGE_FACTOR,
        &[0xf3, 0x0f, 0x59, 0x30], // mulss xmm6, [rax]
        DAMAGE_CALL + DAMAGE_BYTES.len(),
    )?;
    let heat = trampoline(
        None,
        &[0x48, 0x8b, 0x83, 0xb8, 0x00, 0x00, 0x00], // mov rax, [rbx + 0xb8]
        HEAT_FACTOR,
        &[0xf3, 0x44, 0x0f, 0x10, 0x00], // movss xmm8, [rax]
        HEAT_CALL + HEAT_BYTES.len(),
    )?;
    let mut session = PatchSession::new();
    session
        .detour_trampoline(DAMAGE_CALL + CALL_LEN, DAMAGE_BYTES.len() - CALL_LEN, damage)
        .map_err(|e| e.to_string())?;
    session.detour_trampoline(HEAT_CALL + CALL_LEN, HEAT_BYTES.len() - CALL_LEN, heat).map_err(|e| e.to_string())?;
    session.install_permanently().map_err(|e| e.to_string())?;
    Ok(true)
}
