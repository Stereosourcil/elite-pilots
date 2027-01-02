//! Behaviour profiles (v1.38.1): one sheet per profile says what sets it apart; every steering rule is shared and
//! reads the sheet instead of asking "is it Artillerie?". A new profile = a new file here, its sheet in `ALL`, and its
//! button picture settings (precombat.rs paints one button state per sheet, in `ALL` order).

mod artillery;
mod brawler;
mod standard;

pub(crate) use artillery::*;
pub(crate) use brawler::*;
pub(crate) use standard::*;

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;

use crate::*;

pub(crate) const PROFILE_STANDARD: u32 = 0;
pub(crate) const PROFILE_ARTILLERY: u32 = 1;
pub(crate) const PROFILE_BRAWLER: u32 = 2;

/// What sets one profile apart from the others.
pub(crate) struct Profile {
    /// Index in `ALL` (the value kept per ship).
    pub(crate) id: u32,
    /// In the log lines.
    pub(crate) name: &'static str,
    /// On the planning screen (picture file log lines).
    pub(crate) button: &'static str,
    /// The `default_profile` values that pick it (lowercase).
    pub(crate) aliases: &'static [&'static str],
    /// The game sprite its button shows when no setting names one (NUL-terminated).
    pub(crate) fallback_sprite: &'static [u8],
    /// Stays out of every enemy's reach and runs every dodge, fall-back or not.
    pub(crate) keeps_away: bool,
    /// Runs the dodges outside a fall-back (`keeps_away` ships always do).
    pub(crate) dodges: fn() -> bool,
    /// May fall back under pressure or low health.
    pub(crate) may_retreat: fn() -> bool,
    /// v1.38.2: goes in close to fight (STRIKE, UNDER / OVER, ISOLATED).
    pub(crate) goes_close: bool,
    /// v1.38.2: holds its `standoff` distance from the nearest enemy with its own push (RANGE).
    pub(crate) holds_range: bool,
    /// v1.38.88: goes into contact with enemies of its calibre or less (steer/brawl.rs), no fall-back on pressure alone.
    pub(crate) brawls: bool,
    /// The stand-off distance from the stock one (`None` = keep stock): weapon reach, stock distance, caution,
    /// falling back.
    pub(crate) standoff: fn(f32, f32, f32, bool) -> Option<f32>,
}

/// Every profile, by id; the planning screen button goes through them in this order.
pub(crate) static ALL: [&Profile; 3] = [&STANDARD, &ARTILLERY, &BRAWLER];

/// Profile of ships nobody chose a profile for.
pub(crate) static DEFAULT_PROFILE: AtomicU32 = AtomicU32::new(PROFILE_STANDARD);
/// Profiles chosen on the planning screen, by ship. The card's ship is the creature that flies in the battle
/// (hf_ally's plane armaments rely on the same identity), and ships persist across battles.
pub(crate) static PROFILES: Mutex<Option<HashMap<usize, u32>>> = Mutex::new(None);

/// The sheet of a profile id (Standard for an unknown one).
pub(crate) fn sheet(profile: u32) -> &'static Profile {
    ALL.get(profile as usize).copied().unwrap_or(&STANDARD)
}

pub(crate) fn profile_name(profile: u32) -> &'static str {
    sheet(profile).name
}

/// The profile a `default_profile` setting names (Standard when none matches).
pub(crate) fn profile_named(text: &str) -> u32 {
    let text = text.trim().to_ascii_lowercase();
    ALL.iter().find(|p| p.aliases.contains(&text.as_str())).map_or(PROFILE_STANDARD, |p| p.id)
}

/// The profile after `profile` on the planning screen button (back to the first after the last).
pub(crate) fn next_profile(profile: u32) -> u32 {
    (profile + 1) % ALL.len() as u32
}

/// The profile of `ship`. Game thread only (the planning screen and the AI tick both run there): `try_lock`
/// never waits, and falls back to the default.
pub(crate) fn profile_of(ship: usize) -> u32 {
    let default = DEFAULT_PROFILE.load(Ordering::Relaxed);
    match PROFILES.try_lock() {
        Ok(guard) => match &*guard {
            Some(map) => map.get(&ship).copied().unwrap_or(default),
            None => default,
        },
        Err(_) => default,
    }
}

pub(crate) fn set_profile(ship: usize, profile: u32) {
    if let Ok(mut guard) = PROFILES.lock() {
        guard.get_or_insert_with(HashMap::new).insert(ship, profile);
    }
}

/// Whether this module looks after `creature`, and with which sheet: `keeps_away` profiles always, the others for
/// their dodges and fall-back when those are on.
pub(crate) unsafe fn managed(creature: usize) -> Option<&'static Profile> {
    if !allied_ai(creature) {
        return None;
    }
    let profile = sheet(profile_of(creature));
    (profile.keeps_away || (profile.may_retreat)() || (profile.dodges)()).then_some(profile)
}

/// The stand-off distance during a fall-back, whatever the profile: as far as `artillery_max_distance`.
pub(crate) fn fall_back_standoff() -> f32 {
    fload(&ARTILLERY_MAX)
}
