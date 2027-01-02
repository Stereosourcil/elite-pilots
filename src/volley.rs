//! v1.38.45, VOLLEY (Stereosourcil's correction, 27/12 01:14 log, combat 2 +24 s: "j'ai pas compris pourquoi il n'a pas
//! continué à gauche. En plus c'est des roquettes, il faut absolument éviter ça"): one side per volley. Under the same
//! rockets both allies changed sides several times (swerve, SHELLTAP, STRIKE, ISOLATED each picking its own), cancelled
//! their own speed (A1 219 -> 25 u/s, A2 164 -> 15) and were hit. Dodges over 3 s in the logs of 24-27/12: hit 16 % of
//! the time without a change of side (115), 35 % with two or more (17).
//! This file: which shells and rockets come at the ship, the side taken at a rocket launch, and the side held until
//! the volley is past. The course itself is set in steer/shell_dodge.rs (rule_volley_start, rule_volley_hold).

use std::collections::HashMap;
use std::sync::Mutex;

/// A volley ends when nothing has come at the ship for this long (s).
pub(crate) const GAP: f64 = 0.4;
/// v1.38.89: between two rockets of a salvo the side is kept this long at most (s).
const SALVO_GAP: f64 = 2.5;
/// The course is left alone while it points at least this much (cosine) to the held side; else it takes that side.
pub(crate) const KEEP_COS: f32 = 0.7;
/// Under this speed across the line (u/s) the ship is not sliding: the side with the most room.
pub(crate) const SLIDE: f32 = 30.0;
/// Rockets (RSZO 220) leave at ~45 u/s and speed up by ~450 u/s2 for 1.5 s, to ~675 (27/12 log): under ROCKET_CRUISE
/// they are taken by the direction they leave in, within ROCKET_AIM_COS (12 degrees) of the ship or of where it will be.
const ROCKET_CRUISE: f32 = 600.0;
const ROCKET_ACCEL: f32 = 450.0;
const ROCKET_TOP: f32 = 675.0;
const ROCKET_AIM_COS: f32 = 0.978;

/// A shell or rocket: position, velocity, and for a rocket its launcher's velocity.
#[derive(Clone, Copy)]
pub(crate) struct Round {
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    pub rocket: Option<(f32, f32)>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Incoming {
    /// Mean direction the rounds fly in (unit); (0, 0) when they come from opposite sides.
    pub line: (f32, f32),
    /// Seconds to the first one.
    pub soonest: f32,
    pub count: u32,
    /// Rockets still speeding up.
    pub launch: bool,
    /// Shells among them.
    pub shells: bool,
}

/// Seconds a rocket at speed `v` needs to fly `d` u.
pub(crate) fn rocket_seconds(v: f32, d: f32) -> f32 {
    let burn = ((ROCKET_TOP - v) / ROCKET_ACCEL).max(0.0);
    let far = v * burn + 0.5 * ROCKET_ACCEL * burn * burn;
    if d > far {
        burn + (d - far) / ROCKET_TOP
    } else {
        ((v * v + 2.0 * ROCKET_ACCEL * d).sqrt() - v) / ROCKET_ACCEL
    }
}

/// The rounds that will pass within `lane` of a ship at `p` moving at `v`: shells within `horizon` s, rockets within
/// `rocket_horizon` s.
pub(crate) fn incoming(p: (f32, f32), v: (f32, f32), lane: f32, horizon: f32, rocket_horizon: f32, rounds: impl Iterator<Item = Round>) -> Option<Incoming> {
    let (mut lx, mut ly, mut total) = (0.0f32, 0.0f32, 0.0f32);
    let mut out = Incoming { line: (0.0, 0.0), soonest: f32::INFINITY, count: 0, launch: false, shells: false };
    for r in rounds {
        let (rx, ry) = (p.0 - r.x, p.1 - r.y);
        let speed = r.vx.hypot(r.vy);
        let d = rx.hypot(ry);
        if !(speed > 1.0 && d > 1.0 && d.is_finite()) {
            continue;
        }
        let limit = if r.rocket.is_some() { rocket_horizon.max(horizon) } else { horizon };
        let (t, dir, launch) = match r.rocket {
            Some(from) if speed < ROCKET_CRUISE => {
                let t = rocket_seconds(speed, d);
                let (wx, wy) = (r.vx - from.0, r.vy - from.1);
                let w = wx.hypot(wy);
                if !(w > 1.0) {
                    continue;
                }
                let (ux, uy) = (wx / w, wy / w);
                let at = |x: f32, y: f32| (x * ux + y * uy) / x.hypot(y).max(1.0) >= ROCKET_AIM_COS;
                // from close by, a direction a little off still passes within the lane
                let near = rx * ux + ry * uy > 0.0 && (rx * uy - ry * ux).abs() < lane;
                if !(near || at(rx, ry) || at(rx + v.0 * t, ry + v.1 * t)) {
                    continue;
                }
                (t, (ux, uy), true)
            }
            _ => {
                let (wx, wy) = (r.vx - v.0, r.vy - v.1);
                let w2 = wx * wx + wy * wy;
                if !(w2 > 1.0) {
                    continue;
                }
                let t = (rx * wx + ry * wy) / w2;
                if !(t > 0.0) || (rx - wx * t).hypot(ry - wy * t) >= lane {
                    continue;
                }
                (t, (r.vx / speed, r.vy / speed), false)
            }
        };
        if !(t < limit) {
            continue;
        }
        let k = 1.0 - 0.8 * t / limit;
        lx += dir.0 * k;
        ly += dir.1 * k;
        total += k;
        out.count += 1;
        out.launch |= launch;
        out.shells |= r.rocket.is_none();
        out.soonest = out.soonest.min(t);
    }
    if out.count == 0 {
        return None;
    }
    let n = lx.hypot(ly);
    if n > 0.3 * total {
        out.line = (lx / n, ly / n);
    }
    Some(out)
}

/// Whether rocket `r` lands within `seconds` less than `lane` from the middle of a ship at `p`, moving at `v` and
/// gaining `accel` (u/s2, a vector).
pub(crate) fn rocket_hits(r: &Round, p: (f32, f32), v: (f32, f32), accel: (f32, f32), lane: f32, seconds: f32) -> bool {
    let Some(from) = r.rocket else { return false };
    let speed = r.vx.hypot(r.vy);
    let from = if speed < ROCKET_CRUISE { from } else { (0.0, 0.0) };
    let (wx, wy) = (r.vx - from.0, r.vy - from.1);
    let w = wx.hypot(wy);
    let t = rocket_seconds(speed.min(ROCKET_TOP), (p.0 - r.x).hypot(p.1 - r.y));
    if !(w > 1.0 && t < seconds) {
        return false;
    }
    let dx = p.0 + (v.0 - from.0) * t + 0.5 * accel.0 * t * t - r.x;
    let dy = p.1 + (v.1 - from.1) * t + 0.5 * accel.1 * t * t - r.y;
    (dx * wx + dy * wy) / w > -lane && (dx * wy - dy * wx).abs() / w < lane
}

/// The side to take when rockets leave or are about to: across their line, with the slide (v1.38.55, Stereosourcil's slow
/// glide, see glide.rs; before: against it when there was time to turn round), unless it has no room at all; without
/// a slide, the one with the most room. Never a `bad` one while the other is free. None: no line.
pub(crate) fn launch_side(inc: &Incoming, v: (f32, f32), bad: &dyn Fn(f32, f32) -> bool, room: &dyn Fn(f32, f32) -> f32) -> Option<(f32, f32)> {
    let (lx, ly) = inc.line;
    if lx == 0.0 && ly == 0.0 {
        return None;
    }
    let (px, py) = (-ly, lx);
    let slide = v.0 * px + v.1 * py;
    let (rp, rm) = (room(px, py), room(-px, -py));
    let plus = if slide.abs() >= SLIDE && (rp > 0.0) == (rm > 0.0) { slide > 0.0 } else { rp >= rm };
    let side = if plus { (px, py) } else { (-px, -py) };
    match (bad(side.0, side.1), bad(-side.0, -side.1)) {
        (false, _) => Some(side),
        (true, false) => Some((-side.0, -side.1)),
        _ => None,
    }
}

#[derive(Clone, Copy)]
struct Hold {
    /// The side taken when the volley began: the held one never turns past square to it.
    first: (f32, f32),
    dir: (f32, f32),
    since: f64,
    seen: f64,
    /// Last time rounds came or were about to, and nothing but rockets.
    real: f64,
    rockets: bool,
}
static HOLDS: Mutex<Option<HashMap<usize, Hold>>> = Mutex::new(None);

/// The side `line` is crossed on, following the held one as the line turns.
fn follow(h: &Hold, line: (f32, f32)) -> (f32, f32) {
    let (px, py) = (-line.1, line.0);
    let dot = px * h.dir.0 + py * h.dir.1;
    if dot.abs() < 0.3 {
        return h.dir; // nearly along the held side: a second gun there, the side stays
    }
    let d = if dot > 0.0 { (px, py) } else { (-px, -py) };
    if d.0 * h.first.0 + d.1 * h.first.1 > 0.0 { d } else { h.dir }
}

/// The side held for `ship`, updated with what comes at it now (None = nothing). None: no volley (over, or not begun).
pub(crate) fn held(ship: usize, now: f64, inc: Option<&Incoming>) -> Option<(f32, f32)> {
    let mut g = HOLDS.try_lock().ok()?;
    let m = g.get_or_insert_with(HashMap::new);
    let h = m.get_mut(&ship)?;
    if !(now >= h.seen && now - h.seen <= GAP) {
        m.remove(&ship);
        return None;
    }
    if let Some(i) = inc {
        (h.seen, h.real) = (now, now);
        h.rockets = !i.shells;
        if i.line != (0.0, 0.0) {
            h.dir = follow(h, i.line);
        }
    }
    Some(h.dir)
}

/// v1.38.89 (Stereosourcil's correction, 01/01 14:17 log: between two rockets of one salvo the ally turned along their line):
/// the side goes on with the rockets still to come (a launcher in the middle of its salvo). Called before `held`.
pub(crate) fn wait_next(ship: usize, now: f64, salvo_on: impl FnOnce() -> bool) -> bool {
    let Ok(mut g) = HOLDS.try_lock() else { return false };
    let Some(h) = g.as_mut().and_then(|m| m.get_mut(&ship)) else { return false };
    let alive = now >= h.seen && now - h.seen <= GAP;
    if !(alive && h.rockets && now >= h.real && now - h.real <= SALVO_GAP && salvo_on()) {
        return false;
    }
    h.seen = now;
    true
}

/// Takes `dir` as the side of the volley that begins (or, a wall being in the way, of what is left of it).
pub(crate) fn take(ship: usize, now: f64, dir: (f32, f32)) {
    if let Ok(mut g) = HOLDS.try_lock() {
        let m = g.get_or_insert_with(HashMap::new);
        if m.len() > 64 {
            m.retain(|_, h| (now - h.seen).abs() < 10.0);
        }
        let since = m.get(&ship).map_or(now, |h| h.since);
        m.insert(ship, Hold { first: dir, dir, since, seen: now, real: now, rockets: false });
    }
}

pub(crate) fn drop_side(ship: usize) {
    if let Ok(mut g) = HOLDS.try_lock() {
        if let Some(m) = g.as_mut() {
            m.remove(&ship);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FREE: fn(f32, f32) -> bool = |_, _| false;
    fn rocket(x: f32, y: f32, vx: f32, vy: f32) -> Round {
        Round { x, y, vx, vy, rocket: Some((8.0, 1.0)) }
    }

    /// The two allies of the 27/12 log (t 591.4) at the first rockets: seen at once, both to the left.
    #[test]
    fn rockets_of_27_12() {
        let rounds = [rocket(-617.0, 288.0, 18.0, -68.0), rocket(-603.0, 289.0, 19.0, -57.0)];
        let (a2, v2) = ((-653.0, -817.0), (66.0, -74.0));
        let i = incoming(a2, v2, 137.0, 2.5, 4.0, rounds.iter().copied()).expect("rockets seen");
        assert!(i.launch && i.count == 2 && i.soonest > 1.3, "{i:?}");
        let room = |x: f32, _: f32| if x > 0.0 { 2000.0 } else { 900.0 };
        // A2 goes on to the right, as it slides (v1.38.55), unless a wall or an enemy is there
        assert!(launch_side(&i, v2, &FREE, &room).unwrap().0 > 0.9);
        assert!(launch_side(&i, v2, &|x, _| x > 0.0, &room).unwrap().0 < -0.9);
        assert!(launch_side(&i, v2, &FREE, &|x, _| if x > 0.0 { 0.0 } else { 900.0 }).unwrap().0 < -0.9);
        // A1 hardly slides, an enemy on its right
        let (a1, v1) = ((-612.0, -500.0), (27.0, -97.0));
        let i = incoming(a1, v1, 129.0, 2.5, 4.0, rounds.iter().copied()).expect("rockets seen");
        let room = |x: f32, _: f32| if x > 0.0 { 0.0 } else { 900.0 };
        assert!(launch_side(&i, v1, &FREE, &room).unwrap().0 < -0.9);
        // a ship far to the side is not concerned
        assert!(incoming((600.0, -500.0), (0.0, 0.0), 129.0, 2.5, 4.0, rounds.iter().copied()).is_none());
    }

    #[test]
    fn rocket_about_to_hit() {
        let r = rocket(0.0, 0.0, 0.0, -600.0);
        let hits = |v, a| rocket_hits(&r, (0.0, -400.0), v, a, 60.0, 1.0);
        assert!(hits((0.0, 0.0), (0.0, 0.0)) && hits((60.0, 0.0), (35.0, 0.0)));
        assert!(!hits((120.0, 0.0), (35.0, 0.0)));
        // too far to be urgent, or already past
        assert!(!rocket_hits(&r, (0.0, -900.0), (0.0, 0.0), (0.0, 0.0), 60.0, 1.0));
        assert!(!rocket_hits(&r, (0.0, 300.0), (0.0, 0.0), (0.0, 0.0), 60.0, 1.0));
    }

    #[test]
    fn side_is_held() {
        let up = Incoming { line: (0.0, -1.0), soonest: 1.0, count: 1, launch: false, shells: false };
        let tilted = Incoming { line: (0.4, -0.9165), ..up };
        let across = Incoming { line: (-1.0, 0.0), ..up };
        take(7, 10.0, (-1.0, 0.0));
        assert!(held(7, 10.1, Some(&up)).unwrap().0 < -0.9);
        assert!(held(7, 10.2, Some(&tilted)).unwrap().0 < -0.9);
        assert!(held(7, 10.3, Some(&across)).unwrap().0 < 0.0);
        assert!(held(7, 10.6, None).is_some());
        assert!(held(7, 10.8, None).is_none());
        assert!(held(7, 10.9, Some(&up)).is_none());
        // the clock going back (another battle)
        take(8, 50.0, (1.0, 0.0));
        assert!(held(8, 1.0, Some(&up)).is_none());
        // between two rockets of a salvo: kept, 2.5 s at most; not for shells, nor once the launcher is empty
        let rocket = Incoming { launch: true, ..up };
        take(9, 10.0, (-1.0, 0.0));
        held(9, 10.1, Some(&rocket));
        for i in 1..=24 {
            assert!(wait_next(9, 10.1 + 0.1 * i as f64, || true));
        }
        assert!(held(9, 12.6, None).is_some() && !wait_next(9, 12.7, || true));
        held(9, 12.7, Some(&rocket));
        assert!(!wait_next(9, 12.8, || false) && wait_next(9, 12.8, || true));
        held(9, 12.9, Some(&Incoming { shells: true, ..up }));
        assert!(!wait_next(9, 13.0, || true));
    }
}
