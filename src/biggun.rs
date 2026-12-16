//! v1.16.0 (Stereosourcil): an allied AI ship's 180 mm guns fire only at the biggest enemies.
//!
//! AiWeaponController (0x14007a8d0) aims every gun of a ship at one target, the ship's target link (Creature +0xaf8,
//! node at +0xb00, chosen by AiShip_ChooseTarget and by hf_ally's focus / prize rules, which are not touched). So the
//! target itself is left alone; only the big guns hold their fire, the others shoot as usual.
//!
//! Held like firecontrol.rs holds a gun: Part_Tick (0x140054fb0) fires a gun again only once its rate timer (gun
//! +0x86c, f32 s, counted down with game time) is back to 0; while the target is small, it is kept at HOLD seconds
//! from the steering hook (earlier in the same AiShipTick than the weapon controller). Nothing is hooked.
//!
//! "Big": the target has at least `big_gun_min_share` of the part count (Creature +0x1330 part list) of the biggest
//! live enemy. When only small enemies are left, the biggest of them qualifies, so the guns are never idle for good.
//! The big gun calibre key is foes.rs's `heavy_calibre_key` (25 = MDL_CANNON_180_2, read from the stats record +0x144).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Mutex;

use super::*;

static ENABLED: AtomicBool = AtomicBool::new(true);
static MIN_SHARE: AtomicU32 = AtomicU32::new(0x3f33_3333); // 0.7
const OFF_RATE_TIMER: usize = 0x86c;
const HOLD: f32 = 0.3;
const OFF_PARTS: usize = 0x1330;
const MAX_PARTS: usize = 8192;
/// The biggest enemy's part count is counted again after this long (s).
const RECOUNT: f64 = 1.0;
/// (clock of the count, biggest live enemy's part count)
static BIGGEST: Mutex<(f64, usize)> = Mutex::new((f64::NEG_INFINITY, 0));
/// Per ship: (held, target) last logged.
static LOGGED: Mutex<Option<HashMap<usize, (bool, usize)>>> = Mutex::new(None);

pub fn configure(on: bool, min_share: f32) {
    ENABLED.store(on, Ordering::Relaxed);
    MIN_SHARE.store(min_share.to_bits(), Ordering::Relaxed);
}

pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

unsafe fn parts(ship: usize) -> usize {
    let (b, e) = (read::<usize>(ship + OFF_PARTS), read::<usize>(ship + OFF_PARTS + 8));
    if !plausible(b) || e < b || (e - b) % LINK_SIZE != 0 {
        return 0;
    }
    ((e - b) / LINK_SIZE).min(MAX_PARTS)
}

unsafe fn biggest(now: f64) -> usize {
    let Ok(mut g) = BIGGEST.try_lock() else { return 0 };
    if now >= g.0 && now - g.0 < RECOUNT {
        return g.1;
    }
    let mut most = 0usize;
    let (begin, end) = (read::<usize>(CREATURES_BEGIN), read::<usize>(CREATURES_END));
    if plausible(begin) && end > begin {
        for slot in (begin..end).step_by(0x18).take(MAX_CREATURES) {
            let e: usize = read(slot + 8);
            if live_ship(e) && read::<f32>(e + OFF_SIDE) < 0.0 {
                most = most.max(parts(e));
            }
        }
    }
    *g = (now, most);
    most
}

/// Called on each steering tick of an allied AI ship.
pub unsafe fn tick(ship: usize, now: f64) {
    let key = foes::heavy_key();
    if key <= 0 {
        return;
    }
    // the ship's target: a ship, or a part of one (its owner)
    let node: usize = read(ship + OFF_TARGET);
    let target = if live_ship(node) {
        node
    } else if plausible(node) {
        read::<usize>(node + OFF_NODE_OWNER)
    } else {
        0
    };
    if !live_ship(target) || !(read::<f32>(target + OFF_SIDE) < 0.0) {
        return;
    }
    let (size, most) = (parts(target), biggest(now));
    let held = most > 0 && (size as f32) < most as f32 * fload(&MIN_SHARE);
    let mut guns = 0u32;
    for group in OFF_GUN_GROUPS {
        let (begin, end) = (read::<usize>(ship + group), read::<usize>(ship + group + 8));
        if !plausible(begin) || end <= begin || (end - begin) % LINK_SIZE != 0 || (end - begin) / LINK_SIZE > MAX_GUNS {
            continue;
        }
        for link in (begin..end).step_by(LINK_SIZE) {
            let gun: usize = read(link + OFF_LINK_TARGET);
            if !plausible(gun) || read::<usize>(gun + OFF_NODE_OWNER_PART) != ship || read::<i32>(gun + OFF_STATE) == 0 {
                continue;
            }
            if foes::calibre(gun) != Some(key) {
                continue;
            }
            guns += 1;
            if held {
                let t = read::<f32>(gun + OFF_RATE_TIMER);
                if t.is_finite() && t < HOLD {
                    (gun as *mut u8).add(OFF_RATE_TIMER).cast::<f32>().write_unaligned(HOLD);
                }
            }
        }
    }
    if guns == 0 {
        return;
    }
    if let Ok(mut g) = LOGGED.try_lock() {
        let m = g.get_or_insert_with(HashMap::new);
        if m.len() > 64 && !m.contains_key(&ship) {
            m.clear();
        }
        if m.get(&ship) != Some(&(held, target)) {
            m.insert(ship, (held, target));
            log::info!(
                "hf_elite_pilots: BIGGUN {ship:#x} | {guns} gun(s) key {key} | target {target:#x} {size} parts / biggest enemy {most} | {}",
                if held { "hold (target too small)" } else { "fire" }
            );
        }
    }
}
