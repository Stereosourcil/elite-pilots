//! v1.38.28 (Stereosourcil, 26/12): steady turbine and engine sounds when more than four ships fly.
//!
//! The game has 4 voices for turbines (sound kind 7) and 4 for engines (kind 6), shared by all ships of the battle, even
//! those too far away to be heard. A ship without a voice asks for one at every frame (`playCombatRocketNoises`
//! 0x14006b540) and always gets it: `playSFXSound` drops the oldest voice, which fades out in 0.4 s; the ship that lost it
//! then asks again, and so on. From five ships on, every turbine is cut and started again in turn, the player's included.
//!
//! Here a ship only gets a voice when one is free, or when it is clearly louder for the players than the quietest ship
//! that has one; that one is then dropped, not the oldest. The players' own ships come before all others.
//!
//! A flaw of the game that allies make common. Setting: `engine_sound_fix` (true). First written in hf_coop, moved here.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};

use patchy::{Condition, PatchSession, ReturnType, Trampoline};

use crate::{read, OFF_POS_X};

const GET_PROFILE: usize = 0x1_4029_2a90;
const GET_PROFILE_PROLOGUE: [u8; 8] = [0x0f, 0xb6, 0x15, 0xea, 0x44, 0xd3, 0x07, 0x0f];
const PROFILE_PLAYERS: usize = 0x50; // + n * 0x18: ship of player n (hf_coop adds a second one)
const PROFILE_STRIDE: usize = 0x18;
const PROFILE_COUNT: usize = 0xa8; // i32
const CAM_X: usize = 0x1_4807_5ce8; // camera centre, + 4 = y
const SOUND_NODE: usize = 0x70; // the ship that owns the sound
const PLAY_SFX: usize = 0x1_402e_30e0; // playSFXSound(kind, name, owner, volume, ...)
/// The two calls that ask for a looping voice: turbines, engines.
const CALLS: [(usize, [u8; 5]); 2] =
    [(0x1_4006_b7c6, [0xe8, 0x15, 0x79, 0x27, 0x00]), (0x1_4006_b997, [0xe8, 0x44, 0x77, 0x27, 0x00])];

const VOICE_TABLE: usize = 0x1_47fc_7660; // -> one array of Sound* per kind
const VOICE_COUNTS: usize = 0x1_403c_2cc0; // i32 per kind
const HEARING_RANGE: usize = 0x1_403c_2c88; // f32 per kind, world units
const SOUND_BASE_VOLUME: usize = 0x58;
const SOUND_FADE: usize = 0x88; // -> f32 of the owner, multiplies the volume (-1 = the owner has no voice)
const SOUND_VOLUME: usize = 0xa4; // f32, as heard
const MAX_VOICES: usize = 16;

/// Loudness of a player's own ship: above any other (1.0 at most, or 2.0 for engines at full power).
const PLAYER: f32 = 10.0;

static ENABLED: AtomicBool = AtomicBool::new(true);
static LOGGED: AtomicBool = AtomicBool::new(false);

pub fn configure(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

fn plausible(p: usize) -> bool {
    p >= 0x10000 && p < 0x7fff_ffff_0000 && p % 8 == 0
}

unsafe fn profile() -> Option<usize> {
    let get: unsafe extern "C" fn() -> usize = std::mem::transmute(GET_PROFILE);
    let p = get();
    plausible(p).then_some(p)
}

unsafe fn slot(profile: usize, n: usize) -> usize {
    read::<usize>(profile + PROFILE_PLAYERS + n * PROFILE_STRIDE)
}

/// Offsets in the ship for a kind of sound: its smoothed power (kept up to date without a voice too) and the fade value of
/// its voice.
fn ship_offsets(kind: usize) -> Option<(usize, usize)> {
    match kind {
        6 => Some((0x5e4, 0x600)),
        7 => Some((0x5a4, 0x5c0)),
        _ => None,
    }
}

/// The game's fall-off with distance: 1 at the ship, 0 from `range` on.
fn falloff(distance: f32, range: f32) -> f32 {
    if distance.is_nan() || distance >= range {
        return 0.0;
    }
    ((std::f32::consts::PI * distance / range).cos() + 1.0) * 0.5
}

/// The voice to drop for a ship of loudness `asking`, if any. The margin keeps two similar ships from swapping for ever.
fn quietest_below(voices: &[f32], asking: f32) -> Option<usize> {
    let (index, &level) = voices.iter().enumerate().min_by(|a, b| a.1.total_cmp(b.1))?;
    (asking > level * 1.5 + 0.05).then_some(index)
}

/// Loudness of a ship for the nearest player (for the camera when no player flies).
unsafe fn ship_level(ship: usize, kind: usize, power: usize) -> f32 {
    let place = |at: usize| (read::<f32>(at), read::<f32>(at + 4));
    let (x, y) = place(ship + OFF_POS_X);
    let range = read::<f32>(HEARING_RANGE + kind * 4);
    let mut nearest = f32::INFINITY;
    if let Some(profile) = profile() {
        for n in 0..read::<i32>(profile + PROFILE_COUNT).clamp(0, 2) as usize {
            let player = slot(profile, n);
            if player == ship {
                return PLAYER;
            }
            if plausible(player) {
                let (px, py) = place(player + OFF_POS_X);
                nearest = nearest.min((px - x).hypot(py - y));
            }
        }
    }
    if nearest == f32::INFINITY {
        let (cx, cy) = place(CAM_X);
        nearest = (cx - x).hypot(cy - y);
    }
    let level = falloff(nearest, range) * read::<f32>(ship + power);
    if level.is_finite() { level } else { 0.0 }
}

unsafe fn voice_level(sound: usize, kind: usize, power: usize, fade: usize) -> f32 {
    let owner = read::<usize>(sound + SOUND_NODE);
    if plausible(owner) && read::<usize>(sound + SOUND_FADE) == owner + fade {
        return ship_level(owner, kind, power);
    }
    // Not a ship's engine: as loud as the game made it.
    let level = read::<f32>(sound + SOUND_VOLUME) / read::<f32>(sound + SOUND_BASE_VOLUME);
    if level.is_finite() { level } else { 0.0 }
}

/// 1 = let the ship ask for its voice, 0 = not this frame. In the registers of the call: rcx = kind, r8 = ship.
unsafe extern "win64" fn on_ask(kind: i32, _name: usize, ship: usize) -> u32 {
    catch_unwind(AssertUnwindSafe(|| allowed(kind as usize, ship))).unwrap_or(true) as u32
}

unsafe fn allowed(kind: usize, ship: usize) -> bool {
    let Some((power, fade)) = ship_offsets(kind) else { return true };
    let table = read::<usize>(VOICE_TABLE);
    let count = read::<i32>(VOICE_COUNTS + kind * 4);
    if !plausible(ship) || !plausible(table) || !(1..=MAX_VOICES as i32).contains(&count) {
        return true;
    }
    let (voices, count) = (read::<usize>(table + kind * 8), count as usize);
    if !plausible(voices) {
        return true;
    }
    let mut levels = [0.0f32; MAX_VOICES];
    for (n, level) in levels[..count].iter_mut().enumerate() {
        let sound = read::<usize>(voices + n * 8);
        if !plausible(sound) {
            return true; // a free voice
        }
        *level = voice_level(sound, kind, power, fade);
    }
    if !LOGGED.swap(true, Ordering::Relaxed) {
        log::info!("hf_elite_pilots: ENGINESOUND more than {count} ships with engines, the {count} loudest keep their sound");
    }
    let Some(quiet) = quietest_below(&levels[..count], ship_level(ship, kind, power)) else { return false };
    // The game drops the last one of the array.
    let (a, b) = ((voices + quiet * 8) as *mut usize, (voices + (count - 1) * 8) as *mut usize);
    std::ptr::swap(a, b);
    true
}

/// Own patch session, so a clash with another mod only leaves the game's sounds.
pub unsafe fn install() -> Result<bool, String> {
    if !ENABLED.load(Ordering::Relaxed) {
        return Ok(false);
    }
    if std::slice::from_raw_parts(GET_PROFILE as *const u8, GET_PROFILE_PROLOGUE.len()) != &GET_PROFILE_PROLOGUE[..] {
        return Err(format!("GetProfile at {GET_PROFILE:#x}: unexpected bytes"));
    }
    for (site, bytes) in CALLS {
        if std::slice::from_raw_parts(site as *const u8, bytes.len()) != &bytes[..] {
            return Err(format!("engine sound call at {site:#x}: unexpected bytes"));
        }
    }
    let mut session = PatchSession::new();
    for (site, bytes) in CALLS {
        let mut t = Trampoline::new();
        let skip = t.new_label();
        t.preserved_call(on_ask as *const (), &[], &[], ReturnType::Rax); // the game does not use rax after the call
        t.bytes(&[0x85, 0xc0]); // test eax, eax
        t.jump_if(Condition::Equal, skip);
        t.absolute_call(PLAY_SFX as *const ());
        t.bind(skip).map_err(|e| e.to_string())?;
        t.absolute_jump(site + bytes.len());
        session.detour_trampoline(site, bytes.len(), t).map_err(|e| e.to_string())?;
    }
    session.install_permanently().map(|_| ()).map_err(|e| e.to_string())?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn falloff_like_the_game() {
        assert!((falloff(0.0, 800.0) - 1.0).abs() < 1e-6);
        assert!((falloff(400.0, 800.0) - 0.5).abs() < 1e-6);
        assert_eq!(falloff(900.0, 800.0), 0.0);
        assert_eq!(falloff(f32::NAN, 800.0), 0.0);
    }

    #[test]
    fn a_louder_ship_takes_the_quietest_voice() {
        assert_eq!(quietest_below(&[PLAYER, 0.6, 0.1, 0.4], 0.5), Some(2));
        assert_eq!(quietest_below(&[1.0, 0.6, 0.5, 0.4], PLAYER), Some(3));
    }

    #[test]
    fn similar_or_silent_ships_do_not_swap() {
        assert_eq!(quietest_below(&[PLAYER, 0.6, 0.5, 0.5], 0.55), None);
        assert_eq!(quietest_below(&[PLAYER, 0.0, 0.0, 0.0], 0.0), None);
        // After a swap, the ship that lost its voice cannot take it back.
        assert_eq!(quietest_below(&[PLAYER, 0.6, 0.5, 0.7], 0.4), None);
    }
}
