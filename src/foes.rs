//! v1.15.0: what an enemy ship carries, for the close manoeuvres (UNDER / OVER, lib.rs 47.). Read only.
//!
//! - Its guns' calibre key: each gun part's stats index (`Body::part_index` +0x188) picks a record in the game's part
//!   stats list (begin 0x143a33bf0, end 0x143a33bf8); the record's `caliber` (+0x144) is the key FireShell dispatches on
//!   (5, 10, 15, 20, 25, 30, 40). hf_ally's ally_ammo.rs reads the same field (37 / 57 mm = 5 / 10, 100 mm = 15...).
//!   Stereosourcil (12/12): an enemy with 180 mm guns (key `heavy_calibre_key`, 25 by default) is kept at a distance and
//!   never approached (no UNDER / OVER on it or near it).
//! - How much of its top is armour: the parts (`Creature::parts` +0x1330) are binned in columns of COLUMN units by
//!   their master-relative position (+0x964 x, +0x968 y, saved at creation, the ship's own frame); in each column the
//!   highest part (smallest y, y grows downward as on screen) is what a shot from above meets first. The share of
//!   columns whose highest part is an armour plate (OID "MDL_ARMOR*", missiles.rs) is the top cover. Stereosourcil (12/12):
//!   OVER only above an enemy whose top is not armoured. The bottom cover is logged too, to check the y direction.

use std::collections::HashMap;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::Mutex;

use super::*;

const OFF_PARTS: usize = 0x1330;
const PART_LINK_STRIDE: usize = 0x18;
const PART_LINK_TARGET: usize = 0x8;
/// Part: master-relative position (f32 x, y), as fss.rs PART_POS.
const PART_POS: usize = 0x964;
/// Part: index into the game's part stats list (i32, `Body::part_index`).
const PART_STATS: usize = 0x188;
/// Part stats record: calibre key (i32, `PartStats::caliber`).
const STAT_CAL: usize = 0x144;
const STAT_LIST_BASE: usize = 0x1_43a3_3bf0;
const STAT_LIST_END: usize = 0x1_43a3_3bf8;
/// Part OID (MSVC std::string), as missiles.rs OFF_OID.
const OFF_OID: usize = 0x190;
/// Column width for the top cover (units of the ship's own frame).
const COLUMN: f32 = 10.0;
/// An enemy is read again after this long (s): plates and guns get shot off.
const REREAD: f64 = 5.0;
const MAX_PARTS: usize = 4096;
const MAX_SHIPS: usize = 64;

/// Calibre key of the guns that make an enemy "heavy" (kept at a distance); 0 = off.
static HEAVY_KEY: AtomicI32 = AtomicI32::new(25);

pub fn configure(heavy_key: i32) {
    HEAVY_KEY.store(heavy_key, Ordering::Relaxed);
}

/// v1.16.0: the 180 mm calibre key, also used for the allies' own big guns (biggun.rs).
pub fn heavy_key() -> i32 {
    HEAVY_KEY.load(Ordering::Relaxed)
}

#[derive(Clone, Copy)]
pub struct Info {
    /// It carries guns of the heavy calibre key.
    pub heavy: bool,
    /// Share (0..1) of its columns whose highest part is armour; NaN when unread.
    pub top_cover: f32,
    /// v1.33.0: it carries a rocket launcher (gun OID ROCKET_PREFIX), and only rocket launchers.
    pub rockets: bool,
    pub rockets_only: bool,
    /// v1.38.8: every gun it carries is of the smallest calibre key (LIGHT_KEY), at least one gun.
    pub light_only: bool,
}

/// v1.38.8 (Stereosourcil, 19/12: "l'allié devrait ignorer les cibles ne possédant que le calibre 37mm"): the smallest
/// calibre key (5, MDL_CANNON_30_6 in the logs).
pub(crate) const LIGHT_KEY: i32 = 5;

/// v1.33.0 (Stereosourcil, 17/12 18:05 log: "E3 a lancé des roquettes, A2 avait LARGEMENT le temps de réagir"): the
/// RSZO 220 launchers (MDL_RSZO_220, ammo ITEM_AMMO_220MM, muzzle speed 150 u/s in the game's ammo table).
const ROCKET_PREFIX: &str = "MDL_RSZO";

/// Per enemy: (read at, info, what was logged: heavy, top cover in %).
static CACHE: Mutex<Option<HashMap<usize, (f64, Info, Option<(bool, i32)>)>>> = Mutex::new(None);

unsafe fn oid(part: usize) -> String {
    let s = part + OFF_OID;
    let len = read::<u64>(s + 0x10) as usize;
    let cap = read::<u64>(s + 0x18) as usize;
    if len == 0 || len > 64 {
        return String::new();
    }
    let data = if cap > 15 { read::<usize>(s) } else { s };
    if !plausible(data & !7) {
        return String::new();
    }
    (0..len).map(|i| read::<u8>(data + i) as char).collect()
}

pub(crate) unsafe fn calibre(part: usize) -> Option<i32> {
    let idx = read::<i32>(part + PART_STATS);
    let (base, end) = (read::<usize>(STAT_LIST_BASE), read::<usize>(STAT_LIST_END));
    if idx < 0 || !plausible(base) || end < base || idx as usize >= (end - base) / 8 {
        return None;
    }
    let record = read::<usize>(base + idx as usize * 8);
    plausible(record).then(|| read::<i32>(record + STAT_CAL))
}

/// The calibre keys of the ship's guns (both gun groups, as lib.rs guns_ready), the first gun's OID, and how many
/// guns are rocket launchers out of how many.
pub(crate) unsafe fn guns(ship: usize) -> (Vec<i32>, String, u32, u32) {
    let mut keys: Vec<i32> = Vec::new();
    let mut first = String::new();
    let (mut rockets, mut total) = (0u32, 0u32);
    for group in OFF_GUN_GROUPS {
        let (begin, end) = (read::<usize>(ship + group), read::<usize>(ship + group + 8));
        if !plausible(begin) || end <= begin || (end - begin) % LINK_SIZE != 0 || (end - begin) / LINK_SIZE > MAX_GUNS {
            continue;
        }
        for link in (begin..end).step_by(LINK_SIZE) {
            let gun: usize = read(link + OFF_LINK_TARGET);
            if !plausible(gun) || read::<usize>(gun + OFF_NODE_OWNER_PART) != ship {
                continue;
            }
            total += 1;
            if oid(gun).starts_with(ROCKET_PREFIX) {
                rockets += 1;
            }
            if let Some(k) = calibre(gun) {
                if !keys.contains(&k) {
                    keys.push(k);
                }
                if first.is_empty() {
                    first = oid(gun);
                }
            }
        }
    }
    keys.sort();
    (keys, first, rockets, total)
}

/// (plates, columns, top cover, bottom cover).
unsafe fn cover(ship: usize) -> (u32, usize, f32, f32) {
    let (begin, end) = (read::<usize>(ship + OFF_PARTS), read::<usize>(ship + OFF_PARTS + 8));
    if !plausible(begin) || end < begin || (end - begin) / PART_LINK_STRIDE > MAX_PARTS {
        return (0, 0, f32::NAN, f32::NAN);
    }
    // per column: (highest y, armour), (lowest y, armour)
    let mut cols: HashMap<i32, ((f32, bool), (f32, bool))> = HashMap::new();
    let mut plates = 0;
    for link in (begin..end).step_by(PART_LINK_STRIDE) {
        let part = read::<usize>(link + PART_LINK_TARGET);
        if !plausible(part) {
            continue;
        }
        let (x, y) = (read::<f32>(part + PART_POS), read::<f32>(part + PART_POS + 4));
        if !x.is_finite() || !y.is_finite() || x.abs() > 1.0e5 || y.abs() > 1.0e5 {
            continue;
        }
        let armour = missiles::is_armor(part);
        if armour {
            plates += 1;
        }
        let c = (x / COLUMN).floor() as i32;
        let e = cols.entry(c).or_insert(((y, armour), (y, armour)));
        if y < e.0 .0 {
            e.0 = (y, armour);
        }
        if y > e.1 .0 {
            e.1 = (y, armour);
        }
    }
    if cols.is_empty() {
        return (plates, 0, f32::NAN, f32::NAN);
    }
    let n = cols.len() as f32;
    let top = cols.values().filter(|c| c.0 .1).count() as f32 / n;
    let bottom = cols.values().filter(|c| c.1 .1).count() as f32 / n;
    (plates, cols.len(), top, bottom)
}

/// What `ship` (an enemy) carries; read again every REREAD seconds; a change is logged (TOPARMOR / CALIBRE).
pub unsafe fn info(ship: usize, now: f64) -> Info {
    let unread = Info { heavy: false, top_cover: f32::NAN, rockets: false, rockets_only: false, light_only: false };
    let Ok(mut g) = CACHE.try_lock() else { return unread };
    let m = g.get_or_insert_with(HashMap::new);
    if let Some(&(t, i, _)) = m.get(&ship) {
        if now >= t && now - t < REREAD {
            return i;
        }
    }
    if m.len() > MAX_SHIPS && !m.contains_key(&ship) {
        m.retain(|_, e| (now - e.0).abs() < 60.0);
    }
    let heavy_key = HEAVY_KEY.load(Ordering::Relaxed);
    let (keys, first, rockets, total) = guns(ship);
    let (plates, ncols, top, bottom) = cover(ship);
    let i = Info {
        heavy: heavy_key > 0 && keys.contains(&heavy_key),
        top_cover: top,
        rockets: rockets > 0,
        rockets_only: rockets > 0 && rockets == total,
        light_only: !keys.is_empty() && keys.iter().all(|&k| k <= LIGHT_KEY),
    };
    let shown = (i.heavy, if top.is_finite() { (top * 100.0).round() as i32 } else { -1 });
    let before = m.get(&ship).and_then(|e| e.2);
    if before.map_or(true, |b| b.0 != shown.0) {
        log::info!(
            "hf_elite_pilots: CALIBRE enemy {ship:#x} | gun calibre keys {keys:?} (first gun {first}) | heavy (key {heavy_key}) {} | rocket launchers {rockets} of {total}",
            if i.heavy { "yes: kept at a distance, no UNDER / OVER" } else { "no" }
        );
    }
    if before.map_or(true, |b| (b.1 - shown.1).abs() >= 10) {
        log::info!(
            "hf_elite_pilots: TOPARMOR enemy {ship:#x} | plates {plates} | columns {ncols} | top armour {:.0} % (bottom {:.0} %)",
            top * 100.0,
            bottom * 100.0
        );
    }
    m.insert(ship, (now, i, Some(shown)));
    i
}
