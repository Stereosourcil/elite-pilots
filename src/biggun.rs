//! v1.38.22 (Stereosourcil, 24/12: "si le vaisseau a le gros calibre, qu'il concentre ses tirs seulement sur la cible la
//! plus grosse"): an allied AI ship with a working 180 mm gun targets the biggest live enemy (part count, Creature
//! +0x1330) instead of the nearest one. With an enemy close by it defends itself: nearest enemy (target.rs NEAR_ENTER).
//! v1.38.56 (Stereosourcil, 28/12: "je veux que les allies possedant le calibre 180mm focus aggressivement les ennemis
//! comptant au moins 4 ak 100. Car ces derniers sont dangereux pour les vaisseaux leger"): an enemy with that many
//! working AK-100 comes before any other, a near one included, until AK100_LEFT of them are left or it is gone.
//! Replaces v1.16.0's BIGGUN, which held the big guns' fire while the ship's target was small.
//!
//! AiWeaponController (0x14007a8d0) aims every gun of a ship at one target, the ship's target link (Creature +0xaf8,
//! node at +0xb00), so the ship's other guns follow. The link is set by target.rs. Run from the steering hook on every
//! tick (earlier in the same AiShipTick than the weapon controller), also when no steering rule pushes the ship.
//! The big gun calibre key is foes.rs's `heavy_calibre_key` (25 = MDL_CANNON_180_2, read from the stats record +0x144).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Mutex;

use super::*;

static ENABLED: AtomicBool = AtomicBool::new(true);
const OFF_PARTS: usize = 0x1330;
const MAX_PARTS: usize = 8192;

/// Calibre key of the AK-100 (MDL_CANNON_100_2).
const AK100_KEY: i32 = 15;
/// Working AK-100 that make an enemy the first target (0 = off).
static AK100_MIN: AtomicU32 = AtomicU32::new(4);
/// With fewer than this left it is a target like the others again.
const AK100_LEFT: u32 = 2;
/// Not seen for this long (s): forgotten.
const AK100_FORGET: f64 = 5.0;
/// enemy -> last time it was a first target
static AK100: Mutex<Option<HashMap<usize, f64>>> = Mutex::new(None);

pub fn configure(on: bool, ak100_min: u32) {
    ENABLED.store(on, Ordering::Relaxed);
    AK100_MIN.store(ak100_min, Ordering::Relaxed);
}

/// Working guns of `ship` with the calibre key `key`.
pub(crate) unsafe fn working(ship: usize, key: i32) -> u32 {
    let mut n = 0;
    for group in OFF_GUN_GROUPS {
        let (begin, end) = (read::<usize>(ship + group), read::<usize>(ship + group + 8));
        if !plausible(begin) || end <= begin || (end - begin) % LINK_SIZE != 0 || (end - begin) / LINK_SIZE > MAX_GUNS {
            continue;
        }
        for link in (begin..end).step_by(LINK_SIZE) {
            let gun: usize = read(link + OFF_LINK_TARGET);
            n += u32::from(
                plausible(gun)
                    && read::<usize>(gun + OFF_NODE_OWNER_PART) == ship
                    && read::<i32>(gun + OFF_STATE) != 0
                    && foes::calibre(gun) == Some(key),
            );
        }
    }
    n
}

/// Whether an enemy with `guns` working AK-100 is a first target; `last`: when it last was one.
fn first(guns: u32, min: u32, last: Option<f64>, now: f64) -> bool {
    let was = last.is_some_and(|t| now >= t && now - t < AK100_FORGET);
    min > 0 && (guns >= min || (was && guns >= AK100_LEFT))
}

/// `enemy`'s working AK-100 if it comes before the other targets.
pub unsafe fn ak100(enemy: usize, now: f64) -> Option<u32> {
    let guns = working(enemy, AK100_KEY);
    let mut g = AK100.try_lock().ok()?;
    let m = g.get_or_insert_with(HashMap::new);
    if !first(guns, AK100_MIN.load(Ordering::Relaxed), m.get(&enemy).copied(), now) {
        m.remove(&enemy);
        return None;
    }
    if m.len() > 64 {
        m.clear();
    }
    m.insert(enemy, now);
    Some(guns)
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
    enabled() && key > 0 && working(ship, key) > 0 && !crate::steer::brawl::picks(ship)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn four_ak100_first() {
        assert!(first(4, 4, None, 10.0) && !first(3, 4, None, 10.0));
        // once a first target, until one gun is left; not after a new battle or a long gap
        assert!(first(2, 4, Some(9.9), 10.0) && !first(1, 4, Some(9.9), 10.0));
        assert!(!first(3, 4, Some(50.0), 10.0) && !first(3, 4, Some(1.0), 10.0));
        assert!(!first(8, 0, None, 10.0));
    }
}
