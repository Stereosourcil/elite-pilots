//! v1.22.0, Stereosourcil (21:16 log): "il faut que l'allié cible l'ennemi le plus proche". Each allied AI ship's target
//! (Creature +0xaf8 is its target Link, the target itself at +0xb00) is set to the nearest live enemy ship, through
//! the game's own SetLink (0x140194de0, `SetLink(link, target)`, the routine hf_ally uses for its focus and prize
//! rules; first bytes checked at start-up). AiShip_ChooseTarget and hf_ally's hooks are not touched: when they pick
//! another ship, the next tick sets the nearest again. Prize ships (byte +0xc19, hf_ally's spare_prizes) are never
//! chosen. A ship already on an enemy within TARGET_MARGIN of the nearest keeps it (no flicker between two ships at
//! nearly the same distance). Ships leaving the battle are not touched (retreat rules).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

const SET_LINK: usize = 0x1_4019_4de0;
const SET_LINK_PROLOGUE: [u8; 10] = [0x48, 0x89, 0x5c, 0x24, 0x08, 0x57, 0x48, 0x83, 0xec, 0x20];
type SetLinkFn = unsafe extern "C" fn(usize, usize);
/// Creature: target Link (its target pointer at +8, i.e. +0xb00).
const OFF_TARGET_LINK: usize = 0xaf8;
const OFF_TARGET: usize = 0xb00;
/// Creature: threat Link (a missile or an aircraft near the ship; its pointer at +8).
const OFF_THREAT_LINK: usize = 0xb10;
/// Part: owning ship.
const OFF_NODE_OWNER: usize = 0xb8;
/// Creature: prize flag (hf_ally native.rs OFF_PRIZE).
const OFF_PRIZE: usize = 0xc19;
const OFF_POS_X: usize = 0x1840;
const OFF_POS_Y: usize = 0x1844;
/// A current target at most this much farther than the nearest enemy is kept.
const TARGET_MARGIN: f32 = 100.0;

/// v1.38.22 (biggun.rs): a ship with 180 mm guns targets the biggest enemy, but the nearest one once an enemy is within
/// NEAR_ENTER, until none is within NEAR_LEAVE.
const NEAR_ENTER: f32 = 450.0;
const NEAR_LEAVE: f32 = 550.0;
/// It changes to another big enemy only when that one has this many times the parts of its current target.
const BIGGER_RATIO: f32 = 1.15;
/// Ships with 180 mm guns now defending themselves against a near enemy.
static NEAR: Mutex<Option<HashMap<usize, bool>>> = Mutex::new(None);

static ENABLED: AtomicBool = AtomicBool::new(true);
/// v1.38.8 (Stereosourcil, 19/12: "l'allié devrait ignorer les cibles ne possédant que le calibre 37mm"): enemies whose
/// guns are all of the smallest calibre (foes.rs light_only) are skipped while any other enemy is left.
static IGNORE_LIGHT: AtomicBool = AtomicBool::new(true);
/// v1.38.63 (Stereosourcil, 30/12: "Quand un ennemi a un incendie, il ne le prend plus pour cible"): an enemy whose fuel
/// tank burns (leave.rs `fire`) is skipped while another one is left; a target again once its fire is out.
static SKIP_BURNING: AtomicBool = AtomicBool::new(true);
static READY: AtomicBool = AtomicBool::new(false);
/// Per ship: the last target this module set (to log each change once).
static LAST: Mutex<Option<HashMap<usize, usize>>> = Mutex::new(None);

unsafe fn read<T: Copy>(address: usize) -> T {
    (address as *const T).read_unaligned()
}

fn plausible(p: usize) -> bool {
    p >= 0x10000 && p < 0x7fff_ffff_0000 && p % 8 == 0
}

pub fn configure(enabled: bool, ignore_light: bool, skip_burning: bool) {
    SKIP_BURNING.store(skip_burning, Ordering::Relaxed);
    ENABLED.store(enabled, Ordering::Relaxed);
    IGNORE_LIGHT.store(ignore_light, Ordering::Relaxed);
}

/// v1.38.63: `enemy` has a tank fire and the rule is on.
pub unsafe fn burning(enemy: usize) -> bool {
    SKIP_BURNING.load(Ordering::Relaxed) && crate::leave::fire(enemy).0
}

/// The enemies to choose from, given (ship, light guns only, burning): neither if any, else the burning ones with bigger
/// guns (v1.38.94, Stereosourcil: "il mieux vaut continuer de tirer sur un ennemi en flamme que de s'attaquer aux navires
/// ayant seulement le 37mm qui ne represente pas de danger"; 01/01 21:03 log, t 40.88: both allies left the burning
/// 128-part ship for a 37 mm one), else the light ones, not burning first (the battle has to end).
fn candidates(all: &[(usize, bool, bool)]) -> Vec<usize> {
    let pick = |f: &dyn Fn(bool, bool) -> bool| all.iter().filter(|e| f(e.1, e.2)).map(|e| e.0).collect::<Vec<_>>();
    [pick(&|light, fire| !light && !fire), pick(&|light, _| !light), pick(&|_, fire| !fire)]
        .into_iter()
        .find(|v| !v.is_empty())
        .unwrap_or_else(|| all.iter().map(|e| e.0).collect())
}

/// v1.38.93 (Stereosourcil's correction, 01/01 20:39 log, battle 4 +14.8 s: "à cet instant il aurait du savoir qu'il pouvait
/// strike E1": it burned at 356 u, the ally went for another one 1100 u away): the nearest burning enemy within
/// FIRE_NEAR (u) is a target all the same when the others are FIRE_RATIO times further; less of both to keep it.
const FIRE_NEAR: f32 = 600.0;
const FIRE_NEAR_KEEP: f32 = 750.0;
const FIRE_RATIO: f32 = 2.0;
const FIRE_RATIO_KEEP: f32 = 1.5;

/// `fire`, `other`: distance of the burning enemy and of the nearest other target; `on` = it is the target already.
fn burning_close(fire: f32, other: f32, on: bool) -> bool {
    let (near, ratio) = if on { (FIRE_NEAR_KEEP, FIRE_RATIO_KEEP) } else { (FIRE_NEAR, FIRE_RATIO) };
    fire <= near && other >= ratio * fire
}

/// Checks SetLink's first bytes once at start-up (another game version or a patch there: off).
pub unsafe fn check() -> Result<(), String> {
    if !ENABLED.load(Ordering::Relaxed) && !crate::biggun::enabled() && !crate::bombers::enabled() && !crate::missilegun::enabled() {
        return Ok(());
    }
    let found = std::slice::from_raw_parts(SET_LINK as *const u8, SET_LINK_PROLOGUE.len());
    if found != &SET_LINK_PROLOGUE[..] {
        return Err(format!("SetLink {SET_LINK:#x}: unexpected bytes {found:02x?}"));
    }
    READY.store(true, Ordering::Relaxed);
    Ok(())
}

/// SetLink was checked: `set` works.
pub fn ready() -> bool {
    READY.load(Ordering::Relaxed)
}

/// Sets `ship`'s target link (bombers.rs).
pub unsafe fn set(ship: usize, enemy: usize) {
    if ready() && plausible(ship) && plausible(enemy) {
        let set_link: SetLinkFn = std::mem::transmute(SET_LINK);
        set_link(ship + OFF_TARGET_LINK, enemy);
    }
}

/// A prize ship (hf_ally's spare_prizes): never a target.
pub unsafe fn prize(enemy: usize) -> bool {
    read::<u8>(enemy + OFF_PRIZE) != 0
}

/// `ship` targets `enemy` (brawl.rs), unless it already does (itself or one of its parts); true when changed.
pub unsafe fn aim_at(ship: usize, enemy: usize) -> bool {
    if !ready() || !plausible(ship) {
        return false;
    }
    let node: usize = read(ship + OFF_TARGET);
    if node == enemy || (plausible(node) && read::<usize>(node + OFF_NODE_OWNER) == enemy) {
        return false;
    }
    set(ship, enemy);
    true
}

/// Sets `ship`'s threat link (missilegun.rs), 0 = none, as aiShipDriver does each tick (0x140073c8a). Never to a body
/// the game no longer has (v1.38.33: that froze the game).
pub unsafe fn set_threat(ship: usize, body: usize) {
    if ready() && plausible(ship) && (body == 0 || crate::missiles::in_level(body)) {
        let set_link: SetLinkFn = std::mem::transmute(SET_LINK);
        set_link(ship + OFF_THREAT_LINK, body);
    }
}

/// `ship` (an allied AI ship at sx, sy) targets the nearest of `enemies` (live enemy ships), or with `big` (biggun.rs)
/// the one with the most parts unless one is near. Returns a log line when the target was changed.
pub unsafe fn choose(ship: usize, sx: f32, sy: f32, enemies: &[usize], now: f64, big: bool) -> Option<String> {
    if (!big && !ENABLED.load(Ordering::Relaxed)) || !READY.load(Ordering::Relaxed) || !plausible(ship) {
        return None;
    }
    let dist = |e: usize| {
        let (x, y) = (read::<f32>(e + OFF_POS_X), read::<f32>(e + OFF_POS_Y));
        let d = (x - sx).hypot(y - sy);
        if d.is_finite() { d } else { f32::INFINITY }
    };
    let live: Vec<usize> = enemies.iter().copied().filter(|&e| plausible(e) && read::<u8>(e + OFF_PRIZE) == 0).collect();
    let ignore = IGNORE_LIGHT.load(Ordering::Relaxed);
    let light: Vec<usize> = if ignore { live.iter().copied().filter(|&e| crate::foes::info(e, now).light_only).collect() } else { Vec::new() };
    let fires: Vec<usize> = live.iter().copied().filter(|&e| burning(e)).collect();
    // only light or burning ships left: they are targets again (the battle has to end)
    let mut open = candidates(&live.iter().map(|&e| (e, light.contains(&e), fires.contains(&e))).collect::<Vec<_>>());
    if !big {
        let near = |v: &[usize]| v.iter().map(|&e| (dist(e), e)).min_by(|a, b| a.0.total_cmp(&b.0));
        let closed: Vec<usize> = fires.iter().copied().filter(|e| !open.contains(e) && !light.contains(e)).collect();
        if let Some((d, e)) = near(&closed) {
            let node: usize = read(ship + OFF_TARGET);
            let on = node == e || (plausible(node) && read::<usize>(node + OFF_NODE_OWNER) == e);
            if burning_close(d, near(&open).map_or(f32::INFINITY, |o| o.0), on) {
                open.push(e);
            }
        }
    }
    let skip = |e: usize| !open.contains(&e);
    let mut best = live
        .iter()
        .copied()
        .filter(|&e| !skip(e))
        .map(|e| (dist(e), e))
        .filter(|p| p.0.is_finite())
        .min_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal))?;
    let mut by_size = false;
    if big {
        let mut g = NEAR.lock().ok()?;
        let m = g.get_or_insert_with(HashMap::new);
        if m.len() > 64 {
            m.clear();
        }
        let was = m.get(&ship).copied().unwrap_or(false);
        let near = best.0 < if was { NEAR_LEAVE } else { NEAR_ENTER };
        m.insert(ship, near);
        by_size = !near;
    }
    let size = |e: usize| crate::biggun::parts(e) as f32;
    if by_size {
        // the most parts, the nearer one when equal
        best = live
            .iter()
            .copied()
            .filter(|&e| !skip(e))
            .map(|e| (dist(e), e, size(e)))
            .filter(|p| p.0.is_finite())
            .max_by(|a, b| (a.2, -a.0).partial_cmp(&(b.2, -b.0)).unwrap_or(std::cmp::Ordering::Equal))
            .map(|p| (p.0, p.1))?;
    }
    // v1.38.56: an enemy full of AK-100 before any other, the same one for every such ship (most guns, then most parts)
    let firsts: Vec<(u32, usize)> =
        if big { open.iter().filter_map(|&e| crate::biggun::ak100(e, now).map(|n| (n, e))).collect() } else { Vec::new() };
    if let Some(&(_, e)) = firsts.iter().max_by_key(|&&(n, e)| (n, crate::biggun::parts(e), e)) {
        best = (dist(e), e);
    }
    let node: usize = read(ship + OFF_TARGET);
    // the target may be a part of a ship: its owner is the ship
    let current = if enemies.contains(&node) {
        node
    } else if plausible(node) {
        read::<usize>(node + OFF_NODE_OWNER)
    } else {
        0
    };
    if current == best.1 {
        return None;
    }
    let current_d =
        if enemies.contains(&current) && read::<u8>(current + OFF_PRIZE) == 0 && !skip(current) { dist(current) } else { f32::INFINITY };
    let keep = if !firsts.is_empty() {
        // the one it is on is finished first
        firsts.iter().any(|f| f.1 == current)
    } else if by_size {
        current_d.is_finite() && size(best.1) < size(current) * BIGGER_RATIO
    } else {
        current_d <= best.0 + TARGET_MARGIN
    };
    if keep {
        return None;
    }
    let set_link: SetLinkFn = std::mem::transmute(SET_LINK);
    set_link(ship + OFF_TARGET_LINK, best.1);
    let mut g = LAST.lock().ok()?;
    let m = g.get_or_insert_with(HashMap::new);
    if m.len() > 64 {
        m.clear();
    }
    let changed = m.insert(ship, best.1) != Some(best.1) || current != 0;
    changed.then(|| {
        format!(
            "TARGET {ship:#x} t {now:.2}: {} enemy {:#x} ({:.0} parts) at {:.0} u (was {current:#x}{}){}{}",
            if !firsts.is_empty() {
                "180 mm guns, AK-100"
            } else if by_size {
                "180 mm guns, biggest"
            } else if big {
                "180 mm guns, near"
            } else {
                "nearest"
            },
            best.1,
            size(best.1),
            best.0,
            if current_d.is_finite() { format!(" at {current_d:.0} u") } else { String::new() },
            if light.is_empty() || light.len() == live.len() {
                String::new()
            } else {
                format!(", {} light-only enemies skipped {light:x?}", light.len())
            },
            if fires.iter().any(|&e| skip(e)) { format!(", burning enemies skipped {fires:x?}") } else { String::new() }
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_burning_enemy_close_by_is_a_target() {
        // 01/01 20:39 log, t 390.9: 356 u, the next one at 1175
        assert!(burning_close(356.0, 1175.0, false));
        assert!(!burning_close(356.0, 600.0, false) && burning_close(356.0, 600.0, true));
        assert!(!burning_close(650.0, 2000.0, false) && burning_close(650.0, 2000.0, true) && !burning_close(800.0, 2000.0, true));
    }

    #[test]
    fn burning_enemies_are_left_alone() {
        // (ship, light, burning)
        assert_eq!(candidates(&[(1, false, true), (2, false, false)]), [2]);
        // rather the burning one than the 37 mm one
        assert_eq!(candidates(&[(1, false, true), (2, true, false)]), [1]);
        assert_eq!(candidates(&[(1, true, true), (2, true, false)]), [2]);
        assert_eq!(candidates(&[(1, false, false), (2, true, false)]), [1]);
        // nothing else left: targets again
        assert_eq!(candidates(&[(1, false, true), (2, true, true)]), [1]);
        assert_eq!(candidates(&[(2, true, true)]), [2]);
        assert!(candidates(&[]).is_empty());
    }
}
