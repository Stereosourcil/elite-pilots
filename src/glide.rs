//! v1.38.55, GLIDE (Stereosourcil, 28/12: "pour esquiver les lance roquettes, je commence le sidestep doucement, je fais
//! une glissade lente et l'acceleration est petite"): against rocket launchers, a slow slide across their line that
//! starts before the launch and gains speed gently, without a reversal. In his logs of 18-27/12: 72 u/s across the
//! line 1 s before the launch, 89 at it, 108 one second later (about 35 u/s2), hit by 5.8 % of the rockets; the allies
//! 48 -> 52 -> 58, hit by 16.7 %. An ally whose speed did not change in the second before the launch was hit by 12 %,
//! by 3 % when it changed by more than 50 u/s.
//!
//! The game's governor (sprint.rs) accelerates the ship by (wanted speed x course - velocity) x r / 10, r = its
//! thrust-to-weight ratio, at most 4 (0x140064f58..0x140064ff5, 10 = 0x140352818, 4 = 0x1403547d0). So a course and a
//! wanted speed just ahead of the velocity give the acceleration wanted: `course` works them out, the steering takes
//! the course and sprint.rs's hook the speed.

use std::collections::HashMap;
use std::sync::Mutex;

/// Acceleration across the line (u/s2).
pub(crate) const ACCEL: f32 = 35.0;
/// Speed across the line (u/s) not passed before the launch: some is kept to gain while the rockets fly.
const AIM_SPEED: f32 = 80.0;
/// v1.38.89 (Stereosourcil's correction, 01/01 14:17 log: "il aurait du quand même laché des petit coup de boost pour
/// légèrement accélérer sa glissade et éviter ces roquettes"): the glides of 28/12-01/01 gained 18-20 u/s2, not ACCEL.
/// While the rockets fly, a ship this far (u/s) behind that gain gives short taps of the boost, engines under
/// TAP_TEMPERATURE, TAP_PAUSE between two; the course then asks for TAP_ACCEL so that they push sideways.
const TAP_BEHIND: f32 = 3.0;
const TAP_AFTER: f64 = 0.15;
pub(crate) const TAP_SECONDS: f64 = 0.3;
const TAP_PAUSE: f64 = 0.4;
pub(crate) const TAP_TEMPERATURE: f32 = 200.0;
pub(crate) const TAP_ACCEL: f32 = 100.0;
/// Nor passed at all.
const TOP_SPEED: f32 = 200.0;
/// The slide along the line is eased by at most this (u/s2).
const ALONG_ACCEL: f32 = 15.0;
/// A rocket this close to landing (s) and still on the ship: full power and a boost.
pub(crate) const URGENT_SECONDS: f32 = 1.0;
pub(crate) const URGENT_MARGIN: f32 = 10.0;
/// The full power then lasts at least this long (s).
const URGENT_HOLD: f64 = 0.3;
/// A launcher that aims this long (s) without firing no longer holds the ship's course.
const AIM_SECONDS: f64 = 3.0;
/// ... until it has stopped aiming, or its rockets have flown, for this long.
const AIM_GAP: f64 = 0.5;
/// An order lasts this long unless given again (the steering gives it every tick).
const ORDER_SECONDS: f64 = 0.05;

const GOVERNOR_TIME: f32 = 10.0;
const GOVERNOR_MAX_RATIO: f32 = 4.0;
const GRAVITY: f32 = 9.82;
const OFF_MASS: usize = 0x15b8;
const OFF_THRUST: [usize; 2] = [0x1664, 0x1668];

/// The governor's r of `ship`, when readable.
pub(crate) unsafe fn ratio(ship: usize) -> Option<f32> {
    let read = |o: usize| std::ptr::read_unaligned((ship + o) as *const f32);
    let r = (read(OFF_THRUST[0]) + read(OFF_THRUST[1])) / (read(OFF_MASS) * GRAVITY);
    (r.is_finite() && r > 0.5).then(|| r.min(GOVERNOR_MAX_RATIO))
}

/// The unit course and the wanted speed that slide a ship at velocity `v` toward `side` (unit, across the line).
/// `launched`: the rockets are flying. None while it still slides the other way.
pub(crate) fn course(v: (f32, f32), side: (f32, f32), launched: bool, accel: f32, ratio: f32) -> Option<(f32, f32, f32)> {
    let across = v.0 * side.0 + v.1 * side.1;
    if !(across.is_finite() && across > -crate::volley::SLIDE) {
        return None;
    }
    let (ax, ay) = (-side.1, side.0);
    let along = v.0 * ax + v.1 * ay;
    let top = if launched { TOP_SPEED } else { AIM_SPEED };
    let push = (top - across).clamp(0.0, accel);
    let ease = (-0.5 * along).clamp(-ALONG_ACCEL, ALONG_ACCEL);
    let k = GOVERNOR_TIME / ratio;
    let (wx, wy) = (v.0 + (side.0 * push + ax * ease) * k, v.1 + (side.1 * push + ay * ease) * k);
    let w = wx.hypot(wy);
    (w.is_finite() && w > 1.0).then(|| (wx / w, wy / w, w))
}

#[derive(Clone, Copy)]
struct Gain {
    /// The rockets seen since, the speed across then.
    since: f64,
    across: f32,
    seen: f64,
    tapped: f64,
}
static GAINS: Mutex<Option<HashMap<usize, Gain>>> = Mutex::new(None);

/// Called each tick of a glide with rockets in the air: (a tap is wanted, one is under way).
pub(crate) fn tap(ship: usize, now: f64, across: f32) -> (bool, bool) {
    let Ok(mut g) = GAINS.try_lock() else { return (false, false) };
    let m = g.get_or_insert_with(HashMap::new);
    if m.len() > 64 {
        m.retain(|_, e| (now - e.seen).abs() < 10.0);
    }
    let e = m.entry(ship).or_insert(Gain { since: now, across, seen: now, tapped: f64::NEG_INFINITY });
    if !(now >= e.seen && now - e.seen < 0.2) {
        (e.since, e.across) = (now, across);
        if now < e.seen {
            e.tapped = f64::NEG_INFINITY;
        }
    }
    e.seen = now;
    let wanted = (e.across + ACCEL * (now - e.since) as f32).min(TOP_SPEED);
    let under_way = now - e.tapped < TAP_SECONDS;
    (now - e.since >= TAP_AFTER && across < wanted - TAP_BEHIND && now - e.tapped >= TAP_SECONDS + TAP_PAUSE, under_way)
}

/// The tap wanted has started.
pub(crate) fn tapped(ship: usize, now: f64) {
    if let Ok(mut g) = GAINS.try_lock() {
        if let Some(e) = g.as_mut().and_then(|m| m.get_mut(&ship)) {
            e.tapped = now;
        }
    }
}

/// A tap is under way (boost.rs raises the thrust, which a glide otherwise leaves to the governor).
pub(crate) fn tapping(ship: usize, now: f64) -> bool {
    GAINS.try_lock().is_ok_and(|g| g.as_ref().and_then(|m| m.get(&ship)).is_some_and(|e| now >= e.tapped && now - e.tapped < TAP_SECONDS))
}

#[derive(Clone, Copy)]
struct Run {
    since: f64,
    until: f64,
    speed: f32,
    /// Speed across the line at the start and now.
    across: (f32, f32),
    /// Seconds to the launch when it began, as read on the launcher.
    shot_in: Option<f32>,
    launched: bool,
}
static RUNS: Mutex<Option<HashMap<usize, Run>>> = Mutex::new(None);
static URGENT: Mutex<Option<HashMap<usize, f64>>> = Mutex::new(None);

/// Orders the glide of `ship` for this tick at the wanted speed `speed`; `shot_in`: seconds to the launch, None once
/// the rockets fly. Returns a line for the log when it begins or when the rockets leave.
pub(crate) fn order(ship: usize, now: f64, speed: f32, across: f32, shot_in: Option<f32>) -> Option<String> {
    let mut g = RUNS.try_lock().ok()?;
    let m = g.get_or_insert_with(HashMap::new);
    if m.len() > 64 {
        m.retain(|_, r| (now - r.until).abs() < 10.0);
    }
    let launched = shot_in.is_none();
    if let Some(r) = m.get_mut(&ship).filter(|r| now >= r.since && now <= r.until) {
        (r.until, r.speed, r.across.1) = (now + ORDER_SECONDS, speed, across);
        let first = launched && !r.launched;
        r.launched |= launched;
        return first.then(|| {
            format!("GLIDE {ship:#x} t {now:.2} | rockets seen {:.2} s after its start (read {:.2} s) | across {:.0} -> {across:.0} u/s", now - r.since, r.shot_in.unwrap_or(f32::NAN), r.across.0)
        });
    }
    m.insert(ship, Run { since: now, until: now + ORDER_SECONDS, speed, across: (across, across), shot_in, launched });
    let why = shot_in.map_or("rockets flying".to_string(), |s| format!("launch in {s:.2} s"));
    Some(format!("GLIDE {ship:#x} t {now:.2} | start, {why} | across {across:.0} u/s, wanted {speed:.0}"))
}

/// The line for the log once a glide is over.
pub(crate) fn note(ship: usize, now: f64) -> Option<String> {
    let mut g = RUNS.try_lock().ok()?;
    let m = g.as_mut()?;
    let r = *m.get(&ship)?;
    if now >= r.since && now <= r.until {
        return None;
    }
    m.remove(&ship);
    (now > r.until).then(|| {
        format!("GLIDE {ship:#x} t {now:.2} | end after {:.2} s, rockets {} | across {:.0} -> {:.0} u/s", r.until - ORDER_SECONDS - r.since, if r.launched { "seen" } else { "not seen" }, r.across.0, r.across.1)
    })
}

/// The wanted speed ordered for `ship`; None = no glide now.
pub(crate) fn speed(ship: usize, now: f64) -> Option<f32> {
    let g = RUNS.try_lock().ok()?;
    g.as_ref()?.get(&ship).filter(|r| now >= r.since && now <= r.until).map(|r| r.speed)
}

/// Whether `ship` drops the glide for full power: `hit` = a rocket is about to land on it.
pub(crate) fn urgent(ship: usize, now: f64, hit: bool) -> bool {
    let Ok(mut g) = URGENT.try_lock() else { return hit };
    let m = g.get_or_insert_with(HashMap::new);
    if hit {
        m.insert(ship, now + URGENT_HOLD);
    } else if !m.get(&ship).is_some_and(|&u| now <= u && u - now <= URGENT_HOLD) {
        m.remove(&ship);
    }
    m.contains_key(&ship)
}

/// ship -> (a launcher aims at it since, last seen aiming)
static AIMED: Mutex<Option<HashMap<usize, (f64, f64)>>> = Mutex::new(None);

/// Whether a launcher about to fire at `ship` still counts: not once it has waited AIM_SECONDS without a rocket.
/// Called every tick; `aimed`: such a launcher is there, `flying`: rounds are coming already.
pub(crate) fn aim_counts(ship: usize, now: f64, aimed: bool, flying: bool) -> bool {
    let Ok(mut g) = AIMED.try_lock() else { return aimed };
    let m = g.get_or_insert_with(HashMap::new);
    if flying {
        m.remove(&ship);
        return aimed;
    }
    if !aimed {
        return false;
    }
    if m.len() > 64 {
        m.retain(|_, a| (now - a.1).abs() < 10.0);
    }
    let a = m.entry(ship).or_insert((now, now));
    if !(now >= a.1 && now - a.1 <= AIM_GAP) {
        a.0 = now;
    }
    a.1 = now;
    now - a.0 <= AIM_SECONDS
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The acceleration the governor gives for `course`.
    fn accel(v: (f32, f32), side: (f32, f32), launched: bool, r: f32) -> (f32, f32) {
        let (x, y, w) = course(v, side, launched, ACCEL, r).unwrap();
        ((x * w - v.0) * r / GOVERNOR_TIME, (y * w - v.1) * r / GOVERNOR_TIME)
    }

    #[test]
    fn gentle_and_steady() {
        for r in [1.5, 4.0] {
            let a = accel((60.0, 0.0), (1.0, 0.0), false, r);
            assert!((a.0 - 20.0).abs() < 0.1 && a.1.abs() < 0.1, "{a:?}");
            let a = accel((90.0, 40.0), (1.0, 0.0), true, r);
            assert!((a.0 - ACCEL).abs() < 0.1 && (a.1 + ALONG_ACCEL).abs() < 0.1, "{a:?}");
        }
        // fast enough before the launch: the slide goes on, neither pushed nor braked
        assert!(accel((-120.0, 0.0), (-1.0, 0.0), false, 4.0).0.abs() < 0.1);
        // still sliding the other way: not a glide
        assert!(course((90.0, 0.0), (-1.0, 0.0), true, ACCEL, 4.0).is_none());
    }

    #[test]
    fn taps_when_it_gains_too_little() {
        // the ally of the 01/01 log: 89 u/s across, gaining nothing
        let mut taps = Vec::new();
        for i in 0..100 {
            let t = 10.0 + 0.02 * i as f64;
            if tap(5, t, 89.0).0 {
                tapped(5, t);
                taps.push(t);
                assert!(tapping(5, t + 0.1) && !tapping(5, t + 0.4));
            }
        }
        assert!(taps.len() == 3 && taps[0] < 10.2 && taps[1] - taps[0] >= 0.69, "{taps:?}");
        // one that gains 35 u/s2 by itself, or is at full speed: none
        assert!((0..100).all(|i| !tap(6, 10.0 + 0.02 * i as f64, 60.0 + 0.7 * i as f32).0));
        assert!((0..100).all(|i| !tap(7, 10.0 + 0.02 * i as f64, 200.0).0));
    }

    #[test]
    fn a_launcher_that_waits() {
        assert!(aim_counts(2, 5.0, true, false) && aim_counts(2, 5.4, true, false));
        for i in 0..40 {
            aim_counts(2, 5.4 + 0.1 * i as f64, true, false);
        }
        assert!(!aim_counts(2, 9.4, true, false));
        assert!(aim_counts(2, 9.5, true, true) && aim_counts(2, 9.6, true, false));
        assert!(aim_counts(2, 20.0, true, false) && !aim_counts(2, 20.1, false, false));
    }

    #[test]
    fn orders_expire() {
        assert!(order(1, 10.0, 100.0, 60.0, Some(1.2)).is_some());
        assert!(order(1, 10.02, 110.0, 62.0, Some(1.18)).is_none());
        assert_eq!(speed(1, 10.03), Some(110.0));
        assert!(order(1, 10.04, 120.0, 63.0, None).unwrap().contains("rockets seen"));
        assert!(speed(1, 10.2).is_none() && note(1, 10.2).is_some() && note(1, 10.2).is_none());
        assert!(urgent(1, 20.0, true) && urgent(1, 20.2, false) && !urgent(1, 20.4, false));
    }
}
