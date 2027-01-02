//! Standard: the stock distance (raised to `standard_min_standoff` when set), the dodges and the fall-back when
//! `standard_dodge` / `standard_retreat` are on.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use super::*;

pub(crate) static STANDARD_RETREAT: AtomicBool = AtomicBool::new(true);
pub(crate) static STANDARD_DODGE: AtomicBool = AtomicBool::new(true);
/// standard_min_standoff (f32 bits), 0 = off.
pub(crate) static STANDARD_MIN_STANDOFF: AtomicU32 = AtomicU32::new(0);

pub(crate) static STANDARD: Profile = Profile {
    id: PROFILE_STANDARD,
    name: "standard",
    button: "Standard",
    aliases: &["standard"],
    fallback_sprite: b"order_unset\0",
    keeps_away: false,
    dodges: || STANDARD_DODGE.load(Ordering::Relaxed),
    may_retreat: || STANDARD_RETREAT.load(Ordering::Relaxed),
    goes_close: true,
    holds_range: false,
    brawls: false,
    standoff,
};

fn standoff(reach: f32, stock: f32, _care: f32, retreat: bool) -> Option<f32> {
    if retreat {
        return Some(fall_back_standoff());
    }
    // stock distance outside a fall-back, raised to standard_min_standoff when set (v1.25.0)
    let min = fload(&STANDARD_MIN_STANDOFF).min(reach * FIRING_SHARE);
    (min > 0.0 && stock.is_finite() && min > stock).then_some(min)
}
