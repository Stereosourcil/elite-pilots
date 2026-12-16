//! v1.18.0, test autopilot (Stereosourcil, 12/12: battles without a player, for automatic tests): with `autopilot_player`
//! true, the ship the player flies is driven by the game's AI each AI tick, exactly as an ally is, so hf_ai and this
//! mod steer it with the allies' rules.
//!
//! Why it is not driven already: Creature_RegisterInWorldLists (0x14006bf60) puts a ship on the AI list
//! (0x143faa608..0x143faa610) only if its AI flag +0xbd4 is set at registration, and the player's ship has it at 0
//! (Profile_SetControlledShip 0x1402a7e30). SomethingAITask (0x140011180) calls aiShipDriver (0x1400739c0) for the
//! list's ships only. This hook takes SomethingAITask's `call AircraftFormationManager` at 0x140011286 (reached
//! after the AI loop, and also when the loop is skipped at dt 0) and, when the frame dt is not 0, calls
//! aiShipDriver for the player's ship with its AI flag raised to 1 for the length of the call (so every AI-flag gate
//! inside AiShipTick, hf_ai's and this mod's, treats it as an ally), then puts the flag back to 0 (the rest of the
//! game, hf_ally and the PLAYER / STRACK log still see the player's ship).
//!
//! The player's controls: Player_SendThrustCommands (0x1402a9300, from SomethingInputTask) sends the engine angle
//! commands every frame, before the AI task in FrameFunc; the AI's commands sent after them win.
//!
//! v1.18.1, gun aim (Stereosourcil, 11:49 log: the autopilot ship fired very rarely, the allies far more): the player's
//! aim angle +0xbb4 (written every frame by Input_UpdateMouseAim 0x14018b310 from the mouse) is assumed to steer
//! the player's guns, against the AI's aim command (200) that AiWeaponController (0x14007a8d0) sends; its fire gate
//! needs the gun angle +0x138 within 0.025 rad of the AI's aim angle (0x14007ba8e..0x14007badc). After each driver
//! call, +0xbb4 is set to the AI's aim angle: -atan2(x, y) of the aim direction it stored at +0xbf8 / +0xbfc
//! (0x14007b92a..0x14007b972), the same value as its command 200. Log AUTOAIM once a second to check it.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;

use patchy::{PatchSession, ReturnType, Trampoline};

use super::*;

/// SomethingAITask: `call AircraftFormationManager` (0x140009250), after the AI loop.
const SITE: usize = 0x1_4001_1286;
const SITE_BYTES: [u8; 5] = [0xe8, 0xc5, 0x7f, 0xff, 0xff];
const FORMATION_MANAGER: usize = 0x1_4000_9250;
/// aiShipDriver(creature): first bytes, checked before it is ever called.
const DRIVER: usize = 0x1_4007_39c0;
const DRIVER_PROLOGUE: [u8; 10] = [0x48, 0x89, 0x5c, 0x24, 0x10, 0x48, 0x89, 0x6c, 0x24, 0x18];
/// Frame dt (0 while paused): SomethingAITask skips its loop at 0.
const FRAME_DT: usize = 0x1_403c_126c;
/// Game flags, logged once per ship: in the editor (Shipworks), arcade battle.
const IS_IN_EDITOR: usize = 0x1_403e_f368;
const IS_ARCADE_BATTLE: usize = 0x1_47fc_6fb7;
/// aiShipDriver's selectors: +0xbd8 kind (1 = ship), +0xbdc state.
const OFF_KIND: usize = 0xbd8;
/// v1.18.1: the player's aim angle (Input_UpdateMouseAim), the AI's aim direction (AiWeaponController), gun lists
/// (group 0 +0x13a8..+0x13b0, group 1 +0x13c0..+0x13c8, stride 0x18, gun at +8), gun angle, loaded rounds, range.
const OFF_PLAYER_AIM: usize = 0xbb4;
const OFF_AI_AIM_X: usize = 0xbf8;
const OFF_AI_AIM_Y: usize = 0xbfc;
const GUN_GROUPS: [usize; 2] = [0x13a8, 0x13c0];
const OFF_GUN_ANGLE: usize = 0x138;
const OFF_GUN_LOADED: usize = 0x860;
const OFF_RANGE: usize = 0x1838;
/// The AI's angle gate (0x140354678).
const AIM_GATE: f32 = 0.025;
/// Clock of the next AUTOAIM line.
static NEXT_LOG: Mutex<f64> = Mutex::new(0.0);

static ENABLED: AtomicBool = AtomicBool::new(false);
static LOGGED_PANIC: AtomicBool = AtomicBool::new(false);
/// The last ship driven (logged when it changes).
static LAST: AtomicUsize = AtomicUsize::new(0);

pub fn configure(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

/// The player's ship: a live airborne ship on the player's side with the AI flag at 0 (as player.rs finds it).
unsafe fn player_ship() -> Option<usize> {
    let (begin, end) = (read::<usize>(CREATURES_BEGIN), read::<usize>(CREATURES_END));
    if !plausible(begin) || end <= begin {
        return None;
    }
    for slot in (begin..end).step_by(0x18).take(MAX_CREATURES) {
        let c: usize = read(slot + 8);
        if live_ship(c)
            && read::<f32>(c + OFF_SIDE) > 0.0
            && read::<i32>(c + OFF_MODE) == 1
            && read::<u8>(c + OFF_AI_FLAG) == 0
        {
            return Some(c);
        }
    }
    None
}

unsafe fn drive() {
    let dt = read::<f32>(FRAME_DT);
    if !(dt.is_finite() && dt != 0.0) {
        return;
    }
    let Some(ship) = player_ship() else { return };
    let kind = read::<i32>(ship + OFF_KIND);
    if LAST.swap(ship, Ordering::Relaxed) != ship {
        log::info!(
            "hf_elite_pilots: AUTOPILOT the game's AI flies the player's ship {ship:#x} (kind {kind}, state {}, editor {}, arcade {})",
            read::<i32>(ship + OFF_DRIVER_STATE),
            read::<u8>(IS_IN_EDITOR),
            read::<u8>(IS_ARCADE_BATTLE),
        );
    }
    if kind != 1 {
        return;
    }
    let driver: unsafe extern "C" fn(usize) -> u64 = std::mem::transmute(DRIVER);
    let flag = (ship + OFF_AI_FLAG) as *mut u8;
    flag.write(1);
    driver(ship);
    // The ship may have been removed during the call; its memory stays valid until the end of the frame.
    flag.write(0);
    // v1.18.1: the player's aim follows the AI's.
    let before = read::<f32>(ship + OFF_PLAYER_AIM);
    let (x, y) = (read::<f32>(ship + OFF_AI_AIM_X), read::<f32>(ship + OFF_AI_AIM_Y));
    let aim = -x.atan2(y);
    if x.is_finite() && y.is_finite() && x.hypot(y) > 1.0e-3 {
        // v1.18.2: the 12:02 log (1.18.1) showed the guns settling 179-180 deg from the AI's aim while it was
        // steady: +0xbb4 is the aim turned by pi against AiWeaponController's angle, and the guns follow it.
        let turned = aim + std::f32::consts::PI;
        let turned = if turned > std::f32::consts::PI { turned - std::f32::consts::TAU } else { turned };
        ((ship + OFF_PLAYER_AIM) as *mut f32).write_unaligned(turned);
    }
    log_aim(ship, aim, before);
}

/// Angle difference wrapped to [0, pi].
fn wrap(a: f32) -> f32 {
    let t = std::f32::consts::TAU;
    let d = (a % t + t) % t;
    d.min(t - d)
}

/// One AUTOAIM line a second: the AI's aim, the player's aim before this tick's write, each gun's angle error
/// against the AI's aim (* = within the fire gate) and loaded rounds, the range +0x1838.
unsafe fn log_aim(ship: usize, aim: f32, before: f32) {
    let now = read::<f64>(CLOCK);
    let Ok(mut next) = NEXT_LOG.try_lock() else { return };
    if !now.is_finite() || (now >= *next - 5.0 && now < *next) {
        return;
    }
    *next = now + 1.0;
    let mut guns = String::new();
    let (mut total, mut on) = (0, 0);
    for group in GUN_GROUPS {
        let (begin, end) = (read::<usize>(ship + group), read::<usize>(ship + group + 8));
        if !plausible(begin) || end < begin || end - begin > 0x18 * 64 {
            continue;
        }
        for slot in (begin..end).step_by(0x18) {
            let g: usize = read(slot + 8);
            if !plausible(g) {
                continue;
            }
            let err = wrap(read::<f32>(g + OFF_GUN_ANGLE) - aim);
            total += 1;
            if err <= AIM_GATE {
                on += 1;
            }
            if total <= 6 {
                guns += &format!(
                    " {:.1}{}/{:.0}",
                    err.to_degrees(),
                    if err <= AIM_GATE { "*" } else { "" },
                    read::<f32>(g + OFF_GUN_LOADED)
                );
            }
        }
    }
    log::info!(
        "hf_elite_pilots: AUTOAIM {ship:#x} | ai aim {:.1} deg | player aim before {:.1} deg | guns on aim {on}/{total} (error deg / loaded):{guns} | range {:.0}",
        aim.to_degrees(),
        before.to_degrees(),
        read::<f32>(ship + OFF_RANGE),
    );
}

unsafe extern "C" fn on_ai_task() {
    // v1.20.0: test_draw_every (speed.rs) shares this per-frame hook; the autopilot itself only when its key is on.
    super::speed::on_frame();
    if !ENABLED.load(Ordering::Relaxed) {
        return;
    }
    if catch_unwind(AssertUnwindSafe(|| drive())).is_err() && !LOGGED_PANIC.swap(true, Ordering::Relaxed) {
        log::error!("hf_elite_pilots: a panic was caught in the autopilot and ignored");
    }
}

/// Installs the hook in its own session, only when the autopilot or test_draw_every is on.
pub unsafe fn install() -> Result<bool, String> {
    if !ENABLED.load(Ordering::Relaxed) && !super::speed::draw_skipping() {
        return Ok(false);
    }
    let found = std::slice::from_raw_parts(SITE as *const u8, SITE_BYTES.len());
    if found != &SITE_BYTES[..] {
        return Err(format!("AI task site {SITE:#x}: unexpected bytes {found:02x?} (another mod?)"));
    }
    let found = std::slice::from_raw_parts(DRIVER as *const u8, DRIVER_PROLOGUE.len());
    if found != &DRIVER_PROLOGUE[..] {
        return Err(format!("aiShipDriver {DRIVER:#x}: unexpected bytes {found:02x?}"));
    }
    // Our call, then the original one. At a call site RSP is 16-byte aligned, as patchy's saver wants.
    let mut t = Trampoline::new();
    t.preserved_call(on_ai_task as *const (), &[], &[], ReturnType::None);
    t.absolute_call(FORMATION_MANAGER as *const ());
    t.relative_jump(SITE + SITE_BYTES.len());
    let mut session = PatchSession::new();
    session.detour_trampoline(SITE, SITE_BYTES.len(), t).map_err(|e| e.to_string())?;
    session.install_permanently().map_err(|e| e.to_string())?;
    Ok(true)
}
