//! Artillerie: fights from `artillery_reach_factor` x its weapon reach (up to `artillery_max_distance`, further when
//! careful), stays out of every enemy's reach, always dodges and may always fall back.

use std::sync::atomic::AtomicU32;

use super::*;

pub(crate) static ARTILLERY_FACTOR: AtomicU32 = AtomicU32::new(0);
pub(crate) static ARTILLERY_MAX: AtomicU32 = AtomicU32::new(0);

pub(crate) static ARTILLERY: Profile = Profile {
    id: PROFILE_ARTILLERY,
    name: "artillerie",
    button: "Artillerie",
    aliases: &["artillerie", "artillery"],
    fallback_sprite: b"order_bombing_on\0",
    keeps_away: true,
    dodges: || true,
    may_retreat: || true,
    goes_close: false,
    holds_range: true,
    brawls: false,
    standoff,
};

fn standoff(reach: f32, _stock: f32, care: f32, retreat: bool) -> Option<f32> {
    if retreat {
        return Some(fall_back_standoff());
    }
    // careful, but still inside its own firing distance
    let max = fload(&ARTILLERY_MAX);
    Some((reach * fload(&ARTILLERY_FACTOR) * care).min(reach * FIRING_SHARE).min(max))
}
