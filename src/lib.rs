//! hf_elite_pilots: allied AI behaviour profiles for HighFleet (Steam 1.163). Requires hf_ai.
//!
//! Profiles, chosen per ship on the combat planning screen with a button under each allied ship card
//! (see `precombat.rs`):
//! * Standard   : stock behaviour, nothing changed.
//! * Artillerie : the ship keeps a longer stand-off distance from its target
//!                (`artillery_reach_factor` x weapon reach instead of the stock 0.35, up to `artillery_max_distance`).
//!
//! Battle side: `AiShipTick` (0x140062f90) computes a stand-off distance `min(max(reach0, reach1) * 0.35, 1000)`
//! and stores it at 0x140063230 (`movss [rbp-0x68], xmm3`, r14 = the ship). That value then feeds the stock steering
//! vectors. We hook that store, so the whole stock steering is built around our distance, and hf_ai still applies its
//! dodges/missile evasion afterwards at its own site (0x140064a8d).
//! Sites used by hf_ai (0x64a8d, 0x65744) and hf_ally (0x64a96, 0x64f58, 0x65734, 0x65750, ClickFunc and
//! SomethingInputTask entries, pre-combat seams) are not touched. One value of the loaded hf_ally is (allygap.rs).

mod precombat;
mod boost;
mod leave;
mod fss;
mod anticipate;
mod sprint;
mod fastthrust;
mod avoidance;
mod flares;
mod refill;
mod overlay;
mod aimlines;
mod allygap;
mod enginesound;
mod chevron;
mod evade;
mod player;
mod firecontrol;
mod missiles;
mod stock_reload;
mod foes;
mod biggun;
mod bombers;
mod light;
mod slow;
mod volley;
mod glide;
mod specialammo;
mod missilegun;
mod sprinthold;
mod autopilot;
mod speed;
mod damage;
mod combatfuel;
mod durability;
mod mirror;
mod target;
mod aimfix;
mod longrange;
mod steer;
mod config;
mod game;
mod projectiles;
mod enemy_guns;
mod arena;
mod profiles;
pub(crate) use config::*;
pub(crate) use game::*;
pub(crate) use projectiles::*;
pub(crate) use enemy_guns::*;
pub(crate) use arena::*;
pub(crate) use profiles::*;
pub(crate) use steer::*;

use std::ffi::{c_char, CStr};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use patchy::{PatchSession, ReturnType, Trampoline};
use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Module32FirstW, Module32NextW, MODULEENTRY32W, TH32CS_SNAPMODULE,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleA;
use windows_sys::Win32::System::Threading::ExitProcess;
use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};

highfleet_mod_api::export_logger!();

const IMAGE_BASE: usize = 0x1_4000_0000;

// ---- Native addresses (Steam 1.163) ----
/// AiShipTick: first bytes, checked so we only patch the function that was analysed (same check as hf_ai).
const TICK: usize = 0x1_4006_2f90;
const TICK_PROLOGUE: [u8; 12] = [0x48, 0x8b, 0xc4, 0x55, 0x53, 0x41, 0x56, 0x48, 0x8d, 0xa8, 0xa8, 0xfe];
/// `movss dword ptr [rbp-0x68], xmm3`: stores the stand-off distance. The next instruction (`jz` at 0x140063235)
/// uses the flags of the `cmp` at 0x140063206, so the trampoline saves and restores the flags.
const STANDOFF_SITE: usize = 0x1_4006_3230;
const STANDOFF_BYTES: [u8; 5] = [0xf3, 0x0f, 0x11, 0x5d, 0x98];

/// `movaps xmm0, xmm9` + `mulss xmm0, xmm9`: xmm9/xmm10 hold the summed (not yet normalized) steering vector of the
/// stock AI; the next lines normalize it and place the waypoint 200 units along it. Strike runs (role 2) jump past this.
/// The flags are recomputed right after (xorps/ucomiss), so none need saving.
const STEER_SITE: usize = 0x1_4006_4a1c;
const STEER_BYTES: [u8; 9] = [0x41, 0x0f, 0x28, 0xc1, 0xf3, 0x41, 0x0f, 0x59, 0xc1];

/// Scratch shared with the steering trampoline: the summed steering vector (x, y) in and out.
static STEER: [AtomicU32; 2] = [AtomicU32::new(0), AtomicU32::new(0)];
static SUPPORTED: AtomicBool = AtomicBool::new(false);
static LOGGED_PANIC: AtomicBool = AtomicBool::new(false);

/// Scratch slot shared with the trampoline: the stand-off distance in, the (possibly changed) distance out.
static STANDOFF: AtomicU32 = AtomicU32::new(0);

/// Called from AiShipTick with the ship; reads and may rewrite `STANDOFF`.
unsafe extern "C" fn on_standoff(creature: usize) {
    // A Rust panic must never unwind into the game.
    if catch_unwind(AssertUnwindSafe(|| apply_profile(creature))).is_err() && !LOGGED_PANIC.swap(true, Ordering::Relaxed) {
        log::error!("hf_elite_pilots: a panic was caught in the stand-off hook and ignored");
    }
}

unsafe fn apply_profile(creature: usize) {
    let Some(profile) = managed(creature) else { return };
    let reach = read::<f32>(creature + OFF_REACH_0).max(read::<f32>(creature + OFF_REACH_1));
    if !reach.is_finite() || reach <= 0.0 {
        return;
    }
    let stock = fload(&STANDOFF);
    let hp = health(creature);
    let (care, retreat, _) = caution(creature, hp);
    // v1.38.75: a slow ally drawing 180 mm fire
    let retreat = retreat && !steer::decoy::stays(creature, retreat, hp);
    // Never closer than stock (keeps the native special cases that double the distance).
    if let Some(wanted) = (profile.standoff)(reach, stock, care, retreat) {
        if wanted.is_finite() && stock.is_finite() && wanted > stock {
            STANDOFF.store(wanted.to_bits(), Ordering::Relaxed);
        }
    }
}

/// `mov rax, imm64` with the address of `STANDOFF`.
fn load_slot_address(code: &mut Vec<u8>) {
    code.extend_from_slice(&[0x48, 0xb8]);
    code.extend_from_slice(&(std::ptr::addr_of!(STANDOFF) as u64).to_le_bytes());
}

unsafe fn install_standoff_hook(session: &mut PatchSession) -> Result<(), String> {
    if std::slice::from_raw_parts(TICK as *const u8, TICK_PROLOGUE.len()) != &TICK_PROLOGUE[..] {
        return Err(format!("AiShipTick at {TICK:#x}: unexpected bytes"));
    }
    let found = std::slice::from_raw_parts(STANDOFF_SITE as *const u8, STANDOFF_BYTES.len());
    if found != &STANDOFF_BYTES[..] {
        return Err(format!("stand-off site {STANDOFF_SITE:#x}: unexpected bytes {found:02x?} (another mod?)"));
    }
    // Arguments: xmm3 -> STANDOFF, rcx = r14 (the ship).
    let mut setup = Vec::new();
    load_slot_address(&mut setup);
    setup.extend_from_slice(&[0xf3, 0x0f, 0x11, 0x18]); // movss [rax], xmm3
    setup.extend_from_slice(&[0x4c, 0x89, 0xf1]); // mov rcx, r14
    // Result: STANDOFF -> xmm3 (rax saved around it).
    let mut reload = vec![0x50]; // push rax
    load_slot_address(&mut reload);
    reload.extend_from_slice(&[0xf3, 0x0f, 0x10, 0x18]); // movss xmm3, [rax]
    reload.push(0x58); // pop rax

    let mut t = Trampoline::new();
    t.bytes(&[0x9c]); // pushfq: the jz after the site needs the flags of an earlier cmp
    t.bytes(&[0x48, 0x83, 0xec, 0x08]); // sub rsp, 8: keep the stack 16-byte aligned
    t.preserved_call(on_standoff as *const (), &setup, &[], ReturnType::None);
    t.bytes(&[0x48, 0x83, 0xc4, 0x08]); // add rsp, 8
    t.bytes(&reload);
    t.bytes(&[0x9d]); // popfq
    t.bytes(&STANDOFF_BYTES); // replay: movss [rbp-0x68], xmm3
    t.absolute_jump(STANDOFF_SITE + STANDOFF_BYTES.len());
    session
        .detour_trampoline(STANDOFF_SITE, STANDOFF_BYTES.len(), t)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

unsafe extern "C" fn on_steer(creature: usize) {
    // v0.75: the player's log (writes only), from any ship's tick
    if player::enabled() && catch_unwind(AssertUnwindSafe(|| player::tick())).is_err() && !LOGGED_PANIC.swap(true, Ordering::Relaxed) {
        log::error!("hf_elite_pilots: a panic was caught in the player log and ignored");
    }
    if catch_unwind(AssertUnwindSafe(|| artillery_steer(creature))).is_err() && !LOGGED_PANIC.swap(true, Ordering::Relaxed) {
        log::error!("hf_elite_pilots: a panic was caught in the steering hook and ignored");
    }
    // v0.84: AK-100 fire control (allied AI ships' 100 mm guns fire slower at far targets)
    if (firecontrol::enabled() || firecontrol::hold_wanted())
        && allied_ai(creature)
        && catch_unwind(AssertUnwindSafe(|| firecontrol::tick(creature))).is_err()
        && !LOGGED_PANIC.swap(true, Ordering::Relaxed)
    {
        log::error!("hf_elite_pilots: a panic was caught in the AK-100 fire control and ignored");
    }
    // v1.21.5: an allied ship's own launches, for the OWNM guard (48a.)
    if allied_ai(creature)
        && catch_unwind(AssertUnwindSafe(|| missiles::watch_launch(creature, read::<f64>(CLOCK)))).is_err()
        && !LOGGED_PANIC.swap(true, Ordering::Relaxed)
    {
        log::error!("hf_elite_pilots: a panic was caught in the launch watch and ignored");
    }
    // v1.9.0: missiles kept for armoured targets (the launch check comes later in the same AiShipTick)
    // v1.35.3: always (the friend-in-the-line hold), the armour / speed rules only when configured
    if allied_ai(creature)
        && catch_unwind(AssertUnwindSafe(|| missiles::tick(creature, read::<f64>(CLOCK)))).is_err()
        && !LOGGED_PANIC.swap(true, Ordering::Relaxed)
    {
        log::error!("hf_elite_pilots: a panic was caught in the missile rule and ignored");
    }
    // v1.38.24: missiles in flight at one ally (enemy ships' launches)
    if catch_unwind(AssertUnwindSafe(|| missiles::cap_tick(creature, read::<f64>(CLOCK)))).is_err()
        && !LOGGED_PANIC.swap(true, Ordering::Relaxed)
    {
        log::error!("hf_elite_pilots: a panic was caught in the missile cap and ignored");
    }
    // v1.38.22: ships with 180 mm guns target the biggest enemy; v1.16.0: interceptors only at our own chasers (both checked later in this AiShipTick)
    if biggun::enabled()
        && allied_ai(creature)
        && catch_unwind(AssertUnwindSafe(|| biggun::tick(creature, read::<f64>(CLOCK)))).is_err()
        && !LOGGED_PANIC.swap(true, Ordering::Relaxed)
    {
        log::error!("hf_elite_pilots: a panic was caught in the big gun rule and ignored");
    }
    // v1.38.25: light bombers target the most armoured enemy and leave once their bombs are gone
    if bombers::enabled()
        && catch_unwind(AssertUnwindSafe(|| bombers::tick(creature, read::<f64>(CLOCK)))).is_err()
        && !LOGGED_PANIC.swap(true, Ordering::Relaxed)
    {
        log::error!("hf_elite_pilots: a panic was caught in the bomber rule and ignored");
    }
    // v1.38.30: 37 mm kept for the missiles following the ship; no gun at the others (after firecontrol's holds)
    if missilegun::enabled()
        && catch_unwind(AssertUnwindSafe(|| missilegun::tick(creature, read::<f64>(CLOCK)))).is_err()
        && !LOGGED_PANIC.swap(true, Ordering::Relaxed)
    {
        log::error!("hf_elite_pilots: a panic was caught in the missile gun rule and ignored");
    }
    // v1.38.48: the special shell of an ally only at the target it suits (after the target choice above)
    if specialammo::enabled()
        && allied_ai(creature)
        && catch_unwind(AssertUnwindSafe(|| specialammo::tick(creature, read::<f64>(CLOCK)))).is_err()
        && !LOGGED_PANIC.swap(true, Ordering::Relaxed)
    {
        log::error!("hf_elite_pilots: a panic was caught in the special ammo rule and ignored");
    }
    if sprinthold::enabled()
        && allied_ai(creature)
        && catch_unwind(AssertUnwindSafe(|| sprinthold::tick(creature))).is_err()
        && !LOGGED_PANIC.swap(true, Ordering::Relaxed)
    {
        log::error!("hf_elite_pilots: a panic was caught in the interceptor rule and ignored");
    }
    // v0.62: the course this tick leaves with, put back if hf_ai's missile evasion replaces it.
    if evade::active() && allied_ai(creature) {
        evade::remember(creature, read::<f64>(CLOCK), fload(&STEER[0]), fload(&STEER[1]));
    }
}

/// `mov rax, imm64` with the address of `STEER`.
fn load_steer_address(code: &mut Vec<u8>) {
    code.extend_from_slice(&[0x48, 0xb8]);
    code.extend_from_slice(&(STEER.as_ptr() as u64).to_le_bytes());
}

unsafe fn install_steer_hook(session: &mut PatchSession) -> Result<(), String> {
    let found = std::slice::from_raw_parts(STEER_SITE as *const u8, STEER_BYTES.len());
    if found != &STEER_BYTES[..] {
        return Err(format!("steering site {STEER_SITE:#x}: unexpected bytes {found:02x?} (another mod?)"));
    }
    // Same pattern as hf_ai's waypoint hook: xmm9/xmm10 -> STEER, rcx = r14; afterwards STEER -> xmm9/xmm10.
    let mut setup = Vec::new();
    load_steer_address(&mut setup);
    setup.extend_from_slice(&[
        0xf3, 0x44, 0x0f, 0x11, 0x08, // movss [rax], xmm9
        0xf3, 0x44, 0x0f, 0x11, 0x50, 0x04, // movss [rax+4], xmm10
        0x4c, 0x89, 0xf1, // mov rcx, r14
    ]);
    let mut result = Vec::new();
    load_steer_address(&mut result);
    result.extend_from_slice(&[
        0xf3, 0x44, 0x0f, 0x10, 0x08, // movss xmm9, [rax]
        0xf3, 0x44, 0x0f, 0x10, 0x50, 0x04, // movss xmm10, [rax+4]
    ]);
    let mut t = Trampoline::new();
    t.preserved_call(on_steer as *const (), &setup, &result, ReturnType::None);
    t.bytes(&STEER_BYTES); // replay: movaps xmm0, xmm9 ; mulss xmm0, xmm9
    t.absolute_jump(STEER_SITE + STEER_BYTES.len());
    session
        .detour_trampoline(STEER_SITE, STEER_BYTES.len(), t)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

// ---- hf_ai requirement ----
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// True when a loaded module's file name starts with "hf_ai" (not "hf_ally"); DLL names may carry a version.
unsafe fn hf_ai_loaded() -> bool {
    let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPMODULE, 0);
    if snapshot == INVALID_HANDLE_VALUE {
        return true; // cannot tell: do not block the game
    }
    let mut entry: MODULEENTRY32W = std::mem::zeroed();
    entry.dwSize = std::mem::size_of::<MODULEENTRY32W>() as u32;
    let mut found = false;
    let mut more = Module32FirstW(snapshot, &mut entry) != 0;
    while more {
        let len = entry.szModule.iter().position(|&c| c == 0).unwrap_or(entry.szModule.len());
        let name = String::from_utf16_lossy(&entry.szModule[..len]).to_ascii_lowercase();
        if name.starts_with("hf_ai") && !name.starts_with("hf_ally") {
            found = true;
            break;
        }
        more = Module32NextW(snapshot, &mut entry) != 0;
    }
    CloseHandle(snapshot);
    found
}

/// Runs a few seconds after init, when every mod is loaded (no work under the loader lock).
fn spawn_hf_ai_check(required: bool) {
    let _ = std::thread::Builder::new().name("hf_elite_pilots_dep_check".into()).spawn(move || unsafe {
        std::thread::sleep(std::time::Duration::from_secs(3));
        if hf_ai_loaded() {
            log::info!("hf_elite_pilots: hf_ai found");
            return;
        }
        if !required {
            log::warn!("hf_elite_pilots: hf_ai not loaded: allies are flown by this mod, enemies by the stock AI (tuned with hf_ai)");
            return;
        }
        log::error!("hf_elite_pilots: hf_ai not loaded, closing the game");
        let text = wide(
            "hf_elite_pilots needs the hf_ai mod.\n\n\
             Install it in Modloader\\mods, or remove hf_elite_pilots.dll from that folder.\n\n\
             The game will now close.",
        );
        let title = wide("Elite Pilots (hf_elite_pilots)");
        MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), MB_OK | MB_ICONERROR);
        ExitProcess(1);
    });
}

// ---- Mod entry points ----
#[no_mangle]
unsafe extern "C" fn version(version: *const c_char) -> bool {
    let ok = CStr::from_ptr(version).to_bytes() == b"Steam 1.163";
    SUPPORTED.store(ok, Ordering::Relaxed);
    ok
}

#[no_mangle]
unsafe extern "C" fn init() -> bool {
    log::info!("hf_elite_pilots v{} (Elite Pilots, was hf_elite_pilot and hf_behavior)", env!("CARGO_PKG_VERSION"));
    if !SUPPORTED.load(Ordering::Relaxed) || GetModuleHandleA(std::ptr::null()) as usize != IMAGE_BASE {
        log::error!("hf_elite_pilots: needs Steam 1.163, not started");
        return false;
    }
    let config = load_config();
    if !config.enabled {
        log::info!("hf_elite_pilots: disabled in {CONFIG_PATH}, nothing installed");
        return true;
    }
    spawn_hf_ai_check(config.require_hf_ai);
    let factor = if config.artillery_reach_factor.is_finite() { config.artillery_reach_factor.clamp(0.35, 3.0) } else { 0.8 };
    let max = if config.artillery_max_distance.is_finite() { config.artillery_max_distance.clamp(100.0, 10_000.0) } else { 2500.0 };
    ARTILLERY_FACTOR.store(factor.to_bits(), Ordering::Relaxed);
    ARTILLERY_MAX.store(max.to_bits(), Ordering::Relaxed);
    let keep_away = if config.artillery_keep_away.is_finite() { config.artillery_keep_away.clamp(0.0, 5000.0) } else { 900.0 };
    let weight = if config.artillery_keep_away_weight.is_finite() { config.artillery_keep_away_weight.clamp(0.0, 20.0) } else { 2.0 };
    KEEP_AWAY.store(keep_away.to_bits(), Ordering::Relaxed);
    KEEP_AWAY_WEIGHT.store(weight.to_bits(), Ordering::Relaxed);
    let clamp = |v: f32, lo: f32, hi: f32, fallback: f32| if v.is_finite() { v.clamp(lo, hi) } else { fallback };
    let store = |a: &AtomicU32, v: f32| a.store(v.to_bits(), Ordering::Relaxed);
    store(&REACH_MARGIN, clamp(config.artillery_enemy_reach_margin, 0.0, 2.0, 0.6));
    store(&DODGE_WEIGHT, clamp(config.artillery_dodge_weight, 0.0, 20.0, 2.0));
    store(&DODGE_RANGE, clamp(config.artillery_dodge_range, 0.0, 6000.0, 2500.0));
    store(&DODGE_TOLERANCE, clamp(config.artillery_dodge_tolerance, 10.0, 2000.0, 250.0));
    store(&MISSILE_WEIGHT, clamp(config.artillery_missile_weight, 0.0, 20.0, 5.0));
    store(&MISSILE_RANGE, clamp(config.artillery_missile_range, 0.0, 6000.0, 1500.0));
    store(&CAUTION_GAIN, clamp(config.artillery_caution, 0.0, 5.0, 0.75));
    store(&RETREAT_HEALTH, clamp(config.artillery_retreat_health, 0.0, 1.0, 0.25));
    store(&PRESSURE_GAIN, clamp(config.artillery_pressure_gain, 0.0, 5.0, 1.0));
    store(&PRESSURE_MEMORY, clamp(config.artillery_pressure_memory, 0.1, 30.0, 3.0));
    store(&RETREAT_PRESSURE, clamp(config.artillery_retreat_pressure, 0.0, 50.0, 2.5));
    store(&DAMAGE_PRESSURE, clamp(config.artillery_damage_pressure, 0.0, 20.0, 1.0));
    store(&RETREAT_MIN_SECONDS, clamp(config.artillery_retreat_min_seconds, 0.0, 120.0, 8.0));
    DEBUG_LOG.store(config.debug_log, Ordering::Relaxed);
    player::configure(config.player_log);
    firecontrol::configure_molot(config.molot_fire_control);
    firecontrol::configure_volley(config.ak100_volley, config.molot_volley);
    firecontrol::configure(
        config.ak100_fire_control,
        config.ak100_near,
        config.ak100_far,
        config.ak100_max_factor,
        config.ak100_reserve,
        config.ak100_reserve_distance,
    );
    if config.ak100_fire_control {
        log::info!(
            "hf_elite_pilots: AK-100 fire control on (stock rate up to {:.0} u, interval x{:.1} from {:.0} u, {:.0} % of the magazine kept beyond {:.0} u)",
            config.ak100_near,
            config.ak100_max_factor,
            config.ak100_far,
            config.ak100_reserve * 100.0,
            config.ak100_reserve_distance
        );
    }
    if config.player_log {
        log::info!("hf_elite_pilots: player log on (\"PLAYER\" lines, 4 a second; set \"player_log\": false to stop)");
    }
    overlay::configure(config.debug_overlay);
    STANDARD_RETREAT.store(config.standard_retreat, Ordering::Relaxed);
    STANDARD_DODGE.store(config.standard_dodge, Ordering::Relaxed);
    let min_standoff = if config.standard_min_standoff.is_finite() { config.standard_min_standoff.clamp(0.0, 3000.0) } else { 0.0 };
    STANDARD_MIN_STANDOFF.store(min_standoff.to_bits(), Ordering::Relaxed);
    log::info!("hf_elite_pilots: STANDOFF Standard allies' minimum stand-off {min_standoff:.0} (0 = stock)");
    MISSILE_BEAM.store(config.missile_beam, Ordering::Relaxed);
    MISSILE_DIP.store(config.missile_dip, Ordering::Relaxed);
    MISSILE_FLEE.store(config.missile_flee, Ordering::Relaxed);
    slow::configure(config.slow_ally_distance);
    steer::heavy::configure(config.heavy_loaded_distance);
    log::info!("hf_elite_pilots: HEAVYLOADED light allies keep {:.0} u from loaded 180 mm guns (0 = off)", config.heavy_loaded_distance);
    log::info!("hf_elite_pilots: SLOW allies too slow to dodge keep {:.0} u from the enemies (0 = off)", slow::distance());
    MISSILE_CROSS.store(config.missile_cross, Ordering::Relaxed);
    log::info!("hf_elite_pilots: CROSS full power across when the ship's path meets the missile's: {}", config.missile_cross);
    log::info!("hf_elite_pilots: FLEE away from the missiles when there is no good way across: {}", config.missile_flee);
    log::info!("hf_elite_pilots: DIP light dive before a missile, then up: {}", config.missile_dip);
    target::configure(config.target_nearest, config.ally_ignore_light, config.ally_ignore_burning);
    OVER_TOP_ARMOR_MAX.store(config.over_top_armor_max.to_bits(), Ordering::Relaxed);
    foes::configure(config.heavy_calibre_key);
    biggun::configure(config.big_guns_big_targets, config.big_guns_ak100_min);
    if config.big_guns_big_targets {
        log::info!(
            "hf_elite_pilots: allies with calibre key {} guns (180 mm) target the biggest enemy, the nearest one when an enemy is close",
            config.heavy_calibre_key
        );
    }
    specialammo::configure(config.special_ammo_armor);
    log::info!("hf_elite_pilots: SHELL special shells of the allies: armour piercing at {} armour plates or more, proximity below (0 = off)", config.special_ammo_armor);
    bombers::configure(config.light_bombers);
    log::info!("hf_elite_pilots: BOMBERS allies with bombs and no gun above 37 mm target the most armoured enemy and leave once the bombs are gone: {}", config.light_bombers);
    missilegun::configure(
        config.light_guns_vs_missiles,
        config.guns_own_missiles,
        config.light_gun_missile_distance,
        config.light_gun_missile_burst,
        config.light_gun_far_distance,
        config.light_gun_far_burst,
    );
    if missilegun::enabled() {
        if let Err(e) = unsafe { missilegun::check() } {
            log::error!("hf_elite_pilots: MGUN aim tested from the ship's centre: {e}");
        }
    }
    sprinthold::configure(config.sprint_own_missiles);
    log::info!(
        "hf_elite_pilots: OVER above enemies whose top is under {:.0} % armour; enemies with gun calibre key {} (180 mm) and proximity shells kept at {HEAVY_DISTANCE:.0} u, no UNDER / OVER near them",
        config.over_top_armor_max * 100.0,
        config.heavy_calibre_key
    );
    log::info!("hf_elite_pilots: missile dodge {}", if config.missile_beam { "MBEAM (square across the missile from 3 s out)" } else { "older rules (missile_beam false)" });
    store(&SHELL_WEIGHT, clamp(config.shell_dodge_weight, 0.0, 20.0, 4.0));
    store(&SHELL_HORIZON, clamp(config.shell_dodge_horizon, 0.0, 5.0, 2.5));
    store(&SHELL_MARGIN, clamp(config.shell_dodge_margin, 0.0, 1000.0, 150.0));
    store(&SHELL_PRESSURE, clamp(config.shell_pressure, 0.0, 10.0, 0.5));
    store(&FLANK_WEIGHT, clamp(config.flank_weight, 0.0, 10.0, 4.0));
    store(&FLANK_RANGE, clamp(config.flank_range, 0.0, 6000.0, 2500.0));
    store(&CROWD_WEIGHT, clamp(config.crowd_weight, 0.0, 10.0, 3.0));
    store(&LOW_WEIGHT, clamp(config.low_altitude_weight, 0.0, 10.0, 4.0));
    store(&OPEN_WEIGHT, clamp(config.open_space_weight, 0.0, 10.0, 3.0));
    store(&SPACING_WEIGHT, clamp(config.ally_spacing_weight, 0.0, 10.0, 3.0));
    store(&ROOM_WEIGHT, clamp(config.missile_room_weight, 0.0, 10.0, 3.0));
    store(&CROWD_RANGE, clamp(config.crowd_range, 0.0, 6000.0, 1200.0));
    store(&REGROUP_WEIGHT, clamp(config.retreat_regroup_weight, 0.0, 10.0, 4.0));
    store(&REGROUP_DISTANCE, clamp(config.retreat_regroup_distance, 0.0, 3000.0, 600.0));
    if std::slice::from_raw_parts(STATS_LOOKUP as *const u8, STATS_LOOKUP_PROLOGUE.len()) != &STATS_LOOKUP_PROLOGUE[..] {
        log::warn!("hf_elite_pilots: stats lookup {STATS_LOOKUP:#x} differs: missile sidestep off");
        store(&MISSILE_RANGE, 0.0);
    }
    let default = profile_named(&config.default_profile);
    DEFAULT_PROFILE.store(default, Ordering::Relaxed);
    evade::configure(config.override_hf_ai_evade, config.override_hf_ai_tactics);
    leave::configure(config.leave_battle_health, config.leave_on_fire_without_fss);
    leave::configure_ammo_boxes(config.leave_without_ammo_boxes);
    fss::configure(config.fire_suppression);
    anticipate::configure(config.anticipate_shots);
    anticipate::configure_lead(config.shot_reverse_lead);
    sprint::configure(config.sprint);
    fastthrust::configure(config.fast_thrust);
    avoidance::configure(config.dodge_ignore_neighbours);
    anticipate::configure_calibre(config.shot_by_calibre);
    steer::press::configure(config.ally_salvo_approach);
    steer::decoy::configure(config.ally_decoy);
    steer::rearm::configure(config.ally_rocket_reload_attack);
    steer::weakside::configure(config.ally_weak_side);
    steer::clearguns::configure(config.ally_clear_guns);
    MISSILE_FLIGHT_RULES.store(config.missile_wide_turns, Ordering::Relaxed);
    flares::configure(config.ally_flares);
    FLARE_VOLLEY.store(config.flare_volley.min(FLARE_VOLLEY_MAX), Ordering::Relaxed);
    FLARE_DODGE_SPEED.store(clamp(config.flare_dodge_speed, 0.0, 1000.0, 100.0).to_bits(), Ordering::Relaxed);
    RELOAD_RULE.store(config.reload_keep_away, Ordering::Relaxed);
    firecontrol::configure_hold(config.hold_fire_friends);
    missiles::configure_cap(config.enemy_missiles_per_ally);
    missiles::configure(config.missile_armor_min.min(1000), clamp(config.missile_max_speed_x, 0.0, 2000.0, 100.0));
    missiles::configure_below(config.missile_max_below);
    boost::configure(config.dodge_boost, config.dodge_boost_seconds, config.dodge_boost_cooldown, config.dodge_boost_min_twr);
    // one (sprite, picture file) per profile, in profile id order (crate::ALL)
    precombat::configure(
        &[
            (&config.sprite_standard, &config.sprite_standard_file),
            (&config.sprite_artillery, &config.sprite_artillery_file),
            (&config.sprite_brawler, &config.sprite_brawler_file),
        ],
        config.button_offset_x,
        config.button_offset_y,
    );

    // One session: either everything is installed, or nothing.
    let mut session = PatchSession::new();
    let prepared = install_standoff_hook(&mut session)
        .and_then(|_| install_steer_hook(&mut session))
        .and_then(|_| precombat::install(&mut session));
    if let Err(error) = prepared {
        log::error!("hf_elite_pilots: not installed: {error}");
        return false;
    }
    if let Err(error) = session.install_permanently() {
        log::error!("hf_elite_pilots: installing the hooks failed: {error}");
        return false;
    }
    log::info!(
        "hf_elite_pilots: installed (default profile {}, artillerie = {factor} x reach up to {max}, keep-away {keep_away} weight {weight}; buttons on the planning screen)",
        profile_name(default)
    );
    log::info!(
        "hf_elite_pilots: artillerie enemy reach x{}, dodge {} (range {}, width {}), missiles {} (range {}), caution: damage {} / pressure {} over {} s, retreat at {} parts or pressure {} for at least {} s, damage weight {} (standard too: {}); shells dodge {} ({} s ahead, margin {}, pressure {}), standard dodges: {}, get-under push removed in 1.14.2 (below_target_weight {} / below_target_offset {} ignored), retreat regroup {} (within {}), not between enemies {} (within {}), one close enemy at a time {} (within {}), minimum altitude {} (below y {}), open space {}, spacing {} (within {}), missile room {}, debug log {}",
        fload(&REACH_MARGIN), fload(&DODGE_WEIGHT), fload(&DODGE_RANGE), fload(&DODGE_TOLERANCE),
        fload(&MISSILE_WEIGHT), fload(&MISSILE_RANGE), fload(&CAUTION_GAIN), fload(&PRESSURE_GAIN),
        fload(&PRESSURE_MEMORY), fload(&RETREAT_HEALTH), fload(&RETREAT_PRESSURE), fload(&RETREAT_MIN_SECONDS), fload(&DAMAGE_PRESSURE), config.standard_retreat,
        fload(&SHELL_WEIGHT), fload(&SHELL_HORIZON), fload(&SHELL_MARGIN), fload(&SHELL_PRESSURE), config.standard_dodge,
        config.below_target_weight, config.below_target_offset, fload(&REGROUP_WEIGHT), fload(&REGROUP_DISTANCE),
        fload(&FLANK_WEIGHT), fload(&FLANK_RANGE), fload(&CROWD_WEIGHT), fload(&CROWD_RANGE), fload(&LOW_WEIGHT), LOW_FLOOR_Y, fload(&OPEN_WEIGHT), fload(&SPACING_WEIGHT), SPACING_RANGE, fload(&ROOM_WEIGHT), config.debug_log
    );
    // Separate and optional: a clash at this site only turns the dodge boost off.
    match boost::install() {
        Ok(()) if config.dodge_boost > 1.0 => log::info!(
            "hf_elite_pilots: dodge boost x{} for {} s (every {} s at most, strategic TWR >= {})",
            config.dodge_boost, config.dodge_boost_seconds, config.dodge_boost_cooldown, config.dodge_boost_min_twr
        ),
        Ok(()) => {}
        Err(error) => log::warn!("hf_elite_pilots: dodge boost not installed: {error}"),
    }
    // v1.4, separate and optional: a clash at this site only turns the sprint off. Needs the boost hook (which holds
    // the engines at full power during a sprint, not the governor's overdrive).
    if config.sprint && !boost::hooked() {
        log::warn!("hf_elite_pilots: sprint off (the engine command hook is not installed)");
    } else {
        match sprint::install() {
            Ok(()) if config.sprint => log::info!(
                "hf_elite_pilots: sprint on (shot due or locked missile: wanted speed up to {:.0} u/s, engines at full power, not from {:.0} degrees)",
                sprint::SPRINT_SPEED,
                sprint::START_TEMPERATURE
            ),
            Ok(()) => {}
            Err(error) => log::warn!("hf_elite_pilots: sprint not installed: {error}"),
        }
    }
    // v1.7, separate and optional: a clash at this site only turns the fast thrust off.
    match fastthrust::install() {
        Ok(()) if config.fast_thrust => {
            log::info!("hf_elite_pilots: fast thrust on (during a dodge the engines follow the new push at once, whatever their temperature)")
        }
        Ok(()) => log::info!("hf_elite_pilots: fast thrust off (the game's engine smoothing is kept; fast_thrust in elite_pilots.json)"),
        Err(error) => log::warn!("hf_elite_pilots: fast thrust not installed: {error}"),
    }
    // v1.38.64, separate and optional: a clash at this site only leaves the game's avoidance as it is.
    match avoidance::install() {
        Ok(()) => log::info!(
            "hf_elite_pilots: neighbours ignored during a missile dodge, except before a collision (AVOID lines): {}",
            config.dodge_ignore_neighbours
        ),
        Err(error) => log::warn!("hf_elite_pilots: neighbours ignored during a missile dodge: not installed: {error}"),
    }
    // v1.22.0: allies target the nearest enemy (the game's SetLink, bytes checked)
    match target::check() {
        Ok(()) if config.target_nearest => log::info!("hf_elite_pilots: allies target the nearest enemy (TARGET lines)"),
        Ok(()) => log::info!("hf_elite_pilots: target choice left to the game (target_nearest false)"),
        Err(error) => log::warn!("hf_elite_pilots: nearest target off: {error}"),
    }
    // v1.5: missile flight rules, own flares, reload keep-away, friendly hold-fire (no hook of their own)
    match flares::check() {
        Ok(()) if config.ally_flares => log::info!("hf_elite_pilots: allied flares on (volleys of {} per missile it cannot dodge, dodged from {:.0} u/s across)", config.flare_volley.min(FLARE_VOLLEY_MAX), fload(&FLARE_DODGE_SPEED)),
        Ok(()) => {}
        Err(error) => log::warn!("hf_elite_pilots: allied flares off: {error}"),
    }
    log::info!(
        "hf_elite_pilots: missile wide turns {}, reload keep-away {} ({:.0} u), hold fire with a friend in the line of fire {}",
        config.missile_wide_turns,
        config.reload_keep_away,
        RELOAD_RANGE,
        config.hold_fire_friends
    );
    // v1.14.0: stock reload rate for every AI ship. Separate and optional: a clash at this site only turns it off.
    stock_reload::configure(config.ai_reload_stock, config.ally_damage_dealt);
    match stock_reload::install() {
        Ok(true) => log::info!("hf_elite_pilots: reload hook: {}", stock_reload::summary()),
        Ok(false) => log::info!("hf_elite_pilots: hf_ai's AI reload rates kept (ai_reload_stock false, ally_damage_dealt 1)"),
        Err(error) => log::warn!("hf_elite_pilots: stock AI reload not installed: {error}"),
    }
    // v1.21.0: allies take less damage, as the player's ship does. Separate and optional.
    // v1.38.52: and every ship, in a battle, takes all_damage_taken times the damage.
    damage::configure(config.ally_damage_taken, config.all_damage_taken);
    // v1.38.53: a missile's explosion is told apart, first (damage.rs and durability.rs read it).
    match damage::install_missile_blast() {
        Ok(()) => log::info!(
            "hf_elite_pilots: MISSILEDMG missile explosions keep their damage: not reduced by all_damage_taken{}",
            if config.missile_full_damage && config.ai_player_durability { ", nor by the ships' x 0.60 (missile_full_damage)" } else { "" }
        ),
        Err(error) => log::warn!("hf_elite_pilots: missile explosions not told apart, reduced like the rest: {error}"),
    }
    match damage::install() {
        Ok(true) => log::info!("hf_elite_pilots: ALLDMG every ship takes x {:.2} damage in a battle, missile hits excepted (all_damage_taken); ALLYDMG allies take x {:.2} more (ally_damage_taken), deal x {:.2} (ally_damage_dealt, gun reload)", damage::all_factor(), damage::factor(), stock_reload::ally_rate()),
        Ok(false) => log::info!("hf_elite_pilots: ALLDMG and ALLYDMG off (all_damage_taken 1, ally_damage_taken 1)"),
        Err(error) => log::warn!("hf_elite_pilots: damage factors not installed: {error}"),
    }
    // v1.38.52: less fuel burned in a battle, as it lasts longer. Separate and optional.
    combatfuel::configure(config.combat_fuel_use);
    match combatfuel::install() {
        Ok(true) => log::info!("hf_elite_pilots: COMBATFUEL every ship burns x {:.2} fuel in a battle (combat_fuel_use)", combatfuel::factor()),
        Ok(false) => log::info!("hf_elite_pilots: COMBATFUEL off (combat_fuel_use 1)"),
        Err(error) => log::warn!("hf_elite_pilots: combat fuel factor not installed: {error}"),
    }
    // v1.38.27: less time between two allies coming in. Separate and optional.
    allygap::install(config.ally_gap_seconds);
    // v1.38.28: the turbine and engine voices stay with the loudest ships. Separate and optional.
    enginesound::configure(config.engine_sound_fix);
    match enginesound::install() {
        Ok(true) => log::info!("hf_elite_pilots: ENGINESOUND turbines and engines keep their sound with more than 4 ships (engine_sound_fix)"),
        Ok(false) => log::info!("hf_elite_pilots: ENGINESOUND off (engine_sound_fix false)"),
        Err(error) => log::warn!("hf_elite_pilots: engine sound fix not installed: {error}"),
    }
    // v1.38.24: every ship gets the player's durability. Separate and optional.
    durability::configure(config.ai_player_durability, config.missile_full_damage);
    match durability::install() {
        Ok(true) => log::info!("hf_elite_pilots: DURABILITY every AI ship, allied or enemy, takes damage and blast heat like the player's (ai_player_durability)"),
        Ok(false) => log::info!("hf_elite_pilots: DURABILITY off, only the player's ship is spared (ai_player_durability false)"),
        Err(error) => log::warn!("hf_elite_pilots: player durability for AI ships not installed: {error}"),
    }
    // v1.31.0: allies correct their aim between shots, and empty their magazines once on target. Separate and optional.
    aimfix::configure(config.aim_learning, config.aim_learning_max);
    SHELL_TAP.store(config.shell_tap, Ordering::Relaxed);
    log::info!("hf_elite_pilots: SHELLTAP short boosts across shells about to hit: {}", if config.shell_tap { "on" } else { "off" });
    firecontrol::configure_dump(config.dump_on_hit_range);
    match aimfix::install() {
        Ok(true) => log::info!(
            "hf_elite_pilots: AIMFIX allies correct their aim from their last shells (up to {:.0} % of the mean miss), click by click within {:.0} u, magazines emptied once sure (2 shells on target, target steady)",
            aimfix::max_gain() * 100.0,
            firecontrol::dump_range()
        ),
        Ok(false) => log::info!("hf_elite_pilots: AIMFIX off (aim_learning false)"),
        Err(error) => log::warn!("hf_elite_pilots: aim correction not installed: {error}"),
    }
    // v1.38.7: allies' guns above 57 mm fire past the game's weapon reach. Separate and optional.
    longrange::configure(config.ally_long_range);
    match longrange::install() {
        Ok(true) => log::info!("hf_elite_pilots: LONGRANGE allies' guns above 57 mm fire at any distance (ally_long_range)"),
        Ok(false) => log::info!("hf_elite_pilots: LONGRANGE off (ally_long_range false)"),
        Err(error) => log::warn!("hf_elite_pilots: long range fire not installed: {error}"),
    }
    // v1.24.0: allies keep the mirror engine running when one engine locks. Separate and optional.
    mirror::configure(config.ally_mirror_engines);
    match mirror::install() {
        Ok(true) => log::info!("hf_elite_pilots: MIRROR allies keep their mirror engine when one locks (ally_mirror_engines)"),
        Ok(false) => log::info!("hf_elite_pilots: MIRROR off (ally_mirror_engines false)"),
        Err(error) => log::warn!("hf_elite_pilots: mirror engine rule not installed: {error}"),
    }
    // v1.18.0: test autopilot of the player's ship. Separate and optional (off by default).
    autopilot::configure(config.autopilot_player);
    // v1.20.0: test_draw_every uses the autopilot's per-frame hook, so it is set up first.
    match speed::configure_draw(config.test_draw_every) {
        Ok(true) => log::warn!("hf_elite_pilots: DRAW one frame in {} (test_draw_every, tests only)", config.test_draw_every),
        Ok(false) => {}
        Err(error) => log::warn!("hf_elite_pilots: test_draw_every not installed: {error}"),
    }
    match autopilot::install() {
        Ok(true) if !config.autopilot_player => log::info!("hf_elite_pilots: per-frame AI task hook installed for test_draw_every (autopilot off)"),
        Ok(true) => log::warn!("hf_elite_pilots: AUTOPILOT on: the game's AI flies the player's ship (autopilot_player true, tests only)"),
        Ok(false) => {}
        Err(error) => log::warn!("hf_elite_pilots: autopilot not installed: {error}"),
    }
    // v1.19.0: test speed (no frame limiter wait). Separate and optional (off by default).
    match speed::install(config.test_unlimited_speed) {
        Ok(true) => log::warn!("hf_elite_pilots: SPEED on: no frame limiter wait, the game runs as fast as it can (test_unlimited_speed true, tests only)"),
        Ok(false) => {}
        Err(error) => log::warn!("hf_elite_pilots: test speed not installed: {error}"),
    }
    // v1.13.4: the allies' player-rate reload (reload.rs, ally_player_reload / ally_reload_factor, site 0x1400554b3)
    // was removed at Stereosourcil's request (11/12); old keys left in behavior.json are ignored.
    // Separate and optional: a clash at this site only turns the hf_ai evasion override off.
    match evade::install() {
        Ok(()) if evade::wanted() => log::info!(
            "hf_elite_pilots: hf_ai manoeuvres overridden on allied AI ships: missile evasion {}, tactics (aim dodge, dive) {} (their flares stay)",
            config.override_hf_ai_evade, config.override_hf_ai_tactics
        ),
        Ok(()) => {}
        Err(error) => log::warn!("hf_elite_pilots: hf_ai manoeuvre override not installed: {error}"),
    }
    // Its engine half (after the boost hook, which records the commands): only the course is overridden without it.
    match evade::install_engine() {
        Ok(()) if evade::wanted() => log::info!("hf_elite_pilots: hf_ai's engine dash overridden too on those ticks"),
        Ok(()) => {}
        Err(error) => log::warn!("hf_elite_pilots: hf_ai engine override not installed (course only): {error}"),
    }
    // Separate and optional: a clash at this site only turns the overlay off.
    match overlay::install() {
        Ok(()) if config.debug_overlay => {
            log::info!("hf_elite_pilots: in-battle overlay on (decisions and steering of allied AI ships)")
        }
        Ok(()) => {}
        Err(error) => log::warn!("hf_elite_pilots: in-battle overlay not installed: {error}"),
    }
    // v1.38.18: a chevron under friendly ships instead of the game's star. Separate: a clash only leaves the star.
    chevron::configure(config.ally_chevron);
    match chevron::install() {
        Ok(true) => log::info!("hf_elite_pilots: CHEVRON friendly ships marked by a chevron instead of the star (ally_chevron)"),
        Ok(false) => log::info!("hf_elite_pilots: CHEVRON off, the game's star stays (ally_chevron false)"),
        Err(error) => log::warn!("hf_elite_pilots: chevron not installed, the star stays: {error}"),
    }
    // v1.38.23: no pre-fire aim lines on friendly ships. Separate: a clash only leaves the lines.
    aimlines::configure(config.ally_aim_lines);
    match aimlines::install() {
        Ok(true) => log::info!("hf_elite_pilots: AIMLINES pre-fire aim lines hidden on friendly ships (ally_aim_lines false)"),
        Ok(false) => log::info!("hf_elite_pilots: AIMLINES off, friendly ships keep the game's aim lines (ally_aim_lines true)"),
        Err(error) => log::warn!("hf_elite_pilots: friendly aim lines not hidden: {error}"),
    }
    true
}
