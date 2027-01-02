//! AK-100 fire control (v0.84): an allied AI ship's 100 mm guns fire their magazine slower the farther the target.
//!
//! Part_Tick (0x140054fb0): a gun's rate timer (+0x86c) is set when it fires and counted down with game time; the gun
//! fires again only once it is back to 0. Right after each shot this module stretches it by a factor that grows with
//! the target's distance: point blank keeps the stock rate, far targets get fewer, spaced shots, so the magazine
//! (+0x860 rounds ready, reloaded one by one through +0x864) is not emptied at long range where most rounds miss.
//!
//! v0.85, like a person on the trigger: the shots come in short bursts with an aiming pause after each, the bursts
//! shorter the farther the target (up to 5 shots point blank, 1 or 2 far away), every interval a little random.
//! Within a burst the interval stays near the stock one; the pause after it makes up the slower average rate, so on
//! average the gun still fires at stock rate / factor(distance).
//!
//! v1.5 (HOLDFIRE): an allied AI ship holds ALL its guns while the player or another ally is in its line of fire
//! (its aim direction, from the ship out to its target plus FRIEND_BEYOND), the same way the reserve holds a gun:
//! the gun's rate timer is kept at HOLD_SECONDS (it fires again once the line is clear). In the last three logs,
//! 10 allied shells passed close to the player (2 hit) and 2 close to another ally.
//!
//! v1.26.1 (Stereosourcil, 15/12: "chaque tir fasse tirer tous les canons concernés simultanément, comme un clic gauche"):
//! with `ak100_volley` the AK-100 guns of one ship fire together. The burst and the spacing are kept per ship, not
//! per gun: the first gun to fire starts a volley and sets the time of the next one; any AK-100 of that ship firing
//! within VOLLEY_JOIN joins it (same next time); after that window every AK-100 of the ship is held (rate timer)
//! until the next volley, so all that are aimed and loaded leave together. One gun part may hold two barrels (the
//! game's "2x100mm"): that part's own barrel order is untouched.
//!
//! v1.27.1 (Stereosourcil, 15/12): the same volleys for the D-80 (130 mm) with `molot_volley`; a ship's 130 mm guns keep a
//! volley state of their own (key ship + 1), apart from its 100 mm guns.
//!
//! The gun is recognised by its part OID (part +0x190, an MSVC std::string): "MDL_CANNON_100..." (the game's 100 mm
//! cannon, "CANNON 2x100mm" in the ship designs). Only allied AI ships are touched; enemies and the player are not.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Mutex;

use super::*;

static ENABLED: AtomicBool = AtomicBool::new(true);
/// v1.5: hold fire with a friend in the line of fire (any gun, not only the AK-100).
static HOLD_FRIENDLY: AtomicBool = AtomicBool::new(true);
/// A friend counts as in the line when it is closer to the aim line than its radius + half ours + FRIEND_MARGIN +
/// FRIEND_SPREAD x its distance along the line (the guns sit apart on the hull and the rounds spread), and no farther
/// along it than the target + FRIEND_BEYOND (a round that misses goes on), at most FRIEND_RANGE.
const FRIEND_MARGIN: f32 = 40.0;
const FRIEND_SPREAD: f32 = 0.04;
const FRIEND_BEYOND: f32 = 300.0;
const FRIEND_RANGE: f32 = 3000.0;
/// Per ship: when it last held fire for a friend (for the log line).
static FRIEND_HELD: Mutex<Option<HashMap<usize, f64>>> = Mutex::new(None);
static NEAR: AtomicU32 = AtomicU32::new(0x43fa_0000); // 500.0 (v0.87, was 700)
static FAR: AtomicU32 = AtomicU32::new(0x44c8_0000); // 1600.0 (v0.87, was 2500)
static MAX_FACTOR: AtomicU32 = AtomicU32::new(0x40a0_0000); // 5.0 (v0.87, was 3)
/// v0.87: beyond RESERVE_DISTANCE the gun keeps RESERVE_SHARE of its magazine for close range: it holds fire while
/// fewer rounds are ready (the reload keeps going).
static RESERVE_SHARE: AtomicU32 = AtomicU32::new(0x3ecc_cccd); // 0.4
static RESERVE_DISTANCE: AtomicU32 = AtomicU32::new(0x447a_0000); // 1000.0
/// Per gun: the most rounds seen ready (its magazine size, as far as seen).
static MAGAZINE: Mutex<Option<HashMap<usize, f32>>> = Mutex::new(None);
const OFF_LOADED: usize = 0x860;
/// Held fire: the rate timer is kept at least this high (s) while the reserve is untouched.
const HOLD_SECONDS: f32 = 0.3;
static FIRST_GUN: AtomicBool = AtomicBool::new(false);
/// Per gun: (rate timer seen last tick, shots left in the current burst, its length).
static GUNS: Mutex<Option<HashMap<usize, (f32, u32, u32)>>> = Mutex::new(None);
static SEED: AtomicU32 = AtomicU32::new(0x9e37_79b9);
/// v1.26.1: AK-100 volleys (see the module doc).
static VOLLEY: AtomicBool = AtomicBool::new(true);
/// v1.27.1: D-80 volleys.
static MOLOT_VOLLEY: AtomicBool = AtomicBool::new(true);
/// Per ship: (volley start, next volley, shots left in the burst, its length).
static VOLLEYS: Mutex<Option<HashMap<usize, (f64, f64, u32, u32)>>> = Mutex::new(None);
/// A gun firing this soon (s) after the volley's first one joins it.
const VOLLEY_JOIN: f64 = 0.1;
static FIRST_VOLLEY: AtomicBool = AtomicBool::new(false);
static FIRST_MOLOT_VOLLEY: AtomicBool = AtomicBool::new(false);
/// Volleys started and guns that joined one (log, totals since the game started).
static VOLLEY_COUNT: AtomicU32 = AtomicU32::new(0);
static VOLLEY_JOINED: AtomicU32 = AtomicU32::new(0);

pub fn configure_volley(on: bool, molot: bool) {
    VOLLEY.store(on, Ordering::Relaxed);
    MOLOT_VOLLEY.store(molot, Ordering::Relaxed);
}
/// v1.31.0 (Stereosourcil, 17/12: "à courte/moyenne portée, l'allié fait quelques tirs pour ajuster sa visée, et s'il
/// fait mouche, il vide son chargeur"; v1.37.0: only when sure, see aimfix::sure): once the ship's last shells hit its
/// target (aimfix.rs), the newest less than DUMP_HIT_SECONDS and the target is within `dump_on_hit_range`, its AK-100 / D-80 guns fire at the stock rate (no burst pause, no
/// volley wait) until their magazines are empty, the target changes or moves out of range. 0 = off.
static DUMP_RANGE: AtomicU32 = AtomicU32::new(0x447a_0000); // 1000.0
const DUMP_HIT_SECONDS: f64 = 1.5;
/// Per ship: the target it is emptying its magazines on, since when, the target's velocity then (v1.37.0).
static DUMPS: Mutex<Option<HashMap<usize, (usize, f64, (f32, f32))>>> = Mutex::new(None);

/// v1.37.0 (Stereosourcil, 18/12: "coup par coup", "imagine clic gauche par clic gauche"): within dump_on_hit_range and
/// not dumping, each volley is one round per gun (no burst), the next one CLICK_SECONDS later (+-JITTER) or when the
/// guns are ready if that is longer. aimfix corrects the aim between clicks from every result known by then.
const CLICK_SECONDS: f32 = 0.5;
static CLICKS: AtomicU32 = AtomicU32::new(0);
static FIRST_CLICK: AtomicBool = AtomicBool::new(false);

pub fn configure_dump(range: f32) {
    let r = if range.is_finite() { range.clamp(0.0, 5000.0) } else { 1000.0 };
    DUMP_RANGE.store(r.to_bits(), Ordering::Relaxed);
}

pub fn dump_range() -> f32 {
    fload(&DUMP_RANGE)
}

/// Whether the ship empties its magazines now (see DUMP_RANGE); starts and ends the state, with its log lines.
unsafe fn dumping(ship: usize) -> bool {
    let range = fload(&DUMP_RANGE);
    let Ok(mut g) = DUMPS.try_lock() else { return false };
    let m = g.get_or_insert_with(HashMap::new);
    if range <= 0.0 {
        m.clear();
        return false;
    }
    let now = read::<f64>(CLOCK);
    let target = read::<usize>(ship + OFF_TARGET);
    let d = target_distance(ship);
    let in_range = live_ship(target) && d.is_finite() && d <= range;
    if let Some(&(t0, since, v0)) = m.get(&ship) {
        // v1.37.0: also ends once it is no longer sure: a shell missed, or the target changed its flight
        let why = if t0 != target {
            "target changed"
        } else if !in_range || !(now >= since) {
            "out of range"
        } else if aimfix::missed_since(ship, target, since) {
            "miss"
        } else if body_velocity(target).is_some_and(|v| !aimfix::steady(v0, v)) {
            "target turned"
        } else {
            return true;
        };
        m.remove(&ship);
        if DEBUG_LOG.load(Ordering::Relaxed) {
            log::info!("hf_elite_pilots: DUMP end {ship:#x} -> {t0:#x} after {:.1} s ({why})", now - since);
        }
        return false;
    }
    if in_range {
        if let Some(v) = aimfix::sure(ship, target, now, DUMP_HIT_SECONDS) {
            if m.len() > 64 {
                m.clear();
            }
            m.insert(ship, (target, now, v));
            if DEBUG_LOG.load(Ordering::Relaxed) {
                log::info!(
                    "hf_elite_pilots: DUMP start {ship:#x} -> {target:#x} at {d:.0} u: sure (last 2 shells on target, target steady), magazines emptied at the stock rate"
                );
            }
            return true;
        }
    }
    false
}

/// Ends the ship's dump once its magazines are empty.
unsafe fn dump_done(ship: usize) {
    let Ok(mut g) = DUMPS.try_lock() else { return };
    if let Some((t0, since, _)) = g.as_mut().and_then(|m| m.remove(&ship)) {
        if DEBUG_LOG.load(Ordering::Relaxed) {
            log::info!(
                "hf_elite_pilots: DUMP end {ship:#x} -> {t0:#x} after {:.1} s (magazines empty)",
                read::<f64>(CLOCK) - since
            );
        }
    }
}

/// v1.38.70 (Stereosourcil, 31/12: "je manoeuvre pendant que je recharge (je poke un peu de temps en temps [...] pour pas
/// garder mes chargeurs pleins pour rien) et quand je suis plein je cherche a m'approcher de l'ennemi pour lacher une
/// salve qui fait mal"): beyond press::REFILL_DISTANCE an AK-100 fires a round only once its magazine is full again. The
/// rounds fired at long range are as many as the reload gives, but the magazine is nearly full when the ship goes in
/// (steer/press.rs). Closer, or dumping (sure of its aim), as before.
/// Per gun: rounds loaded and since when; a gun that no longer reloads (no ammunition left) is not held.
static SAVED: Mutex<Option<HashMap<usize, (f32, f64)>>> = Mutex::new(None);
const SAVED_MARGIN: f64 = 2.0;

/// The gun waits for its full magazine: `loaded` of `size` rounds, unchanged for `idle` s; `time` its reload time (s).
fn waits_full(loaded: f32, size: f32, idle: f64, time: f32) -> bool {
    size >= 2.0 && loaded < size - 0.5 && idle <= time as f64 + SAVED_MARGIN
}

unsafe fn saved(gun: usize, now: f64) -> bool {
    let Some((_, size, time)) = foes::gun_stats(gun) else { return false };
    let loaded = read::<f32>(gun + OFF_LOADED);
    if !loaded.is_finite() {
        return false;
    }
    let Ok(mut g) = SAVED.try_lock() else { return false };
    let m = g.get_or_insert_with(HashMap::new);
    if m.len() > 512 {
        m.clear();
    }
    let e = m.entry(gun).or_insert((loaded, now));
    if e.0 != loaded || now < e.1 {
        *e = (loaded, now);
    }
    waits_full(loaded, size, now - e.1, time)
}

pub fn ak100_on() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// Longest burst point blank, and the share of randomness on the intervals.
const BURST_MAX: f32 = 5.0;
const JITTER: f32 = 0.2;

/// Uniform 0..1 from a xorshift stream stirred by the clock.
fn unit(now: f64) -> f32 {
    let mut x = SEED.load(Ordering::Relaxed) ^ (now.to_bits() as u32).wrapping_mul(0x85eb_ca6b);
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    SEED.store(x, Ordering::Relaxed);
    (x >> 8) as f32 / (1u32 << 24) as f32
}

/// A factor around 1, within +-spread.
fn jitter(now: f64, spread: f32) -> f32 {
    1.0 + spread * (2.0 * unit(now) - 1.0)
}
static REPORTED: Mutex<Option<HashMap<usize, f64>>> = Mutex::new(None);

const OFF_OID: usize = 0x190;
const OFF_RATE_TIMER: usize = 0x86c;
const OID_PREFIX: &[u8] = b"MDL_CANNON_100";
/// v1.16.1 (Stereosourcil): the D-80 "Molot" (130 mm, OID MDL_CANNON_130, the module above the AK-100) gets the same spacing
/// and bursts, with the AK-100's distances, but no magazine reserve.
const MOLOT_PREFIX: &[u8] = b"MDL_CANNON_130";
static MOLOT: AtomicBool = AtomicBool::new(true);
static FIRST_MOLOT: AtomicBool = AtomicBool::new(false);

pub fn configure_molot(on: bool) {
    MOLOT.store(on, Ordering::Relaxed);
}

pub fn configure(enabled: bool, near: f32, far: f32, max_factor: f32, reserve: f32, reserve_distance: f32) {
    ENABLED.store(enabled, Ordering::Relaxed);
    let near = if near.is_finite() { near.clamp(0.0, 10000.0) } else { 700.0 };
    let far = if far.is_finite() { far.clamp(near + 1.0, 20000.0) } else { 2500.0 };
    let max_factor = if max_factor.is_finite() { max_factor.clamp(1.0, 10.0) } else { 3.0 };
    NEAR.store(near.to_bits(), Ordering::Relaxed);
    FAR.store(far.to_bits(), Ordering::Relaxed);
    MAX_FACTOR.store(max_factor.to_bits(), Ordering::Relaxed);
    let reserve = if reserve.is_finite() { reserve.clamp(0.0, 0.9) } else { 0.4 };
    let reserve_distance = if reserve_distance.is_finite() { reserve_distance.max(0.0) } else { 1000.0 };
    RESERVE_SHARE.store(reserve.to_bits(), Ordering::Relaxed);
    RESERVE_DISTANCE.store(reserve_distance.to_bits(), Ordering::Relaxed);
}

/// The AK-100 rule or the D-80 rule is on.
pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed) || MOLOT.load(Ordering::Relaxed)
}

pub fn configure_hold(on: bool) {
    HOLD_FRIENDLY.store(on, Ordering::Relaxed);
}

pub fn hold_wanted() -> bool {
    HOLD_FRIENDLY.load(Ordering::Relaxed)
}

/// Whether `ship` held fire for a friend in the last half second.
pub fn holding_for_friend(ship: usize, now: f64) -> bool {
    FRIEND_HELD
        .try_lock()
        .ok()
        .and_then(|g| g.as_ref().and_then(|m| m.get(&ship).copied()))
        .is_some_and(|t| now >= t && now - t < 0.5)
}

/// The player's ship or another ally in the line of fire of `ship`, if any.
unsafe fn friend_in_line(ship: usize) -> Option<usize> {
    let (sx, sy) = (read::<f32>(ship + OFF_POS_X), read::<f32>(ship + OFF_POS_Y));
    let (ax, ay) = (read::<f32>(ship + OFF_AI_AIM), read::<f32>(ship + OFF_AI_AIM + 4));
    let alen = ax.hypot(ay);
    if !(alen.is_finite() && alen > 0.1 && sx.is_finite() && sy.is_finite()) {
        return None;
    }
    let (ux, uy) = (ax / alen, ay / alen);
    let reach = (target_distance(ship) + FRIEND_BEYOND).min(FRIEND_RANGE);
    let own = read::<f32>(ship + OFF_RADIUS).clamp(0.0, 600.0);
    let own = if own.is_finite() { own } else { 0.0 };
    let (begin, end) = (read::<usize>(CREATURES_BEGIN), read::<usize>(CREATURES_END));
    if !plausible(begin) || end <= begin {
        return None;
    }
    for slot in (begin..end).step_by(0x18).take(MAX_CREATURES) {
        let f: usize = read(slot + 8);
        if f == ship || !live_ship(f) || !(read::<f32>(f + OFF_SIDE) > 0.0) {
            continue;
        }
        let (dx, dy) = (read::<f32>(f + OFF_POS_X) - sx, read::<f32>(f + OFF_POS_Y) - sy);
        let along = dx * ux + dy * uy;
        if !(along > 0.0 && along < reach) {
            continue;
        }
        let across = (dx * uy - dy * ux).abs();
        let r = read::<f32>(f + OFF_RADIUS).clamp(0.0, 600.0);
        let r = if r.is_finite() { r } else { 0.0 };
        if across < r + 0.5 * own + FRIEND_MARGIN + FRIEND_SPREAD * along {
            return Some(f);
        }
    }
    None
}

/// True when the part's OID starts with OID_PREFIX (std::string: inline up to 15 bytes, else a pointer at +0).
unsafe fn is_ak100(gun: usize) -> bool {
    oid_starts(gun, OID_PREFIX)
}

/// True when the part's OID starts with `prefix`.
unsafe fn oid_starts(gun: usize, prefix: &[u8]) -> bool {
    let s = gun + OFF_OID;
    let len = read::<u64>(s + 0x10) as usize;
    let cap = read::<u64>(s + 0x18) as usize;
    if len < prefix.len() || len > 64 {
        return false;
    }
    let data = if cap > 15 { read::<usize>(s) } else { s };
    if !plausible(data & !7) {
        return false;
    }
    prefix.iter().enumerate().all(|(i, &b)| read::<u8>(data + i) == b)
}

/// Distance to the enemy the ship's guns point at (the best match of its aim direction), else the nearest enemy.
unsafe fn target_distance(ship: usize) -> f32 {
    let (sx, sy) = (read::<f32>(ship + OFF_POS_X), read::<f32>(ship + OFF_POS_Y));
    let (ax, ay) = (read::<f32>(ship + OFF_AI_AIM), read::<f32>(ship + OFF_AI_AIM + 4));
    let alen = ax.hypot(ay);
    let (begin, end) = (read::<usize>(CREATURES_BEGIN), read::<usize>(CREATURES_END));
    if !plausible(begin) || end <= begin {
        return f32::INFINITY;
    }
    let (mut best_cos, mut aimed_d, mut nearest) = (0.9f32, f32::INFINITY, f32::INFINITY);
    for slot in (begin..end).step_by(0x18).take(MAX_CREATURES) {
        let e: usize = read(slot + 8);
        if !live_ship(e) || !(read::<f32>(e + OFF_SIDE) < 0.0) {
            continue;
        }
        let (dx, dy) = (read::<f32>(e + OFF_POS_X) - sx, read::<f32>(e + OFF_POS_Y) - sy);
        let d = dx.hypot(dy);
        if !d.is_finite() || d < 1.0 {
            continue;
        }
        nearest = nearest.min(d);
        if alen.is_finite() && alen > 0.1 {
            let c = (dx * ax + dy * ay) / (d * alen);
            if c > best_cos {
                best_cos = c;
                aimed_d = d;
            }
        }
    }
    if aimed_d.is_finite() {
        aimed_d
    } else {
        nearest
    }
}

/// Called on each steering tick of an allied AI ship.
pub unsafe fn tick(ship: usize) {
    if !enabled() && !hold_wanted() {
        return;
    }
    // v1.5: a friend in the line of fire holds every gun this tick
    let friend = if hold_wanted() { friend_in_line(ship) } else { None };
    if friend.is_some() {
        if let Ok(mut h) = FRIEND_HELD.try_lock() {
            let m = h.get_or_insert_with(HashMap::new);
            if m.len() > 64 {
                m.clear();
            }
            m.insert(ship, read::<f64>(CLOCK));
        }
    }
    let mut friend_held = 0u32;
    let Ok(mut g) = GUNS.try_lock() else { return };
    let guns = g.get_or_insert_with(HashMap::new);
    if guns.len() > 512 {
        guns.clear();
    }
    let mut factor: Option<f32> = None;
    let mut stretched = 0u32;
    let mut held = 0u32;
    let mut distance: Option<f32> = None;
    // v1.38.89: a brawler on its target's weak side empties its magazines too (ELIMINATION)
    let dump = enabled() && (dumping(ship) || steer::brawl::hits(ship));
    let mut dump_loaded = false;
    // v1.37.0: click by click within the dump range while not dumping
    let click = enabled() && !dump && {
        let range = fload(&DUMP_RANGE);
        let d = *distance.get_or_insert_with(|| target_distance(ship));
        range > 0.0 && d.is_finite() && d <= range
    };
    let mut clicked = false;
    let now_s = read::<f64>(CLOCK);
    let saving = enabled() && !dump && steer::press::saves(ship, now_s) && {
        let d = *distance.get_or_insert_with(|| target_distance(ship));
        d.is_finite() && d > steer::press::REFILL_DISTANCE
    };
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
            if friend.is_some() {
                let t = read::<f32>(gun + OFF_RATE_TIMER);
                if t.is_finite() && t < HOLD_SECONDS {
                    (gun as *mut u8).add(OFF_RATE_TIMER).cast::<f32>().write_unaligned(HOLD_SECONDS);
                    friend_held += 1;
                }
                // the AK-100 bookkeeping must not read this as a shot: it sees the timer as it is now
                let now_t = read::<f32>(gun + OFF_RATE_TIMER);
                if now_t.is_finite() {
                    guns.entry(gun).or_insert((now_t, 0, 1)).0 = now_t;
                }
                continue;
            }
            let ak = ENABLED.load(Ordering::Relaxed) && is_ak100(gun);
            let molot = !ak && MOLOT.load(Ordering::Relaxed) && oid_starts(gun, MOLOT_PREFIX);
            if !ak && !molot {
                continue;
            }
            if ak && !FIRST_GUN.swap(true, Ordering::Relaxed) {
                log::info!("hf_elite_pilots: AK-100 fire control: first 100 mm gun found on an ally ({ship:#x}, gun {gun:#x})");
            }
            if molot && !FIRST_MOLOT.swap(true, Ordering::Relaxed) {
                log::info!("hf_elite_pilots: D-80 fire control: first 130 mm gun found on an ally ({ship:#x}, gun {gun:#x})");
            }
            let t = read::<f32>(gun + OFF_RATE_TIMER);
            if !t.is_finite() {
                continue;
            }
            if dump {
                // v1.31.0: on target: the stock rate, the burst and volley state start over afterwards
                if read::<f32>(gun + OFF_LOADED) >= 1.0 {
                    dump_loaded = true;
                }
                guns.insert(gun, (t, 0, 1));
                if let Ok(mut vg) = VOLLEYS.try_lock() {
                    if let Some(vm) = vg.as_mut() {
                        vm.remove(&(ship + molot as usize));
                    }
                }
                continue;
            }
            if ak && saving && saved(gun, now_s) {
                if t < HOLD_SECONDS {
                    (gun as *mut u8).add(OFF_RATE_TIMER).cast::<f32>().write_unaligned(HOLD_SECONDS);
                    held += 1;
                }
                guns.insert(gun, (t.max(HOLD_SECONDS), 0, 1));
                continue;
            }
            // v0.87: the reserve: far away, the last RESERVE_SHARE of the magazine waits for close range
            let loaded = read::<f32>(gun + OFF_LOADED);
            if ak && loaded.is_finite() && fload(&RESERVE_SHARE) > 0.0 {
                let cap = if let Ok(mut mg) = MAGAZINE.try_lock() {
                    let m = mg.get_or_insert_with(HashMap::new);
                    if m.len() > 512 {
                        m.clear();
                    }
                    let e = m.entry(gun).or_insert(0.0);
                    *e = e.max(loaded);
                    *e
                } else {
                    0.0
                };
                if cap >= 2.0 && loaded < cap * fload(&RESERVE_SHARE) {
                    let d = *distance.get_or_insert_with(|| target_distance(ship));
                    if d.is_finite() && d > fload(&RESERVE_DISTANCE) && t < HOLD_SECONDS {
                        (gun as *mut u8).add(OFF_RATE_TIMER).cast::<f32>().write_unaligned(HOLD_SECONDS);
                        guns.insert(gun, (HOLD_SECONDS, 0, 1));
                        held += 1;
                        continue;
                    }
                }
            }
            let (prev, mut left, mut n) = guns.get(&gun).copied().unwrap_or((0.0, 0, 1));
            guns.insert(gun, (t, left, n));
            // v1.26.1: AK-100 volleys, burst and spacing per ship
            if (ak && VOLLEY.load(Ordering::Relaxed)) || (molot && MOLOT_VOLLEY.load(Ordering::Relaxed)) {
                // the 130 mm guns of a ship keep their own volley (other rate)
                let key = ship + molot as usize;
                let now = read::<f64>(CLOCK);
                let Ok(mut vg) = VOLLEYS.try_lock() else { continue };
                let vm = vg.get_or_insert_with(HashMap::new);
                if vm.len() > 64 && !vm.contains_key(&key) {
                    vm.clear();
                }
                // a state from another battle / a long pause is forgotten
                let st = vm.get(&key).copied().filter(|s| now >= s.0 && now - s.1 < 5.0);
                let fired = t > prev + 0.02 && t > 0.0;
                if fired {
                    match st {
                        Some((start, next, _, _)) if now - start <= VOLLEY_JOIN => {
                            // joins the volley: ready again with the others
                            let v = ((next - now) as f32).max(0.0);
                            (gun as *mut u8).add(OFF_RATE_TIMER).cast::<f32>().write_unaligned(v);
                            guns.insert(gun, (v, 0, 1));
                            stretched += 1;
                            VOLLEY_JOINED.fetch_add(1, Ordering::Relaxed);
                        }
                        _ => {
                            let f = *factor.get_or_insert_with(|| {
                                let d = *distance.get_or_insert_with(|| target_distance(ship));
                                let (near, far, max) = (fload(&NEAR), fload(&FAR), fload(&MAX_FACTOR));
                                if !d.is_finite() {
                                    1.0
                                } else {
                                    1.0 + (max - 1.0) * ((d - near) / (far - near)).clamp(0.0, 1.0)
                                }
                            });
                            let share = ((f - 1.0) / (fload(&MAX_FACTOR) - 1.0).max(0.01)).clamp(0.0, 1.0);
                            let (mut vl, mut vn) = st.map(|s| (s.2, s.3)).unwrap_or((0, 1));
                            if click {
                                // one round per gun, then the next click
                                vl = 1;
                                vn = 1;
                            }
                            if vl == 0 {
                                let top = 1.0 + (BURST_MAX - 1.0) * (1.0 - share);
                                vl = (1.0 + unit(now) * top).floor().clamp(1.0, BURST_MAX) as u32;
                                vn = vl;
                            }
                            vl -= 1;
                            let v = if click {
                                clicked = true;
                                t.max(CLICK_SECONDS * jitter(now, JITTER))
                            } else if vl > 0 {
                                t * jitter(now, JITTER * 0.5)
                            } else {
                                let n = vn.max(1) as f32;
                                t * (n * f - (n - 1.0)).max(1.0) * jitter(now, JITTER)
                            };
                            (gun as *mut u8).add(OFF_RATE_TIMER).cast::<f32>().write_unaligned(v);
                            guns.insert(gun, (v, 0, 1));
                            vm.insert(key, (now, now + v as f64, vl, vn));
                            VOLLEY_COUNT.fetch_add(1, Ordering::Relaxed);
                            stretched += 1;
                            if !(if molot { &FIRST_MOLOT_VOLLEY } else { &FIRST_VOLLEY }).swap(true, Ordering::Relaxed) {
                                log::info!(
                                    "hf_elite_pilots: AK-100 volley: first volley of an ally ({ship:#x}), all its {} guns fire together",
                                    if molot { "130 mm" } else { "100 mm" }
                                );
                            }
                        }
                    }
                } else if let Some((start, next, _, _)) = st {
                    // outside the join window: wait for the next volley
                    if now - start > VOLLEY_JOIN && now < next {
                        let want = (next - now) as f32;
                        if t < want - 0.005 {
                            (gun as *mut u8).add(OFF_RATE_TIMER).cast::<f32>().write_unaligned(want);
                            guns.insert(gun, (want, 0, 1));
                        }
                    }
                }
                continue;
            }
            // the timer jumped up: the gun has just fired (t = its stock interval)
            if t > prev + 0.02 && t > 0.0 {
                let now = read::<f64>(CLOCK);
                let f = *factor.get_or_insert_with(|| {
                    let d = *distance.get_or_insert_with(|| target_distance(ship));
                    let (near, far, max) = (fload(&NEAR), fload(&FAR), fload(&MAX_FACTOR));
                    if !d.is_finite() {
                        1.0
                    } else {
                        1.0 + (max - 1.0) * ((d - near) / (far - near)).clamp(0.0, 1.0)
                    }
                });
                // a new burst: its length shrinks with the distance (5 shots point blank down to 1-2 far away)
                let share = ((f - 1.0) / (fload(&MAX_FACTOR) - 1.0).max(0.01)).clamp(0.0, 1.0);
                if click {
                    left = 1;
                    n = 1;
                }
                if left == 0 {
                    let top = 1.0 + (BURST_MAX - 1.0) * (1.0 - share);
                    left = (1.0 + unit(now) * top).floor().clamp(1.0, BURST_MAX) as u32;
                    n = left;
                }
                left -= 1;
                let v = if click {
                    clicked = true;
                    t.max(CLICK_SECONDS * jitter(now, JITTER))
                } else if left > 0 {
                    // inside the burst: near the stock interval, a little uneven
                    t * jitter(now, JITTER * 0.5)
                } else {
                    // the aiming pause after the burst: it makes up the average rate t * f over the burst
                    let n = n.max(1) as f32;
                    t * (n * f - (n - 1.0)).max(1.0) * jitter(now, JITTER)
                };
                if (v - t).abs() > 0.005 {
                    (gun as *mut u8).add(OFF_RATE_TIMER).cast::<f32>().write_unaligned(v);
                    stretched += 1;
                }
                guns.insert(gun, (v, left, n));
            }
        }
    }
    drop(g);
    if clicked {
        CLICKS.fetch_add(1, Ordering::Relaxed);
        if !FIRST_CLICK.swap(true, Ordering::Relaxed) {
            log::info!("hf_elite_pilots: AK-100 click: first click by click volley of an ally ({ship:#x}), one round per gun");
        }
    }
    if dump && !dump_loaded && friend.is_none() {
        dump_done(ship);
    }
    if let Some(f) = friend {
        if friend_held > 0 && DEBUG_LOG.load(Ordering::Relaxed) {
            let now = read::<f64>(CLOCK);
            if let Ok(mut r) = REPORTED.try_lock() {
                let m = r.get_or_insert_with(HashMap::new);
                let key = ship ^ 1; // its own slot, apart from the AK-100 line
                let last = m.get(&key).copied().unwrap_or(f64::NEG_INFINITY);
                if !(now >= last && now - last < 5.0) {
                    m.insert(key, now);
                    log::info!(
                        "hf_elite_pilots: HOLDFIRE {ship:#x} t {now:.2}: {friend_held} gun(s) held, {} {f:#x} in the line of fire",
                        if read::<u8>(f + OFF_AI_FLAG) == 0 { "the player" } else { "ally" }
                    );
                }
            }
        }
        return;
    }
    if (stretched > 0 || held > 0) && DEBUG_LOG.load(Ordering::Relaxed) {
        let now = read::<f64>(CLOCK);
        if let Ok(mut r) = REPORTED.try_lock() {
            let m = r.get_or_insert_with(HashMap::new);
            let last = m.get(&ship).copied().unwrap_or(f64::NEG_INFINITY);
            if !(now >= last && now - last < 5.0) {
                m.insert(ship, now);
                let d = target_distance(ship);
                log::info!(
                    "hf_elite_pilots: AK-100 fire control {ship:#x}: target {d:.0} u, interval x{:.2} ({stretched} gun(s)), {held} holding the reserve{} | volleys {} with {} more gun(s) joined, clicks {} (all allies, total)",
                    factor.unwrap_or(1.0),
                    if click { " | click" } else { "" },
                    VOLLEY_COUNT.load(Ordering::Relaxed),
                    VOLLEY_JOINED.load(Ordering::Relaxed),
                    CLICKS.load(Ordering::Relaxed)
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn far_rounds_wait_for_a_full_magazine() {
        assert!(waits_full(3.0, 4.0, 1.0, 5.0) && waits_full(0.0, 4.0, 1.0, 5.0));
        assert!(!waits_full(4.0, 4.0, 1.0, 5.0));
        // no longer reloading: the last rounds are not kept for ever
        assert!(!waits_full(2.0, 4.0, 7.5, 5.0));
        // one round guns are not concerned
        assert!(!waits_full(0.0, 1.0, 1.0, 5.0));
    }
}
