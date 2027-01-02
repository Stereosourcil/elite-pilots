//! v1.38.30 (Stereosourcil, 26/12: "pour ceux possédant le 37mm, quand des missiles approchent d'eux, qu'ils gardent leur
//! chargeur pour ensuite tirer des petit burst sur les missiles une fois assez proche" and "éviter aux alliés de tirer
//! sur des missiles qui ne sont pas sur eux").
//!
//! aiShipDriver (0x1400739c0) sets each tick a second target, the threat (Creature link +0xb10, node +0xb18), chosen by
//! 0x14006c100 from the threat list: aircraft and enemy missiles within the ship's radius + 500 u, those aimed at the
//! ship first, else any missile whose heading is less than 90 degrees off the ship. AiWeaponController (0x14007a8d0),
//! later in the same tick, points every gun at the threat instead of the ship's target. A gun starts only with a full
//! magazine (+0x860), then its latch (+0x875) keeps it firing, without any aim test, until it is empty. The 37 mm
//! (calibre key 5) empties its 50 rounds in 1.5 s and takes 20 s to load them.
//!
//! From the steering hook, between the two (no hook of its own):
//! - a threat that is a missile not following this ship is taken off the link: the guns stay on the ship's target;
//! - while a missile follows the ship within HOLD_DISTANCE, its 37 mm hold (rate timer +0x86c, latch cleared);
//! - once that missile is within the ship's radius + `light_gun_missile_distance`, they fire at it in bursts of
//!   `light_gun_missile_burst` rounds, whatever is left in the magazine: the latch is set while the gun points along
//!   the aim (+0xbf8) and cleared after each burst. A ship with 37 mm only aims PRE_AIM u earlier.
//! v1.38.31 (Stereosourcil: "on peut accepter que le 37mm tire sur le missile même s'il n'est pas pour lui. A condition
//! bien sur que l'allié ne soit pas dans la ligne de mire"): a ship with 37 mm only, no missile following it, also
//! fires its bursts at the nearest enemy missile within the same distance that comes closer or follows a friend. With
//! bigger guns it does not: the game gives all the guns of a ship one aim. Never with the player or another ally near
//! the line of fire, before or behind the missile (FRIEND_*), and that also goes for the missiles following it.
//! v1.38.34 (Stereosourcil: "si aucun missile n'est sur lui, qu'il puisse se permettre de tirer sur des missiles assez loin
//! avec un plus grand burst"): while no missile follows such a ship, it fires at the others from
//! `light_gun_far_distance` (1200; the shell flies 1000 u/s, the controller leads the missile), in bursts of
//! `light_gun_far_burst` rounds beyond the short distance. FAR_RESERVE rounds stay in each magazine for the near ones.
//! v1.38.36 (Stereosourcil's correction, 26/12 21:58 log +5.0 s, a missile coming at the player: "J'aurais voulu qu'il tir
//! avec ces 37mm sur ce missile qui arrive vers moi la"): 7 to 16 rounds per gun early in the battle, all under
//! FAR_RESERVE. A far missile following the player or an ally: fired at from HUNTED_START rounds, down to HUNTED_RESERVE.
//! v1.38.37 (Stereosourcil: "il a plusieurs canons qui couvrent tous les angles mort"): the same missile was not fired at
//! within 500 u either. The game turns each gun (0x140053870) so that its own line passes through the point at the
//! target's distance on the ship's aim; the test here compared the gun with the ship's aim itself, which a gun mounted
//! off that line never matches near the missile (30 u off at 300 u: 6 degrees, 2.9 allowed). Now from the gun's place.
//! v1.38.92 (Stereosourcil, 01/01: "il faut pas que les alliés utilisent autre chose que le 37mm pour tirer sur les
//! missiles, à moins d'avoir des proximity fuse"): a ship without 37 mm rounds nor proximity shells keeps its guns on
//! its target. Else its other guns hold while the aim is on the missile, and until they are back on the target; the
//! guns of 100 to 230 mm of a ship with proximity shells fire them at it, whatever specialammo.rs says of the target.
//! The rate timer is only ever raised, so HOLDFIRE (a friend in the line of fire) still holds these guns.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Mutex;

use super::*;

const OFF_THREAT: usize = 0xb18;
const OFF_SHIP_TARGET: usize = 0xb00;
/// Node_GetWorldPosition(node, out): the game's own, checked at start-up.
const WORLD_POSITION: usize = 0x1_4004_8b60;
const WORLD_POSITION_BYTES: [u8; 19] =
    [0x40, 0x53, 0x48, 0x83, 0xec, 0x20, 0x33, 0xc0, 0x48, 0x8b, 0xda, 0x48, 0x89, 0x02, 0x48, 0x8b, 0x01, 0xff, 0x90];
type WorldPositionFn = unsafe extern "C" fn(usize, *mut [f32; 2]) -> usize;
static WORLD_READY: AtomicBool = AtomicBool::new(false);
/// A gun also counts as aimed when its line passes this close to the aim point (u): more than AIM_TOLERANCE under 300 u.
const AIM_MISS: f32 = 15.0;
/// Missiles following the ship from this far (u) make its 37 mm hold.
const HOLD_DISTANCE: f32 = 2500.0;
/// The game's own threat range beyond the ship's radius (u).
const GAME_RANGE: f32 = 500.0;
const PRE_AIM: f32 = 400.0;
/// Rate timer of a held gun (s): it fires again this long after the hold at most.
const HOLD: f32 = 0.1;
const BURST_PAUSE: f64 = 0.25;
/// The controller itself fires within 0.025 rad; the aim read here is one tick old.
const AIM_TOLERANCE: f32 = 0.05;
/// The same for a far missile (30 u at 1200 u).
const FAR_AIM_TOLERANCE: f32 = 0.025;
/// Rounds a gun keeps when it fires at far missiles.
const FAR_RESERVE: f32 = 16.0;
/// The same while that missile follows the player or another ally, and the rounds needed to start a burst at it.
const HUNTED_RESERVE: f32 = 2.0;
const HUNTED_START: f32 = 8.0;
/// 37 mm rounds (all guns) a ship with bigger guns needs to turn to a missile; once turned, one is enough.
const TAKE_ROUNDS: f32 = 8.0;
/// After a missile, the other guns hold until they are this near their target's line (rad), at most BACK_SECONDS.
const BACK_TOLERANCE: f32 = 0.1;
const BACK_SECONDS: f64 = 1.0;
const GUNS_REREAD: f64 = 1.0;
const FORGET: f64 = 3.0;
/// A friend is in the line of fire within its radius + half ours + FRIEND_MARGIN + FRIEND_SPREAD x its distance along
/// it (firecontrol.rs's HOLDFIRE values), up to FRIEND_RANGE.
const FRIEND_MARGIN: f32 = 40.0;
const FRIEND_SPREAD: f32 = 0.04;
const FRIEND_RANGE: f32 = 3000.0;

static GUARD: AtomicBool = AtomicBool::new(true);
static OWN_ONLY: AtomicBool = AtomicBool::new(true);
static DISTANCE: AtomicU32 = AtomicU32::new(0x43fa_0000); // 500.0
static BURST: AtomicU32 = AtomicU32::new(8);
static FAR_DISTANCE: AtomicU32 = AtomicU32::new(0x4496_0000); // 1200.0
static FAR_BURST: AtomicU32 = AtomicU32::new(20);

struct Entry {
    seen: f64,
    guns_at: f64,
    light: Vec<usize>,
    /// The other guns, and whether they can fire proximity shells.
    others: Vec<(usize, bool)>,
    /// The aim is on a missile; last time it was.
    at_missile: bool,
    last_aimed: f64,
    /// Every gun of the ship is a 37 mm.
    only_light: bool,
    /// The missile the guns aim at, since when; 0 = none.
    missile: usize,
    since: f64,
    holding: bool,
    /// Per gun: rounds left at the start of the burst (none yet: NaN), pause end.
    bursts: HashMap<usize, (f32, f64)>,
    /// For the log: rounds loaded when the hold began, rounds fired at `missile`, its last distance.
    fired: f32,
    distance: f32,
    ignored: usize,
    blocked: bool,
    /// For the log, gun ticks within the firing distance: all, too few rounds, off the aim, a friend in the line, no
    /// ship target; and the smallest aim error (rad).
    why: [u32; 5],
    error: f32,
    /// v1.38.38, for the log (0 rounds twice with a clear line, 22:28 log): gun ticks told to fire, of which with the
    /// rate timer running, the block timer (+0x870) running, the latch found cleared since the last tick.
    told: [u32; 4],
}

static STATE: Mutex<Option<HashMap<usize, Entry>>> = Mutex::new(None);

pub fn configure(guard: bool, own_only: bool, distance: f32, burst: u32, far_distance: f32, far_burst: u32) {
    GUARD.store(guard, Ordering::Relaxed);
    OWN_ONLY.store(own_only, Ordering::Relaxed);
    let distance = if distance.is_finite() { distance.clamp(100.0, 2000.0) } else { 500.0 };
    DISTANCE.store(distance.to_bits(), Ordering::Relaxed);
    BURST.store(burst.clamp(1, 50), Ordering::Relaxed);
    let far = if far_distance.is_finite() { far_distance.clamp(0.0, 2500.0) } else { 1200.0 };
    FAR_DISTANCE.store(far.to_bits(), Ordering::Relaxed);
    FAR_BURST.store(far_burst.clamp(1, 50), Ordering::Relaxed);
    log::info!(
        "hf_elite_pilots: MGUN 37 mm kept for the missiles following the ship: {guard} (fire within {distance:.0} u, bursts of {}), others' missiles only by ships with 37 mm alone and a clear line: {own_only} (within {far:.0} u, bursts of {} when far)",
        burst.clamp(1, 50),
        far_burst.clamp(1, 50)
    );
}

pub fn enabled() -> bool {
    GUARD.load(Ordering::Relaxed) || OWN_ONLY.load(Ordering::Relaxed)
}

/// The guns the game gives proximity shells: 100 to 230 mm, first group.
fn proximity_gun(key: i32, group: usize) -> bool {
    group == 0 && (15..=30).contains(&key)
}

/// A ship may turn its guns to a missile: `light` rounds of 37 mm (`on` = turned already), or `prox` guns to fire
/// proximity shells.
fn may_turn(light: f32, on: bool, prox: bool) -> bool {
    prox || light >= if on { 1.0 } else { TAKE_ROUNDS }
}

/// The aim of `ship` is on a missile (specialammo.rs).
pub fn at_missile(ship: usize, now: f64) -> bool {
    STATE.try_lock().is_ok_and(|g| g.as_ref().and_then(|m| m.get(&ship)).is_some_and(|e| e.at_missile && now >= e.seen && now - e.seen < 0.5))
}

/// Holds a gun without ending its salvo.
unsafe fn pause(gun: usize) {
    let p = (gun + OFF_GUN_RATE_TIMER) as *mut f32;
    let t = p.read_unaligned();
    if !(t.is_finite() && t >= HOLD) {
        p.write_unaligned(HOLD);
    }
}

/// The ship's working 37 mm guns, and the others (can they fire proximity shells?).
unsafe fn light_guns(ship: usize) -> (Vec<usize>, Vec<(usize, bool)>) {
    let (mut light, mut others) = (Vec::new(), Vec::new());
    for (nr, group) in OFF_GUN_GROUPS.into_iter().enumerate() {
        let (begin, end) = (read::<usize>(ship + group), read::<usize>(ship + group + 8));
        if !plausible(begin) || end <= begin || (end - begin) % LINK_SIZE != 0 || (end - begin) / LINK_SIZE > MAX_GUNS {
            continue;
        }
        for link in (begin..end).step_by(LINK_SIZE) {
            let gun: usize = read(link + OFF_LINK_TARGET);
            if !plausible(gun) || read::<usize>(gun + OFF_NODE_OWNER_PART) != ship {
                continue;
            }
            match foes::calibre(gun) {
                Some(foes::LIGHT_KEY) => light.push(gun),
                key => others.push((gun, key.is_some_and(|k| proximity_gun(k, nr)))),
            }
        }
    }
    (light, others)
}

/// The gun is still a live part of the ship (it may be shot off between two reads of the list).
unsafe fn mounted(gun: usize, ship: usize) -> bool {
    plausible(gun) && read::<i32>(gun + OFF_STATE) != 0 && read::<usize>(gun + OFF_NODE_OWNER_PART) == ship
}

unsafe fn hold(gun: usize) {
    let p = (gun + OFF_GUN_RATE_TIMER) as *mut f32;
    let t = p.read_unaligned();
    if !(t.is_finite() && t >= HOLD) {
        p.write_unaligned(HOLD);
    }
    ((gun + OFF_GUN_LATCH) as *mut u8).write_unaligned(0);
}

unsafe fn rounds(guns: &[usize]) -> f32 {
    guns.iter().map(|&g| read::<f32>(g + OFF_GUN_LOADED)).filter(|r| r.is_finite()).sum()
}

/// Checks the bytes of Node_GetWorldPosition; without it the guns are tested from the ship's centre, as before.
pub unsafe fn check() -> Result<(), String> {
    let found = std::slice::from_raw_parts(WORLD_POSITION as *const u8, WORLD_POSITION_BYTES.len());
    if found != &WORLD_POSITION_BYTES[..] {
        return Err(format!("Node_GetWorldPosition {WORLD_POSITION:#x}: unexpected bytes {found:02x?}"));
    }
    WORLD_READY.store(true, Ordering::Relaxed);
    Ok(())
}

/// Angle between the gun and the line from its own place to the aim point, `distance` u away on the ship's aim of the
/// last tick (angles as the game's: -atan2(x, y)).
unsafe fn aim_error(gun: usize, ship: usize, distance: f32) -> f32 {
    let (ax, ay) = (read::<f32>(ship + OFF_AI_AIM), read::<f32>(ship + OFF_AI_AIM + 4));
    if !(ax.hypot(ay) > 0.1) {
        return f32::INFINITY;
    }
    let (mut tx, mut ty) = (ax, ay);
    if WORLD_READY.load(Ordering::Relaxed) {
        let mut p = [0.0f32; 2];
        let position: WorldPositionFn = std::mem::transmute(WORLD_POSITION);
        position(gun, &mut p);
        let k = distance / ax.hypot(ay);
        let x = read::<f32>(ship + OFF_POS_X) + ax * k - p[0];
        let y = read::<f32>(ship + OFF_POS_Y) + ay * k - p[1];
        if x.is_finite() && y.is_finite() && x.hypot(y) > 1.0 {
            (tx, ty) = (x, y);
        }
    }
    let off = read::<f32>(gun + OFF_GUN_ANGLE) + tx.atan2(ty);
    let off = off - (off / std::f32::consts::TAU).round() * std::f32::consts::TAU;
    off.abs()
}

/// The player's ship or another ally near the line from `ship` along (ux, uy).
unsafe fn friend_along(ship: usize, sx: f32, sy: f32, radius: f32, ux: f32, uy: f32) -> bool {
    let (begin, end) = (read::<usize>(CREATURES_BEGIN), read::<usize>(CREATURES_END));
    if !plausible(begin) || end <= begin {
        return false;
    }
    for slot in (begin..end).step_by(0x18).take(MAX_CREATURES) {
        let f: usize = read(slot + 8);
        if f == ship || !live_ship(f) || !(read::<f32>(f + OFF_SIDE) > 0.0) {
            continue;
        }
        let (dx, dy) = (read::<f32>(f + OFF_POS_X) - sx, read::<f32>(f + OFF_POS_Y) - sy);
        let along = dx * ux + dy * uy;
        if !(along > 0.0 && along < FRIEND_RANGE) {
            continue;
        }
        let r = read::<f32>(f + OFF_RADIUS);
        let r = if r.is_finite() { r.clamp(0.0, 600.0) } else { 0.0 };
        if (dx * uy - dy * ux).abs() < r + 0.5 * radius + FRIEND_MARGIN + FRIEND_SPREAD * along {
            return true;
        }
    }
    false
}

/// A friend near the line to `body`, or near the ship's aim of the last tick with `aim`.
unsafe fn line_blocked(ship: usize, sx: f32, sy: f32, radius: f32, body: usize, aim: bool) -> bool {
    let (dx, dy) = (read::<f32>(body + OFF_BODY_POS_X) - sx, read::<f32>(body + OFF_BODY_POS_Y) - sy);
    let d = dx.hypot(dy);
    if !(d > 1.0) || friend_along(ship, sx, sy, radius, dx / d, dy / d) {
        return true;
    }
    let (ax, ay) = (read::<f32>(ship + OFF_AI_AIM), read::<f32>(ship + OFF_AI_AIM + 4));
    let a = ax.hypot(ay);
    aim && a > 0.1 && friend_along(ship, sx, sy, radius, ax / a, ay / a)
}

/// The nearest enemy missile following `ship` and, with `others`, the nearest other one within that distance that comes
/// closer or follows a friend, with a clear line of fire; each with its distance.
unsafe fn nearest_missiles(ship: usize, sx: f32, sy: f32, radius: f32, now: f64, others: Option<f32>) -> [Option<(usize, f32)>; 2] {
    let mut best: [Option<(usize, f32)>; 2] = [None, None];
    let Ok(mut missiles) = MISSILES.try_lock() else { return best };
    refresh_missiles(&mut missiles, now);
    for (&body, m) in missiles.bodies.iter().zip(missiles.list.iter()) {
        // the list is up to 0.1 s old
        if !missiles::in_level(body) {
            continue;
        }
        // v1.38.32: the side flag (m.5) reads 0 on missiles, so 1.38.30 and 1.38.31 never saw one: an enemy missile is
        // one that follows a friendly ship, or did in the last MISSILE_MEMORY_SECONDS
        let hostile = m.5 || missiles::follows_friend(body) || missiles.recent.iter().any(|r| r.0 == body);
        if !hostile || !missiles::is_missile(body) {
            continue;
        }
        let (dx, dy) = (read::<f32>(body + OFF_BODY_POS_X) - sx, read::<f32>(body + OFF_BODY_POS_Y) - sy);
        let d = dx.hypot(dy);
        let own = missiles::follows(body, ship);
        let slot = if own { 0 } else { 1 };
        if !d.is_finite() || best[slot].is_some_and(|b| d >= b.1) {
            continue;
        }
        if !own {
            let closing = dx * m.3 + dy * m.4 < 0.0;
            if !others.is_some_and(|reach| d <= reach) || !(closing || missiles::follows_friend(body)) || line_blocked(ship, sx, sy, radius, body, false) {
                continue;
            }
        }
        best[slot] = Some((body, d));
    }
    best
}

/// Every steering tick of an allied AI ship.
pub unsafe fn tick(ship: usize, now: f64) {
    if !now.is_finite() || !live_ship(ship) || !(read::<f32>(ship + OFF_SIDE) > 0.0) || read::<u8>(ship + OFF_AI_FLAG) == 0 {
        return;
    }
    let (sx, sy) = (read::<f32>(ship + OFF_POS_X), read::<f32>(ship + OFF_POS_Y));
    let radius = read::<f32>(ship + OFF_RADIUS);
    if !(sx.is_finite() && sy.is_finite() && radius.is_finite()) {
        return;
    }
    let radius = radius.clamp(0.0, 600.0);
    let debug = DEBUG_LOG.load(Ordering::Relaxed);
    let Ok(mut g) = STATE.try_lock() else { return };
    let m = g.get_or_insert_with(HashMap::new);
    if m.len() > 64 {
        m.retain(|_, e| now >= e.seen && now - e.seen < FORGET);
    }
    if m.get(&ship).is_some_and(|e| now < e.seen || now - e.seen > FORGET) {
        m.remove(&ship);
    }
    let e = m.entry(ship).or_insert_with(|| Entry {
        seen: now,
        guns_at: f64::NEG_INFINITY,
        light: Vec::new(),
        others: Vec::new(),
        at_missile: false,
        last_aimed: f64::NEG_INFINITY,
        only_light: false,
        missile: 0,
        since: now,
        holding: false,
        bursts: HashMap::new(),
        fired: 0.0,
        distance: 0.0,
        ignored: 0,
        blocked: false,
        why: [0; 5],
        error: f32::INFINITY,
        told: [0; 4],
    });
    e.seen = now;

    if now - e.guns_at >= GUNS_REREAD {
        (e.light, e.others) = light_guns(ship);
        e.only_light = e.others.is_empty();
        e.guns_at = now;
    }
    e.light.retain(|&gun| mounted(gun, ship));
    e.others.retain(|g| mounted(g.0, ship));
    // v1.38.92: 37 mm or proximity shells only
    let strict = OWN_ONLY.load(Ordering::Relaxed);
    let proximity = read::<u8>(ship + specialammo::OFF_HAS_PROXY) != 0;
    let turn = !strict || e.only_light && !e.light.is_empty() || may_turn(rounds(&e.light), e.at_missile, proximity && e.others.iter().any(|g| g.1));
    let guard = GUARD.load(Ordering::Relaxed) && !e.light.is_empty();
    let reach = radius + f32::from_bits(DISTANCE.load(Ordering::Relaxed));
    let far_reach = reach.max(radius + f32::from_bits(FAR_DISTANCE.load(Ordering::Relaxed)));
    // a ship with bigger guns turns them all toward the missile only where the game would
    let aim_reach = if e.only_light { reach + PRE_AIM } else { reach.min(radius + GAME_RANGE) };
    let (mut near, mut target, mut other) = (None, 0, false);
    if guard {
        let [own, free] = nearest_missiles(ship, sx, sy, radius, now, e.only_light.then_some(far_reach));
        near = own.filter(|n| n.1 < HOLD_DISTANCE);
        target = near.filter(|n| turn && n.1 <= aim_reach).map_or(0, |n| n.0);
        // the rounds are kept for its own missiles first
        if near.is_none() && free.is_some() {
            near = free;
            target = free.map_or(0, |n| n.0);
            other = true;
        }
    }
    // the game's choice: no missile that follows someone else, unless chosen above
    let threat = read::<usize>(ship + OFF_THREAT);
    if OWN_ONLY.load(Ordering::Relaxed) && threat != target && missiles::is_missile(threat) && !(turn && missiles::follows(threat, ship)) {
        target::set_threat(ship, 0);
        if debug && e.ignored != threat {
            e.ignored = threat;
            if missiles::follows(threat, ship) {
                log::info!("hf_elite_pilots: MGUN {ship:#x} t {now:.2} | missile {threat:#x} follows it, no 37 mm round nor proximity shell: {} gun(s) stay on the target", e.others.len());
            } else {
            log::info!("hf_elite_pilots: MGUN {ship:#x} t {now:.2} | missile {threat:#x} does not follow it: not a target");
            }
        }
    }
    if strict {
        let aimed = if target != 0 { target } else { read::<usize>(ship + OFF_THREAT) };
        let on = aimed != 0 && missiles::is_missile(aimed);
        if debug && on && !e.at_missile && !e.others.is_empty() {
            let prox = if proximity { e.others.iter().filter(|g| g.1).count() } else { 0 };
            log::info!("hf_elite_pilots: MGUN {ship:#x} t {now:.2} | aim on missile {aimed:#x}: {prox} gun(s) with proximity shells fire, {} other(s) hold", e.others.len() - prox);
        }
        if on {
            e.last_aimed = now;
            if proximity {
                specialammo::proximity_now(ship);
            }
        } else if e.at_missile && proximity {
            specialammo::draw_again(ship);
        }
        e.at_missile = on;
        // back to the target: a salvo under way fires without any aim test
        let node = read::<usize>(ship + OFF_SHIP_TARGET);
        let back = !on && now > e.last_aimed && now - e.last_aimed < BACK_SECONDS && plausible(node);
        if on || back {
            let d = if back { (read::<f32>(node + OFF_POS_X) - sx).hypot(read::<f32>(node + OFF_POS_Y) - sy) } else { 0.0 };
            for &(gun, prox) in &e.others {
                let wait = if on { !(prox && proximity) } else { now - e.last_aimed < 0.05 || !(aim_error(gun, ship, d) <= BACK_TOLERANCE) };
                if wait {
                    pause(gun);
                }
            }
        }
    }
    if !guard {
        return;
    }
    if target != e.missile {
        if debug && e.missile != 0 && (e.fired > 0.0 || e.why[0] > 0) {
            let gone = !missiles::in_level(e.missile) || !missiles::is_missile(e.missile);
            log::info!(
                "hf_elite_pilots: MGUN {ship:#x} t {now:.2} | {:.0} round(s) at missile {:#x}, {} at {:.0} u | {:.0} left | gun ticks in reach {}: few rounds {}, off the aim {} (best {:.1} deg), friend in the line {}, no ship target {} | told to fire {}: rate timer {}, block timer {}, latch lost {}",
                e.fired,
                e.missile,
                if gone { "gone" } else { "no longer aimed at" },
                e.distance,
                rounds(&e.light),
                e.why[0],
                e.why[1],
                e.why[2],
                e.error.to_degrees(),
                e.why[3],
                e.why[4],
                e.told[0],
                e.told[1],
                e.told[2],
                e.told[3]
            );
        }
        e.why = [0; 5];
        e.told = [0; 4];
        e.error = f32::INFINITY;
        e.missile = target;
        e.since = now;
        e.fired = 0.0;
        e.bursts.clear();
    }
    let Some((_, d)) = near else {
        if e.holding {
            // back to the game: a latch left on would fire without any aim test
            e.holding = false;
            for &gun in &e.light {
                ((gun + OFF_GUN_LATCH) as *mut u8).write_unaligned(0);
            }
            if debug {
                log::info!("hf_elite_pilots: MGUN {ship:#x} t {now:.2} | no more missile: 37 mm released, {:.0} round(s) loaded", rounds(&e.light));
            }
        }
        return;
    };
    e.distance = d;
    if !e.holding {
        e.holding = true;
        if debug {
            log::info!(
                "hf_elite_pilots: MGUN {ship:#x} t {now:.2} | missile at {d:.0} u{}: {} gun(s) of 37 mm{} held, {:.0} round(s) loaded",
                if other { " (not following it)" } else { "" },
                e.light.len(),
                if e.only_light { " (no other gun)" } else { " (and bigger guns)" },
                rounds(&e.light)
            );
        }
    }
    if target != 0 && read::<usize>(ship + OFF_THREAT) != target {
        target::set_threat(ship, target);
    }
    let far = other && d > reach;
    let open = target != 0 && now > e.since && d <= if other { far_reach } else { reach };
    let blocked = open && line_blocked(ship, sx, sy, radius, target, true);
    if debug && blocked != e.blocked && open {
        log::info!("hf_elite_pilots: MGUN {ship:#x} t {now:.2} | missile {target:#x}: line of fire {}", if blocked { "blocked by a friend, held" } else { "clear" });
    }
    if open {
        e.blocked = blocked;
    }
    if open {
        e.why[0] += e.light.len() as u32;
    }
    if open && !blocked && read::<usize>(ship + OFF_SHIP_TARGET) == 0 {
        e.why[4] += e.light.len() as u32;
        // no ship to shoot at: the controller's other branch fires at the threat itself and leaves +0xbf8 as it was
        return;
    }
    let burst = if far { &FAR_BURST } else { &BURST }.load(Ordering::Relaxed) as f32;
    let hunted = far && missiles::follows_friend(target);
    let (start, least, tolerance) = if hunted {
        (HUNTED_START, HUNTED_RESERVE + 1.0, FAR_AIM_TOLERANCE)
    } else if far {
        (FAR_RESERVE + 1.0, FAR_RESERVE + 1.0, FAR_AIM_TOLERANCE)
    } else {
        (1.0, 1.0, AIM_TOLERANCE)
    };
    for &gun in &e.light {
        let loaded = read::<f32>(gun + OFF_GUN_LOADED);
        let b = e.bursts.entry(gun).or_insert((f32::NAN, f64::NEG_INFINITY));
        if b.0.is_finite() && loaded.is_finite() && b.0 - loaded >= burst.min(b.0) {
            // the burst is over (or the magazine empty)
            e.fired += b.0 - loaded;
            *b = (f32::NAN, now + BURST_PAUSE);
        }
        let few = !(loaded >= if b.0.is_finite() { least } else { start });
        let error = aim_error(gun, ship, d);
        let off = !(error <= tolerance.max(AIM_MISS / d.max(30.0)));
        if open {
            e.error = e.error.min(error);
            if blocked {
                e.why[3] += 1;
            } else if few {
                e.why[1] += 1;
            } else if off {
                e.why[2] += 1;
            }
        }
        if !open || blocked || few || now < b.1 || off {
            if b.0.is_finite() && loaded.is_finite() {
                e.fired += (b.0 - loaded).max(0.0);
                b.0 = f32::NAN;
            }
            hold(gun);
            continue;
        }
        e.told[0] += 1;
        e.told[1] += (read::<f32>(gun + OFF_GUN_RATE_TIMER) > 0.0) as u32;
        e.told[2] += (read::<f32>(gun + OFF_GUN_BLOCK_TIMER) > 0.0) as u32;
        if !b.0.is_finite() {
            b.0 = loaded;
        } else {
            e.told[3] += (read::<u8>(gun + OFF_GUN_LATCH) == 0) as u32;
        }
        // v1.38.42: no trigger delay at a missile. Part_Tick (0x140054fb0) makes every ship's guns but the player's wait
        // 1.5 s (+0x870) after the trigger is pulled; the missile was often past by then (0 rounds, 22:57 log).
        if read::<f32>(gun + OFF_GUN_BLOCK_TIMER) > 0.0 {
            ((gun + OFF_GUN_BLOCK_TIMER) as *mut f32).write_unaligned(0.0);
        }
        ((gun + OFF_GUN_LATCH) as *mut u8).write_unaligned(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_37_mm_or_proximity_at_missiles() {
        // 100 to 230 mm guns of the first group only: not the 57 mm, nor the rockets
        assert!(proximity_gun(15, 0) && proximity_gun(30, 0) && !proximity_gun(10, 0) && !proximity_gun(52, 0) && !proximity_gun(25, 1));
        // no 37 mm and no proximity shell: never
        assert!(!may_turn(0.0, false, false) && !may_turn(0.0, true, false));
        assert!(may_turn(0.0, false, true));
        // a few 37 mm rounds: not enough to turn to it, enough to go on
        assert!(!may_turn(3.0, false, false) && may_turn(3.0, true, false) && may_turn(8.0, false, false));
    }
}
