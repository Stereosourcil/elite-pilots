//! Player log (v0.75): what the player's own ship meets and does, four times a second, to learn its good maneuvers.
//! Nothing here changes any behaviour; it only writes "hf_elite_pilots: PLAYER ..." lines to the log (v0.92: also MTRACK
//! lines for the enemy missiles and the AMMO table, for the combat simulation).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use super::*;

static ENABLED: AtomicBool = AtomicBool::new(false);
/// Clock of the next line (any ship's steering tick writes it, so it runs as long as one AI ship flies).
static NEXT: Mutex<f64> = Mutex::new(0.0);

/// Seconds between two lines.
const INTERVAL: f64 = 0.25;
/// v0.92 (simulation): the game's ammo list (MSVC vector: begin, end), stride and the fields logged once a session.
const AMMO_BEGIN: usize = 0x1_43a1_3be0;
const AMMO_END: usize = 0x1_43a1_3be8;
const AMMO_STRIDE: usize = 0x188;
const AMMO_NAME: usize = 0x8; // std::string
const AMMO_SPEED: usize = 0x158; // f32 muzzle speed (BulletImpact multiplies it by a 0.98-1.2 roll)
static AMMO_LOGGED: AtomicBool = AtomicBool::new(false);
/// Shell hypotheses sampled this many times over the shell horizon.
const SAMPLES: u32 = 25;
/// Braking hypothesis: an even stop over this many seconds (as BRAKE_STOP_SECONDS).
const STOP_SECONDS: f32 = 1.2;
/// v0.79: shells as the game flies them (hf_ally's aim_math: gravity 9.82 down, linear damping 0.05 per second).
const SHELL_GRAVITY: f32 = 9.82;
const SHELL_DAMPING: f32 = 0.05;
/// v0.79: the player's input records (std::vector, stride 0xf0): move vector +0x10/+0x14, keys up +0xde, left +0xdf,
/// down +0xe0, right +0xe1, roll +0xe2 / +0xe3, player index +0xe4 (Input_KeyDown 0x1401896a0, Input_KeyUp
/// 0x14018a530, Player_SendThrustCommands 0x1402a9300).
const INPUT_BEGIN: usize = 0x1_439e_9388;
const INPUT_END: usize = 0x1_439e_9390;
const INPUT_STRIDE: usize = 0xf0;
/// v0.79: on the player's creature: thrust strength (2.0 while boosting, 1.0 otherwise), fire 1 / fire 2 held,
/// flare bytes, bomb.
const OFF_THRUST: usize = 0xba8;
const OFF_FIRE1: usize = 0xbbc;
const OFF_FIRE2: usize = 0xbbd;
const OFF_FLARES: usize = 0xbbf;
const OFF_BOMB: usize = 0xce8;

/// Shell position after t seconds: damped speed, gravity pulling down (y grows downward).
/// v0.90b: the two factors of `shell_at` after t seconds (distance factor, gravity drop), to sample a whole salvo once.
pub(crate) fn shell_factors(t: f32) -> (f32, f32) {
    let f = (1.0 - (-SHELL_DAMPING * t).exp()) / SHELL_DAMPING;
    (f, SHELL_GRAVITY / SHELL_DAMPING * (t - f))
}

#[allow(dead_code)]
pub(crate) fn shell_at(x: f32, y: f32, vx: f32, vy: f32, t: f32) -> (f32, f32) {
    let f = (1.0 - (-SHELL_DAMPING * t).exp()) / SHELL_DAMPING;
    let g = SHELL_GRAVITY / SHELL_DAMPING * (t - f);
    (x + vx * f, y + vy * f + g)
}

/// The player's controls this tick, as a short text: move vector, keys, roll, boost, fire, flares, bomb.
unsafe fn controls(p: usize) -> String {
    let (begin, end) = (read::<usize>(INPUT_BEGIN), read::<usize>(INPUT_END));
    let mut out = String::new();
    if plausible(begin) && end > begin && (end - begin) % INPUT_STRIDE == 0 && (end - begin) / INPUT_STRIDE <= 8 {
        for r in (begin..end).step_by(INPUT_STRIDE) {
            if read::<i32>(r + 0xe4) != 0 {
                continue;
            }
            let (mx, my) = (read::<f32>(r + 0x10), read::<f32>(r + 0x14));
            let key = |o: usize, c: char| if read::<u8>(r + o) != 0 { c } else { '-' };
            out = format!(
                "move {mx:+.1} {my:+.1} keys {}{}{}{} roll {}{}",
                key(0xde, 'U'),
                key(0xdf, 'L'),
                key(0xe0, 'D'),
                key(0xe1, 'R'),
                key(0xe3, 'Q'),
                key(0xe2, 'E')
            );
            break;
        }
    }
    if out.is_empty() {
        out.push_str("move ?");
    }
    let thrust = read::<f32>(p + OFF_THRUST);
    let flag = |o: usize| read::<u8>(p + o) != 0;
    out.push_str(&format!(
        " boost {} fire {}{} flares {} bomb {}",
        if thrust > 1.5 { 1 } else { 0 },
        if flag(OFF_FIRE1) { 1 } else { 0 },
        if flag(OFF_FIRE2) { 1 } else { 0 },
        if flag(OFF_FLARES) || flag(OFF_FLARES + 1) || flag(OFF_FLARES + 2) { 1 } else { 0 },
        if flag(OFF_BOMB) { 1 } else { 0 }
    ));
    out
}

pub fn configure(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// The player's ship: an airborne live ship on the player's side flown by a person.
unsafe fn find_player() -> Option<usize> {
    let (begin, end) = (read::<usize>(CREATURES_BEGIN), read::<usize>(CREATURES_END));
    if !plausible(begin) || end <= begin {
        return None;
    }
    for slot in (begin..end).step_by(0x18).take(MAX_CREATURES) {
        let c: usize = read(slot + 8);
        if !live_ship(c) || !(read::<f32>(c + OFF_SIDE) > 0.0) || read::<i32>(c + OFF_MODE) != 1 {
            continue;
        }
        if read::<u8>(c + OFF_AI_FLAG) == 0 {
            return Some(c);
        }
    }
    None
}

/// Called from every steering tick; writes one line every INTERVAL seconds.
pub unsafe fn tick() {
    if !enabled() {
        return;
    }
    let now = read::<f64>(CLOCK);
    if !now.is_finite() {
        return;
    }
    mend(now);
    {
        let Ok(mut next) = NEXT.try_lock() else { return };
        // a new battle restarts the clock
        if now < *next - 10.0 {
            *next = now;
        }
        if now < *next {
            return;
        }
        *next = now + INTERVAL;
    }
    let Some(p) = find_player() else { return };
    let (x, y) = (read::<f32>(p + OFF_POS_X), read::<f32>(p + OFF_POS_Y));
    if !x.is_finite() || !y.is_finite() {
        return;
    }
    let hp = health(p) * 100.0;
    let radius = read::<f32>(p + OFF_RADIUS).clamp(0.0, 600.0);
    let (vx, vy) = ship_velocity(p, now, x, y);
    let (vx, vy) = if vx.is_finite() && vy.is_finite() { (vx, vy) } else { (0.0, 0.0) };

    // Shells: would they hit if it goes on at its speed, if it stays still, if it brakes to a stop?
    let lane = radius + fload(&SHELL_MARGIN);
    let horizon = fload(&SHELL_HORIZON).max(1.0);
    let (mut on_hits, mut still_hits, mut brake_hits) = (0u32, 0u32, 0u32);
    // soonest shell hitting it going on: (time, shell direction, miss if still, miss if braking)
    let mut first: Option<(f32, f32, f32, f32, f32)> = None;
    if let Ok(mut shells) = SHELLS.try_lock() {
        refresh_shells(&mut shells, now);
        for &(sx_, sy_, svx, svy) in &shells.list {
            let (mut min_on, mut t_on, mut min_still, mut min_brake) = (f32::INFINITY, 0.0f32, f32::INFINITY, f32::INFINITY);
            for k in 1..=SAMPLES {
                let t = horizon * k as f32 / SAMPLES as f32;
                let (qx, qy) = shell_at(sx_, sy_, svx, svy, t);
                let tb = if t < STOP_SECONDS { t - t * t / (2.0 * STOP_SECONDS) } else { 0.5 * STOP_SECONDS };
                let d_on = (x + vx * t - qx).hypot(y + vy * t - qy);
                if d_on < min_on {
                    min_on = d_on;
                    t_on = t;
                }
                min_still = min_still.min((x - qx).hypot(y - qy));
                min_brake = min_brake.min((x + vx * tb - qx).hypot(y + vy * tb - qy));
            }
            if min_still < lane {
                still_hits += 1;
            }
            if min_brake < lane {
                brake_hits += 1;
            }
            if min_on < lane {
                on_hits += 1;
                if first.map_or(true, |f| t_on < f.0) {
                    let s = svx.hypot(svy).max(1.0);
                    first = Some((t_on, svx / s, svy / s, min_still - lane, min_brake - lane));
                }
            }
        }
    }

    // Missiles locked on it: the soonest one (time, distance, flight axis).
    let (mut locked, mut m_first) = (0u32, None::<(f32, f32, f32, f32)>);
    if let Ok(mut missiles) = MISSILES.try_lock() {
        refresh_missiles(&mut missiles, now);
        for &(target, mx, my, mvx, mvy, _) in &missiles.list {
            let on_it = target == p || (plausible(target) && read::<usize>(target + OFF_NODE_OWNER) == p);
            if !on_it {
                continue;
            }
            let (dx, dy) = (x - mx, y - my);
            let d = dx.hypot(dy);
            if !d.is_finite() || d < 1.0 {
                continue;
            }
            locked += 1;
            let sp = mvx.hypot(mvy);
            let closing = if sp > 1.0 { (mvx * dx + mvy * dy) / d } else { 0.0 };
            let t = d / closing.max(MISSILE_MIN_CLOSING);
            let (ax, ay) = if sp > 50.0 { (mvx / sp, mvy / sp) } else { (dx / d, dy / d) };
            if m_first.map_or(true, |f| t < f.0) {
                m_first = Some((t, d, ax, ay));
            }
        }
    }

    // Enemies: how many, the nearest, how many aim at it and when their next round lands.
    let (mut enemies, mut aimed) = (0u32, 0u32);
    let (mut near_d, mut near_x, mut near_y) = (f32::INFINITY, f32::NAN, f32::NAN);
    let mut next_land = f32::INFINITY;
    // v0.81: every enemy: (x, y, distance, aiming at the player)
    let mut foes: Vec<(f32, f32, f32, bool)> = Vec::new();
    let tolerance = fload(&DODGE_TOLERANCE) + radius * 0.5;
    let (begin, end) = (read::<usize>(CREATURES_BEGIN), read::<usize>(CREATURES_END));
    if plausible(begin) && end > begin {
        for slot in (begin..end).step_by(0x18).take(MAX_CREATURES) {
            let e: usize = read(slot + 8);
            if !live_ship(e) || !(read::<f32>(e + OFF_SIDE) < 0.0) {
                continue;
            }
            let (ex, ey) = (read::<f32>(e + OFF_POS_X), read::<f32>(e + OFF_POS_Y));
            let (dx, dy) = (x - ex, y - ey);
            let d = dx.hypot(dy);
            if !d.is_finite() {
                continue;
            }
            enemies += 1;
            if d < near_d {
                (near_d, near_x, near_y) = (d, ex, ey);
            }
            if foes.len() < 12 {
                foes.push((ex, ey, d, false));
            }
            if read::<u8>(e + OFF_AI_FLAG) == 0 || disarmed(e) {
                continue;
            }
            let (aim_x, aim_y) = (read::<f32>(e + OFF_AI_AIM), read::<f32>(e + OFF_AI_AIM + 4));
            let len = aim_x.hypot(aim_y);
            if !(len.is_finite() && len > 0.1) {
                continue;
            }
            let (ux, uy) = (aim_x / len, aim_y / len);
            let along = dx * ux + dy * uy;
            let across = dx * uy - dy * ux;
            if along > 0.0 && across.abs() < tolerance {
                aimed += 1;
                if let Some(f) = foes.last_mut() {
                    if f.0 == ex && f.1 == ey {
                        f.3 = true;
                    }
                }
                let t = next_shot(e) + along / fload(&SHELL_SPEED).max(300.0);
                if t.is_finite() {
                    next_land = next_land.min(t);
                }
            }
        }
    }

    let shells_part = match first {
        Some((t, ux, uy, still, brake)) => format!(
            "shells on {on_hits} still {still_hits} brake {brake_hits} first {t:.2}s from {ux:+.2} {uy:+.2} (clear if still {still:+.0}, braking {brake:+.0})"
        ),
        None => format!("shells on {on_hits} still {still_hits} brake {brake_hits}"),
    };
    let missiles_part = match m_first {
        Some((t, d, ax, ay)) => format!("missiles {locked} first {t:.2}s d {d:.0} axis {ax:+.2} {ay:+.2}"),
        None => format!("missiles {locked}"),
    };
    let input = controls(p);
    foes.sort_by(|a, b| a.2.partial_cmp(&b.2).unwrap_or(std::cmp::Ordering::Equal));
    let foes_part: Vec<String> =
        foes.iter().take(6).map(|f| format!("{:.0},{:.0},{:.0}{}", f.0, f.1, f.2, if f.3 { ",A" } else { "" })).collect();
    let foes_part = foes_part.join(" ");
    log::info!(
        "hf_elite_pilots: PLAYER {p:#x} t {now:.2} hp {hp:.1}% x {x:.0} y {y:.0} v {vx:+.0} {vy:+.0} | {input} | {shells_part} | {missiles_part} | aimed {aimed} next {next_land:.2}s | enemies {enemies} nearest {near_d:.0} at {near_x:.0} {near_y:.0} | foes {foes_part}"
    );
    tracks(now);
}

/// v0.98 (simulation viewer): an enemy shell is logged when it is this close to a friendly ship (at most
/// STRACK_MAX_SHELLS per line).
const STRACK_RANGE: f32 = 1200.0;
const STRACK_MAX_SHELLS: usize = 60;
/// v1.27.4 (log only): Creature +0x1658, u8, the ship is burning (leave.rs OFF_ON_FIRE).
const OFF_BURNING: usize = 0x1658;
/// v1.27.4: the friendly ships burning at the last FIRES line (written when the set changes).
static LAST_FIRES: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

/// v0.98 (simulation viewer, "Combat réel" tab): every ship (P = the player, A = friendly, E = enemy: position,
/// velocity, parts left in %) and every enemy shell near a friendly ship (position, velocity, v1.27.2: the ship that
/// fired it), four times a second,
/// to replay the shells. Log only.
unsafe fn strack(now: f64) {
    let (begin, end) = (read::<usize>(CREATURES_BEGIN), read::<usize>(CREATURES_END));
    if !plausible(begin) || end <= begin {
        return;
    }
    let player = find_player();
    let mut ships = String::new();
    let mut friends: Vec<(f32, f32)> = Vec::new();
    let mut burning = String::new();
    for slot in (begin..end).step_by(0x18).take(MAX_CREATURES) {
        let c: usize = read(slot + 8);
        if !live_ship(c) {
            continue;
        }
        let side = read::<f32>(c + OFF_SIDE);
        let (x, y) = (read::<f32>(c + OFF_POS_X), read::<f32>(c + OFF_POS_Y));
        if !x.is_finite() || !y.is_finite() {
            continue;
        }
        let kind = if player == Some(c) {
            'P'
        } else if side > 0.0 {
            'A'
        } else if side < 0.0 {
            'E'
        } else {
            continue;
        };
        if side > 0.0 {
            friends.push((x, y));
            if read::<u8>(c + OFF_BURNING) != 0 {
                burning.push_str(&format!(" {kind}{c:x}"));
            }
        }
        let (vx, vy) = body_velocity(c).filter(|v| v.0.is_finite() && v.1.is_finite()).unwrap_or((0.0, 0.0));
        ships.push_str(&format!(" {kind}{c:x},{x:.0},{y:.0},{vx:.0},{vy:.0},{:.0}", health(c) * 100.0));
    }
    if ships.is_empty() || friends.is_empty() {
        return;
    }
    let mut shells_part = String::new();
    if let Ok(mut shells) = SHELLS.try_lock() {
        refresh_shells(&mut shells, now);
        let mut n = 0usize;
        for (i, &(x, y, vx, vy)) in shells.list.iter().enumerate() {
            if n >= STRACK_MAX_SHELLS {
                break;
            }
            if friends.iter().any(|&(fx, fy)| (x - fx).hypot(y - fy) < STRACK_RANGE) {
                // v1.27.2: 5th field, the ship that fired it (hex, as in `ships`; 0 = unknown)
                let owner = shells.owners.get(i).copied().unwrap_or(0);
                shells_part.push_str(&format!(" {x:.0},{y:.0},{vx:.0},{vy:.0},{owner:x}"));
                n += 1;
            }
        }
    }
    log::info!("hf_elite_pilots: STRACK t {now:.2} | ships{ships} | shells{shells_part}");
    // v1.27.4: which friendly ships burn (a line when that changes), to tell fire damage from the rest
    if let Ok(mut last) = LAST_FIRES.try_lock() {
        if *last != burning {
            log::info!("hf_elite_pilots: FIRES t {now:.2} |{burning}");
            *last = burning;
        }
    }
}

/// v0.92 (simulation): every enemy missile flying at the player's side (position, velocity, target ship, its centre
/// and radius), four times a second, to fit the missiles' guidance; and the game's ammo table once a session (muzzle
/// speeds). Log only.
unsafe fn tracks(now: f64) {
    strack(now);
    if let Ok(missiles) = MISSILES.try_lock() {
        for (i, &(target, mx, my, mvx, mvy, enemy)) in missiles.list.iter().enumerate() {
            // v0.93: the body alignment flag is 0 on missiles, so the side is taken from the target instead
            let _ = enemy;
            if !plausible(target) {
                continue;
            }
            let owner = if live_ship(target) { target } else { read::<usize>(target + OFF_NODE_OWNER) };
            if !live_ship(owner) || !(read::<f32>(owner + OFF_SIDE) > 0.0) {
                continue;
            }
            let (tx, ty, r) = (read::<f32>(owner + OFF_POS_X), read::<f32>(owner + OFF_POS_Y), read::<f32>(owner + OFF_RADIUS));
            log::info!(
                "hf_elite_pilots: MTRACK t {now:.2} m {i} x {mx:.0} y {my:.0} v {mvx:+.0} {mvy:+.0} target {owner:#x} at {tx:.0} {ty:.0} r {r:.0}"
            );
        }
    }
    if AMMO_LOGGED.swap(true, Ordering::Relaxed) {
        return;
    }
    let (begin, end) = (read::<usize>(AMMO_BEGIN), read::<usize>(AMMO_END));
    if !plausible(begin) || end <= begin || (end - begin) % AMMO_STRIDE != 0 || (end - begin) / AMMO_STRIDE > 256 {
        log::info!("hf_elite_pilots: AMMO table not readable ({begin:#x}..{end:#x})");
        return;
    }
    for (i, a) in (begin..end).step_by(AMMO_STRIDE).enumerate() {
        let s = a + AMMO_NAME;
        let len = read::<u64>(s + 0x10) as usize;
        let cap = read::<u64>(s + 0x18) as usize;
        let mut name = String::new();
        if len > 0 && len <= 64 {
            let data = if cap > 15 { read::<usize>(s) } else { s };
            if plausible(data & !7) {
                name = (0..len).map(|k| read::<u8>(data + k)).filter(|b| b.is_ascii_graphic()).map(|b| b as char).collect();
            }
        }
        // the floats around the speed, to find the spread and the mass later
        let around: Vec<String> = (0x140..0x180).step_by(4).map(|o| format!("{:.3}", read::<f32>(a + o))).collect();
        log::info!(
            "hf_elite_pilots: AMMO {i} {name} speed {:.0} | f140..f17c {}",
            read::<f32>(a + AMMO_SPEED),
            around.join(" ")
        );
    }
}

/// v0.99 (missile ends): a missile end is logged when the missile was closer than this to its ship.
const MEND_RANGE: f32 = 400.0;
/// After the end, the missile is followed this many seconds (closest pass, disappearance) before the line is
/// written with the ship's parts left then.
const MEND_FOLLOW: f64 = 0.8;
const MEND_MAX: usize = 64;

/// One enemy missile locked on one friendly ship.
struct MendTrack {
    body: usize,
    ship: usize,
    player: bool,
    /// Clock of the last scan where it was locked on the ship.
    last: f64,
    /// At that scan: missile x, y, vx, vy; ship x, y, vx, vy.
    snap: [f32; 8],
    /// The ship's parts left at that scan (%).
    hp: f32,
    /// Clock it stopped targeting the ship, how, and the friendly ship it then targets (0: none).
    end: Option<(f64, &'static str, usize)>,
    /// After the end: closest distance to the ship, last distance seen, and the distance when it disappeared.
    closest: f32,
    seen_d: f32,
    gone: f32,
}

/// (last missile scan handled, followed missiles)
static MEND: Mutex<(f64, Vec<MendTrack>)> = Mutex::new((f64::NEG_INFINITY, Vec::new()));

/// v0.99 (missile ends): every enemy missile locked on a friendly ship (the player's or an ally) is followed at each
/// missile scan (ten a second) until it stops targeting that ship: it disappears while still locked (it exploded or
/// was shot down), it lets go while still flying, or it switches to another ship. One MEND line then gives the last
/// locked state (distance, time to go, angle off its nose, where its straight line passes the ship, the ship's speed
/// across that line, + = away from it), what the missile did in the next MEND_FOLLOW s and the ship's parts before
/// and after. Log only.
unsafe fn mend(now: f64) {
    let Ok(mut missiles) = MISSILES.try_lock() else { return };
    refresh_missiles(&mut missiles, now);
    let Ok(mut guard) = MEND.try_lock() else { return };
    let (seen, tracks) = &mut *guard;
    let scan = missiles.last_scan;
    if scan == *seen {
        return;
    }
    if scan < *seen {
        tracks.clear(); // a new battle
    }
    *seen = scan;
    // each missile now: (body, friendly ship it targets or 0, x, y, vx, vy)
    let mut cur: Vec<(usize, usize, f32, f32, f32, f32)> = Vec::with_capacity(missiles.list.len());
    for (k, &(target, x, y, vx, vy, _)) in missiles.list.iter().enumerate() {
        let Some(&body) = missiles.bodies.get(k) else { break };
        let mut owner = 0usize;
        if plausible(target) {
            let o = if live_ship(target) { target } else { read::<usize>(target + OFF_NODE_OWNER) };
            if live_ship(o) && read::<f32>(o + OFF_SIDE) > 0.0 {
                owner = o;
            }
        }
        cur.push((body, owner, x, y, vx, vy));
    }
    drop(missiles);
    let ship_state = |ship: usize| -> Option<(f32, f32, f32, f32)> {
        if !live_ship(ship) {
            return None;
        }
        let (x, y) = (read::<f32>(ship + OFF_POS_X), read::<f32>(ship + OFF_POS_Y));
        if !x.is_finite() || !y.is_finite() {
            return None;
        }
        let (vx, vy) = body_velocity(ship).filter(|v| v.0.is_finite() && v.1.is_finite()).unwrap_or((0.0, 0.0));
        Some((x, y, vx, vy))
    };
    // follow the known ones
    let mut done: Vec<usize> = Vec::new();
    for (i, t) in tracks.iter_mut().enumerate() {
        let c = cur.iter().find(|c| c.0 == t.body).copied();
        let ship = ship_state(t.ship);
        let ended = t.end;
        match ended {
            None => match c {
                Some(c) if c.1 == t.ship => {
                    if let Some((x, y, vx, vy)) = ship {
                        t.snap = [c.2, c.3, c.4, c.5, x, y, vx, vy];
                        t.hp = health(t.ship) * 100.0;
                        t.last = scan;
                    }
                }
                Some(c) => {
                    t.end = Some((scan, if c.1 == 0 { "LET GO" } else { "SWITCHED" }, c.1));
                    let d = ship.map_or(f32::NAN, |s| (s.0 - c.2).hypot(s.1 - c.3));
                    (t.closest, t.seen_d) = (d, d);
                }
                None => t.end = Some((scan, "GONE while locked", 0)),
            },
            Some(_) => {
                if let (Some(c), Some(s)) = (c, ship) {
                    let d = (s.0 - c.2).hypot(s.1 - c.3);
                    if t.gone.is_nan() && d.is_finite() {
                        t.closest = if t.closest.is_finite() { t.closest.min(d) } else { d };
                        t.seen_d = d;
                    }
                } else if c.is_none() && t.gone.is_nan() && t.end.map_or(false, |e| e.1 != "GONE while locked") {
                    t.gone = t.seen_d;
                }
            }
        }
        let over = match t.end {
            Some((e, _, _)) => scan - e >= MEND_FOLLOW || ship.is_none(),
            None => scan - t.last > 2.0,
        };
        if over {
            done.push(i);
        }
    }
    for &i in done.iter().rev() {
        let t = tracks.remove(i);
        if let Some(end) = t.end {
            mend_log(&t, end);
        }
    }
    // start following the new ones
    for &(body, owner, x, y, vx, vy) in &cur {
        if owner == 0 || tracks.iter().any(|t| t.body == body && t.ship == owner && t.end.is_none()) {
            continue;
        }
        let Some((sx, sy, svx, svy)) = ship_state(owner) else { continue };
        if tracks.len() >= MEND_MAX {
            break;
        }
        tracks.push(MendTrack {
            body,
            ship: owner,
            player: read::<u8>(owner + OFF_AI_FLAG) == 0,
            last: scan,
            snap: [x, y, vx, vy, sx, sy, svx, svy],
            hp: health(owner) * 100.0,
            end: None,
            closest: f32::NAN,
            seen_d: f32::NAN,
            gone: f32::NAN,
        });
    }
}

unsafe fn mend_log(t: &MendTrack, (end, how, next): (f64, &'static str, usize)) {
    let [mx, my, mvx, mvy, sx, sy, svx, svy] = t.snap;
    let (px, py) = (sx - mx, sy - my);
    let d = px.hypot(py);
    if !(d < MEND_RANGE) {
        return;
    }
    let (wx, wy) = (svx - mvx, svy - mvy);
    let w2 = wx * wx + wy * wy;
    let closing = if d > 1.0 { -(px * wx + py * wy) / d } else { 0.0 };
    let ttg = if closing > 1.0 { d / closing } else { f32::INFINITY };
    let ms = mvx.hypot(mvy);
    let nose = if ms > 1.0 && d > 1.0 { ((mvx * px + mvy * py) / (ms * d)).clamp(-1.0, 1.0).acos().to_degrees() } else { f32::NAN };
    let ts = if w2 > 1.0 { (-(px * wx + py * wy) / w2).max(0.0) } else { 0.0 };
    let pass = (px + wx * ts).hypot(py + wy * ts);
    // the ship's speed across the missile's line, + = away from it
    let across = if ms > 1.0 {
        let (ux, uy) = (mvx / ms, mvy / ms);
        let side = if ux * py - uy * px >= 0.0 { 1.0 } else { -1.0 };
        (svx * -uy + svy * ux) * side
    } else {
        f32::NAN
    };
    let kind = if t.player { 'P' } else { 'A' };
    let next_part = if next != 0 { format!(" to {next:#x}") } else { String::new() };
    let after = if how == "GONE while locked" {
        String::new()
    } else if t.gone.is_finite() {
        format!(" | then closest {:.0}, gone at {:.0}", t.closest, t.gone)
    } else {
        format!(" | then closest {:.0}", t.closest)
    };
    let hp_after = if live_ship(t.ship) { health(t.ship) * 100.0 } else { f32::NAN };
    log::info!(
        "hf_elite_pilots: MEND {kind}{:x} t {end:.2} {how}{next_part} | {:.2} s after the last lock: d {d:.0} in {ttg:.2} s nose {nose:.0} straight pass {pass:.0} ship v {svx:+.0} {svy:+.0} across {across:+.0}{after} | hp {:.1} -> {hp_after:.1}",
        t.ship,
        end - t.last,
        t.hp
    );
}
