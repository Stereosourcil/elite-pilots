//! v1.38.18: a small chevron under friendly ships instead of the game's star (Stereosourcil: "plus discret").
//!
//! The star is the game's own `sign_friend` sprite, drawn by `BattleHud_DrawCombatMarkers` over every ship whose side
//! (+0xad4) is above 0 and only when the camera is not at its far zoom. hf_ally only recolours it (the colour
//! immediate at 0x14029e009, its site, left alone). We replace the sprite's render call that follows,
//! `call Gfx_QuadRenderEx` at 0x14029e044, by our drawing: same conditions, same place, so nothing else changes.
//! At that call xmm1 / xmm2 hold the star's screen point (the ship's projected centre, 50 px higher: the
//! constant at 0x140352824) and xmm15 the sprite scale. The chevron is two lines from the game's line primitive
//! `Gfx_DrawWorldLine` (0x140248ba0, screen coordinates, the same call as the native circle drawer's segments).

use std::sync::atomic::{AtomicBool, Ordering};

use patchy::{PatchSession, ReturnType, Trampoline};

/// `call Gfx_QuadRenderEx` (0x140172aa0) for the sign_friend sprite.
const SITE: usize = 0x1_4029_e044;
const SITE_BYTES: [u8; 5] = [0xe8, 0x57, 0x4a, 0xed, 0xff];
/// The instruction after it.
const RESUME: usize = 0x1_4029_e049;
/// The sprite load and the side test before it, checked so the site is the one read in Ghidra.
const CHECK_SITE: usize = 0x1_4029_dffa;
const CHECK_BYTES: [u8; 14] = [0xf3, 0x0f, 0x10, 0x86, 0xd4, 0x0a, 0x00, 0x00, 0x41, 0x0f, 0x2f, 0xc0, 0x76, 0x41];
/// The star's height above the ship's centre, in screen pixels.
const STAR_OFFSET: usize = 0x1_4035_2824;
const DRAW_LINE: usize = 0x1_4024_8ba0;

/// Chevron shape in screen pixels at sprite scale 1: apex this far under the ship's centre, arms this wide and low.
const APEX_BELOW: f32 = 22.0;
const HALF_WIDTH: f32 = 7.0;
const ARM_DROP: f32 = 4.5;
/// v1.38.19: 1.6 -> 2.5 (Stereosourcil: "un peu plus épais").
const LINE_WIDTH: f32 = 2.5;
/// Muted cyan, about 70 % opaque (the mockup's colour).
const COLOR: u32 = 0xb878_c8d7;

static ENABLED: AtomicBool = AtomicBool::new(false);
static LOGGED_PANIC: AtomicBool = AtomicBool::new(false);

type DrawLineFn = unsafe extern "C" fn(u64, u64, f32, u32, u32, u8, f32, u32, f32);

pub fn configure(enabled: bool) {
    ENABLED.store(enabled, Ordering::Relaxed);
}

fn pack(x: f32, y: f32) -> u64 {
    (x.to_bits() as u64) | ((y.to_bits() as u64) << 32)
}

unsafe fn line(from: (f32, f32), to: (f32, f32), width: f32) {
    let draw: DrawLineFn = std::mem::transmute(DRAW_LINE);
    // width, colour, blend 3 and "already on screen", as the native circle drawer passes them.
    draw(pack(from.0, from.1), pack(to.0, to.1), width, COLOR, 3, 1, 0.0, 1, 1.0);
}

unsafe fn draw(x: f32, star_y: f32, scale: f32) {
    let offset = std::ptr::read_unaligned(STAR_OFFSET as *const f32);
    let s = if scale.is_finite() { scale.clamp(0.5, 2.0) } else { 1.0 };
    if !x.is_finite() || !star_y.is_finite() || !offset.is_finite() {
        return;
    }
    let centre_y = star_y + offset;
    let apex = (x, centre_y + APEX_BELOW * s);
    let w = (LINE_WIDTH * s).max(1.0);
    line((x - HALF_WIDTH * s, apex.1 + ARM_DROP * s), apex, w);
    line(apex, (x + HALF_WIDTH * s, apex.1 + ARM_DROP * s), w);
}

extern "C" fn on_star(x: f32, star_y: f32, scale: f32) {
    let result = std::panic::catch_unwind(|| unsafe { draw(x, star_y, scale) });
    if result.is_err() && !LOGGED_PANIC.swap(true, Ordering::Relaxed) {
        log::error!("hf_elite_pilots: a panic was caught in the ally chevron and ignored");
    }
}

/// Installs the hook in its own session, so a clash with another mod only leaves the star.
pub unsafe fn install() -> Result<bool, String> {
    if !ENABLED.load(Ordering::Relaxed) {
        return Ok(false);
    }
    let check = std::slice::from_raw_parts(CHECK_SITE as *const u8, CHECK_BYTES.len());
    if check != &CHECK_BYTES[..] {
        return Err(format!("friend star test {CHECK_SITE:#x}: unexpected bytes {check:02x?} (another mod?)"));
    }
    let found = std::slice::from_raw_parts(SITE as *const u8, SITE_BYTES.len());
    if found != &SITE_BYTES[..] {
        return Err(format!("friend star draw {SITE:#x}: unexpected bytes {found:02x?} (another mod?)"));
    }
    // At a call site RSP is 16-byte aligned, as preserved_call needs. The skipped call returned nothing used after.
    let mut t = Trampoline::new();
    t.preserved_call(
        on_star as *const (),
        &[
            0x0f, 0x28, 0xc1, // movaps xmm0, xmm1 (x)
            0x0f, 0x28, 0xca, // movaps xmm1, xmm2 (star y)
            0x41, 0x0f, 0x28, 0xd7, // movaps xmm2, xmm15 (sprite scale)
        ],
        &[],
        ReturnType::None,
    );
    t.absolute_jump(RESUME);
    let mut session = PatchSession::new();
    session.detour_trampoline(SITE, SITE_BYTES.len(), t).map_err(|e| e.to_string())?;
    session.install_permanently().map_err(|e| e.to_string())?;
    Ok(true)
}
