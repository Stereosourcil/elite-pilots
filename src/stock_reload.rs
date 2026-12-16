//! v1.14.0: every AI-flown ship (allies and enemies) reloads its guns at the stock game rate, cancelling hf_ai's
//! reload multipliers (Stereosourcil: one switch, apply hf_ai's change or not).
//!
//! Part_Tick (0x140054fb0) counts a gun's per-round reload timer (part +0x864) down by `frame_dt * rate`:
//!     0x1400552f4  movaps xmm7, xmm8          (rate 1.0, [0x1403524d8], every AI ship)
//!     0x1400552fc  movss xmm7, [0x14035478c]  (rate 1.75, only the ship the player flies)
//!     0x1400554b3  movss xmm0, [0x1403c126c]  (frame dt)        <- this hook (8 bytes)
//!     0x1400554bb  mulss xmm0, xmm7; movss xmm1, [rbx+0x864]; subss xmm1, xmm0; movss [rbx+0x864], xmm1
//! hf_ai replaces the 24 bytes from 0x1400554bb (its own site, never touched here) with its countdown, whose rate
//! comes from hf_ai.json (`reload_rate_ally`, `reload_rate_ai`; 1.75 in Stereosourcil's config). This hook only takes the
//! 8-byte frame-dt load before it: it adds `dt * (rate_applied_next - stock)` to the timer, so that after the
//! countdown that follows (hf_ai's) the timer has run down by exactly `dt * stock`, stock = xmm7 (the game's rate).
//! rbx = the part, rsi = the owning creature (may be null), r14b = 1 when the ship is not the player's, xmm7 = the
//! game's rate. Flags are dead at the site (the next instructions set them before any branch).
//!
//! v1.21.0 (Stereosourcil, 12/12): `ally_damage_dealt` scales allied AI ships' reload rate (their damage per second), the
//! price of `ally_damage_taken` (damage.rs). The game gives no way to know a shell's shooter where damage is
//! applied, so the malus is on the rate of fire. Guns only (this countdown); missiles and planes are untouched.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use patchy::{PatchSession, ReturnType, Trampoline};

const SITE: usize = 0x1_4005_54b3;
const SITE_BYTES: [u8; 8] = [0xf3, 0x0f, 0x10, 0x05, 0xb1, 0xbd, 0x36, 0x00];
/// The countdown that follows (hf_ai's site). Its stock first bytes: mulss xmm0, xmm7.
const NEXT: usize = 0x1_4005_54bb;
const NEXT_STOCK: [u8; 4] = [0xf3, 0x0f, 0x59, 0xc7];
const FRAME_DT: usize = 0x1_403c_126c;
const OFF_TIMER: usize = 0x864;

const OFF_CODE: usize = 0x28;
const CODE_CREATURE: u32 = 0x2f;
const OFF_SIDE: usize = 0xad4;

const HF_AI_CONFIG: &str = "Modloader/config/hf_ai.json";
/// hf_ai's own default and fallback for an invalid value (ai/src/reload_rate.rs).
const HF_AI_DEFAULT: f32 = 1.75;

static ENABLED: AtomicBool = AtomicBool::new(false);
static HF_AI_ALLY: AtomicU32 = AtomicU32::new(0x3fe0_0000);
static HF_AI_ENEMY: AtomicU32 = AtomicU32::new(0x3fe0_0000);
static LOGGED_MODE: AtomicU32 = AtomicU32::new(0); // 1 = stock countdown seen, 2 = hf_ai's
static LOGGED_PANIC: AtomicBool = AtomicBool::new(false);
/// v1.21.0: allied AI ships' reload rate factor (1.0 = unchanged).
static ALLY_RATE: AtomicU32 = AtomicU32::new(0x3f80_0000);

/// hf_ai's rule for a value from its file (same bounds and fallback as hf_ai).
fn hf_ai_rate(value: Option<f64>) -> f32 {
    match value {
        Some(v) if v.is_finite() && (0.0..=100.0).contains(&v) => v as f32,
        _ => HF_AI_DEFAULT,
    }
}

/// Reads hf_ai's reload rates (read only; a missing file or key = hf_ai's default, as hf_ai does).
fn read_hf_ai() -> (f32, f32) {
    let value: Option<serde_json::Value> =
        std::fs::read_to_string(HF_AI_CONFIG).ok().and_then(|t| serde_json::from_str(&t).ok());
    let get = |key: &str| value.as_ref().and_then(|v| v.get(key)).and_then(|v| v.as_f64());
    (hf_ai_rate(get("reload_rate_ally")), hf_ai_rate(get("reload_rate_ai")))
}

pub fn configure(enabled: bool, ally_rate: f32) {
    ENABLED.store(enabled, Ordering::Relaxed);
    let ally_rate = if ally_rate.is_finite() && ally_rate > 0.0 { ally_rate.min(10.0) } else { 1.0 };
    ALLY_RATE.store(ally_rate.to_bits(), Ordering::Relaxed);
    let (a, e) = read_hf_ai();
    HF_AI_ALLY.store(a.to_bits(), Ordering::Relaxed);
    HF_AI_ENEMY.store(e.to_bits(), Ordering::Relaxed);
}

fn plausible(p: usize) -> bool {
    p >= 0x10000 && p < 0x7fff_ffff_0000
}

unsafe fn read<T: Copy>(address: usize) -> T {
    std::ptr::read_unaligned(address as *const T)
}

unsafe extern "C" fn on_countdown(part: usize, owner: usize, non_player: u64, game_rate: u64) {
    let result = catch_unwind(AssertUnwindSafe(|| {
        if !plausible(part) || non_player as u8 == 0 || !plausible(owner) {
            return; // the player's own ship, or a part with no ship: untouched
        }
        if read::<u32>(owner + OFF_CODE) & CODE_CREATURE != CODE_CREATURE {
            return;
        }
        let side = read::<f32>(owner + OFF_SIDE);
        if !(side > 0.0 || side < 0.0) {
            return;
        }
        let ally = side > 0.0;
        // The game's own rate for this ship (1.0 for every AI ship, [0x1403524d8]).
        let wanted = f32::from_bits(game_rate as u32);
        // Which countdown runs next: the game's (its first bytes intact, nothing to undo) or hf_ai's detour.
        let stock = std::slice::from_raw_parts(NEXT as *const u8, NEXT_STOCK.len()) == &NEXT_STOCK[..];
        let applied = if stock {
            wanted
        } else {
            f32::from_bits(if ally { &HF_AI_ALLY } else { &HF_AI_ENEMY }.load(Ordering::Relaxed))
        };
        let mode = if stock { 1 } else { 2 };
        if ENABLED.load(Ordering::Relaxed) && LOGGED_MODE.swap(mode, Ordering::Relaxed) != mode {
            if stock {
                log::info!("hf_elite_pilots: RELOADSTOCK countdown stock | nothing to undo, AI ships reload at {wanted:.2}");
            } else {
                log::info!(
                    "hf_elite_pilots: RELOADSTOCK countdown hf_ai | allies {:.2} -> {wanted:.2}, enemies {:.2} -> {wanted:.2}",
                    f32::from_bits(HF_AI_ALLY.load(Ordering::Relaxed)),
                    f32::from_bits(HF_AI_ENEMY.load(Ordering::Relaxed)),
                );
            }
        }
        // The rate wanted in the end: the game's (ai_reload_stock) or the one applied next, times the allies' factor.
        let mut target = if ENABLED.load(Ordering::Relaxed) { wanted } else { applied };
        if ally {
            target *= f32::from_bits(ALLY_RATE.load(Ordering::Relaxed));
        }
        let dt = read::<f32>(FRAME_DT);
        if !applied.is_finite() || !target.is_finite() || !dt.is_finite() || (applied - target).abs() < 1.0e-4 {
            return;
        }
        let timer = (part + OFF_TIMER) as *mut f32;
        let t = timer.read_unaligned();
        if t.is_finite() {
            timer.write_unaligned(t + dt * (applied - target));
        }
    }));
    if result.is_err() && !LOGGED_PANIC.swap(true, Ordering::Relaxed) {
        log::error!("hf_elite_pilots: a panic was caught in the stock reload hook and ignored");
    }
}

fn mov_rax(code: &mut Vec<u8>, value: u64) {
    code.extend_from_slice(&[0x48, 0xb8]);
    code.extend_from_slice(&value.to_le_bytes());
}

/// Installs the hook in its own session, so a clash with another mod only disables this feature.
pub unsafe fn install() -> Result<bool, String> {
    if !ENABLED.load(Ordering::Relaxed) && f32::from_bits(ALLY_RATE.load(Ordering::Relaxed)) == 1.0 {
        return Ok(false);
    }
    let found = std::slice::from_raw_parts(SITE as *const u8, SITE_BYTES.len());
    if found != &SITE_BYTES[..] {
        return Err(format!("reload site {SITE:#x}: unexpected bytes {found:02x?} (another mod?)"));
    }
    // Arguments: rcx = rbx (part), rdx = rsi (owner), r8 = r14 (low byte: not the player's ship), r9d = xmm7 bits.
    let setup = [
        0x48, 0x89, 0xd9, // mov rcx, rbx
        0x48, 0x89, 0xf2, // mov rdx, rsi
        0x4d, 0x89, 0xf0, // mov r8, r14
        0x66, 0x41, 0x0f, 0x7e, 0xf9, // movd r9d, xmm7
    ];
    let mut t = Trampoline::new();
    t.bytes(&[0x9c]); // pushfq
    t.bytes(&[0x48, 0x83, 0xec, 0x08]); // sub rsp, 8: keep the stack 16-byte aligned
    t.preserved_call(on_countdown as *const (), &setup, &[], ReturnType::None);
    t.bytes(&[0x48, 0x83, 0xc4, 0x08]); // add rsp, 8
    t.bytes(&[0x9d]); // popfq
    // Replay the displaced instruction: xmm0 = frame dt.
    let mut tail = vec![0x50]; // push rax
    mov_rax(&mut tail, FRAME_DT as u64);
    tail.extend_from_slice(&[0xf3, 0x0f, 0x10, 0x00]); // movss xmm0, [rax]
    tail.push(0x58); // pop rax
    t.bytes(&tail);
    t.absolute_jump(SITE + SITE_BYTES.len());

    let mut session = PatchSession::new();
    session.detour_trampoline(SITE, SITE_BYTES.len(), t).map_err(|e| e.to_string())?;
    session.install_permanently().map_err(|e| e.to_string())?;
    Ok(true)
}

pub fn ally_rate() -> f32 {
    f32::from_bits(ALLY_RATE.load(Ordering::Relaxed))
}

pub fn summary() -> String {
    if !ENABLED.load(Ordering::Relaxed) {
        return format!("hf_ai.json's reload rates kept, allies x {:.2}", ally_rate());
    }
    format!(
        "hf_ai.json's reload rates (allies {:.2}, enemies {:.2}) are undone, allies x {:.2}",
        f32::from_bits(HF_AI_ALLY.load(Ordering::Relaxed)),
        f32::from_bits(HF_AI_ENEMY.load(Ordering::Relaxed)),
        ally_rate(),
    )
}
