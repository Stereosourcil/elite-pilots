//! v1.38.43, SLOW allies (Stereosourcil, 26/12). In 14 logs the allies fall into two groups by the acceleration they
//! reach (97th percentile of the measured velocity changes): 85 u/s2 or more, and well under. The second group cannot
//! dodge a shell however hard it is pushed (48 u/s2 at strength 1.6, against 104): shells passing near it hit 33-59 %
//! of the time under 600 u from the gun, 15 % at 600-800 u, as for the others. Those ships keep `slow_ally_distance`
//! from every enemy (placement.rs, HEAVYHOLD). The group is read from the flight itself, about 10 s into a battle.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;

/// The measuring step (s), as in the study.
const STEP: f64 = 0.25;
const STEP_MAX: f64 = 0.40;
/// No answer before this many steps (replayed on the logs: 100 % of the slow ships found, 2 % of the others' time).
const MIN_STEPS: u32 = 40;
const SHARE: f32 = 0.97;
/// Under this (u/s2) the ship is slow; a slow ship is one no more above SLOW_RELEASE.
const SLOW_ACCEL: f32 = 85.0;
const SLOW_RELEASE: f32 = 95.0;
/// Histogram: BINS bins of BIN u/s2, the last one open.
const BIN: f32 = 5.0;
const BINS: usize = 40;
/// Not seen for this long, or the clock went back: another battle, or another ship at the same address.
const FORGET: f64 = 5.0;

struct Track {
    seen: f64,
    at: f64,
    v: (f32, f32),
    bins: [u32; BINS],
    steps: u32,
    slow: bool,
    told: bool,
}

static TRACKS: Mutex<Option<HashMap<usize, Track>>> = Mutex::new(None);
/// slow_ally_distance (f32 bits), 0 = off.
static DISTANCE: AtomicU32 = AtomicU32::new(0);

pub(crate) fn configure(distance: f32) {
    let d = if distance.is_finite() { distance.clamp(0.0, 2000.0) } else { 0.0 };
    DISTANCE.store(d.to_bits(), Ordering::Relaxed);
}

/// The distance slow allies keep, 0 = off.
pub(crate) fn distance() -> f32 {
    f32::from_bits(DISTANCE.load(Ordering::Relaxed))
}

fn peak(bins: &[u32; BINS], steps: u32) -> f32 {
    let rank = (steps as f32 * SHARE) as u32;
    let mut below = 0;
    for (i, n) in bins.iter().enumerate() {
        below += n;
        if below > rank {
            return (i as f32 + 0.5) * BIN;
        }
    }
    BINS as f32 * BIN
}

/// The last answer of `note` for `ship`.
pub(crate) fn is_slow(ship: usize, now: f64) -> bool {
    TRACKS.lock().ok().and_then(|g| g.as_ref().and_then(|m| m.get(&ship).map(|t| t.slow && now >= t.seen && now - t.seen < FORGET))).unwrap_or(false)
}

/// Every steering tick: the ship's velocity; `light` (light.rs): never slow (v1.38.96: those that hardly moved in the
/// first 10 s were taken for slow ones). Returns whether it is slow, and a log line when that is settled or changes.
pub(crate) fn note(ship: usize, now: f64, v: (f32, f32), light: bool) -> (bool, Option<String>) {
    if !now.is_finite() || !v.0.is_finite() || !v.1.is_finite() {
        return (false, None);
    }
    let Ok(mut g) = TRACKS.lock() else { return (false, None) };
    let m = g.get_or_insert_with(HashMap::new);
    if m.len() > 64 {
        m.retain(|_, t| (now - t.seen).abs() < FORGET);
    }
    let new = || Track { seen: now, at: now, v, bins: [0; BINS], steps: 0, slow: false, told: false };
    let t = m.entry(ship).or_insert_with(new);
    if now < t.seen || now - t.seen > FORGET {
        *t = new();
    }
    t.seen = now;
    let dt = now - t.at;
    if dt < STEP {
        return (t.slow, None);
    }
    let accel = (v.0 - t.v.0).hypot(v.1 - t.v.1) / dt as f32;
    (t.at, t.v) = (now, v);
    if dt > STEP_MAX || !accel.is_finite() {
        return (t.slow, None);
    }
    t.bins[((accel / BIN) as usize).min(BINS - 1)] += 1;
    t.steps += 1;
    if t.steps < MIN_STEPS {
        return (false, None);
    }
    let p = peak(&t.bins, t.steps);
    let slow = !light && p < if t.slow { SLOW_RELEASE } else { SLOW_ACCEL };
    let changed = slow != t.slow || !t.told;
    (t.slow, t.told) = (slow, true);
    let line = changed.then(|| format!("SLOW {ship:#x} t {now:.2} | peak accel {p:.0} over {} steps | slow {}", t.steps, slow as u8));
    (slow, line)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fly(ship: usize, accel: f32, steps: usize) -> bool {
        let (mut t, mut v, mut slow) = (100.0, 0.0, false);
        for i in 0..steps * 16 {
            slow = note(ship, t, (v, 0.0), ship == 4).0;
            t += 1.0 / 60.0;
            // back and forth
            v += accel / 60.0 * if (i / 60) % 2 == 0 { 1.0 } else { -1.0 };
        }
        slow
    }

    #[test]
    fn groups() {
        assert!(!fly(1, 45.0, 30)); // not settled yet
        assert!(fly(2, 45.0, 80));
        assert!(!fly(3, 120.0, 80));
        // a light ship that hardly moves
        assert!(!fly(4, 45.0, 80));
        // the same address in another battle starts afresh
        assert!(!note(2, 1.0, (0.0, 0.0), false).0);
    }
}
