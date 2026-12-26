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
static READY: AtomicBool = AtomicBool::new(false);
/// Per ship: the last target this module set (to log each change once).
static LAST: Mutex<Option<HashMap<usize, usize>>> = Mutex::new(None);

unsafe fn read<T: Copy>(address: usize) -> T {
    (address as *const T).read_unaligned()
}

fn plausible(p: usize) -> bool {
    p >= 0x10000 && p < 0x7fff_ffff_0000 && p % 8 == 0
}

pub fn configure(enabled: bool, ignore_light: bool) {
    ENABLED.store(enabled, Ordering::Relaxed);
    IGNORE_LIGHT.store(ignore_light, Ordering::Relaxed);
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
    // only light ships left: they are targets again (the battle has to end)
    let skip = |e: usize| light.len() < live.len() && light.contains(&e);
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
    let keep = if by_size {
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
            "TARGET {ship:#x} t {now:.2}: {} enemy {:#x} ({:.0} parts) at {:.0} u (was {current:#x}{}){}",
            if by_size {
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
            }
        )
    })
}
