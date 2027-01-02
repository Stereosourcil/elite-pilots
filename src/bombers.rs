//! v1.38.25 (Stereosourcil, 26/12: "il faudrait pour les alliés, s'il possède des bombe et pas plus que le calibre 37mm,
//! qu'une fois les bombes largués, ils battent en retraite. Il faut aussi qu'il focus la cible ayant le plus d'armure,
//! sinon le plus gros"): an allied AI ship with ship bombs and no gun above 37 mm (foes.rs LIGHT_KEY; no gun at all counts
//! too) targets the enemy with the most armour plates, or the one with the most parts when none has any, and is ordered
//! out of the battle (leave.rs) once it has no bomb left.
//!
//! hf_ally's bomber.rs flies the dive and drops the bombs, only on a LANDED enemy (Creature +0xb48 == 3) that is the
//! ship's target, so landed enemies come first; flying ones are chosen only while none is landed. During a dive hf_ally
//! puts its own target back, so a landed target is kept here until it is dead, gone or flying again.
//!
//! After the salvo hf_ally pulls the ship up (1.5 s at least, until it no longer descends and is clear of the target),
//! and only while the driver state is 1. The order out sets that state to 2, so it waits for the same conditions.
//! hf_ally's code, hooks and data are not touched; the bomb list (+0x1438) is only read, with hf_ally's own test of a
//! bomb still attached. Run from the steering hook on every tick, before hf_ally's course hook of the same AiShipTick.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use super::*;

const OFF_BOMBS: usize = 0x1438;
const OFF_MASTER: usize = 0x88;
/// Body velocity in world units (y grows downward), read on the ship's root part as hf_ally does.
const OFF_BODY_VEL_Y: usize = 0x134;
const OFF_PRIZE: usize = 0xc19;
const MODE_FLYING: i32 = 1;
const MODE_LANDED: i32 = 3;
const MAX_BOMBS: usize = 256;
/// Guns are read again after this long (s).
const GUNS_REREAD: f64 = 1.0;
/// A ship not seen for this long (s) starts over (another battle, or the address reused).
const FORGET: f64 = 5.0;
/// hf_ally's pull-up lasts 1.5 s at least and ends this far (u) above the target, hulls excluded (HULL_MARGIN).
const PULL_UP: f64 = 2.0;
const CLEARANCE: f32 = 80.0;
/// The pull-up conditions must hold this long (s), so hf_ally's own end of the pull-up comes first.
const CLEAR_FOR: f64 = 0.3;
/// Without enough height after this long (s), leaving only needs the ship not to be descending.
const PULL_UP_MAX: f64 = 12.0;
/// Another flying enemy is taken only with this many times the plates (or parts) of the current one.
const RATIO: f32 = 1.15;

static ENABLED: AtomicBool = AtomicBool::new(true);

struct Entry {
    seen: f64,
    /// The most bombs seen; 0 = not a bomber.
    most: u32,
    bombs: u32,
    guns_at: f64,
    /// A gun above 37 mm was seen, even if it is shot off later.
    big_gun: bool,
    /// The target this rule chose; 0 = none yet. The game may change the link in between.
    target: usize,
    /// Last landed target: y and radius.
    floor: Option<(f32, f32)>,
    empty_since: Option<f64>,
    clear_since: Option<f64>,
}

static SHIPS: Mutex<Option<HashMap<usize, Entry>>> = Mutex::new(None);

pub fn configure(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// The topmost body of `node`'s ship: masters only, not owners (hf_ally's root_part).
unsafe fn root_part(mut node: usize) -> Option<usize> {
    for _ in 0..64 {
        if !plausible(node) {
            return None;
        }
        let parent = read::<usize>(node + OFF_MASTER);
        if parent == 0 {
            return Some(node);
        }
        if !plausible(parent) {
            return None;
        }
        if read::<u8>(parent + OFF_CODE) & 0xf != 0xf {
            return Some(node);
        }
        node = parent;
    }
    None
}

/// Bombs still attached to `ship`; None when the list cannot be read.
unsafe fn bombs(ship: usize) -> Option<u32> {
    let (begin, end) = (read::<usize>(ship + OFF_BOMBS), read::<usize>(ship + OFF_BOMBS + 8));
    if begin == end {
        return Some(0);
    }
    if !plausible(begin) || end < begin || (end - begin) % LINK_SIZE != 0 || (end - begin) / LINK_SIZE > MAX_BOMBS {
        return None;
    }
    let root = root_part(ship)?;
    let mut n = 0;
    for link in (begin..end).step_by(LINK_SIZE) {
        let bomb = read::<usize>(link + OFF_LINK_TARGET);
        if plausible(bomb)
            && read::<usize>(bomb + OFF_NODE_OWNER_PART) == ship
            && read::<i32>(bomb + OFF_STATE) != 0
            && root_part(bomb) == Some(root)
        {
            n += 1;
        }
    }
    Some(n)
}

/// The rule picks this ship's target: a light bomber with bombs left (as of its last tick).
pub fn chooses(ship: usize) -> bool {
    enabled()
        && target::ready()
        && SHIPS
            .lock()
            .ok()
            .and_then(|g| g.as_ref().and_then(|m| m.get(&ship).map(|e| e.bombs > 0 && !e.big_gun)))
            .unwrap_or(false)
}

/// Live enemy ships, prizes excluded.
unsafe fn enemies() -> Vec<usize> {
    let mut out = Vec::new();
    let (begin, end) = (read::<usize>(CREATURES_BEGIN), read::<usize>(CREATURES_END));
    if plausible(begin) && end > begin {
        for slot in (begin..end).step_by(0x18).take(MAX_CREATURES) {
            let e: usize = read(slot + 8);
            if live_ship(e) && read::<f32>(e + OFF_SIDE) < 0.0 && read::<u8>(e + OFF_PRIZE) == 0 {
                out.push(e);
            }
        }
    }
    out
}

/// Targets the most armoured enemy (landed ones first), else the biggest.
unsafe fn aim(ship: usize, now: f64, entry: &mut Entry) {
    let all = enemies();
    let is_landed = |e: usize| read::<i32>(e + OFF_MODE) == MODE_LANDED;
    let node = read::<usize>(ship + OFF_TARGET);
    let current = if all.contains(&node) {
        node
    } else if plausible(node) {
        read::<usize>(node + OFF_NODE_OWNER)
    } else {
        0
    };
    // v1.38.63: burning enemies are left alone while another one is there (target.rs)
    let open: Vec<usize> = all.iter().copied().filter(|&e| !target::burning(e)).collect();
    let light = |e: usize| foes::info(e, now).light_only;
    // v1.38.94: nor left for 37 mm ships, unless one of those is landed (a bomb needs that) and no burning one is
    let strong: Vec<usize> = all.iter().copied().filter(|&e| target::burning(e) && !light(e)).collect();
    let down = |v: &[usize]| v.iter().any(|&e| is_landed(e));
    let stay = !strong.is_empty() && open.iter().all(|&e| light(e)) && (down(&strong) || !down(&open));
    let all = if stay {
        strong
    } else if open.is_empty() {
        all
    } else {
        open
    };
    let landed: Vec<usize> = all.iter().copied().filter(|&e| is_landed(e)).collect();
    let on_ground = !landed.is_empty();
    let pool = if on_ground { landed } else { all };
    let plates = |e: usize| missiles::plates(e, now) as f32;
    let armoured = pool.iter().any(|&e| plates(e) > 0.0);
    let score = |e: usize| if armoured { plates(e) } else { biggun::parts(e) as f32 };
    let (sx, sy) = (read::<f32>(ship + OFF_POS_X), read::<f32>(ship + OFF_POS_Y));
    let near = |e: usize| -(read::<f32>(e + OFF_POS_X) - sx).hypot(read::<f32>(e + OFF_POS_Y) - sy);
    let key = |e: usize| (score(e), biggun::parts(e) as f32, near(e));
    let Some(best) = pool.iter().copied().max_by(|&a, &b| key(a).partial_cmp(&key(b)).unwrap_or(std::cmp::Ordering::Equal)) else {
        return;
    };
    // this rule's own last choice is kept: a landed one always, a flying one unless another is clearly better
    let last = entry.target;
    let keep = pool.contains(&last) && (on_ground || score(best) < score(last) * RATIO);
    let chosen = if keep { last } else { best };
    entry.target = chosen;
    entry.floor = on_ground.then(|| (read::<f32>(chosen + OFF_POS_Y), read::<f32>(chosen + OFF_RADIUS)));
    if chosen != current {
        target::set(ship, chosen);
        if chosen != last && DEBUG_LOG.load(Ordering::Relaxed) {
            log::info!(
                "hf_elite_pilots: TARGET {ship:#x} t {now:.2}: light bomber ({} bombs), {} {} enemy {chosen:#x} ({:.0} plates, {} parts) (was {current:#x})",
                entry.bombs,
                if armoured { "most armoured" } else { "biggest" },
                if on_ground { "landed" } else { "flying" },
                plates(chosen),
                biggun::parts(chosen)
            );
        }
    }
}

/// hf_ally's pull-up is over: not descending, and above the last landed target by the clearance it uses.
unsafe fn pulled_up(ship: usize, now: f64, since: f64, floor: Option<(f32, f32)>) -> bool {
    let Some(root) = root_part(ship) else { return false };
    let vy = read::<f32>(root + OFF_BODY_VEL_Y);
    if now - since < PULL_UP || !(vy <= 0.0) {
        return false;
    }
    let high = floor.map_or(true, |(y, r)| y - read::<f32>(ship + OFF_POS_Y) > r + read::<f32>(ship + OFF_RADIUS) + CLEARANCE);
    high || now - since > PULL_UP_MAX
}

/// Called on each steering tick of any ship; acts on live allied AI ships in the air. The order role is not looked at
/// (allied_ai would skip a ship given the bombing role on the planning screen).
pub unsafe fn tick(ship: usize, now: f64) {
    if !now.is_finite()
        || !live_ship(ship)
        || !(read::<f32>(ship + OFF_SIDE) > 0.0)
        || read::<u8>(ship + OFF_AI_FLAG) == 0
        || read::<i32>(ship + OFF_DRIVER_STATE) != 1
        || read::<i32>(ship + OFF_MODE) != MODE_FLYING
    {
        return;
    }
    let Some(count) = bombs(ship) else { return };
    let Ok(mut g) = SHIPS.lock() else { return };
    let m = g.get_or_insert_with(HashMap::new);
    m.retain(|_, e| now >= e.seen && now - e.seen < FORGET);
    if count == 0 && !m.contains_key(&ship) {
        return; // never had a bomb
    }
    let e = m.entry(ship).or_insert(Entry {
        seen: now,
        most: 0,
        bombs: 0,
        guns_at: f64::NEG_INFINITY,
        big_gun: false,
        target: 0,
        floor: None,
        empty_since: None,
        clear_since: None,
    });
    e.seen = now;
    e.bombs = count;
    e.most = e.most.max(count);
    if !e.big_gun && now - e.guns_at >= GUNS_REREAD {
        e.guns_at = now;
        let (keys, _, _, total) = foes::guns(ship);
        // guns whose calibre cannot be read: not taken for a light ship
        e.big_gun = keys.iter().any(|&k| k > foes::LIGHT_KEY) || (total > 0 && keys.is_empty());
    }
    if e.big_gun {
        return;
    }
    if count > 0 {
        e.empty_since = None;
        e.clear_since = None;
        if target::ready() {
            aim(ship, now, e);
        }
        return;
    }
    let since = *e.empty_since.get_or_insert(now);
    if !pulled_up(ship, now, since, e.floor) {
        e.clear_since = None;
        return;
    }
    let clear = *e.clear_since.get_or_insert(now);
    if now - clear >= CLEAR_FOR && leave::order_out(ship, &format!("light bomber, its {} bombs are gone", e.most)) {
        m.remove(&ship);
    }
}
