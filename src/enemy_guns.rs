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
