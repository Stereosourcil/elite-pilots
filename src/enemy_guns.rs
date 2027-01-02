//! Enemy guns: when each enemy ship fires next, how many guns are ready, and the ENEMYGUNS statistics.
//! Split out of lib.rs in v1.38.0.

use crate::*;
use std::collections::HashMap;
use std::sync::Mutex;

/// Seconds before this ship's next round can leave a barrel: the soonest of its live guns (rate and block timers when
/// a round is loaded, the reload timer otherwise). Infinite with no gun.
pub(crate) unsafe fn next_shot(ship: usize) -> f32 {
    let mut best = f32::INFINITY;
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
            let loaded = read::<f32>(gun + OFF_GUN_LOADED);
            let t = if loaded.is_finite() && loaded >= 1.0 {
                read::<f32>(gun + OFF_GUN_RATE_TIMER).max(read::<f32>(gun + OFF_GUN_BLOCK_TIMER)).max(0.0)
            } else {
                read::<f32>(gun + OFF_GUN_LOAD_TIMER).max(0.0)
            };
            if t.is_finite() && t < best {
                best = t;
            }
        }
    }
    best
}

/// v1.38.67: one gun as Part_Tick (0x140054fb0), FireGun (0x140032e60) and AiWeaponController (0x14007a8d0) see it.
#[derive(Clone, Copy)]
pub(crate) struct GunState {
    /// Rounds loaded, rounds in a full magazine.
    pub loaded: f32,
    pub full: f32,
    /// Emptying its magazine (+0x875): fires whatever the aim until it is empty.
    pub latch: bool,
    /// Seconds left on the round being loaded, seconds per round.
    pub load_timer: f32,
    pub per_round: f32,
    /// The trigger was pulled (+0x874), and its delay (+0x870).
    pub pulled: bool,
    pub delay: f32,
    /// Time left before the next round of a burst (+0x86c).
    pub rate: f32,
}

/// The delay between the trigger and the first round of every gun but the player's (s); it runs on below zero, and the
/// gun fires without delay, until TRIGGER_END, then starts again from TRIGGER_DELAY at the next pull.
const TRIGGER_DELAY: f32 = 1.5;
const TRIGGER_END: f32 = -3.0;

/// v1.38.67: seconds before the gun's next round, and whether it is in the middle of a burst. next_shot counted any gun
/// with one round loaded; the AI opens fire with a full magazine only, then the trigger delay runs: from the pull the
/// first round is known 1.5 s ahead (30/12 study: next_shot right within 0.3 s for 25-30 % of the mixed ships' shots).
pub(crate) fn first_round(g: &GunState) -> (f32, bool) {
    let busy = g.latch && g.loaded >= 1.0;
    let ready = if busy || g.loaded >= g.full.max(1.0) {
        0.0
    } else {
        let now = if g.load_timer > 0.0 { g.load_timer } else { g.per_round };
        now + (g.full - g.loaded - 1.0).max(0.0) * g.per_round
    };
    let t = if !g.pulled {
        ready + g.delay.max(0.0)
    } else if ready <= g.delay - TRIGGER_END {
        ready.max(g.delay)
    } else {
        ready + TRIGGER_DELAY
    };
    (t.max(g.rate), busy && g.delay <= 0.0)
}

/// v1.38.67: a ship's next round, of its big guns (100 mm and more) or of its small ones.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Fire {
    pub tau: f32,
    /// Calibre key (foes.rs), 0 when unread.
    pub key: i32,
    /// A burst under way.
    pub going: bool,
}

/// Calibre keys of the big guns: 100, 130, 180, 230 mm (15..=30); under them 37 and 57 mm, over them the rockets.
pub(crate) const BIG_KEYS: std::ops::RangeInclusive<i32> = 15..=30;
/// A gun not firing yet, this far off the aim (rad), or out of its reach by this factor, is not counted.
const FIRE_AIM: f32 = 0.35;
const FIRE_REACH: f32 = 1.1;

/// v1.38.82 (31/12 19:59 log, t 453-462: a 57 mm gun still read as firing 8 s after its last shell, an ally pushed at full
/// power against nothing): the latch stays on until the magazine is empty, even when the gun has stopped. A burst
/// under way whose rounds have not gone down for this long (s) no longer counts.
const SILENT_SECONDS: f64 = 0.8;
/// Not looked at for this long (s): watched afresh.
const WATCH_GAP: f64 = 0.5;

struct Burst {
    loaded: f32,
    changed: f64,
    looked: f64,
    told: bool,
}

/// gun -> its burst
static BURSTS: Mutex<Option<HashMap<usize, Burst>>> = Mutex::new(None);

/// The gun `g` (`firing`: burst under way, trigger delay over) at `now`: (silent, newly so).
fn silent(m: &mut HashMap<usize, Burst>, g: usize, loaded: f32, firing: bool, now: f64) -> (bool, bool) {
    if m.len() > 512 && !m.contains_key(&g) {
        m.clear();
    }
    let b = m.entry(g).or_insert(Burst { loaded, changed: now, looked: now, told: false });
    if !firing || b.loaded != loaded || !(now >= b.looked && now - b.looked < WATCH_GAP) {
        (b.loaded, b.changed, b.told) = (loaded, now, false);
    }
    b.looked = now;
    let quiet = now - b.changed > SILENT_SECONDS;
    let new = quiet && !b.told;
    b.told |= quiet;
    (quiet, new)
}

/// v1.38.83 (31/12 22:48 log: 147 of the 158 silent guns had a full magazine, on the aim, told to fire every 4.5 s): the
/// game's 1.151 check that a gun does not fire through its own hull is put back by hf_qol, by a jump at this place of
/// FireGun. Without that jump guns fire through their hull and nothing is skipped here.
const FIRE_CHECK: usize = 0x140032f22;
const FIRE_CHECK_STOCK: [u8; 4] = [0xf3, 0x0f, 0x5c, 0xcf];
const OFF_MASTER: usize = 0x88;
const OFF_BODY_CODE: usize = 0x28;
/// 360 floats, one a degree from the hull's own angle: 0 = the hull is in the way.
const OFF_SECTORS: usize = 0x508;
/// The hull turns: a gun this close (deg) to an open sector still counts.
const ARC_MARGIN: i32 = 5;

/// gun -> (last seen blocked, its rounds then)
static ARCS: Mutex<Option<HashMap<usize, (f64, f32)>>> = Mutex::new(None);

/// The gun turned by `rel` rad from its hull has it in the way, ARC_MARGIN on each side included.
fn arc_closed(rel: f32, open: impl Fn(usize) -> bool) -> bool {
    if !rel.is_finite() {
        return false;
    }
    let deg = (rel.rem_euclid(std::f32::consts::TAU).to_degrees() as i32).clamp(0, 359);
    (-ARC_MARGIN..=ARC_MARGIN).all(|k| !open((deg + k).rem_euclid(360) as usize))
}

/// The firing sectors of `gun` (360 floats) and the angle of its hull; None when nothing stops it from firing through it
/// (same reading as hf_qol guns.rs is_gun_blocked).
pub(crate) unsafe fn own_hull_sectors(gun: usize) -> Option<(usize, f32)> {
    if read::<[u8; 4]>(FIRE_CHECK) == FIRE_CHECK_STOCK || !foes::has_sectors(gun) {
        return None;
    }
    let (begin, end) = (read::<usize>(gun + OFF_SECTORS), read::<usize>(gun + OFF_SECTORS + 8));
    let mut root = read::<usize>(gun + OFF_NODE_OWNER_PART);
    if !plausible(begin) || end.wrapping_sub(begin) != 360 * 4 || !plausible(root) {
        return None;
    }
    for _ in 0..16 {
        let up = read::<usize>(root + OFF_MASTER);
        if !plausible(up) || read::<u8>(up + OFF_BODY_CODE) & 0x0f != 0x0f {
            break;
        }
        root = up;
    }
    Some((begin, read::<f32>(root + OFF_GUN_ANGLE)))
}

/// `gun` cannot fire: the hull of its own ship is in the way.
unsafe fn own_hull_blocks(gun: usize) -> bool {
    own_hull_sectors(gun).is_some_and(|(begin, hull)| arc_closed(read::<f32>(gun + OFF_GUN_ANGLE) - hull, |i| read::<f32>(begin + i * 4) != 0.0))
}

/// Log only: a gun starts being skipped, or it fired all the same.
unsafe fn arc_log(ship: usize, gun: usize, loaded: f32, now: f64) {
    if !DEBUG_LOG.load(Ordering::Relaxed) {
        return;
    }
    let Ok(mut g) = ARCS.try_lock() else { return };
    let m = g.get_or_insert_with(HashMap::new);
    if m.len() > 512 {
        m.clear();
    }
    let was = m.insert(gun, (now, loaded)).filter(|w| now >= w.0 && now - w.0 < 2.0);
    if was.is_none() {
        log::info!("hf_elite_pilots: HULLBLOCK {gun:#x} of {ship:#x} t {now:.2} | {loaded:.0} rounds, its own hull in the way: not counted");
    } else if was.is_some_and(|w| now - w.0 < 0.1 && loaded < w.1) {
        log::info!("hf_elite_pilots: HULLBLOCK {gun:#x} of {ship:#x} t {now:.2} | FIRED all the same, {loaded:.0} rounds left");
    }
}

/// v1.38.67: when `ship`'s guns fire next at something `distance` away: (any gun, the big ones, the small ones).
/// v1.38.82: `on_us` = its target is the ship that asks; else a burst counts only once its barrel is on the aim.
/// v1.38.83: `skip_blocked`: the guns whose own hull is in the way are left out.
pub(crate) unsafe fn next_fire(ship: usize, distance: f32, on_us: bool, skip_blocked: bool) -> (f32, Option<Fire>, Option<Fire>) {
    let (mut any, mut big, mut small) = (f32::INFINITY, None::<Fire>, None::<Fire>);
    let aim = (read::<f32>(ship + OFF_AI_AIM), read::<f32>(ship + OFF_AI_AIM + 4));
    for (group, reach) in OFF_GUN_GROUPS.into_iter().zip([OFF_REACH_0, OFF_REACH_1]) {
        let (begin, end) = (read::<usize>(ship + group), read::<usize>(ship + group + 8));
        if !plausible(begin) || end <= begin || (end - begin) % LINK_SIZE != 0 || (end - begin) / LINK_SIZE > MAX_GUNS {
            continue;
        }
        let reach = read::<f32>(ship + reach);
        let far = reach.is_finite() && reach > 0.0 && distance > reach * FIRE_REACH;
        for link in (begin..end).step_by(LINK_SIZE) {
            let gun: usize = read(link + OFF_LINK_TARGET);
            if !plausible(gun) || read::<usize>(gun + OFF_NODE_OWNER_PART) != ship || read::<i32>(gun + OFF_STATE) == 0 {
                continue;
            }
            let latch = read::<u8>(gun + OFF_GUN_LATCH) != 0;
            let off = read::<f32>(gun + OFF_GUN_ANGLE) + aim.0.atan2(aim.1);
            let off = (off - (off / std::f32::consts::TAU).round() * std::f32::consts::TAU).abs();
            if (!latch && (far || off > FIRE_AIM)) || (latch && !on_us && off > FIRE_AIM) {
                continue;
            }
            let loaded: f32 = read(gun + OFF_GUN_LOADED);
            let blocked = own_hull_blocks(gun);
            if blocked && skip_blocked {
                arc_log(ship, gun, loaded, read(CLOCK));
                continue;
            }
            let (key, full, time) = foes::gun_stats(gun).unwrap_or((0, 1.0, 0.0));
            let (tau, going) = first_round(&GunState {
                loaded,
                full,
                latch,
                load_timer: read(gun + OFF_GUN_LOAD_TIMER),
                per_round: time / full.max(1.0),
                pulled: read::<u8>(gun + OFF_GUN_PULLED) != 0,
                delay: read(gun + OFF_GUN_BLOCK_TIMER),
                rate: read(gun + OFF_GUN_RATE_TIMER),
            });
            if !tau.is_finite() {
                continue;
            }
            let now = read::<f64>(CLOCK);
            let (quiet, new) = match BURSTS.try_lock() {
                Ok(mut g) => silent(g.get_or_insert_with(HashMap::new), gun, loaded, going, now),
                Err(_) => (false, false),
            };
            if new && DEBUG_LOG.load(Ordering::Relaxed) {
                log::info!(
                    "hf_elite_pilots: SILENTGUN {gun:#x} of {ship:#x} t {now:.2} | calibre {key}, {loaded:.0} of {full:.0} rounds, no shot for {SILENT_SECONDS} s | state {} power {:.1} pulled {} delay {:.2} rate {:.2} load {:.2} | {:.0} deg off the aim, ship target {:#x}, blocked {blocked}",
                    read::<i32>(gun + OFF_STATE),
                    read::<f32>(gun + 0x80c),
                    read::<u8>(gun + OFF_GUN_PULLED),
                    read::<f32>(gun + OFF_GUN_BLOCK_TIMER),
                    read::<f32>(gun + OFF_GUN_RATE_TIMER),
                    read::<f32>(gun + OFF_GUN_LOAD_TIMER),
                    off.to_degrees(),
                    read::<usize>(ship + OFF_TARGET)
                );
            }
            if quiet {
                continue;
            }
            any = any.min(tau);
            let slot = if BIG_KEYS.contains(&key) {
                &mut big
            } else if key < *BIG_KEYS.start() {
                &mut small
            } else {
                continue; // rockets: volley.rs and glide.rs
            };
            if slot.is_none_or(|f| tau < f.tau) {
                *slot = Some(Fire { tau, key, going });
            }
        }
    }
    (any, big, small)
}

/// v1.38.67: `ship` fires proximity shells now (the 100 mm and bigger guns; flags as in specialammo.rs). They go off within
/// 150 u of a hull part ahead of them: about 130 u from the ship's centre to never set one off.
pub(crate) unsafe fn proximity(ship: usize) -> bool {
    read::<u8>(ship + 0xc7d) != 0 && (read::<u8>(ship + 0xc75) != 0 || read::<u8>(ship + 0xc76) != 0)
}

/// v1.38.73: `ship`'s special shell in this battle is the proximity one.
pub(crate) unsafe fn has_proximity(ship: usize) -> bool {
    read::<u8>(ship + 0xc7d) != 0 && read::<u8>(ship + 0xc7c) == 0
}

/// v1.25.2, log only (Stereosourcil, 15/12: measure the enemies' real firing rhythm before fixing STRIKE): every enemy gun
/// is watched once per game tick; a shot = rounds loaded (+0x860) dropping or the rate timer (+0x86c) jumping up.
/// Per gun: time between two shots, rate timer right after a shot, most rounds held. Per enemy ship: a salvo = half of
/// its guns or more fired within GUN_SALVO_WINDOW; then the time until one of its guns can fire again (next_shot <=
/// GUN_READY_EPS) and until half can (guns_ready). ENEMYGUNS line every GUN_WATCH_LOG_SECONDS of game time.
pub(crate) struct GunWatch {
    pub(crate) clock: f64,
    pub(crate) logged: f64,
    /// gun -> (rounds loaded, rate timer, last shot, last seen)
    pub(crate) guns: HashMap<usize, (f32, f32, f64, f64)>,
    /// ship -> (recent shot times, salvo time waiting for the first gun, salvo time waiting for half the guns)
    pub(crate) ships: HashMap<usize, (Vec<f64>, Option<f64>, Option<f64>)>,
    pub(crate) intervals: [u32; 7],
    pub(crate) first_ready: [u32; 7],
    pub(crate) half_ready: [u32; 7],
    pub(crate) rate_sum: f64,
    pub(crate) rate_max: f32,
    pub(crate) rate_n: u32,
    pub(crate) rounds_max: f32,
    pub(crate) shots: u32,
    pub(crate) salvos: u32,
}
pub(crate) static GUN_WATCH: Mutex<Option<GunWatch>> = Mutex::new(None);
pub(crate) const GUN_SALVO_WINDOW: f64 = 0.5;
pub(crate) const GUN_READY_EPS: f32 = 0.05;
pub(crate) const GUN_WATCH_LOG_SECONDS: f64 = 60.0;
/// Bin edges (s) for the ENEMYGUNS histograms: <0.25, 0.25-0.5, 0.5-1, 1-1.5, 1.5-2, 2-3, >= 3.
pub(crate) const GUN_BINS: [f64; 6] = [0.25, 0.5, 1.0, 1.5, 2.0, 3.0];

pub(crate) fn gun_bin(t: f64) -> usize {
    GUN_BINS.iter().position(|&e| t < e).unwrap_or(GUN_BINS.len())
}

pub(crate) unsafe fn watch_enemy_guns(enemies: &[usize], now: f64) {
    if !now.is_finite() {
        return;
    }
    let Ok(mut g) = GUN_WATCH.try_lock() else { return };
    let w = g.get_or_insert_with(|| GunWatch {
        clock: f64::NAN,
        logged: now,
        guns: HashMap::new(),
        ships: HashMap::new(),
        intervals: [0; 7],
        first_ready: [0; 7],
        half_ready: [0; 7],
        rate_sum: 0.0,
        rate_max: 0.0,
        rate_n: 0,
        rounds_max: 0.0,
        shots: 0,
        salvos: 0,
    });
    if w.clock == now {
        return; // already watched this game tick (another ally)
    }
    if now < w.clock || now < w.logged {
        // new battle (clock restarted)
        w.guns.clear();
        w.ships.clear();
        w.logged = now;
    }
    w.clock = now;
    for &ship in enemies {
        let mut fired = 0u32;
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
                let loaded = read::<f32>(gun + OFF_GUN_LOADED);
                let rate = read::<f32>(gun + OFF_GUN_RATE_TIMER);
                if !loaded.is_finite() || !rate.is_finite() {
                    continue;
                }
                if loaded > w.rounds_max {
                    w.rounds_max = loaded;
                }
                match w.guns.get_mut(&gun) {
                    Some(e) => {
                        let shot = loaded < e.0 - 0.5 || rate > e.1 + 0.05;
                        if shot {
                            fired += 1;
                            w.shots += 1;
                            if e.2.is_finite() {
                                w.intervals[gun_bin(now - e.2)] += 1;
                            }
                            e.2 = now;
                            if rate > 0.0 {
                                w.rate_sum += rate as f64;
                                w.rate_n += 1;
                                if rate > w.rate_max {
                                    w.rate_max = rate;
                                }
                            }
                        }
                        e.0 = loaded;
                        e.1 = rate;
                        e.3 = now;
                    }
                    None => {
                        w.guns.insert(gun, (loaded, rate, f64::NAN, now));
                    }
                }
            }
        }
        let (ready, total) = guns_ready(ship, 0.0);
        let first_ok = next_shot(ship) <= GUN_READY_EPS;
        let half_ok = total > 0 && ready * 2 >= total;
        let e = w.ships.entry(ship).or_insert((Vec::new(), None, None));
        for _ in 0..fired {
            e.0.push(now);
        }
        e.0.retain(|&t| now - t < GUN_SALVO_WINDOW);
        if total > 0 && fired > 0 && (e.0.len() as u32) * 2 >= total && e.1.is_none() && e.2.is_none() {
            e.1 = Some(now);
            e.2 = Some(now);
            e.0.clear();
            w.salvos += 1;
        }
        // measured from the next tick on (the shot tick itself still shows the old timers)
        if let Some(t0) = e.1 {
            if now > t0 && first_ok {
                w.first_ready[gun_bin(now - t0)] += 1;
                e.1 = None;
            }
        }
        if let Some(t0) = e.2 {
            if now > t0 && half_ok {
                w.half_ready[gun_bin(now - t0)] += 1;
                e.2 = None;
            }
        }
    }
    w.guns.retain(|_, v| now - v.3 < 10.0);
    if now - w.logged >= GUN_WATCH_LOG_SECONDS {
        let rate_avg = if w.rate_n > 0 { w.rate_sum / w.rate_n as f64 } else { f64::NAN };
        log::info!(
            "hf_elite_pilots: ENEMYGUNS {:.0} s | shots {} | gun interval {:?} | rate timer after shot avg {:.2} max {:.2} | rounds max {:.0} | salvos {} | first gun ready after {:?} | half ready after {:?} | bins <0.25 <0.5 <1 <1.5 <2 <3 >=3",
            now - w.logged, w.shots, w.intervals, rate_avg, w.rate_max, w.rounds_max, w.salvos, w.first_ready, w.half_ready
        );
        w.logged = now;
        w.intervals = [0; 7];
        w.first_ready = [0; 7];
        w.half_ready = [0; 7];
        w.rate_sum = 0.0;
        w.rate_max = 0.0;
        w.rate_n = 0;
        w.shots = 0;
        w.salvos = 0;
    }
}

/// v1.38.84: seconds until the first of `ship`'s working guns whose calibre key passes `pick` can open fire: the AI waits
/// for a full magazine (first_round). None without such a gun, or when one cannot be read.
pub(crate) unsafe fn opens_fire_in(ship: usize, pick: impl Fn(i32) -> bool) -> Option<f32> {
    let mut best: Option<f32> = None;
    let read_all = each_gun(ship, |_, key, g| {
        let tau = first_round(&g).0;
        if pick(key) && tau.is_finite() {
            best = Some(best.map_or(tau, |b: f32| b.min(tau)));
        }
    });
    best.filter(|_| read_all)
}

/// Calls `f` with each of `ship`'s working guns (part, calibre key, state); false when one cannot be read.
unsafe fn each_gun(ship: usize, mut f: impl FnMut(usize, i32, GunState)) -> bool {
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
            let Some((key, full, time)) = foes::gun_stats(gun) else { return false };
            let state = GunState {
                loaded: read(gun + OFF_GUN_LOADED),
                full,
                latch: read::<u8>(gun + OFF_GUN_LATCH) != 0,
                load_timer: read(gun + OFF_GUN_LOAD_TIMER),
                per_round: time / full.max(1.0),
                pulled: read::<u8>(gun + OFF_GUN_PULLED) != 0,
                delay: read(gun + OFF_GUN_BLOCK_TIMER),
                rate: read(gun + OFF_GUN_RATE_TIMER),
            };
            f(gun, key, state);
        }
    }
    true
}

/// v1.38.89 (brawl.rs): what `ship`'s guns of the calibre `key` can do: guns that can fire now, rounds loaded.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Salvo {
    pub ready: u32,
    pub rounds: f32,
}

pub(crate) unsafe fn salvo(ship: usize, key: i32) -> Salvo {
    let mut s = Salvo::default();
    each_gun(ship, |_, k, g| {
        if k == key {
            s.ready += (first_round(&g).0 <= 0.5) as u32;
            s.rounds += if g.loaded.is_finite() { g.loaded } else { 0.0 };
        }
    });
    s
}

/// v1.38.89: a rocket launcher of `ship` is in the middle of its salvo.
pub(crate) unsafe fn rockets_left(ship: usize) -> bool {
    let mut left = false;
    each_gun(ship, |_, k, g| left |= k > *BIG_KEYS.end() && g.latch && g.loaded >= 1.0);
    left
}

/// v1.14.3: (guns ready within `within` s, working guns) of `ship`, read as next_shot does.
pub(crate) unsafe fn guns_ready(ship: usize, within: f32) -> (u32, u32) {
    let (mut ready, mut total) = (0u32, 0u32);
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
            let loaded = read::<f32>(gun + OFF_GUN_LOADED);
            let t = if loaded.is_finite() && loaded >= 1.0 {
                read::<f32>(gun + OFF_GUN_RATE_TIMER).max(read::<f32>(gun + OFF_GUN_BLOCK_TIMER)).max(0.0)
            } else {
                read::<f32>(gun + OFF_GUN_LOAD_TIMER).max(0.0)
            };
            total += 1;
            if t.is_finite() && t <= within {
                ready += 1;
            }
        }
    }
    (ready, total)
}

/// An enemy that has just emptied its magazines (v0.36): it has guns, and none holds a loaded round. Until one
/// is loaded again it cannot shoot, so it is no threat (shells already in the air are still dodged).
pub(crate) unsafe fn disarmed(ship: usize) -> bool {
    let mut guns = 0usize;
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
            guns += 1;
            let loaded = read::<f32>(gun + OFF_GUN_LOADED);
            if !loaded.is_finite() || loaded >= 1.0 {
                return false;
            }
            // Empty and actually reloading (its load timer runs); a gun with no load timer at all (load time 0 in
            // its stats) may fire without a magazine, so it counts as armed.
            let timer = read::<f32>(gun + OFF_GUN_LOAD_TIMER);
            if !(timer > 0.0) {
                return false;
            }
        }
    }
    guns > 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hull_in_the_way() {
        // open from 100 to 200 deg
        let open = |i: usize| (100..200).contains(&i);
        let at = |deg: f32| arc_closed(deg.to_radians(), open);
        assert!(at(0.0) && at(90.0) && at(-90.0) && at(359.9) && at(720.5));
        // open, about to open, the same angle a turn away
        assert!(!at(150.0) && !at(96.0) && !at(203.0) && !at(-210.0) && !at(510.0));
        assert!(!arc_closed(f32::NAN, |_| false));
    }

    #[test]
    fn a_burst_that_stopped() {
        let mut m = HashMap::new();
        let at = |i: i32| 100.0 + i as f64 * 0.1;
        // a round every 0.3 s, then none
        for i in 0..12 {
            assert!(!silent(&mut m, 1, 20.0 - (i / 3) as f32, true, at(i)).0);
        }
        for i in 12..17 {
            assert_eq!(silent(&mut m, 1, 17.0, true, at(i)), (false, false));
        }
        assert_eq!(silent(&mut m, 1, 17.0, true, at(18)), (true, true));
        assert_eq!(silent(&mut m, 1, 17.0, true, at(19)), (true, false));
        // it fires again; waiting for its trigger delay; not looked at for a while
        assert!(!silent(&mut m, 1, 16.0, true, at(20)).0);
        assert!(!silent(&mut m, 1, 16.0, false, at(24)).0 && !silent(&mut m, 1, 16.0, true, at(28)).0);
        assert!(!silent(&mut m, 1, 16.0, true, at(90)).0);
    }

    #[test]
    fn two_rounds_before_it_fires() {
        // 31/12 23:27 log: 180 mm guns fire every 11.7 s; one round of two loaded is not ready yet
        let gun = GunState { loaded: 0.0, full: 2.0, latch: false, load_timer: 5.0, per_round: 5.1, pulled: false, delay: 1.5, rate: 0.0 };
        assert!((first_round(&gun).0 - 11.6).abs() < 0.01);
        assert!((first_round(&GunState { loaded: 1.0, ..gun }).0 - 6.5).abs() < 0.01);
        // a round left in a burst under way still counts
        assert_eq!(first_round(&GunState { loaded: 1.0, latch: true, pulled: true, delay: -0.2, ..gun }).0, 0.0);
    }

    #[test]
    fn first_round_of_a_gun() {
        let rest = GunState { loaded: 4.0, full: 4.0, latch: false, load_timer: 0.0, per_round: 1.0, pulled: false, delay: 1.5, rate: 0.0 };
        assert_eq!(first_round(&rest), (1.5, false));
        // the trigger pulled 0.9 s ago
        assert_eq!(first_round(&GunState { latch: true, pulled: true, delay: 0.6, ..rest }), (0.6, false));
        // in the burst
        assert_eq!(first_round(&GunState { latch: true, pulled: true, delay: -0.4, loaded: 2.0, rate: 0.2, ..rest }), (0.2, true));
        // two rounds loaded of four, no burst: 0.5 s + 1 s more, no delay left; later than that the delay starts again
        let loading = GunState { loaded: 2.0, load_timer: 0.5, pulled: true, delay: -1.0, ..rest };
        assert_eq!(first_round(&loading), (1.5, false));
        assert_eq!(first_round(&GunState { delay: -2.0, ..loading }), (3.0, false));
    }
}
