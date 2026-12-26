//! v1.38.22 (Stereosourcil, 24/12: "si le vaisseau a le gros calibre, qu'il concentre ses tirs seulement sur la cible la
//! plus grosse"): an allied AI ship with a working 180 mm gun targets the biggest live enemy (part count, Creature
//! +0x1330) instead of the nearest one. With an enemy close by it defends itself: nearest enemy (target.rs NEAR_ENTER).
//! Replaces v1.16.0's BIGGUN, which held the big guns' fire while the ship's target was small.
//!
//! AiWeaponController (0x14007a8d0) aims every gun of a ship at one target, the ship's target link (Creature +0xaf8,
//! node at +0xb00), so the ship's other guns follow. The link is set by target.rs. Run from the steering hook on every
//! tick (earlier in the same AiShipTick than the weapon controller), also when no steering rule pushes the ship.
//! The big gun calibre key is foes.rs's `heavy_calibre_key` (25 = MDL_CANNON_180_2, read from the stats record +0x144).

use std::sync::atomic::{AtomicBool, Ordering};

use super::*;

static ENABLED: AtomicBool = AtomicBool::new(true);
const OFF_PARTS: usize = 0x1330;
const MAX_PARTS: usize = 8192;

pub fn configure(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// The ship's current part count.
pub unsafe fn parts(ship: usize) -> usize {
    let (b, e) = (read::<usize>(ship + OFF_PARTS), read::<usize>(ship + OFF_PARTS + 8));
    if !plausible(b) || e < b || (e - b) % LINK_SIZE != 0 {
        return 0;
    }
    ((e - b) / LINK_SIZE).min(MAX_PARTS)
}

/// The rule is on and the ship has a working gun of the big calibre key: its target is chosen here.
pub unsafe fn chooses(ship: usize) -> bool {
    let key = foes::heavy_key();
    if !enabled() || key <= 0 {
        return false;
    }
    for group in OFF_GUN_GROUPS {
        let (begin, end) = (read::<usize>(ship + group), read::<usize>(ship + group + 8));
        if !plausible(begin) || end <= begin || (end - begin) % LINK_SIZE != 0 || (end - begin) / LINK_SIZE > MAX_GUNS {
            continue;
        }
        for link in (begin..end).step_by(LINK_SIZE) {
            let gun: usize = read(link + OFF_LINK_TARGET);
            if plausible(gun)
                && read::<usize>(gun + OFF_NODE_OWNER_PART) == ship
                && read::<i32>(gun + OFF_STATE) != 0
                && foes::calibre(gun) == Some(key)
            {
                return true;
            }
        }
    }
    false
}

/// Called on each steering tick of an allied AI ship.
pub unsafe fn tick(ship: usize, now: f64) {
    if leave::leaving(ship) || !chooses(ship) {
        return;
    }
    let mut enemies: Vec<usize> = Vec::new();
    let (begin, end) = (read::<usize>(CREATURES_BEGIN), read::<usize>(CREATURES_END));
    if plausible(begin) && end > begin {
        for slot in (begin..end).step_by(0x18).take(MAX_CREATURES) {
            let e: usize = read(slot + 8);
            if live_ship(e) && read::<f32>(e + OFF_SIDE) < 0.0 {
                enemies.push(e);
            }
        }
    }
    let (sx, sy) = (read::<f32>(ship + OFF_POS_X), read::<f32>(ship + OFF_POS_Y));
    if let Some(line) = target::choose(ship, sx, sy, &enemies, now, true) {
        if DEBUG_LOG.load(Ordering::Relaxed) {
            log::info!("hf_elite_pilots: {line}");
        }
    }
}
