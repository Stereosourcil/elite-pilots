//! Shot anticipation v3 (v1.1, no weave since v1.8.0).
//!
//! The enemy guns lead the ship with its velocity of about AIM_LAG s before the shot (75 frames, decoded from
//! AiWeaponController; sim.js aimPoint). In the STRACK logs of 28/11 (15:50, 16:25, 16:51) a shell missed in
//! proportion to the error that gives across the line of fire: the ship's velocity change across it between AIM_LAG
//! s before the shot and the flight, times the flight time. Allies hit 55 % under 10 u of error, 27 % at 20-35 u, 12 %
//! at 35-60 u, 4 % beyond (the player: 35, 16, 10, 4 %); median error 29 u for the allies, 47 u for the player. The
//! along-the-line part hardly matters.
//!
//! The mod knows when a gun will fire (its rate timer, `next_shot`) and where it aims (the AI aim vector), so from
//! LEAD s before the shot the ship pushes at full thrust across the line of fire, on one side, until the shell has
//! landed: full thrust from AIM_LAG s before the shot gives about ACCEL x (AIM_LAG x flight + flight^2 / 2), 50 u for
//! a 0.5 s flight. v0.67's anticipation started at zero strength and grew until the shot: strong when too late.
//!
//! Volleys: the guns fire in bursts, the shells follow each other on one line (63 % of the logged shells fly in
//! files of 2 to 9, about 105 u apart) that opens into a cone with the distance (dispersion, depending on the
//! calibre); 72 % of the shells that hit came less than 0.4 s after another one of the same gun on the same ship.
//! The side is therefore held until the last shell of the volley is past (each new shot of the same gun extends it,
//! plus TAIL), and the error aimed for covers the ship and the cone: radius + CONE x distance + MARGIN.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Mutex;

/// A shot due this soon (s) starts the push.
/// v1.6.1 had 1.9 (an ally's velocity follows a new push late: v1.6 log, +6 u/s in the first 0.5 s against the
/// player's +30, +33 in 1 s against +63).
/// v1.7.2: back to the v1.6 value (1.7.1 log: with the fast thrust on 99 % of the time under fire the allies' velocity
/// across the line settled, |dv| under 20 u/s between the gun's reference and mid-flight on 32 % of the shots against 21 %
/// in v1.6, hit 30 % against 21 %; the 1.6.1 values, set for the engines' delay, were never measured on their own).
/// v1.8.0: AIM_LAG. The push starts when the gun takes the ship's velocity as its reference, not before: a push
/// started earlier is partly in that reference and the gun leads it.
pub const LEAD: f32 = AIM_LAG;
/// The gun leads with the ship's velocity this long before the shot.
const AIM_LAG: f32 = 1.25;
/// Full thrust (u/s^2, measured).
const ACCEL: f32 = 68.0;
/// Held after the last expected landing, for the rest of the volley.
const TAIL: f64 = 0.3;
/// One side is held at most this long in a row before it is chosen again.
const MAX_HOLD: f64 = 4.0;
// (KEEP_SIN 0.5 until v1.13.1: a shot of another gun across the push extended the side held; v1.13.2 holds a side for
// one gun's volley only)
/// A velocity change across the line already under way (u/s) is carried on rather than undone.
const TREND_MIN: f32 = 20.0;
/// Half-width of a volley's cone per unit of distance (about 0.9 degree), until it is measured per gun.
const CONE: f32 = 0.015;
/// v1.38.10 (Stereosourcil, 20/12: "une plus grande marge"): 80 u past the ship and the cone (was 10).
const MARGIN: f32 = 80.0;
/// v1.2, close range: a shot flying less than this (s) also pushes CLOSE_AWAY of the course away from the gun, along
/// its line (v1.1 log: 53 % of the shells hit under 0.4 s of flight, 43 % at 0.4-0.6 s, 17 % at 0.6-0.9 s, 11 %
/// beyond; full thrust alone gives about 30 u at 0.35 s).
const CLOSE_FLIGHT: f32 = 0.5;
const CLOSE_AWAY: f32 = 0.3;
/// v1.8.0: the stall watchdog (v1.5.1, flipping the side when the velocity across the line did not change) and the
/// close-range weave (v1.6, pushing against the sideways motion past 60 u/s) are gone: both turned the push over and
/// kept the allies slow across the line. Logs of 09/12 (1.7.1, 12 000 shells flying under 0.2 s): at the shot, an ally
/// crossing under 50 u/s was hit 40 %, 150-200 u/s 22 %; the player 18 % and 13 %, median speed 115 u/s against 76.
/// At that range nothing after the shot moves the ship: what counts is flying fast across the line when the gun fires.
/// One side is now chosen per shot and held from the gun's reference to the landing (+ TAIL, through the volley).
///
/// v1.8.0, the player's answer (Stereosourcil): against a volley he pushes the other way from his slide across its line
/// (the gun leads him with that slide); when that side is blocked he accelerates the way he already goes instead.
/// Logs 1.4-1.5: against a close shot he pushed against his own sideways motion 45 % of the time and was hit 6 %.
/// A slide this fast across the line (u/s) counts; slower, the side comes from a change under way, the route or up.
/// (v1.5.1's brake past 110 u/s and v1.6's weave past 60 u/s are gone: the reversal is now chosen once per shot.)
const SLIDE_CROSS: f32 = 40.0;
/// v1.14.5: a side across the line is "cramped" with less than this free room (units to a wall, the low limit LOW_Y
/// or the ceiling, lib.rs room_along) while the other has at least CLEAR_RATIO times more: the roomy side is taken,
/// whatever the slide (kept tight so the v1.8.0 rule, against the slide, still decides almost everywhere).
const CLEAR_TIGHT: f32 = 300.0;
const CLEAR_RATIO: f32 = 3.0;
/// v1.13.1, Stereosourcil's correction (20:51 log, A1 at +25 s): "plus loin des ennemis". Sliding down at 100 u/s 210 u
/// above-right of an enemy going the same way, the ally took the side that kept it there for over a second (the
/// distance stayed 205-215 u; his route opened it to 344 u in 1.6 s). With an enemy closer than lib.rs's
/// CLOSE_DISTANCE (`away`: unit vector from it to the ship), the side whose push leads away from it by at least
/// AWAY_MIN (cosine) is taken first; a side held that leads toward it by more than AWAY_MIN is dropped and chosen
/// again. Walls, ground and ceiling (`bad`) still come first.
const AWAY_MIN: f32 = 0.2;
/// v1.10.0, crossfire (Stereosourcil: "évite les tirs croisés"). Logs of 27/11-09/12 (5 logs, 9 000 shells within 250 u):
/// alone under one gun an ally crossed the line at 57 u/s median when missed, but with a second gun's line at 45
/// degrees or more landing within 1.5 s it crossed each line at 40 u/s (the push across the urgent line ran along the
/// other one); the player kept 95-105 u/s across both. A second shot (another gun) landing within CROSS_WINDOW of the
/// urgent one, its line at least CROSS_SIN across it, bends the push to the middle of the two sides across both lines
/// (the side across the second line that agrees with the side held), so the ship crosses both.
const CROSS_WINDOW: f32 = 1.5;
const CROSS_SIN: f32 = 0.707;
/// A close shot (flight under this, s): the sprint may overdrive its engines just before it (lib.rs, v1.6).
pub const NEAR_FLIGHT: f32 = 0.7;
/// Velocity samples kept per ship (s) and their spacing.
const HISTORY: f64 = 2.0;
const SAMPLE: f64 = 0.05;
const MAX_SHIPS: usize = 64;

static ENABLED: AtomicBool = AtomicBool::new(true);

// v1.28.0, Stereosourcil's shell dodge (16/12): "au moment où il me vise et s'apprête à tirer, je sois déjà dans une
// trajectoire perpendiculaire, pour qu'ensuite lors du tir, je puisse juste aller dans l'autre sens"; during the burst
// he keeps that slide, and "si je sens que sa visée me rattrape et que je ne peux pas me permettre d'accélérer",
// he reverses again and crosses the line of fire. Logs of 15-16/12 (65 000 near shells, deviation from the position
// extrapolated at constant velocity from 1.25 s before the shot): < 25 u hit 51 %, 50-100 u 16 %, > 100 u 1-5 %;
// the push turned > 90 deg between the aim and the impact on 21-27 % of ANTI's shells (hit 18-23 % against 12-15 %).
// Four switches, all neutral by default:
/// `shot_reverse_lead` (s, default LEAD = AIM_LAG): a new side (the reversal) is chosen this long before the shot;
/// before it, the ship carries on with its slide across the line (why "keep slide"). Stereosourcil would say 0.5 s.
static REVERSE_LEAD: AtomicU32 = AtomicU32::new(0x3FA0_0000); // 1.25
/// `shot_same_line_keep`: another enemy ship's shot whose line runs within SAME_LINE_COS of the held one keeps the
/// side (v1.13.2 chose the side again for any other gun).
static SAME_LINE: AtomicBool = AtomicBool::new(false);
const SAME_LINE_COS: f32 = 0.866; // 30 degrees
/// `shot_recross`: during a held side, the same gun's shells passing closer and closer (lib.rs RECROSS) with no way
/// to accelerate: the side is reversed once, through the line of fire, and held to the volley's end.
static RECROSS: AtomicBool = AtomicBool::new(false);
/// `shot_pre_slide`: a gun aiming at the ship and firing within PRE_HORIZON s (before the reversal): the ship slides
/// across its line (soft push, no sprint / boost), along its slide, else away from a close enemy, else the roomier
/// side (why "pre-slide").
static PRE_SLIDE: AtomicBool = AtomicBool::new(false);
pub const PRE_HORIZON: f32 = 2.5;
/// v1.28.3 `shot_locked_reverse` (16/12 logs, near shells with an engine locked: hit 28 % against 16 % free; reversing
/// during the aim still hit 12 %, but 46 % of those shells met an unchanged speed, hit 44 %; sides held for the route
/// or the last volley hit 42 / 33 %): an engine locked and the ship sliding, a new side is always the reversal against
/// the slide unless that way is blocked (wall, ground, ceiling) or leads toward a missile or a close enemy (why
/// "locked reverse"). Default false.
static LOCKED_REVERSE: AtomicBool = AtomicBool::new(false);

pub fn configure_dodge(lead: f32, same_line: bool, recross: bool, pre_slide: bool, locked_reverse: bool) {
    let lead = if lead.is_finite() { lead.clamp(0.1, LEAD) } else { LEAD };
    REVERSE_LEAD.store(lead.to_bits(), Ordering::Relaxed);
    SAME_LINE.store(same_line, Ordering::Relaxed);
    RECROSS.store(recross, Ordering::Relaxed);
    PRE_SLIDE.store(pre_slide, Ordering::Relaxed);
    LOCKED_REVERSE.store(locked_reverse, Ordering::Relaxed);
    log::info!(
        "hf_elite_pilots: shot dodge v1.28.3: reverse {lead:.2} s before the shot, same line keep {same_line}, recross {recross}, pre-slide {pre_slide}, locked reverse {locked_reverse}"
    );
}

pub fn reverse_lead() -> f32 {
    f32::from_bits(REVERSE_LEAD.load(Ordering::Relaxed))
}

pub fn pre_slide() -> bool {
    PRE_SLIDE.load(Ordering::Relaxed)
}

pub fn recross_on() -> bool {
    RECROSS.load(Ordering::Relaxed)
}

/// v1.28.0: the gun (enemy ship) whose volley the side held for `ship` answers, if any.
pub fn held_gun(ship: usize, now: f64) -> Option<usize> {
    let g = HOLD.try_lock().ok()?;
    let h = g.as_ref()?.get(&ship)?;
    (now >= h.since && now < h.until).then_some(h.gun)
}

/// An enemy shot coming at the ship.
#[derive(Clone, Copy)]
pub struct Shot {
    pub gun: usize,
    /// Unit vector of its line of fire (from the gun).
    pub ux: f32,
    pub uy: f32,
    /// Seconds to the shot, flight time, distance.
    pub tau: f32,
    pub flight: f32,
    pub along: f32,
}

/// What the ship does about it this tick.
pub struct Plan {
    /// Unit push across the line(s) of fire.
    pub dx: f32,
    pub dy: f32,
    /// Error the push should give on the most urgent shot, and the error wanted (ship + cone).
    pub expected: f32,
    pub need: f32,
    /// A new side was chosen this tick (and why).
    pub started: bool,
    pub why: &'static str,
    /// v1.8.0: the side against the slide was blocked, the ship accelerates its slide instead (with the shot boost).
    pub accel: bool,
    pub shot: Shot,
    /// v1.10.0: the angle (degrees) between the urgent line and a second gun's line the push also crosses, NaN if none.
    pub cross: f32,
    /// v1.28.0: a slide before the reversal (keep slide / pre-slide): no full power, sprint or boost.
    pub soft: bool,
    /// v1.28.0: the side held was reversed this tick through the line of fire (recross).
    pub recrossed: bool,
}

struct Hold {
    dx: f32,
    dy: f32,
    since: f64,
    until: f64,
    gun: usize,
    /// The last shot planned for, and its errors (kept for the ticks between its firing and its landing).
    shot: Shot,
    expected: f32,
    need: f32,
    accel: bool,
    /// v1.13.2: why the side was chosen (logged as "held <why>").
    why: &'static str,
    /// v1.28.0: reversed once already (recross).
    recrossed: bool,
}

/// v1.13.2: the reason a side held was chosen, for the log ("held reverse"...).
fn held_why(why: &str) -> &'static str {
    match why {
        "away" => "held away",
        "reverse" => "held reverse",
        "accelerate" => "held accelerate",
        "under way" => "held under way",
        "route" => "held route",
        "up" => "held up",
        "room" => "held room",
        "wall" => "held wall",
        "missile" => "held missile",
        "missile slide" => "held missile slide",
        "clear" => "held clear",
        "volley" => "held volley",
        "recross" => "held recross",
        "locked reverse" => "held locked reverse",
        _ => "held",
    }
}

static HIST: Mutex<Option<HashMap<usize, Vec<(f64, f32, f32)>>>> = Mutex::new(None);
static HOLD: Mutex<Option<HashMap<usize, Hold>>> = Mutex::new(None);
/// v1.21.4: ship -> (gun, side dx / dy, end) of the last side held, for the same gun's next volley.
static LAST_SIDE: Mutex<Option<HashMap<usize, (usize, f32, f32, f64)>>> = Mutex::new(None);
/// v1.21.4 (Stereosourcil's correction, 19:00 log combat 3 +83.5 s: "si rien ne l'empêche, éviter de traverser une ligne de
/// salve d'obus, donc garder le sens de l'esquive"; A1 went up for a gun's shot, then down for its next one 1.5 s
/// later, stopped at 4 u/s and was hit): the same gun firing again within this many seconds of the end of the side
/// held gets the same side, unless it is blocked or leads toward a close enemy or a missile.
const VOLLEY_GAP: f64 = 2.0;

pub fn configure(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
    log::info!(
        "hf_elite_pilots: shot anticipation v3 (full thrust across the line of fire from the gun's aim, {LEAD} s before an enemy shot, one side held to the landing and through the volley, no weave): {on}"
    );
}

pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// v1.3: the side held for `ship` at `now`, if any (the shell swerve prefers it among equally safe headings).
pub fn held(ship: usize, now: f64) -> Option<(f32, f32)> {
    if !enabled() {
        return None;
    }
    let g = HOLD.try_lock().ok()?;
    let h = g.as_ref()?.get(&ship)?;
    if now >= h.since && now < h.until {
        Some((h.dx, h.dy))
    } else {
        None
    }
}

/// The ship's velocity at `t` from its samples (the last one at or before `t`).
fn velocity_at(h: &[(f64, f32, f32)], t: f64) -> Option<(f32, f32)> {
    if h.is_empty() || t < h[0].0 - SAMPLE {
        return None;
    }
    let mut v = (h[0].1, h[0].2);
    for &(ts, vx, vy) in h {
        if ts > t {
            break;
        }
        v = (vx, vy);
    }
    Some(v)
}

/// Records the ship's velocity (every steering tick) and returns its velocity at `t`.
fn record(ship: usize, now: f64, vx: f32, vy: f32, t: f64) -> Option<(f32, f32)> {
    let Ok(mut g) = HIST.try_lock() else { return None };
    let m = g.get_or_insert_with(HashMap::new);
    if m.len() > MAX_SHIPS && !m.contains_key(&ship) {
        m.retain(|_, h| h.last().is_some_and(|e| (now - e.0).abs() < 10.0));
    }
    let h = m.entry(ship).or_default();
    if h.last().is_some_and(|e| now < e.0) {
        h.clear(); // a new battle: the clock restarted
    }
    if vx.is_finite() && vy.is_finite() && h.last().map_or(true, |e| now - e.0 >= SAMPLE) {
        h.push((now, vx, vy));
    }
    while h.first().is_some_and(|e| now - e.0 > HISTORY) {
        h.remove(0);
    }
    velocity_at(h, t)
}

/// v1.14.1 (Stereosourcil's correction, 11/12 20:11 log, +36.7 s: "là il aurait fallu glisser le long du mur, je le
/// garantis"): a side whose push runs into a wall, the ground or the ceiling keeps its side with the blocked part taken
/// out (sliding along the wall) when at least this much of it is left across the line; only below, the other side.
const WALL_KEEP: f32 = 0.5;

/// v1.14.1: the push along the wall, the ground or the ceiling (the blocked parts of `(x, y)` taken out), or None when
/// less than WALL_KEEP is left.
fn wall_slide(x: f32, y: f32, bad: &dyn Fn(f32, f32) -> bool) -> Option<(f32, f32)> {
    let sx = if bad(x, 0.0) { 0.0 } else { x };
    let sy = if bad(0.0, y) { 0.0 } else { y };
    let n = sx.hypot(sy);
    if n >= WALL_KEEP && !bad(sx / n, sy / n) {
        Some((sx / n, sy / n))
    } else {
        None
    }
}

/// `route`: the ship's other pushes this tick (to pick the side that agrees with them); `bad(x, y)`: a push that
/// way would hit a wall, the ground or the ceiling; `away`: unit vector from an enemy closer than CLOSE_DISTANCE to the
/// ship (v1.13.1); `missile`: unit vector from the soonest missile locked on the ship, arriving within
/// MISSILE_SIDE_SECONDS (v1.14.1); `locked`: an engine of the ship is locked (v1.28.3). Returns the push for this tick,
/// if a shot is coming.
pub fn plan(
    ship: usize, now: f64, vx: f32, vy: f32, radius: f32, shots: &[Shot], route: (f32, f32), bad: &dyn Fn(f32, f32) -> bool,
    room: &dyn Fn(f32, f32) -> f32, away: Option<(f32, f32)>, missile: Option<(f32, f32)>, pre: &[Shot],
    recross_gun: Option<usize>, locked: bool,
) -> Option<Plan> {
    let toward = |x: f32, y: f32| {
        away.is_some_and(|(ax, ay)| x * ax + y * ay < -AWAY_MIN)
            || missile.is_some_and(|(ax, ay)| x * ax + y * ay < -AWAY_MIN)
    };
    if !enabled() || !now.is_finite() {
        return None;
    }
    // the most urgent shot (soonest landing)
    let urgent = shots.iter().filter(|s| s.tau.is_finite() && s.flight.is_finite()).min_by(|a, b| {
        (a.tau + a.flight).partial_cmp(&(b.tau + b.flight)).unwrap_or(std::cmp::Ordering::Equal)
    });
    let v_ref = urgent.and_then(|s| record(ship, now, vx, vy, now + (s.tau - AIM_LAG) as f64));
    if urgent.is_none() {
        record(ship, now, vx, vy, now);
    }
    let Ok(mut g) = HOLD.try_lock() else { return None };
    let m = g.get_or_insert_with(HashMap::new);
    if m.len() > MAX_SHIPS && !m.contains_key(&ship) {
        m.retain(|_, h| (now - h.until).abs() < 30.0);
    }
    // the side held: extended by every shot across it (always by the same gun's next rounds: its volley)
    let mut keep = false;
    let mut recrossed = false;
    if let Some(h) = m.get_mut(&ship) {
        // v1.2: in a corner (both sides blocked) the side held is kept (v1.1 chose it again every tick)
        // v1.13.1: a side held toward a close enemy is dropped (unless the other side is blocked)
        let stuck = toward(h.dx, h.dy) && !bad(-h.dx, -h.dy);
        // v1.13.2 (Stereosourcil's corrections, 22:33 log, 3 of 4 on a side held): the side is held for one gun's volley
        // only. Another gun's shot landing first (urgent), or no shot coming at all (the guns have fired, their shells
        // landed), ends it: the side is chosen again across the new line, or the other pushes take the course back.
        let mut other_gun = urgent.map_or(true, |u| u.gun != h.gun);
        // v1.28.0 (shot_same_line_keep): another ship firing along nearly the same line keeps the side
        if other_gun && SAME_LINE.load(Ordering::Relaxed) {
            if let Some(u) = urgent {
                if u.ux * h.shot.ux + u.uy * h.shot.uy >= SAME_LINE_COS {
                    h.gun = u.gun;
                    other_gun = false;
                }
            }
        }
        let stuck = stuck || other_gun;
        if now >= h.since && now < h.until && now - h.since <= MAX_HOLD && (!bad(h.dx, h.dy) || bad(-h.dx, -h.dy)) && !stuck {
            keep = true;
            for s in shots {
                // v1.13.2: only the same gun's next rounds (before: also any shot across the side, KEEP_SIN)
                if s.gun == h.gun {
                    let end = now + (s.tau + s.flight) as f64 + TAIL;
                    if end > h.until && end - h.since <= MAX_HOLD {
                        h.until = end;
                    }
                }
            }
            // v1.28.0 (shot_recross): the gun's aim catches up and the ship cannot speed up: once through the line
            if RECROSS.load(Ordering::Relaxed)
                && recross_gun == Some(h.gun)
                && !h.recrossed
                && !bad(-h.dx, -h.dy)
                && !toward(-h.dx, -h.dy)
            {
                (h.dx, h.dy) = (-h.dx, -h.dy);
                h.recrossed = true;
                h.why = "recross";
                h.since = now;
                h.until = h.until.max(now + RECROSS_HOLD);
                recrossed = true;
            }
        }
    }
    if !keep {
        if let Some(h) = m.remove(&ship) {
            if let Ok(mut l) = LAST_SIDE.try_lock() {
                let lm = l.get_or_insert_with(HashMap::new);
                if lm.len() > MAX_SHIPS {
                    lm.retain(|_, v| (now - v.3).abs() < 30.0);
                }
                lm.insert(ship, (h.gun, h.dx, h.dy, h.until.min(now)));
            }
        }
    }
    let held = m.get(&ship).map(|h| (h.dx, h.dy, h.accel, h.why));
    let Some(&s) = urgent else {
        // v1.28.0 (shot_pre_slide): no shot within LEAD, a gun firing within PRE_HORIZON: slide across its line
        if held.is_none() && PRE_SLIDE.load(Ordering::Relaxed) {
            let p = pre.iter().filter(|s| s.tau.is_finite() && s.flight.is_finite()).min_by(|a, b| {
                (a.tau + a.flight).partial_cmp(&(b.tau + b.flight)).unwrap_or(std::cmp::Ordering::Equal)
            });
            if let Some(&p) = p {
                return slide_plan(vx, vy, p, bad, room, &toward, away, true);
            }
        }
        // between the shot and its landing (the gun is reloading): the side held still pushes
        return m.get(&ship).map(|h| Plan {
            dx: h.dx,
            dy: h.dy,
            expected: h.expected,
            need: h.need,
            started: false,
            why: held_why(h.why),
            shot: h.shot,
            accel: h.accel,
            cross: f32::NAN,
            soft: false,
            recrossed: false,
        });
    };
    // v1.28.0 (shot_reverse_lead): no side chosen yet and the shot still further than the reversal: keep the slide
    if held.is_none() && s.tau > reverse_lead() {
        return slide_plan(vx, vy, s, bad, room, &toward, away, PRE_SLIDE.load(Ordering::Relaxed));
    }
    // the two sides across its line
    let (nx, ny) = (s.uy, -s.ux);
    let trend = if s.tau < AIM_LAG {
        v_ref.map(|r| (vx - r.0) * nx + (vy - r.1) * ny).filter(|t| t.is_finite())
    } else {
        None
    };
    let (lx, ly, started, why, accel) = if let Some((dx, dy, ac, w)) = held {
        (dx, dy, false, held_why(w), ac)
    } else {
        let rl = route.0.hypot(route.1);
        let rd = if rl > 1.0e-3 { (route.0 * nx + route.1 * ny) / rl } else { 0.0 };
        let cross = vx * nx + vy * ny;
        let mut accel = false;
        let off = away.map_or(0.0, |(ax, ay)| nx * ax + ny * ay);
        let off_m = missile.map_or(0.0, |(ax, ay)| nx * ax + ny * ay);
        // v1.21.4: the same gun's next volley keeps the side of its last one (see VOLLEY_GAP)
        let volley = LAST_SIDE.try_lock().ok().and_then(|l| {
            l.as_ref().and_then(|lm| lm.get(&ship).copied()).and_then(|(gun, ldx, ldy, end)| {
                let sg = ldx * nx + ldy * ny;
                (gun == s.gun && now >= end && now - end <= VOLLEY_GAP && sg.abs() > 0.2)
                    .then(|| sg.signum())
                    .filter(|&sg| !bad(nx * sg, ny * sg) && !toward(nx * sg, ny * sg))
            })
        });
        // v1.28.3 (shot_locked_reverse): an engine locked, the reversal first
        let locked_rev = locked
            && LOCKED_REVERSE.load(Ordering::Relaxed)
            && cross.abs() >= SLIDE_CROSS
            && !bad(-nx * cross.signum(), -ny * cross.signum())
            && !toward(-nx * cross.signum(), -ny * cross.signum());
        let (mut sign, mut why) = if locked_rev {
            (-cross.signum(), "locked reverse")
        } else if let Some(sg) = volley {
            (sg, "volley")
        } else if off_m.abs() >= AWAY_MIN {
            // v1.14.1 (Stereosourcil, 20:11 log +71 / +73 s: "un missile c'est encore plus dangereux que la présence d'un
            // ennemi"): a missile coming, the side away from it first
            (off_m.signum(), "missile")
        } else if off.abs() >= AWAY_MIN {
            // v1.13.1: an enemy close, the side away from it
            (off.signum(), "away")
        } else if let Some(sg) = {
            // v1.14.5 (Stereosourcil's correction, 21:41 log +29.7 s: "partir vers le haut à droite car perpendiculaire et
            // zone dégagée, certes il va traverser la ligne de la salve et encaisser quelques coups, mais une fois
            // passé il aurait été en sécurité"; ANTI went the other way, ~100 u above the low limit, 1300 u free on
            // his side): one side cramped, the other much roomier -> the roomy one, whatever the slide
            let (rp, rm) = (room(nx, ny), room(-nx, -ny));
            if rp < CLEAR_TIGHT && rm >= rp * CLEAR_RATIO && !bad(-nx, -ny) {
                Some(-1.0)
            } else if rm < CLEAR_TIGHT && rp >= rm * CLEAR_RATIO && !bad(nx, ny) {
                Some(1.0)
            } else {
                None
            }
        } {
            // along the slide: cross the line fast, with the shot boost
            accel = cross * sg >= SLIDE_CROSS;
            (sg, "clear")
        } else if cross.abs() >= SLIDE_CROSS {
            // v1.8.0: against the slide; blocked, along it (faster). v1.14.1: blocked but able to slide along the wall,
            // still against the slide (the "wall" step below)
            let r = -cross.signum();
            // v1.38.11 (Stereosourcil, 20/12 12:31 log combat 5 +15 s: "un missile est déjà à l'approche, il aurait du
            // poursuivre sur sa glissade. Faire demi tour pour esquiver une autre salve d'obus est très risqué. En plus
            // c'était du 57mm"): a missile locked on the ship within MISSILE_SIDE_SECONDS (`missile`), the slide is
            // carried on, faster, rather than reversed (a shell is cheaper than the missile)
            if missile.is_some() && !bad(nx * cross.signum(), ny * cross.signum()) {
                accel = true;
                (cross.signum(), "missile slide")
            } else if bad(nx * r, ny * r) && wall_slide(nx * r, ny * r, bad).is_none() && !bad(nx * cross.signum(), ny * cross.signum()) {
                accel = true;
                (cross.signum(), "accelerate")
            } else {
                (-cross.signum(), "reverse")
            }
        } else if let Some(t) = trend.filter(|t| t.abs() >= TREND_MIN) {
            (t.signum(), "under way")
        } else if rd.abs() > 0.2 {
            (rd.signum(), "route")
        } else {
            ((-ny).signum(), "up")
        };
        if sign == 0.0 {
            sign = 1.0;
        }
        let (mut px, mut py) = (nx * sign, ny * sign);
        if !accel && bad(px, py) {
            if let Some((wx, wy)) = wall_slide(px, py, bad) {
                // v1.14.1: same side, along the wall
                (px, py) = (wx, wy);
                why = "wall";
            } else if !bad(-px, -py) {
                sign = -sign;
                (px, py) = (nx * sign, ny * sign);
                why = "room";
            }
        }
        (px, py, true, why, accel)
    };
    // v1.10.0: crossfire, across the second line too (the side held stays the reference)
    let (mut dx, mut dy) = (lx, ly);
    let mut cross = f32::NAN;
    let land = s.tau + s.flight;
    let second = shots
        .iter()
        .filter(|o| o.gun != s.gun && o.tau.is_finite() && o.flight.is_finite() && o.tau + o.flight >= 0.0)
        .filter(|o| (o.tau + o.flight - land).abs() <= CROSS_WINDOW && (o.ux * s.uy - o.uy * s.ux).abs() >= CROSS_SIN)
        .min_by(|a, b| (a.tau + a.flight).partial_cmp(&(b.tau + b.flight)).unwrap_or(std::cmp::Ordering::Equal));
    if let Some(o) = second {
        let (mut qx, mut qy) = (o.uy, -o.ux);
        if qx * lx + qy * ly < 0.0 {
            (qx, qy) = (-qx, -qy);
        }
        let (bx, by) = (lx + qx, ly + qy);
        let n = bx.hypot(by);
        if n > 1.0e-3 && !bad(bx / n, by / n) {
            (dx, dy) = (bx / n, by / n);
            cross = (o.ux * s.ux + o.uy * s.uy).abs().min(1.0).acos().to_degrees();
        }
    }
    // v1.2: close range, also away from the gun (along its line), when that way is open
    if s.flight < CLOSE_FLIGHT && !bad(s.ux, s.uy) {
        let (cx, cy) = (dx * (1.0 - CLOSE_AWAY) + s.ux * CLOSE_AWAY, dy * (1.0 - CLOSE_AWAY) + s.uy * CLOSE_AWAY);
        let n = cx.hypot(cy);
        if n > 1.0e-3 {
            (dx, dy) = (cx / n, cy / n);
        }
    }
    // error expected on the urgent shot: the velocity change across its line already made since the reference, and
    // the full-thrust push from now on
    let sin = (dx * s.uy - dy * s.ux).abs();
    let side = if dx * nx + dy * ny >= 0.0 { 1.0 } else { -1.0 };
    let made = trend.map_or(0.0, |t| t * side) * s.flight;
    let push = ACCEL * sin * (s.tau.min(AIM_LAG) * s.flight + s.flight * s.flight * 0.5);
    let expected = (made + push).max(0.0);
    let need = radius.max(0.0) + CONE * s.along.max(0.0) + MARGIN;
    if started {
        m.insert(
            ship,
            Hold { dx: lx, dy: ly, since: now, until: now + (s.tau + s.flight) as f64 + TAIL, gun: s.gun, shot: s, expected, need, accel, why, recrossed: false },
        );
    } else if let Some(h) = m.get_mut(&ship) {
        (h.shot, h.expected, h.need) = (s, expected, need);
    }
    Some(Plan { dx, dy, expected, need, started, why, shot: s, accel, cross, soft: false, recrossed })
}

/// v1.28.0: held at least this long after a recross (the ship goes through the line of fire, about 100 u).
const RECROSS_HOLD: f64 = 1.0;

/// v1.28.0: the slide across `s`'s line before the reversal. Without `pre` only an existing slide (>= SLIDE_CROSS) is
/// carried on (keep slide); with it a side is also picked when slow: away from a close enemy, else the roomier side.
fn slide_plan(
    vx: f32, vy: f32, s: Shot, bad: &dyn Fn(f32, f32) -> bool, room: &dyn Fn(f32, f32) -> f32,
    toward: &dyn Fn(f32, f32) -> bool, away: Option<(f32, f32)>, pre: bool,
) -> Option<Plan> {
    let (nx, ny) = (s.uy, -s.ux);
    let cross = vx * nx + vy * ny;
    let sliding = cross.abs() >= SLIDE_CROSS;
    let sign = if sliding {
        cross.signum()
    } else if !pre {
        return None;
    } else {
        let off = away.map_or(0.0, |(ax, ay)| nx * ax + ny * ay);
        if off.abs() >= AWAY_MIN {
            off.signum()
        } else if room(nx, ny) >= room(-nx, -ny) {
            1.0
        } else {
            -1.0
        }
    };
    let (mut px, mut py) = (nx * sign, ny * sign);
    if bad(px, py) || toward(px, py) {
        if pre && !sliding && !bad(-px, -py) && !toward(-px, -py) {
            (px, py) = (-px, -py);
        } else {
            return None;
        }
    }
    let why = if pre { "pre-slide" } else { "keep slide" };
    Some(Plan { dx: px, dy: py, expected: 0.0, need: 0.0, started: false, why, shot: s, accel: false, cross: f32::NAN, soft: true, recrossed: false })
}
