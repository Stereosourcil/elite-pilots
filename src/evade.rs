//! Override of hf_ai's missile evasion on allied ships (v0.62).
//!
//! With `ai_flares.allies: true` in hf_ai.json, hf_ai takes the steering of a ship a missile locks on for about
//! 3 s (evade, panic evasion or barrel roll) and replaces the waypoint at its own site, 0x140064a8d, after this
//! mod's steering hook (0x140064a1c). Its evasion almost always climbs: an ally went from y -1182 to -1599 next
//! to the right wall, aimed at y -1712. Its flares stay useful, so they are kept.
//!
//! This hook sits a little further in the same tick, at 0x140064aa9, after hf_ai's store (0x64a8d..0x64a96) and
//! hf_ally's bomber hook (0x64a96..0x64a9b); neither site is touched. There xmm9/xmm10 hold the waypoint relative
//! to the ship (xmm12/xmm14 = ship position) and the waypoint is already stored at creature+0xbf0/+0xbf4. When
//! hf_ai reports an evasion for one of our allies (read-only, from its debug-state shared memory, the channel
//! hf_ally's overlay reads), the direction this mod chose this tick is put back, in the registers and in memory.
//! Its flares are left alone; enemies keep all of hf_ai.
//!
//! v0.64: the same for hf_ai's tactics on allies (aim dodge and "deny the dive"; the dive sidestep pulled allies out
//! from under an enemy, the attack position this mod puts them in, and the aim dodge doubled this mod's own). hf_ai
//! also aims both engine banks and the swivel servos along its manoeuvre at x2 (its engine hook, 0x140065744, after
//! this mod's steering): the four engine commands (6 floats on the stack) are recorded in this mod's boost hook
//! (0x140065709, before hf_ai's) and written back at 0x14006575a, inside the command loop after hf_ai's hook and
//! hf_ally's (0x140065750), on the ticks where a manoeuvre was overridden.

use std::collections::HashMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::Mutex;

use patchy::{PatchSession, ReturnType, Trampoline};
use windows_sys::Win32::Foundation::CloseHandle;
use windows_sys::Win32::System::Memory::{MapViewOfFile, OpenFileMappingW, FILE_MAP_READ};

const SITE: usize = 0x1_4006_4aa9;
/// movaps xmm0, xmm9 ; mulss xmm0, xmm9 (the same pair as the main steering site)
const SITE_BYTES: [u8; 9] = [0x41, 0x0f, 0x28, 0xc1, 0xf3, 0x41, 0x0f, 0x59, 0xc1];
/// The game's waypoint distance (200), the factor of the unit direction at 0x140064a79.
const WAYPOINT_DISTANCE: usize = 0x1_4035_282c;
const OFF_WAYPOINT_X: usize = 0xbf0;
const OFF_WAYPOINT_Y: usize = 0xbf4;

// hf_ai's debug-state mapping (hf_ai/src/debug_state.rs; read-only here, as in hf_ally).
const MAP_NAME: &str = "Local\\hf_ai_debug_state_v1";
const MAGIC: u32 = 0x4846_4149; // "HFAI"
const VERSION: u32 = 1;
const CAPACITY: usize = 256;
const TACTICS_PANIC: u8 = 1;
const TACTICS_DIVE: u8 = 2;
const TACTICS_AIM: u8 = 4;
const FLARES_EVADE: u8 = 2;
const FLARES_PANIC: u8 = 3;
const FLARES_ROLL: u8 = 4;
/// An hf_ai entry older than this (game seconds) is ignored.
const STALE_S: f64 = 0.5;
const RETRY_MS: u64 = 2000;

#[repr(C)]
struct Header {
    magic: u32,
    version: u32,
    count: u32,
    reserved: u32,
    generation: u64,
    clock: f64,
}

#[repr(C)]
struct Entry {
    creature: u64,
    clock: f64,
    tactics: u8,
    flares: u8,
    reserved: [u8; 6],
}

static ENABLED: AtomicBool = AtomicBool::new(false);
static EVADE_ON: AtomicBool = AtomicBool::new(false);
static TACTICS_ON: AtomicBool = AtomicBool::new(false);
static ENGINE_INSTALLED: AtomicBool = AtomicBool::new(false);
static LOGGED_ENGINE_PANIC: AtomicBool = AtomicBool::new(false);
static LOGGED_FIRST_TACTIC: AtomicBool = AtomicBool::new(false);
static INSTALLED: AtomicBool = AtomicBool::new(false);
static LOGGED_PANIC: AtomicBool = AtomicBool::new(false);
static LOGGED_FIRST: AtomicBool = AtomicBool::new(false);
static VIEW: AtomicUsize = AtomicUsize::new(0);
static LAST_OPEN_MS: AtomicU64 = AtomicU64::new(0);
/// Scratch shared with the trampoline: relative waypoint x, y (in and out), ship position x, y (in).
static SLOT: [AtomicU32; 4] = [AtomicU32::new(0), AtomicU32::new(0), AtomicU32::new(0), AtomicU32::new(0)];
/// Per ship: the direction this mod left this tick (clock, unit x, unit y).
static CHOSEN: Mutex<Option<HashMap<usize, (f64, f32, f32)>>> = Mutex::new(None);
/// Per ship: the last time an hf_ai manoeuvre was overridden (game clock) and which (for the log).
static OVERRIDDEN: Mutex<Option<HashMap<usize, (f64, &'static str)>>> = Mutex::new(None);
/// Per ship: the engine commands this mod left this tick (clock, 6 floats).
static ENGINE: Mutex<Option<HashMap<usize, (f64, [f32; 6])>>> = Mutex::new(None);
/// Per ship: the tick whose engine commands were already put back (the command loop runs once per engine).
static RESTORED: Mutex<Option<HashMap<usize, f64>>> = Mutex::new(None);
/// The six fields hf_ai rewrites, from the 0x66 command (rbp+0x28): 0x66 / 0x67 strength, 0x66 / 0x67 angle,
/// 0x64 / 0x65 swivel angle (hf_ai/src/ai_flares.rs: COMMAND_STRENGTH, _NEXT_STRENGTH, _ANGLE, _NEXT_ANGLE,
/// _PREV2_ANGLE, _PREV_ANGLE).
const ENGINE_FIELDS: [isize; 6] = [0x4, 0x24, 0x10, 0x30, -0x3c, -0x1c];

const ENGINE_SITE: usize = 0x1_4006_575a;
/// lea rdx, [rbp-0x18] ; call 0x1400533f0 (the call is replayed with an absolute address)
const ENGINE_BYTES: [u8; 9] = [0x48, 0x8d, 0x55, 0xe8, 0xe8, 0x8d, 0xdc, 0xfe, 0xff];
const ENGINE_CALL: usize = 0x1_4005_33f0;

pub fn configure(evade: bool, tactics: bool) {
    EVADE_ON.store(evade, Ordering::Relaxed);
    TACTICS_ON.store(tactics, Ordering::Relaxed);
    ENABLED.store(evade || tactics, Ordering::Relaxed);
}

/// Whether the override is wanted (the boost hook then also records the engine commands).
pub fn wanted() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

pub fn active() -> bool {
    ENABLED.load(Ordering::Relaxed) && INSTALLED.load(Ordering::Relaxed)
}

/// Called by the main steering hook: the direction (any length) left in xmm9/xmm10 for this ship.
pub fn remember(creature: usize, now: f64, dx: f32, dy: f32) {
    if !active() {
        return;
    }
    let d = dx.hypot(dy);
    if !d.is_finite() || d < 1.0e-6 {
        return;
    }
    if let Ok(mut g) = CHOSEN.try_lock() {
        let m = g.get_or_insert_with(HashMap::new);
        if m.len() > 64 {
            m.retain(|_, v| (now - v.0).abs() < 5.0);
        }
        m.insert(creature, (now, dx / d, dy / d));
    }
}

/// Which hf_ai manoeuvre was overridden on this ship within the last second, if any (for the log).
pub fn recently(creature: usize, now: f64) -> Option<&'static str> {
    OVERRIDDEN
        .try_lock()
        .ok()
        .and_then(|g| g.as_ref().and_then(|m| m.get(&creature).copied()))
        .filter(|(t, _)| now >= *t && now - *t < 1.0)
        .map(|(_, kind)| kind)
}

/// Called by the boost hook (before hf_ai's engine hook) for allied AI ships: the commands as this mod leaves them.
pub unsafe fn snapshot_engine(creature: usize, command: usize, now: f64) {
    if !ENGINE_INSTALLED.load(Ordering::Relaxed) || command < 0x10000 {
        return;
    }
    let mut v = [0.0f32; 6];
    for (i, off) in ENGINE_FIELDS.iter().enumerate() {
        v[i] = std::ptr::read_unaligned((command as isize + off) as *const f32);
    }
    if let Ok(mut g) = ENGINE.try_lock() {
        let m = g.get_or_insert_with(HashMap::new);
        if m.len() > 64 {
            m.retain(|_, e| (now - e.0).abs() < 5.0);
        }
        m.insert(creature, (now, v));
    }
}

/// v1.26.2: the engine commands this mod left for `creature` within the last 0.5 s (ENGINE_FIELDS order), for the
/// MENG log line.
pub fn engine_commands(creature: usize, now: f64) -> Option<[f32; 6]> {
    ENGINE
        .try_lock()
        .ok()
        .and_then(|g| g.as_ref().and_then(|m| m.get(&creature).copied()))
        .filter(|(t, _)| now >= *t && now - *t < 0.5)
        .map(|(_, v)| v)
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

unsafe fn view() -> Option<usize> {
    let mapped = VIEW.load(Ordering::Relaxed);
    if mapped != 0 {
        return Some(mapped);
    }
    let now = now_ms();
    if now.wrapping_sub(LAST_OPEN_MS.load(Ordering::Relaxed)) < RETRY_MS {
        return None;
    }
    LAST_OPEN_MS.store(now, Ordering::Relaxed);
    let name: Vec<u16> = MAP_NAME.encode_utf16().chain([0]).collect();
    let handle = OpenFileMappingW(FILE_MAP_READ, 0, name.as_ptr());
    if handle.is_null() {
        return None;
    }
    let size = std::mem::size_of::<Header>() + CAPACITY * std::mem::size_of::<Entry>();
    let mapped = MapViewOfFile(handle, FILE_MAP_READ, 0, 0, size).Value as usize;
    CloseHandle(handle); // the view keeps the mapping alive
    if mapped == 0 {
        return None;
    }
    VIEW.store(mapped, Ordering::Relaxed);
    Some(mapped)
}

/// hf_ai's (tactics, flares) state for this ship, if fresh.
unsafe fn hf_ai_state(creature: usize, now: f64) -> Option<(u8, u8)> {
    let mapped = view()?;
    let header = mapped as *const Header;
    if (*header).magic != MAGIC || (*header).version != VERSION {
        return None;
    }
    let base = (mapped as *const u8).add(std::mem::size_of::<Header>());
    for index in 0..CAPACITY {
        let entry = base.add(index * std::mem::size_of::<Entry>()) as *const Entry;
        if (*entry).creature != creature as u64 {
            continue;
        }
        if (now - (*entry).clock).abs() > STALE_S {
            return None;
        }
        return Some(((*entry).tactics, (*entry).flares));
    }
    None
}

fn f(a: &AtomicU32) -> f32 {
    f32::from_bits(a.load(Ordering::Relaxed))
}

unsafe fn after_hf_ai(creature: usize) {
    if !ENABLED.load(Ordering::Relaxed) || !crate::allied_ai(creature) {
        return;
    }
    let now = crate::read::<f64>(crate::CLOCK);
    let Some((tactics, mode)) = hf_ai_state(creature, now) else {
        return;
    };
    let kind = if EVADE_ON.load(Ordering::Relaxed) && matches!(mode, FLARES_EVADE | FLARES_PANIC | FLARES_ROLL) {
        "EVADE"
    } else if EVADE_ON.load(Ordering::Relaxed) && tactics == TACTICS_PANIC {
        "EVADE"
    } else if TACTICS_ON.load(Ordering::Relaxed) && tactics == TACTICS_DIVE {
        "DIVE"
    } else if TACTICS_ON.load(Ordering::Relaxed) && tactics == TACTICS_AIM {
        "AIM"
    } else {
        return;
    };
    let chosen = CHOSEN
        .try_lock()
        .ok()
        .and_then(|g| g.as_ref().and_then(|m| m.get(&creature).copied()));
    let Some((t, ux, uy)) = chosen else {
        return;
    };
    if (now - t).abs() > 0.2 {
        return;
    }
    let distance = crate::read::<f32>(WAYPOINT_DISTANCE);
    let distance = if distance.is_finite() && distance > 1.0 { distance } else { 200.0 };
    let (px, py) = (f(&SLOT[2]), f(&SLOT[3]));
    if !px.is_finite() || !py.is_finite() {
        return;
    }
    let (dx, dy) = (ux * distance, uy * distance);
    SLOT[0].store(dx.to_bits(), Ordering::Relaxed);
    SLOT[1].store(dy.to_bits(), Ordering::Relaxed);
    std::ptr::write_volatile((creature + OFF_WAYPOINT_X) as *mut f32, px + dx);
    std::ptr::write_volatile((creature + OFF_WAYPOINT_Y) as *mut f32, py + dy);
    if let Ok(mut g) = OVERRIDDEN.try_lock() {
        let m = g.get_or_insert_with(HashMap::new);
        if m.len() > 64 {
            m.retain(|_, v| (now - v.0).abs() < 5.0);
        }
        m.insert(creature, (now, kind));
    }
    if kind == "EVADE" {
        if !LOGGED_FIRST.swap(true, Ordering::Relaxed) {
            log::info!("hf_elite_pilots: first hf_ai evasion overridden on an ally ({creature:#x}, hf_ai mode {mode}): it keeps this mod's course");
        }
    } else if !LOGGED_FIRST_TACTIC.swap(true, Ordering::Relaxed) {
        log::info!("hf_elite_pilots: first hf_ai tactic overridden on an ally ({creature:#x}, {kind}): it keeps this mod's course");
    }
}

/// Inside the engine command loop, after hf_ai's and hf_ally's engine hooks: on a tick where an hf_ai manoeuvre was
/// overridden, the engine commands go back to what this mod left (once per tick).
unsafe fn restore_engine(creature: usize, command: usize) {
    if !ENABLED.load(Ordering::Relaxed) || command < 0x10000 || creature < 0x10000 {
        return;
    }
    let now = crate::read::<f64>(crate::CLOCK);
    let overridden = OVERRIDDEN
        .try_lock()
        .ok()
        .and_then(|g| g.as_ref().and_then(|m| m.get(&creature).copied()))
        .is_some_and(|(t, _)| t == now);
    if !overridden {
        return;
    }
    let Some((t, v)) = ENGINE.try_lock().ok().and_then(|g| g.as_ref().and_then(|m| m.get(&creature).copied())) else {
        return;
    };
    if t != now {
        return;
    }
    if let Ok(mut g) = RESTORED.try_lock() {
        let m = g.get_or_insert_with(HashMap::new);
        if m.get(&creature).is_some_and(|&r| r == now) {
            return;
        }
        if m.len() > 64 {
            m.retain(|_, r| (now - *r).abs() < 5.0);
        }
        m.insert(creature, now);
    } else {
        return;
    }
    for (i, off) in ENGINE_FIELDS.iter().enumerate() {
        if v[i].is_finite() {
            std::ptr::write_unaligned((command as isize + off) as *mut f32, v[i]);
        }
    }
}

unsafe extern "C" fn on_engine_loop(creature: usize, command: usize) {
    if catch_unwind(AssertUnwindSafe(|| restore_engine(creature, command))).is_err() && !LOGGED_ENGINE_PANIC.swap(true, Ordering::Relaxed) {
        log::error!("hf_elite_pilots: a panic was caught in the hf_ai engine override hook and ignored");
    }
}

/// The engine half of the override, in its own session: without it only the course is overridden.
pub unsafe fn install_engine() -> Result<(), String> {
    if !ENABLED.load(Ordering::Relaxed) {
        return Ok(());
    }
    let found = std::slice::from_raw_parts(ENGINE_SITE as *const u8, ENGINE_BYTES.len());
    if found != &ENGINE_BYTES[..] {
        return Err(format!("engine loop site {ENGINE_SITE:#x}: unexpected bytes {found:02x?} (another mod?)"));
    }
    // rcx = r14 (the ship), rdx = rbp+0x28 (the 0x66 force command)
    let setup = [0x4c, 0x89, 0xf1, 0x48, 0x8d, 0x55, 0x28];
    let mut t = Trampoline::new();
    t.preserved_call(on_engine_loop as *const (), &setup, &[], ReturnType::None);
    t.bytes(&[0x48, 0x8d, 0x55, 0xe8]); // lea rdx, [rbp-0x18]
    t.bytes(&[0x48, 0xb8]); // mov rax, imm64
    t.bytes(&(ENGINE_CALL as u64).to_le_bytes());
    t.bytes(&[0xff, 0xd0]); // call rax (rax is the call's return value anyway)
    t.absolute_jump(ENGINE_SITE + ENGINE_BYTES.len());
    let mut session = PatchSession::new();
    session.detour_trampoline(ENGINE_SITE, ENGINE_BYTES.len(), t).map_err(|e| e.to_string())?;
    session.install_permanently().map_err(|e| e.to_string())?;
    ENGINE_INSTALLED.store(true, Ordering::Relaxed);
    Ok(())
}

unsafe extern "C" fn on_after_hf_ai(creature: usize) {
    if catch_unwind(AssertUnwindSafe(|| after_hf_ai(creature))).is_err() && !LOGGED_PANIC.swap(true, Ordering::Relaxed) {
        log::error!("hf_elite_pilots: a panic was caught in the hf_ai evasion override hook and ignored");
    }
}

fn load_slot(code: &mut Vec<u8>) {
    code.extend_from_slice(&[0x48, 0xb8]); // mov rax, imm64
    code.extend_from_slice(&(SLOT.as_ptr() as u64).to_le_bytes());
}

/// Installs the hook in its own session: a clash with another mod only turns the override off.
pub unsafe fn install() -> Result<(), String> {
    if !ENABLED.load(Ordering::Relaxed) {
        return Ok(());
    }
    let found = std::slice::from_raw_parts(SITE as *const u8, SITE_BYTES.len());
    if found != &SITE_BYTES[..] {
        return Err(format!("site {SITE:#x}: unexpected bytes {found:02x?} (another mod?)"));
    }
    let mut setup = Vec::new();
    load_slot(&mut setup);
    setup.extend_from_slice(&[
        0xf3, 0x44, 0x0f, 0x11, 0x08, // movss [rax], xmm9
        0xf3, 0x44, 0x0f, 0x11, 0x50, 0x04, // movss [rax+4], xmm10
        0xf3, 0x44, 0x0f, 0x11, 0x60, 0x08, // movss [rax+8], xmm12
        0xf3, 0x44, 0x0f, 0x11, 0x70, 0x0c, // movss [rax+0xc], xmm14
        0x4c, 0x89, 0xf1, // mov rcx, r14
    ]);
    let mut result = Vec::new();
    load_slot(&mut result);
    result.extend_from_slice(&[
        0xf3, 0x44, 0x0f, 0x10, 0x08, // movss xmm9, [rax]
        0xf3, 0x44, 0x0f, 0x10, 0x50, 0x04, // movss xmm10, [rax+4]
    ]);
    let mut t = Trampoline::new();
    t.preserved_call(on_after_hf_ai as *const (), &setup, &result, ReturnType::None);
    t.bytes(&SITE_BYTES); // replay: movaps xmm0, xmm9 ; mulss xmm0, xmm9
    t.absolute_jump(SITE + SITE_BYTES.len());
    let mut session = PatchSession::new();
    session.detour_trampoline(SITE, SITE_BYTES.len(), t).map_err(|e| e.to_string())?;
    session.install_permanently().map_err(|e| e.to_string())?;
    INSTALLED.store(true, Ordering::Relaxed);
    Ok(())
}
