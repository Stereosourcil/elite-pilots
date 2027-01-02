//! Bagarreur (v1.38.88, Stereosourcil, 01/01: "ce dernier cherche à se coller aux ennemis ayant un calibre inférieur ou
//! égal pour les éliminer"): Standard, plus steer/brawl.rs. It no longer falls back on pressure alone, only when too
//! damaged.

use super::*;

pub(crate) static BRAWLER: Profile = Profile {
    id: PROFILE_BRAWLER,
    name: "bagarreur",
    button: "Bagarreur",
    aliases: &["bagarreur", "brawler"],
    fallback_sprite: b"order_support_on\0",
    keeps_away: false,
    dodges: || (STANDARD.dodges)(),
    may_retreat: || (STANDARD.may_retreat)(),
    goes_close: true,
    holds_range: false,
    brawls: true,
    standoff: |reach, stock, care, retreat| (STANDARD.standoff)(reach, stock, care, retreat),
};
