//! v1.7, fast thrust: during a dodge, an allied AI ship's engines follow its new push at once, as the player's do.
//!
//! AiShipTick does not send the engine force it computes straight to the engines: each bank's force (clamped at
//! twice the bank's thrust) goes through a recursive filter, out = (new force + the last 5 outputs) / 6 (the
//! divisor is the float 6.0 at 0x1403547f4), kept in a ring of 5 (x, y) slots per bank: bank 1 at ship+0xc1c..0xc40,
//! bank 2 at ship+0xc44..0xc68, index at ship+0xc6c (sum from 0x1400652d7, stores at 0x1400653ad / 0x1400653d2).
//! The angle (commands 100 / 0x65) and strength (0x66 / 0x67) sent to the engines come from that output.
//!
//! Engine_ServoUpdate (0x140053690) turns each nozzle toward the angle at a speed proportional to the error, and
//! Engine_ApplyThrustForce (0x140028360) pushes in proportion to cos(error), nothing past 90 degrees. The player's
//! commands (Player_SendThrustCommands 0x1402a9300) go to the same two handlers, unfiltered. Modelled on a full
//! reversal (nozzles fitted on the player's measured +30 u/s in 0.5 s, +63 in 1 s): an ally gains +0 to +7 u/s in
//! 0.5 s and +29 to +35 in 1 s (measured +6 to +17 / +27 to +50); with the filter emptied, as the player.
//!
//! While a dodge is asked (`ask`, from the steering, same tick), this hook writes the new force of both banks into
//! all 5 slots before the game sums them, so the output is the new force. Other ticks keep the game's smoothing.
//! 1.7 log (22:44): shells flying 0.4-0.7 s hit an ally 22 % with the fast thrust through the gun's window (the
//! player 19 %), 42-48 % without it or with it in part (v1.6: 22 %).
//!
//!     0x1400652d7  f3 45 0f 58 a6 1c 0c 00 00   addss xmm12, [r14+0xc1c]
//!
//! r14 = the ship; bank 1 force in xmm12 (x) / xmm10 (y), bank 2 in xmm11 / xmm9. Only reached by the jumps at
//! 0x1400652a8 / 0x1400652ad (to this address) besides the fall-through; nothing jumps into the next instruction.
//! Flags are dead there (next read by CMOVGE at 0x140065400 after CMP at 0x1400653f8). Not a site of hf_ai
//! (0x140064a8d, 0x140065744, 0x14007f864) nor hf_ally (0x140064a96, 0x140064f58, 0x140065734, 0x140065750).
use std::collections::HashMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Mutex;

use patchy::{PatchSession, ReturnType, Trampoline};

const SITE: usize = 0x1_4006_52d7;
const SITE_BYTES: [u8; 9] = [0xf3, 0x45, 0x0f, 0x58, 0xa6, 0x1c, 0x0c, 0x00, 0x00];

const CLOCK: usize = 0x1_43a1_19c0;
const OFF_BANK1: usize = 0xc1c;
const OFF_BANK2: usize = 0xc44;
const SLOTS: usize = 5;
const SLOT_SIZE: usize = 8;

/// A flush asked lasts this long unless asked again (the steering asks every tick while the dodge holds).
const ASK_SECONDS: f64 = 0.1;
// v1.7.1: no temperature limit any more (1.7 stopped at 400 degrees). The heat past 400 comes from hits, not thrust
// (1.6 and 1.7 logs: 99 % of the seconds at 400 or more within 8 s of a jump of 100 degrees or more in a second, none
// from a climb under thrust), so the limit cut the fast thrust right after a hit, as the rest of the volley came. An
// engine locks at 500 (Engine_ApplyThrustForce 0x140028634; on an AI ship it also stops its mirror partner,
// 0x1400286a9..0x14002870a, the player's ship has no such rule).
const MAX_SHIPS: usize = 64;

static CONFIGURED: AtomicBool = AtomicBool::new(true);
static INSTALLED: AtomicBool = AtomicBool::new(false);
static LOGGED_PANIC: AtomicBool = AtomicBool::new(false);
/// xmm12, xmm10, xmm11, xmm9 at the hook (the game runs every ship's tick on one thread).
static RAW: [AtomicU32; 4] = [AtomicU32::new(0), AtomicU32::new(0), AtomicU32::new(0), AtomicU32::new(0)];

#[derive(Clone, Copy)]
struct Run {
    since: f64,
    until: f64,
    why: &'static str,
    /// ticks where the filter was emptied
    ticks: u32,
}

static RUNS: Mutex<Option<HashMap<usize, Run>>> = Mutex::new(None);

pub fn configure(on: bool) {
    CONFIGURED.store(on, Ordering::Relaxed);
}

pub fn enabled() -> bool {
    CONFIGURED.load(Ordering::Relaxed) && INSTALLED.load(Ordering::Relaxed)
}

unsafe fn read<T: Copy>(address: usize) -> T {
    std::ptr::read_unaligned(address as *const T)
}

/// Asks for the engines of `creature` to follow its new force at once, this tick and for ASK_SECONDS (`why`: the
/// dodge, for the log).
pub fn ask(creature: usize, now: f64, why: &'static str) {
    if !enabled() || !now.is_finite() || creature < 0x10000 {
        return;
    }
    let Ok(mut g) = RUNS.try_lock() else { return };
    let m = g.get_or_insert_with(HashMap::new);
    if m.len() > MAX_SHIPS && !m.contains_key(&creature) {
        m.retain(|_, r| (now - r.until).abs() < 30.0);
    }
    if let Some(r) = m.get_mut(&creature) {
        // carried on (the log keeps the dodge that started it)
        if now >= r.since && now <= r.until {
            r.until = now + ASK_SECONDS;
            return;
        }
    }
    m.insert(creature, Run { since: now, until: now + ASK_SECONDS, why, ticks: 0 });
}

/// Whether a flush is asked for `creature` at `now`.
pub fn active(creature: usize, now: f64) -> bool {
    RUNS.try_lock()
        .ok()
        .and_then(|g| g.as_ref().and_then(|m| m.get(&creature).copied()))
        .is_some_and(|r| now >= r.since && now <= r.until)
}

/// Called every tick from the steering: returns the line to log once a run has ended.
pub fn note(creature: usize, now: f64) -> Option<String> {
    let Ok(mut g) = RUNS.try_lock() else { return None };
    let m = g.as_mut()?;
    let r = m.get(&creature).copied()?;
    if now < r.since - 1.0 {
        m.remove(&creature); // a new battle
        return None;
    }
    if now <= r.until {
        return None;
    }
    m.remove(&creature);
    Some(format!(
        "FAST {creature:#x} t {:.2} {} | {:.2} s, filter emptied {} ticks",
        r.since,
        r.why,
        r.until - ASK_SECONDS - r.since,
        r.ticks
    ))
}

unsafe extern "C" fn on_filter(creature: usize) {
    let result = catch_unwind(AssertUnwindSafe(|| {
        if creature < 0x10000 {
            return;
        }
        let now = read::<f64>(CLOCK);
        if !now.is_finite() {
            return;
        }
        // only ships asked by the steering (allied AI ships in a dodge); enemies are never in the map
        let Ok(mut g) = RUNS.try_lock() else { return };
        let Some(r) = g.as_mut().and_then(|m| m.get_mut(&creature)) else { return };
        if !(now >= r.since && now <= r.until) {
            return;
        }
        let raw = [
            f32::from_bits(RAW[0].load(Ordering::Relaxed)),
            f32::from_bits(RAW[1].load(Ordering::Relaxed)),
            f32::from_bits(RAW[2].load(Ordering::Relaxed)),
            f32::from_bits(RAW[3].load(Ordering::Relaxed)),
        ];
        if raw.iter().any(|v| !v.is_finite()) {
            return;
        }
        for i in 0..SLOTS {
            let b1 = creature + OFF_BANK1 + i * SLOT_SIZE;
            let b2 = creature + OFF_BANK2 + i * SLOT_SIZE;
            std::ptr::write_unaligned(b1 as *mut f32, raw[0]);
            std::ptr::write_unaligned((b1 + 4) as *mut f32, raw[1]);
            std::ptr::write_unaligned(b2 as *mut f32, raw[2]);
            std::ptr::write_unaligned((b2 + 4) as *mut f32, raw[3]);
        }
        r.ticks = r.ticks.saturating_add(1);
    }));
    if result.is_err() && !LOGGED_PANIC.swap(true, Ordering::Relaxed) {
        log::error!("hf_elite_pilots: a panic was caught in the fast thrust hook and ignored");
    }
}

/// Installs the hook in its own session: a clash with another mod only turns the fast thrust off.
pub unsafe fn install() -> Result<(), String> {
    if !CONFIGURED.load(Ordering::Relaxed) {
        return Ok(());
    }
    let found = std::slice::from_raw_parts(SITE as *const u8, SITE_BYTES.len());
    if found != &SITE_BYTES[..] {
        return Err(format!("engine filter site {SITE:#x}: unexpected bytes {found:02x?} (another mod?)"));
    }
    // xmm12, xmm10, xmm11, xmm9 -> RAW, rcx = r14 (xmm9-xmm12 are callee-saved: the call keeps them)
    let mut setup = Vec::new();
    setup.extend_from_slice(&[0x48, 0xb8]); // mov rax, imm64
    setup.extend_from_slice(&(RAW.as_ptr() as u64).to_le_bytes());
    setup.extend_from_slice(&[
        0xf3, 0x44, 0x0f, 0x11, 0x20, // movss [rax], xmm12
        0xf3, 0x44, 0x0f, 0x11, 0x50, 0x04, // movss [rax+4], xmm10
        0xf3, 0x44, 0x0f, 0x11, 0x58, 0x08, // movss [rax+8], xmm11
        0xf3, 0x44, 0x0f, 0x11, 0x48, 0x0c, // movss [rax+0xc], xmm9
        0x4c, 0x89, 0xf1, // mov rcx, r14
    ]);
    let mut t = Trampoline::new();
    t.preserved_call(on_filter as *const (), &setup, &[], ReturnType::None);
    t.bytes(&SITE_BYTES); // replay: addss xmm12, [r14+0xc1c] (reads the slot just written)
    t.absolute_jump(SITE + SITE_BYTES.len());

    let mut session = PatchSession::new();
    session.detour_trampoline(SITE, SITE_BYTES.len(), t).map_err(|e| e.to_string())?;
    session.install_permanently().map_err(|e| e.to_string())?;
    INSTALLED.store(true, Ordering::Relaxed);
    Ok(())
}
