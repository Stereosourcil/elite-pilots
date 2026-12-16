//! v1.19.0, tests only (key `test_unlimited_speed`, default false): the game runs as fast as the PC allows, with
//! the same physics.
//!
//! _FrameFunc (0x1401a8970) advances the simulation by a fixed step every frame: frame dt 0x1403c126c =
//! 1.0 / CORE_FRAMERATE (0x1403c0de4, 50.0) x 0x1403c0dec (1.0), written at 0x1401a8a85, whatever the frame's real
//! duration. At the end of the frame its limiter waits until 1/CORE_FRAMERATE has passed (the Sleep call at
//! 0x1401a9030, which hf_perf's frame_pacing replaces), but only when CORE_USE_SLEEP (byte 0x1403c0df0) is not 0
//! (`cmp byte [0x1403c0df0], 0 ; jz past the wait` at 0x1401a8ff6). Holding that byte at 0 removes the wait: frames
//! follow each other as fast as they are computed, each still a 1/50 s step, so the simulation computes the same
//! things, only sooner. Data write only, no hook. Real-time timers (hf_ally's screen delays, staleness checks) see
//! less game time pass per real second.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

/// CORE_USE_SLEEP: 0 = no frame limiter wait.
const CORE_USE_SLEEP: usize = 0x1_403c_0df0;
/// _FrameFunc's test of CORE_USE_SLEEP: `cmp byte ptr [rip+0x217df3], 0` at 0x1401a8ff6 (rip-relative to
/// 0x1401a8ffd + 0x217df3 = 0x1403c0df0).
const CHECK_SITE: usize = 0x1_401a_8ff6;
const CHECK_BYTES: [u8; 7] = [0x80, 0x3d, 0xf3, 0x7d, 0x21, 0x00, 0x00];

static STARTED: AtomicBool = AtomicBool::new(false);

/// v1.20.0 (key `test_draw_every`, default 1): draw one frame in N. SomethingVideoTask 0x140316e20 checks the game's
/// one-shot skip flag 0x143a11963 at 0x140316eac: when set, it clears it and skips the whole render (jump to its
/// epilogue 0x14031823e). _FrameFunc calls SomethingAITask (0x1401a8ec7, where autopilot.rs's hook runs) before
/// SomethingVideoTask (0x1401a8eda), unconditionally, so a flag set from that hook skips the same frame's drawing.
/// The simulation step is untouched. hf_perf's frame_skip writes the same flag (off in Stereosourcil's config).
const SKIP_DRAW: usize = 0x1_43a1_1963;
const SKIP_CHECK_SITE: usize = 0x1_4031_6eac;
/// `cmp byte ptr [rip+0x36faab1], bl` (0x140316eb2 + 0x36faab1 = 0x143a11963).
const SKIP_CHECK_BYTES: [u8; 6] = [0x38, 0x1d, 0xb1, 0xaa, 0x6f, 0x03];
static DRAW_EVERY: AtomicU32 = AtomicU32::new(1);
static FRAME: AtomicU32 = AtomicU32::new(0);

/// Validates the render skip check and stores N. Ok(true) when frames will be skipped (N > 1).
pub fn configure_draw(every: u32) -> Result<bool, String> {
    if every <= 1 {
        return Ok(false);
    }
    let found = unsafe { std::slice::from_raw_parts(SKIP_CHECK_SITE as *const u8, SKIP_CHECK_BYTES.len()) };
    if found != &SKIP_CHECK_BYTES[..] {
        return Err(format!("render skip check differs at {SKIP_CHECK_SITE:#x}: {found:02x?}"));
    }
    DRAW_EVERY.store(every, Ordering::Relaxed);
    Ok(true)
}

pub fn draw_skipping() -> bool {
    DRAW_EVERY.load(Ordering::Relaxed) > 1
}

/// Called once per frame from the AI task hook (before the render): sets the skip flag on N-1 frames of N.
pub unsafe fn on_frame() {
    let every = DRAW_EVERY.load(Ordering::Relaxed);
    if every <= 1 {
        return;
    }
    let n = FRAME.fetch_add(1, Ordering::Relaxed);
    if n % every != 0 {
        (SKIP_DRAW as *mut u8).write_volatile(1);
    }
}

/// Starts a thread that holds CORE_USE_SLEEP at 0 (the game may write it back from its settings). Ok(false) when off.
pub fn install(on: bool) -> Result<bool, String> {
    if !on {
        return Ok(false);
    }
    let found = unsafe { std::slice::from_raw_parts(CHECK_SITE as *const u8, CHECK_BYTES.len()) };
    if found != &CHECK_BYTES[..] {
        return Err(format!("frame limiter test differs at {CHECK_SITE:#x}: {found:02x?}"));
    }
    if STARTED.swap(true, Ordering::Relaxed) {
        return Ok(true);
    }
    std::thread::spawn(|| {
        let mut logged = false;
        loop {
            let flag = CORE_USE_SLEEP as *mut u8;
            unsafe {
                if flag.read_volatile() != 0 {
                    flag.write_volatile(0);
                    if !logged {
                        log::info!("hf_elite_pilots: SPEED frame limiter off (CORE_USE_SLEEP 0x1403c0df0 set to 0)");
                        logged = true;
                    }
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
    });
    Ok(true)
}
