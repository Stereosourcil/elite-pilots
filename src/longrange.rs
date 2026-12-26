//! v1.38.7 (Stereosourcil, 19/12: "je souhaite qu'un allié tire, qu'importe sa portée effective", "sauf pour le petit
//! calibre"): an allied AI ship's guns above 57 mm fire at any distance; the game's own range limit stays for the
//! 37 / 57 mm guns, the enemies and the player's ship.
//!
//! AiWeaponController (0x14007a8d0), per gun, in each gun group's loop (rbx = the gun, rdi = the creature):
//!     0x14007ba70 / 0x14007bd3d  movss xmm1, [rdi + 0x1838 / 0x183c]   the ship's weapon reach for that group
//!     ..                         x 2 when zoomed out
//!     0x14007ba84 / 0x14007bd55  comiss xmm8, xmm1   (xmm8 = distance to the predicted aim point)
//!     0x14007ba88 / 0x14007bd59  ja skip (0x14007bc3b / 0x14007bf05)
//! The load (8 bytes) is replaced: the stock reach, then FAR instead when lift(creature, gun); the game's own compare
//! does the rest, and the next gates (angle, friend in the line, full magazine) are all stock. v1.38.44: until then the
//! compare itself was replaced, which hf_hee 0.13.6 also patches (it then refused to load). The fire control (AK-100 /
//! D-80 spacing, reserve, volleys, firecontrol.rs) is untouched. The game's own small-calibre key limit is used:
//! calibre key > 10 (as its zoom gate). Neither site is hf_ai's or hf_ally's.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};

use patchy::{Condition, PatchSession, ReturnType, Trampoline};

use super::*;

const FUNCTION: usize = 0x1_4007_a8d0;
const FUNCTION_BYTES: [u8; 12] = [0x40, 0x55, 0x53, 0x57, 0x41, 0x54, 0x41, 0x55, 0x41, 0x56, 0x41, 0x57];
/// movss xmm1, [rdi + reach]
const SITES: [(usize, [u8; 8]); 2] = [
    (0x1_4007_ba70, [0xf3, 0x0f, 0x10, 0x8f, 0x38, 0x18, 0x00, 0x00]),
    (0x1_4007_bd3d, [0xf3, 0x0f, 0x10, 0x8f, 0x3c, 0x18, 0x00, 0x00]),
];
/// The reach of a lifted gun (u).
const FAR: f32 = 1.0e9;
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

/// The replaced load, back to `resume`. The flags are kept (at the first site the game tests them right after); every
/// register but xmm1 too. The stack is 16-byte aligned in AiWeaponController's body (as aimfix.rs).
fn reach_load(load: &[u8], resume: usize, lift: extern "C" fn(usize, usize) -> bool) -> Result<Trampoline, String> {
    let mut t = Trampoline::new();
    let stock = t.new_label();
    t.bytes(load);
    t.bytes(&[0x9c]); // pushfq
    t.bytes(&[0x48, 0x83, 0xec, 0x08]); // sub rsp, 8
    t.preserved_call(
        lift as *const (),
        &[0x48, 0x89, 0xf9, 0x48, 0x89, 0xda], // mov rcx, rdi (creature); mov rdx, rbx (gun)
        &[0x84, 0xc0],                         // test al, al (the flags survive the register restore)
        ReturnType::None,
    );
    t.jump_if(Condition::Equal, stock);
    t.bytes(&[0xc7, 0x04, 0x24]); // mov dword [rsp], FAR
    t.bytes(&FAR.to_le_bytes());
    t.bytes(&[0xf3, 0x0f, 0x10, 0x0c, 0x24]); // movss xmm1, [rsp]
    t.bind(stock).map_err(|e| e.to_string())?;
    t.bytes(&[0x48, 0x83, 0xc4, 0x08]); // add rsp, 8
    t.bytes(&[0x9d]); // popfq
    t.absolute_jump(resume);
    Ok(t)
}

pub unsafe fn install() -> Result<bool, String> {
    if !ENABLED.load(Ordering::Relaxed) {
        return Ok(false);
    }
    let start = std::slice::from_raw_parts(FUNCTION as *const u8, FUNCTION_BYTES.len());
    if start != &FUNCTION_BYTES[..] {
        return Err(format!("AiWeaponController at {FUNCTION:#x}: unexpected bytes {start:02x?} (another mod?)"));
    }
    for (site, bytes) in SITES {
        let found = std::slice::from_raw_parts(site as *const u8, bytes.len());
        if found != &bytes[..] {
            return Err(format!("weapon reach {site:#x}: unexpected bytes {found:02x?} (another mod?)"));
        }
    }
    let mut session = PatchSession::new();
    for (site, bytes) in SITES {
        let t = reach_load(&bytes, site + bytes.len(), lift)?;
        session.detour_trampoline(site, bytes.len(), t).map_err(|e| e.to_string())?;
    }
    session.install_permanently().map_err(|e| e.to_string())?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    extern "system" {
        fn VirtualAlloc(address: *mut u8, size: usize, kind: u32, protect: u32) -> *mut u8;
    }

    extern "C" fn flagged(creature: usize, gun: usize) -> bool {
        // uses volatile float registers, as a real call may
        let x = std::hint::black_box(creature as f32).sqrt() * std::hint::black_box(2.5f32);
        x > 0.0 && gun == 77 && unsafe { *(creature as *const u8).add(1) } != 0
    }

    /// The game's code around each site, run outside the game: distance against the reach, doubled when byte 0 is 0.
    #[test]
    fn reach() {
        for (group, (_, load)) in SITES.iter().enumerate() {
            let start = [
                0x57, 0x53, 0x48, 0x83, 0xec, 0x28, // push rdi; push rbx; sub rsp, 0x28
                0x48, 0x89, 0xcf, 0x48, 0x89, 0xd3, // mov rdi, rcx; mov rbx, rdx
                0x44, 0x0f, 0x29, 0x44, 0x24, 0x10, // movaps [rsp+0x10], xmm8
                0x44, 0x0f, 0x28, 0xc2, // movaps xmm8, xmm2
            ];
            let zoom = [0x80, 0x3f, 0x00]; // cmp byte [rdi], 0
            let end = [
                0x75, 0x0a, 0x0f, 0x28, 0xc1, 0xf3, 0x0f, 0x58, 0xc1, 0x0f, 0x28, 0xc8, // jnz; x 2 (the game's bytes)
                0x44, 0x0f, 0x2f, 0xc1, 0x0f, 0x96, 0xc0, 0x0f, 0xb6, 0xc0, // comiss xmm8, xmm1; setbe al; movzx eax, al
                0x44, 0x0f, 0x28, 0x44, 0x24, 0x10, 0x48, 0x83, 0xc4, 0x28, 0x5b, 0x5f, 0xc3,
            ];
            // group 0: the zoom test before the load (its flags must survive); group 1: after
            let mut code = start.to_vec();
            if group == 0 {
                code.extend(zoom);
            }
            let site = code.len();
            code.extend(load);
            if group == 1 {
                code.extend(zoom);
            }
            code.extend(end);
            unsafe {
                let p = VirtualAlloc(std::ptr::null_mut(), 4096, 0x3000, 0x40);
                assert!(!p.is_null());
                std::ptr::copy_nonoverlapping(code.as_ptr(), p, code.len());
                let run: extern "C" fn(*const u8, usize, f32) -> u32 = std::mem::transmute(p);
                let mut ship = vec![0u64; 0x400];
                let ship = ship.as_mut_ptr() as *mut u8;
                (ship.add(0x1838 + 4 * group) as *mut f32).write(1000.0);
                let fires = |zoom: u8, lifted: u8, d: f32| {
                    ship.write(zoom);
                    ship.add(1).write(lifted);
                    run(ship, 77, d)
                };
                let stock = [(1, 900.0, 1), (1, 1500.0, 0), (0, 1500.0, 1), (0, 2500.0, 0)];
                for (z, d, want) in stock {
                    assert_eq!(fires(z, 1, d), want, "unpatched");
                }
                let mut session = PatchSession::new();
                let t = reach_load(load, p as usize + site + load.len(), flagged).unwrap();
                session.detour_trampoline(p as usize + site, load.len(), t).unwrap();
                session.install_permanently().unwrap();
                for (z, d, want) in stock {
                    assert_eq!(fires(z, 0, d), want, "stock, group {group}");
                    assert_eq!(fires(z, 1, d), 1, "lifted, group {group}");
                    assert_eq!(fires(z, 1, 50000.0), 1);
                }
                // the compare hf_hee patches is untouched
                let compare = site + load.len() + 12 + if group == 1 { 3 } else { 0 };
                assert_eq!(std::slice::from_raw_parts(p.add(compare), 4), &[0x44, 0x0f, 0x2f, 0xc1]);
            }
        }
    }
}
