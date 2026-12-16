//! v1.24.0 (Stereosourcil, 15/12): allied AI ships keep their mirror engine running when one engine locks, as the
//! player's ship does.
//!
//! Engine_ApplyThrustForce (0x140028360, the force handler of engine commands 0x66 / 0x67; rsi = the engine part,
//! r15 = its creature): a part at 500 degrees or more (+0x2ec) gets +0x810 = 3.0 (3 s lockout, counted down in
//! Part_Tick) and gives no force (0x140028614..0x140028646). An unlocked engine then asks
//! Profile_IsPlayerShip(profile, creature) (0x14002864c..0x140028657):
//!     0x14002865c  test al, al
//!     0x14002865e  jnz 0x140028719          player's ship: straight to the force
//!     0x140028664  ...                      AI ships: the engine's position (+0x128, through the body's vtable
//!                                           +0xf8) with x times -1 ([0x1403524ec] = -1.0), then each part of the
//!                                           creature's list +0x1390..+0x1398 (stride 0x18, part at +8) whose +0x810
//!                                           is not 0: distance (0x14020f9a0) under 3.0 ([0x140352804]) -> no force
//!                                           (jmp 0x140029b0f, 0x14002870a).
//! So on an AI ship a locked engine also stops the engine mirrored across the hull's x axis for its 3 s; the
//! player's ship loses only the hot one. This hook replaces the 8 bytes `test al, al; jnz` and also takes the
//! player's branch for allied AI ships (side +0xad4 > 0, AI flag +0xbd4 != 0). Enemies keep the game's rule.
//! In the autotests (autopilot.rs) the AI flew the player's ship without this rule and handled the uneven thrust.

use std::collections::HashMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Instant;

use patchy::{Condition, PatchSession, ReturnType, Trampoline};

/// `test al, al; jnz 0x140028719` (rel32 0xb5).
const SITE: usize = 0x1_4002_865c;
const SITE_BYTES: [u8; 8] = [0x84, 0xc0, 0x0f, 0x85, 0xb5, 0x00, 0x00, 0x00];
/// The call before it: `call Profile_IsPlayerShip` (e8 c4 b2 26 00 = 0x140293920).
const CALL_SITE: usize = 0x1_4002_8657;
const CALL_BYTES: [u8; 5] = [0xe8, 0xc4, 0xb2, 0x26, 0x00];
/// The player's branch (the force) and the AI's mirror check.
const FORCE: usize = 0x1_4002_8719;
const MIRROR_CHECK: usize = 0x1_4002_8664;
/// Engine_ApplyThrustForce's first bytes: mov rax, rsp; mov [rax+0x10], rdx; push rbp; push rbx; push rsi.
const FUNCTION: usize = 0x1_4002_8360;
const FUNCTION_BYTES: [u8; 10] = [0x48, 0x8b, 0xc4, 0x48, 0x89, 0x50, 0x10, 0x55, 0x53, 0x56];

const OFF_CODE: usize = 0x28;
const CODE_CREATURE: u8 = 0x2f;
const OFF_SIDE: usize = 0xad4;
const OFF_AI_FLAG: usize = 0xbd4;
/// Creature part list (begin / end, entries of 0x18 bytes, part pointer at +8) and a part's lockout timer.
const OFF_PARTS_BEGIN: usize = 0x1390;
const OFF_PARTS_END: usize = 0x1398;
const PART_ENTRY: usize = 0x18;
const OFF_LOCK: usize = 0x810;
const MAX_PARTS: usize = 4096;
/// One MIRROR log line per ship at most this often.
const LOG_SECONDS: f32 = 5.0;

static ENABLED: AtomicBool = AtomicBool::new(false);
static LOGGED_PANIC: AtomicBool = AtomicBool::new(false);
/// Per ship: last MIRROR line and engine ticks kept running since then.
static SEEN: Mutex<Option<HashMap<usize, (Instant, u32)>>> = Mutex::new(None);

pub fn configure(enabled: bool) {
    ENABLED.store(enabled, Ordering::Relaxed);
}

fn plausible(p: usize) -> bool {
    p >= 0x10000 && p < 0x7fff_ffff_0000 && p % 8 == 0
}

unsafe fn read<T: Copy>(address: usize) -> T {
    std::ptr::read_unaligned(address as *const T)
}

/// Whether the ship has a locked part (the game's mirror test would look at it); only for the log.
unsafe fn has_locked_part(creature: usize) -> bool {
    let begin = read::<usize>(creature + OFF_PARTS_BEGIN);
    let end = read::<usize>(creature + OFF_PARTS_END);
    if !plausible(begin) || end < begin || (end - begin) / PART_ENTRY > MAX_PARTS {
        return false;
    }
    let mut entry = begin;
    while entry < end {
        let part = read::<usize>(entry + 8);
        if plausible(part) && read::<f32>(part + OFF_LOCK) != 0.0 {
            return true;
        }
        entry += PART_ENTRY;
    }
    false
}

/// Called for an unlocked engine of an AI ship: true = take the player's branch (no mirror stop).
unsafe extern "C" fn keep_running(creature: usize) -> u8 {
    let result = catch_unwind(AssertUnwindSafe(|| {
        if !ENABLED.load(Ordering::Relaxed) || !plausible(creature) {
            return false;
        }
        if read::<u8>(creature + OFF_CODE) & CODE_CREATURE != CODE_CREATURE {
            return false;
        }
        // An allied ship flown by the AI; enemies (side <= 0) keep the game's rule.
        if !(read::<f32>(creature + OFF_SIDE) > 0.0) || read::<u8>(creature + OFF_AI_FLAG) == 0 {
            return false;
        }
        if has_locked_part(creature) {
            if let Ok(mut g) = SEEN.try_lock() {
                let m = g.get_or_insert_with(HashMap::new);
                if m.len() > 64 {
                    m.retain(|_, (t, _)| t.elapsed().as_secs_f32() < 60.0);
                }
                let now = Instant::now();
                let first = !m.contains_key(&creature);
                let e = m.entry(creature).or_insert((now, 0));
                e.1 += 1;
                // v1.24.1: the line was written on every call (the count restarted at 0, so it was 1 again).
                if first || e.0.elapsed().as_secs_f32() >= LOG_SECONDS {
                    log::info!(
                        "hf_elite_pilots: MIRROR ally {creature:#x} engine kept running with a locked engine ({} engine ticks since last line)",
                        e.1
                    );
                    *e = (now, 0);
                }
            }
        }
        true
    }));
    match result {
        Ok(keep) => keep as u8,
        Err(_) => {
            if !LOGGED_PANIC.swap(true, Ordering::Relaxed) {
                log::error!("hf_elite_pilots: a panic was caught in the mirror engine hook and ignored");
            }
            0
        }
    }
}

/// Installs the hook in its own session, so a clash with another mod only disables this feature.
pub unsafe fn install() -> Result<bool, String> {
    if !ENABLED.load(Ordering::Relaxed) {
        return Ok(false);
    }
    let start = std::slice::from_raw_parts(FUNCTION as *const u8, FUNCTION_BYTES.len());
    if start != &FUNCTION_BYTES[..] {
        return Err(format!("Engine_ApplyThrustForce at {FUNCTION:#x}: unexpected bytes {start:02x?} (another mod?)"));
    }
    let call = std::slice::from_raw_parts(CALL_SITE as *const u8, CALL_BYTES.len());
    if call != &CALL_BYTES[..] {
        return Err(format!("player test call {CALL_SITE:#x}: unexpected bytes {call:02x?} (another mod?)"));
    }
    let found = std::slice::from_raw_parts(SITE as *const u8, SITE_BYTES.len());
    if found != &SITE_BYTES[..] {
        return Err(format!("mirror site {SITE:#x}: unexpected bytes {found:02x?} (another mod?)"));
    }
    // The stack is 16-byte aligned here (8 pushes + sub rsp, 0x168 after the return address), as preserved_call
    // needs. Flags survive its register restore (LEA and POP), so `test al, al` after the call decides.
    let mut t = Trampoline::new();
    let force = t.new_label();
    t.bytes(&[0x84, 0xc0]); // test al, al: the player's ship
    t.jump_if(Condition::NotEqual, force);
    t.preserved_call(
        keep_running as *const (),
        &[0x4c, 0x89, 0xf9], // mov rcx, r15 (the creature)
        &[0x84, 0xc0],       // test al, al
        ReturnType::None,
    );
    t.jump_if(Condition::NotEqual, force);
    t.absolute_jump(MIRROR_CHECK);
    t.bind(force).map_err(|e| e.to_string())?;
    t.absolute_jump(FORCE);

    let mut session = PatchSession::new();
    session.detour_trampoline(SITE, SITE_BYTES.len(), t).map_err(|e| e.to_string())?;
    session.install_permanently().map_err(|e| e.to_string())?;
    Ok(true)
}
