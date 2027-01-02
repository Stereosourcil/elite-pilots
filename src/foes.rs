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
/// Column width (units of the ship's own frame), and the size of one square of the editor's grid in them.
const COLUMN: f32 = 2.0;
const GRID: f32 = 3.57;
/// Plates one behind the other that count, at most.
const DEPTH: u32 = 2;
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
    /// It carries guns of the heavy calibre key and fires proximity shells (see `kept_off`).
    pub heavy: bool,
    /// Share (0..1) of its columns whose highest part is armour; NaN when unread.
    pub top_cover: f32,
    /// v1.38.80: the same for the lowest part. Both are means over the last reads: the positions tilt with the ship, one
    /// read of a Gladiator's armoured roof gives 12 to 67 %.
    pub bottom_cover: f32,
    /// v1.38.81: the same from each of SIDES (weakside.rs).
    pub sides: [f32; 8],
    /// v1.33.0: it carries a rocket launcher (gun OID ROCKET_PREFIX), and only rocket launchers.
    pub rockets: bool,
    pub rockets_only: bool,
    /// v1.38.8: every gun it carries is of the smallest calibre key (LIGHT_KEY), at least one gun.
    pub light_only: bool,
    /// v1.38.73: every gun it carries is a 37 or 57 mm, at least one gun.
    pub small_only: bool,
}

/// v1.38.8 (Stereosourcil, 19/12: "l'allié devrait ignorer les cibles ne possédant que le calibre 37mm"): the smallest
/// calibre key (5, MDL_CANNON_30_6 in the logs).
pub(crate) const LIGHT_KEY: i32 = 5;
/// v1.38.73: the 57 mm.
const SMALL_KEY: i32 = 10;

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

/// v1.38.67: a gun's calibre key, rounds in a full magazine and seconds to fill it (stats +0x144, +0x148, +0x14c).
pub(crate) unsafe fn gun_stats(part: usize) -> Option<(i32, f32, f32)> {
    let idx = read::<i32>(part + PART_STATS);
    let (base, end) = (read::<usize>(STAT_LIST_BASE), read::<usize>(STAT_LIST_END));
    if idx < 0 || !plausible(base) || end < base || idx as usize >= (end - base) / 8 {
        return None;
    }
    let record = read::<usize>(base + idx as usize * 8);
    if !plausible(record) {
        return None;
    }
    let (full, time) = (read::<i32>(record + STAT_CAL + 4), read::<f32>(record + STAT_CAL + 8));
    ((0..=1000).contains(&full) && time.is_finite() && (0.0..1000.0).contains(&time)).then(|| (read::<i32>(record + STAT_CAL), full as f32, time))
}

/// v1.38.83: the part's record has firing sectors (the game's own-hull check, enemy_guns.rs own_hull_blocks).
pub(crate) unsafe fn has_sectors(part: usize) -> bool {
    let idx = read::<i32>(part + PART_STATS);
    let (base, end) = (read::<usize>(STAT_LIST_BASE), read::<usize>(STAT_LIST_END));
    if idx < 0 || !plausible(base) || end < base || idx as usize >= (end - base) / 8 {
        return false;
    }
    let record = read::<usize>(base + idx as usize * 8);
    plausible(record) && read::<i32>(record + 0x128) != 0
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

/// v1.38.81: the eight sides a ship is seen from (unit vectors from it, y down); 2 = from below, 6 = from above.
const D: f32 = std::f32::consts::FRAC_1_SQRT_2;
pub(crate) const SIDES: [(f32, f32); 8] = [(1.0, 0.0), (D, D), (0.0, 1.0), (-D, D), (-1.0, 0.0), (-D, -D), (0.0, -1.0), (D, -D)];
const BELOW: usize = 2;
const ABOVE: usize = 6;

/// A part as seen from outside: position, half its size, armour plate.
type Seen = (f32, f32, f32, bool);

/// Half the size of a part, from the squares in its OID ("MDL_ARMOR2X1_01"), 2 x 2 without them. None: legs and
/// antennas, which stop nothing and hide the armour behind them.
fn half_size(oid: &str) -> Option<f32> {
    if oid.contains("_LEG") || oid.contains("_ANTENNA") {
        return None;
    }
    let b = oid.as_bytes();
    let squares = (1..b.len().saturating_sub(1)).find(|&i| b[i] == b'X' && b[i - 1].is_ascii_digit() && b[i + 1].is_ascii_digit());
    let n = squares.map_or(4.0, |i| ((b[i - 1] - b'0') as f32 * (b[i + 1] - b'0') as f32).max(1.0));
    Some(0.5 * GRID * n.sqrt())
}

/// What a shell coming from the side `u` meets before the middle of the ship: armour plates a column (DEPTH at most in
/// each), 0 = bare to 1 = one plate everywhere or more; and the columns. v1.38.89 (Stereosourcil, 01/01: "au dessus du
/// nimrod car il y a peu d'armure au dessus"; it read 66 % above and 16 % under): the real width of the parts instead of
/// their centres in columns of 10, the legs left out, and two rows of plates count more than one.
fn armour_seen(parts: &[Seen], (ux, uy): (f32, f32)) -> (f32, usize) {
    let out = |p: &Seen| p.0 * ux + p.1 * uy;
    let mut far: Vec<f32> = parts.iter().map(out).collect();
    if far.is_empty() {
        return (f32::NAN, 0);
    }
    far.sort_by(f32::total_cmp);
    let middle = far[far.len() / 2];
    let mut cols: HashMap<i32, u32> = HashMap::new();
    for p in parts {
        let c = p.0 * uy - p.1 * ux;
        let plate = (p.3 && out(p) >= middle) as u32;
        let first = ((c - p.2) / COLUMN - 0.5).ceil() as i32;
        let last = ((c + p.2) / COLUMN - 0.5).floor() as i32;
        for k in first..=last.min(first + 64) {
            *cols.entry(k).or_insert(0) += plate;
        }
    }
    if cols.is_empty() {
        return (f32::NAN, 0);
    }
    let met: u32 = cols.values().map(|&n| n.min(DEPTH)).sum();
    ((met as f32 / cols.len() as f32).min(1.0), cols.len())
}

/// (plates, columns from above, armour share of each of SIDES).
unsafe fn cover(ship: usize) -> (u32, usize, [f32; 8]) {
    let (begin, end) = (read::<usize>(ship + OFF_PARTS), read::<usize>(ship + OFF_PARTS + 8));
    if !plausible(begin) || end < begin || (end - begin) / PART_LINK_STRIDE > MAX_PARTS {
        return (0, 0, [f32::NAN; 8]);
    }
    let mut parts: Vec<Seen> = Vec::new();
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
        plates += armour as u32;
        if let Some(half) = half_size(&oid(part)) {
            parts.push((x, y, half, armour));
        }
    }
    (plates, armour_seen(&parts, SIDES[ABOVE]).1, SIDES.map(|u| armour_seen(&parts, u).0))
}

/// v1.38.80: ship -> its last (read at, plates, armour share of each side).
static COVERS: Mutex<Option<HashMap<usize, Vec<(f64, u32, [f32; 8])>>>> = Mutex::new(None);
const COVER_READS: usize = 6;
/// More plates lost than this since a read: it no longer counts.
const PLATES_LOST: u32 = 1;

fn mean_cover(ship: usize, now: f64, plates: u32, sides: [f32; 8]) -> [f32; 8] {
    let Ok(mut g) = COVERS.try_lock() else { return sides };
    let m = g.get_or_insert_with(HashMap::new);
    if m.len() > MAX_SHIPS && !m.contains_key(&ship) {
        m.clear();
    }
    let v = m.entry(ship).or_default();
    // not read for a while, or the clock went back: another ship
    v.retain(|r| now >= r.0 && now - r.0 < (COVER_READS as f64 + 1.0) * REREAD && r.1.abs_diff(plates) <= PLATES_LOST);
    if sides.iter().any(|s| !s.is_finite()) {
        return sides;
    }
    if v.len() >= COVER_READS {
        v.remove(0);
    }
    v.push((now, plates, sides));
    let n = v.len() as f32;
    std::array::from_fn(|i| v.iter().map(|r| r.2[i]).sum::<f32>() / n)
}

/// v1.38.74 (Stereosourcil, 31/12: "il faudrait qu'il l'écarte que s'il a des proximity fuse. Un obus de gros calibre normal
/// n'est pas difficile à éviter"): an enemy is kept at a distance for its 180 mm guns only with proximity shells.
fn kept_off(keys: &[i32], heavy_key: i32, proximity: bool) -> bool {
    heavy_key > 0 && keys.contains(&heavy_key) && proximity
}

/// What `ship` (an enemy) carries; read again every REREAD seconds; a change is logged (TOPARMOR / CALIBRE).
pub unsafe fn info(ship: usize, now: f64) -> Info {
    let unread = Info { heavy: false, top_cover: f32::NAN, bottom_cover: f32::NAN, sides: [f32::NAN; 8], rockets: false, rockets_only: false, light_only: false, small_only: false };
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
    let (plates, ncols, seen) = cover(ship);
    let (top, bottom) = (seen[ABOVE], seen[BELOW]);
    let sides = mean_cover(ship, now, plates, seen);
    let i = Info {
        heavy: kept_off(&keys, heavy_key, read::<u8>(ship + 0xc7d) != 0),
        top_cover: sides[ABOVE],
        bottom_cover: sides[BELOW],
        sides,
        rockets: rockets > 0,
        rockets_only: rockets > 0 && rockets == total,
        light_only: !keys.is_empty() && keys.iter().all(|&k| k <= LIGHT_KEY),
        small_only: !keys.is_empty() && rockets == 0 && keys.iter().all(|&k| k <= SMALL_KEY),
    };
    let shown = (i.heavy, if top.is_finite() { (top * 100.0).round() as i32 } else { -1 });
    let before = m.get(&ship).and_then(|e| e.2);
    if before.map_or(true, |b| b.0 != shown.0) {
        log::info!(
            "hf_elite_pilots: CALIBRE enemy {ship:#x} | gun calibre keys {keys:?} (first gun {first}) | 180 mm (key {heavy_key}) with proximity shells {} | rocket launchers {rockets} of {total} | special shell {}",
            if i.heavy { "yes: kept at a distance, no UNDER / OVER" } else { "no" },
            match (read::<u8>(ship + 0xc7c) != 0, read::<u8>(ship + 0xc7d) != 0) {
                (false, false) => "none",
                (true, false) => "armour piercing",
                (false, true) => "proximity",
                (true, true) => "both",
            }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cover_is_a_mean() {
        assert_eq!(mean_cover(0x77, 10.0, 18, [0.1; 8]), [0.1; 8]);
        assert!((mean_cover(0x77, 15.0, 17, [0.7; 8])[3] - 0.4).abs() < 1.0e-6);
        // plates shot off: the old reads are dropped; another battle too
        assert_eq!(mean_cover(0x77, 20.0, 14, [0.2; 8]), [0.2; 8]);
        assert_eq!(mean_cover(0x77, 2.0, 14, [0.3; 8]), [0.3; 8]);
    }

    #[test]
    fn armour_from_each_side() {
        // a roof and a right flank in armour (y down)
        let part = |x: f32, y: f32, oid: &str| (x, y, half_size(oid).unwrap(), oid.contains("ARMOR"));
        let mut parts = vec![part(0.0, 0.0, "MDL_COMBRIDGE_01"), part(-7.1, 0.0, "MDL_FUEL_01"), part(7.1, 0.0, "MDL_FERMA2X2_01"), part(0.0, 7.1, "MDL_FUEL_01")];
        for i in 0..6 {
            let c = -8.9 + 3.57 * i as f32;
            parts.push(part(c, -5.4, "MDL_ARMOR1X1_03"));
            parts.push(part(12.5, c, "MDL_ARMOR1X1_01"));
        }
        let all = |parts: &[Seen]| SIDES.map(|u| armour_seen(parts, u).0);
        let seen = all(&parts);
        assert!(seen[ABOVE] > 0.8 && seen[0] > 0.8 && seen[BELOW] < 0.45 && seen[4] < 0.45, "{seen:?}");
        // one row below; then a second one behind it: each column counts its plates, 1 at most in all
        let hull = [(0.0, 0.0), (-7.1, 0.0), (7.1, 0.0), (0.0, -7.1), (-7.1, -7.1), (7.1, -7.1)];
        let mut parts: Vec<Seen> = hull.iter().map(|&(x, y)| part(x, y, "MDL_FUEL_01")).collect();
        assert_eq!(all(&parts)[BELOW], 0.0);
        let row = |y: f32| (0..6).map(move |i| part(-8.9 + 3.57 * i as f32, y, "MDL_ARMOR1X1_01"));
        parts.extend(row(5.4));
        assert!(all(&parts)[BELOW] > 0.8 && all(&parts)[ABOVE] == 0.0);
        // legs hide nothing, a long plate covers more
        assert!(half_size("MDL_LEG_02").is_none() && half_size("MDL_ANTENNA_01").is_none());
        assert!(half_size("MDL_ARMOR2X1_01").unwrap() > half_size("MDL_ARMOR1X1_01").unwrap());
        assert_eq!(half_size("MDL_CANNON_180_2"), half_size("MDL_FERMA2X2_01"));
    }

    #[test]
    fn only_proximity_180_kept_off() {
        assert!(kept_off(&[5, 25], 25, true));
        assert!(!kept_off(&[5, 25], 25, false)); // plain or armour piercing shells
        assert!(!kept_off(&[20], 25, true)); // 130 mm
        assert!(!kept_off(&[25], 0, true)); // off
    }
}
