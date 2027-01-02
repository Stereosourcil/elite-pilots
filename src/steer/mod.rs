//! The steering tick of the allied AI ships (was one function in lib.rs until v1.38.0): every rule in order,
//! from the ones that pick where to go to the guards that may override the final course, then the log lines.

#![allow(unused_mut, unused_variables, unused_assignments)]

mod placement;
pub(crate) mod heavy;
mod missile_dodge;
mod shell_dodge;
mod edges;
mod motion;
mod logs;
pub(crate) mod press;
pub(crate) mod decoy;
pub(crate) mod rearm;
pub(crate) mod clearguns;
pub(crate) mod weakside;
pub(crate) mod brawl;

use crate::*;
pub(crate) use placement::*;
use heavy::*;
pub(crate) use missile_dodge::*;
pub(crate) use shell_dodge::*;
pub(crate) use edges::*;
pub(crate) use motion::*;
pub(crate) use logs::*;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Mutex;

/// v1.33.0: a rocket is sidestepped (rule 4.) from this many seconds before its closest approach (shells:
/// shell_dodge_horizon), with the ship's own velocity in the path (a slow rocket meets the ship where it will be).
pub(crate) const ROCKET_HORIZON: f32 = 4.0;
/// High guard (v0.53): above this y, fleeing the enemies (keep-away, fallback flight, the stock stand-off from the
/// target) never pushes further up; that upward part turns sideways, over HIGH_GUARD_FADE units. Artillerie allies
/// climbed from y -1150 to the ceiling away from enemies below them, every target of this mod pointing down.
pub(crate) const HIGH_GUARD_Y: f32 = -1300.0;
pub(crate) const HIGH_GUARD_FADE: f32 = 200.0;
/// v1.21.4 (Stereosourcil's corrections, 19:00 log: "le plafond était encore loin"): the dodges (ANTI, MBEAM, every user of
/// `anti_bad`) see "up" as blocked only when the ship would be above this within CLIMB_LOOKAHEAD (was HIGH_GUARD_Y
/// -1300, made for fleeing pushes). The arena ceiling is about -2000 (highest ships seen: -1987). Combat 3 +83.5 s: A1
/// at y -1227 climbing lost its held side (up "blocked") and reversed into the gun's next shot; combat 4 +57.2 s: A1
/// at y -1509 beamed down instead of up.
pub(crate) const DODGE_HIGH_Y: f32 = -1750.0;
/// v1.21.7 (Stereosourcil's correction, 20:32 log combat 1 +26.9 s, "sidestep classique et s'éloigne des autres ennemis.
/// Erreur bidon"): the dodges (`anti_bad`) see a side edge as blocking only within this of it (was WALL_GUARD_MIN 600,
/// made for fleeing pushes): A1 at x ~ -880 found its left side "blocked" and accelerated right instead.
pub(crate) const DODGE_WALL_MIN: f32 = 300.0;
pub(crate) const WALL_GUARD_MIN: f32 = 600.0; // v0.65: was 300 (35 % of the damage was taken within 600 of a side edge)
/// The arena is about x = -1500..1500: past +-EDGE_X the ship is pushed back in, at full strength EDGE_DEPTH further.
pub(crate) const EDGE_X: f32 = 1150.0;
pub(crate) const EDGE_DEPTH: f32 = 300.0;
/// Strength of the push back from the ceiling and the side edges (times the stock steering).
pub(crate) const BOUNDARY_WEIGHT: f32 = 3.0;
pub(crate) const XFIRE_WEIGHT: f32 = 3.0;
/// v1.14.3, MBEAM (Stereosourcil's missile dodge, log 11/12 20:40: 1 hit out of 51 missiles, 43 of 66 approaches under two
/// or more): from MBEAM_SECONDS before the soonest locked missile arrives, the course is square across the line from
/// the missile to the ship (his median 86-102 degrees from 3 s to 0.5 s; the allies 39-64: they fled at a slant), on
/// the side the ship already slides to, the other side if that one is blocked (wall, ground, high guard, enemy
/// group); within MBEAM_LEAN_SECONDS it leans MBEAM_LEAN_DEG toward the missile (cuts its path). Another missile
/// becoming the soonest: square to that one (he turned back in 18 of 66). Replaces the missile rules (MDASH, beam,
/// breaks) for that time; flares, MGUARD, GGUARD and the ground guard still apply. Switch: missile_beam.
pub(crate) const MBEAM_SECONDS: f32 = 3.0;
pub(crate) const MBEAM_LEAN_SECONDS: f32 = 1.0;
pub(crate) const MBEAM_LEAN_DEG: f32 = 10.0;
pub(crate) const SHELL_TAP_BOOST_SECONDS: f64 = 0.3;
/// v1.33.0: under MBEAM, a shell tap only when the beam course is at least this aligned (cosine) with the side the
/// ship should pass on (the boost then carries it across the shell's line; never a reversal of the beam).
pub(crate) const MBEAM_TAP_COS: f32 = 0.3;
pub(crate) const SHELL_TAP_GAP: f64 = 0.3;
/// Per ship: (tap until, next tap allowed, course x, y, shell line x, y, across speed at the start).
pub(crate) static SHELL_TAPS: Mutex<Option<HashMap<usize, (f64, f64, f32, f32, f32, f32, f32)>>> = Mutex::new(None);
/// v1.17.2, ISOLATED (Stereosourcil, 11:11 log +99.5 s: "l'allié est tout seul à rien faire, il aurait dû s'approcher de
/// l'ennemi le plus isolé"): nothing aimed at the ship, no shot due, no missile, no strike, no UNDER point: the course goes
/// to the enemy farthest from the other enemies (at least ISOLATED_GAP from them) until within ISOLATED_STOP of it
/// (STRIKE_RANGE: from there the strike can start).
/// v1.30.0: no longer used (the least exposed path decides, see ISOLATED_SAMPLES).
#[allow(dead_code)]
pub(crate) const ISOLATED_GAP: f32 = 800.0;
pub(crate) const ISOLATED_STOP: f32 = STRIKE_RANGE;
/// v1.30.0 (Stereosourcil, 22:04 log combat 2 +53.5 s: "il y a une ouverture, je me serais mis là pour sortir du bord et
/// m'approcher de la cible isolée E5 en restant peu exposé"; the gap rule took the enemy at the bottom right, A2 flew
/// down the right edge toward it and 1 to 3 guns aimed at it at once): the target is the enemy whose straight path is
/// the least exposed. A path's exposure: every armed enemy gun (the target's included) whose aim line passes within
/// the dodge tolerance of one of ISOLATED_SAMPLES + 1 points along it, within the dodge range, counts 1; a path
/// along a side edge (ship or target past EDGE_X, path within 45 degrees of vertical) or along the ground (both
/// below GROUND_FLOOR_Y - EDGE_DEPTH, within 45 degrees of horizontal) adds ISOLATED_EDGE_COST. Ties: the nearer one.
/// The target is kept ISOLATED_HOLD_SECONDS at least, then while its path is no more than ISOLATED_SWITCH_MARGIN
/// more exposed than the best one.
pub(crate) const ISOLATED_SAMPLES: u32 = 8;
pub(crate) const ISOLATED_EDGE_COST: f32 = 0.5;
pub(crate) const ISOLATED_HOLD_SECONDS: f64 = 2.0;
pub(crate) const ISOLATED_SWITCH_MARGIN: f32 = 0.5;
/// Per ally: the enemy it goes to, since when (logged once per approach).
pub(crate) static ISOLATED: Mutex<Option<HashMap<usize, (usize, f64)>>> = Mutex::new(None);
/// v1.13.3, Stereosourcil (11/12): "il faut vraiment qu'ils s'éloignent de l'ennemi qui bientôt leur tire dessus, ils ont
/// trop souvent du mal à esquiver les tirs proches"; his correction at +24.9 s (19:14 log): same side across the
/// line as the mod, but away from the gun along it (the mod's course went toward it). Moving along the line of fire
/// changes nothing to the miss, and every 100 u gained gives the shell ~0.1 s more. The anticipation push gets this
/// much of the line's direction away from the gun (across part ~0.86 after normalising): for a close shot (flight
/// under anticipate::NEAR_FLIGHT, fired within ANTI_ALONG_LEAD), always; otherwise when the ally's ALIGN point lies
/// that way. Never toward the gun, never into a wall, the ground or the ceiling.
pub(crate) const ANTI_ALONG: f32 = 0.6;
pub(crate) const ANTI_ALONG_LEAD: f32 = 1.25;
pub(crate) const CLOSE_SPACING_WEIGHT: f32 = 12.0;
pub(crate) const SWERVE_FRIEND_CLEAR: f32 = 300.0;
pub(crate) const SWERVE_FRIEND_SECONDS: f32 = 1.0;
/// Sideways escape (v0.31): falling back while low (lower than SIDEWAYS_LOW_Y) with the enemies' average position
/// more than SIDEWAYS_ABOVE higher, the whole flight goes left or right: fleeing away from a group above means
/// diving into the ground. Away from the group's side, unless that leaves less than SIDEWAYS_MIN_ROOM to the edge.
pub(crate) const SIDEWAYS_LOW_Y: f32 = -800.0;
pub(crate) const SIDEWAYS_ABOVE: f32 = 250.0;
pub(crate) const SIDEWAYS_MIN_ROOM: f32 = 400.0; // v0.56: back from 1000 (v0.54), which sent the flight under the group
/// The same high up (v0.33): higher than SIDEWAYS_HIGH_Y with the group more than SIDEWAYS_ABOVE lower, fleeing
/// away from it meant climbing into the ceiling.
pub(crate) const SIDEWAYS_HIGH_Y: f32 = -1300.0;
/// A fall-back from pressure alone ends after this many seconds if the ship lost no part meanwhile (v0.44)...
pub(crate) const UNHURT_RETREAT_SECONDS: f64 = 8.0;
/// ...and pressure alone cannot start another one for this long, unless it loses parts.
pub(crate) const UNHURT_COOLDOWN_SECONDS: f64 = 10.0;
/// v0.70: the unhurt return to the fight only below this many times the retreat pressure.
pub(crate) const UNHURT_MAX_PRESSURE: f32 = 2.0;
/// Parts lost (fraction) that count as being hurt.
pub(crate) const UNHURT_TOLERANCE: f32 = 0.005;
/// Missile room (v0.32): with a guided missile locked on the ship at any distance, it heads for the maneuvering box
/// (|x| < ROOM_X, ROOM_HIGH_Y < y < ROOM_LOW_Y), full push ROOM_RAMP or more outside it, to have room to break.
pub(crate) const ROOM_X: f32 = 1000.0;
pub(crate) const ROOM_LOW_Y: f32 = -800.0;
pub(crate) const ROOM_HIGH_Y: f32 = -1400.0;
pub(crate) const ROOM_RAMP: f32 = 300.0;
/// Sidestep turned toward the box: engine boost once the first missile is this close (seconds).
#[allow(dead_code)] // v0.80: the missile boost now waits for the last 1.2 s
pub(crate) const ROOM_BOOST_SECONDS: f32 = 3.0;
/// Smoothing of the push (v0.40): about this long to turn to a new push; restarted after a gap this long.
pub(crate) const SMOOTH_SECONDS: f64 = 0.5;
pub(crate) const SMOOTH_RESET_S: f64 = 1.0;
/// While retreating, within this of the ceiling, the ground guard or a side edge the flight from the enemies slides
/// along that boundary instead of pushing into it.
#[allow(dead_code)]
pub(crate) const SLIDE_ROOM: f32 = 300.0;
/// A locked missile closer than this (seconds to impact) cuts the flight to MISSILE_FLIGHT_SHARE of its strength: the
/// sidestep decides (v0.55: fleeing straight ahead, a ship kept a missile 1.2 s behind it for 4 s and died).
pub(crate) const MISSILE_FLIGHT_SECONDS: f32 = 2.0;
/// v1.14.2 (Stereosourcil's correction, log 11/12 20:40, A1 +71.5 s: "il fallait descendre ... éloignement de l'ennemi (il
/// était trop près!)"): a gun within CLOSE_GUN_DISTANCE aiming at the ship and firing within CLOSE_GUN_SECONDS turns
/// off the rules that send the ship up (WALL-UP, the "never under the enemies" side_up / under_foes), and the final
/// course never points within CLOSE_GUN_DEG of that gun (tag GGUARD). The mod's course went straight at a gun 290 u
/// away (wall slide up, toward the enemies' height).
pub(crate) const CLOSE_GUN_DISTANCE: f32 = 450.0;
pub(crate) const CLOSE_GUN_SECONDS: f32 = 1.25;
pub(crate) const CLOSE_GUN_DEG: f32 = 60.0;
pub(crate) const MISSILE_FLIGHT_SHARE: f32 = 0.25;
pub(crate) const BOOST_SHELL_THREAT: f32 = 0.5;
/// Recent danger of one Artillerie ship: enemies aiming at it and missiles locked on it, smoothed over
/// `artillery_pressure_memory` seconds. A ship is rarely destroyed after losing many parts (a vital part is
/// enough), so this, not the part count, is what mostly drives its caution.
#[derive(Clone, Copy)]
pub(crate) struct Pressure {
    pub(crate) time: f64,
    pub(crate) value: f32,
    pub(crate) retreat: bool,
    /// When the current fall-back started.
    pub(crate) retreat_since: f64,
    /// Parts fraction at the previous tick, to measure damage taken.
    pub(crate) last_health: f32,
    /// Parts fraction when the current fall-back started, or when the last unhurt one ended (v0.44).
    pub(crate) mark_health: f32,
    /// No fall-back from pressure alone before this (game clock), unless parts are lost (v0.44).
    pub(crate) calm_until: f64,
    /// v1.38.93: last time a missile followed it, an enemy aimed at it or shells came (game clock).
    pub(crate) threatened: f64,
    /// Wall-clock time of the last update. The game clock stops between battles, so a ship that fights again
    /// would otherwise carry its old pressure (and fall-back) into the next battle.
    pub(crate) seen: std::time::Instant,
}

/// Longer than this without a tick (real time) = a new battle.
pub(crate) const PRESSURE_STALE: std::time::Duration = std::time::Duration::from_secs(3);
pub(crate) static PRESSURE: Mutex<Option<HashMap<usize, Pressure>>> = Mutex::new(None);

pub(crate) fn pressure_of(creature: usize) -> Option<Pressure> {
    PRESSURE
        .try_lock()
        .ok()
        .and_then(|guard| guard.as_ref().and_then(|map| map.get(&creature).copied()))
        .filter(|p| p.seen.elapsed() < PRESSURE_STALE)
}

/// Feeds this tick's threats into the smoothed pressure: enemies aiming at the ship, 2 x missiles locked on it, and
/// damage taken (`artillery_damage_pressure` x 1 for every 2 % of its parts lost per second).
/// v1.38.93 (Stereosourcil's correction, 01/01 20:39 log, battle 4 +54.1 s: "il était en sécurité il n'aurait pas du
/// fallback"): nothing after the ship for this long (s), an unhurt one goes back to the fight at once.
const SAFE_SECONDS: f64 = 1.0;

fn safe_again(quiet: f64) -> bool {
    quiet >= SAFE_SECONDS
}

pub(crate) fn update_pressure(creature: usize, now: f64, aimed: u32, missiles: u32, tracking: u32, shells: u32, health: f32) -> Pressure {
    let memory = fload(&PRESSURE_MEMORY).max(0.1) as f64;
    let threshold = fload(&RETREAT_PRESSURE);
    let min_retreat = fload(&RETREAT_MIN_SECONDS) as f64;
    let Ok(mut guard) = PRESSURE.try_lock() else {
        return Pressure { time: now, value: 0.0, retreat: false, retreat_since: now, last_health: health, mark_health: health, calm_until: 0.0, threatened: now, seen: std::time::Instant::now() };
    };
    let map = guard.get_or_insert_with(HashMap::new);
    if map.len() > 256 {
        map.retain(|_, p| (now - p.time).abs() < 30.0);
    }
    let previous = map.get(&creature).copied();
    let mut pressure = match previous {
        Some(p) if now >= p.time && now - p.time < 5.0 && p.seen.elapsed() < PRESSURE_STALE => {
            let dt = (now - p.time).max(0.0);
            let keep = (-(dt / memory)).exp() as f32;
            // parts lost since the previous tick, as a rate: 2 % per second counts as 1
            let lost = (p.last_health - health).max(0.0);
            let damage = if dt > 1.0e-4 { lost * 100.0 / 2.0 / dt as f32 } else { 0.0 } * fload(&DAMAGE_PRESSURE);
            let instant = aimed as f32 + 2.0 * missiles as f32 + fload(&SHELL_PRESSURE) * shells as f32 + damage;
            Pressure {
                time: now,
                value: p.value * keep + instant * (1.0 - keep),
                retreat: p.retreat,
                retreat_since: p.retreat_since,
                last_health: health,
                mark_health: p.mark_health,
                calm_until: p.calm_until,
                threatened: p.threatened,
                seen: std::time::Instant::now(),
            }
        }
        // first sight, or a new battle restarted the clock: start fresh
        _ => Pressure { time: now, value: 0.0, retreat: false, retreat_since: now, last_health: health, mark_health: health, calm_until: 0.0, threatened: now, seen: std::time::Instant::now() },
    };
    if !pressure.value.is_finite() {
        pressure.value = 0.0;
    }
    if aimed > 0 || missiles > 0 || tracking > 0 || shells > 0 {
        pressure.threatened = now;
    }
    // falls back at the threshold; comes back once the pressure has halved AND the minimum time has passed
    if threshold > 0.0 {
        let hurt = health < pressure.mark_health - UNHURT_TOLERANCE;
        // v0.70: not while a missile is still locked on it, nor under heavy fire (an ally came back to the fight at
        // pressure 9.6 with three missiles on it, because its dodges had kept it unhurt)
        if pressure.retreat
            && !hurt
            && tracking == 0
            && (safe_again(now - pressure.threatened)
                || (pressure.value < threshold * UNHURT_MAX_PRESSURE && now - pressure.retreat_since >= UNHURT_RETREAT_SECONDS))
        {
            // fell back on pressure alone and lost nothing meanwhile: back to the fight (v0.44)
            pressure.retreat = false;
            pressure.calm_until = now + UNHURT_COOLDOWN_SECONDS;
            pressure.mark_health = health;
        } else if pressure.value >= threshold && (pressure.retreat || now >= pressure.calm_until || hurt) {
            if !pressure.retreat {
                pressure.retreat_since = now;
                pressure.mark_health = health;
            }
            pressure.retreat = true;
        } else if pressure.retreat && pressure.value < threshold * 0.5 && now - pressure.retreat_since >= min_retreat {
            pressure.retreat = false;
        }
    } else {
        pressure.retreat = false;
    }
    map.insert(creature, pressure);
    pressure
}

/// The care of a ship falling back is multiplied by this.
pub(crate) const RETREAT_CARE: f32 = 1.5;

/// How careful an Artillerie ship is (1 = not at all) and whether it is falling back: from the recent pressure
/// and, to a lesser extent, from the parts it has lost.
pub(crate) fn caution(creature: usize, health: f32) -> (f32, bool, f32) {
    let pressure = pressure_of(creature).map(|p| (p.value, p.retreat)).unwrap_or((0.0, false));
    let from_damage = 1.0 + fload(&CAUTION_GAIN) * (1.0 - health);
    // saturating: a pressure of 2 gives half the gain, 6 gives three quarters
    let from_pressure = 1.0 + fload(&PRESSURE_GAIN) * pressure.0 / (pressure.0 + 2.0);
    let profile = sheet(profile_of(creature));
    let retreat = (profile.may_retreat)() && ((pressure.1 && !profile.brawls) || health < fload(&RETREAT_HEALTH));
    let c = from_damage * from_pressure;
    (if retreat { c * RETREAT_CARE } else { c }, retreat, pressure.0)
}

/// v1.3: (ship, missile body, clock) of the MSIDE lines written, to write one per missile
pub(crate) static MSIDE_DONE: Mutex<Vec<(usize, usize, f64)>> = Mutex::new(Vec::new());

pub(crate) fn mside_first(ship: usize, body: usize, now: f64) -> bool {
    let Ok(mut v) = MSIDE_DONE.try_lock() else { return false };
    v.retain(|e| now - e.2 < 5.0 && e.2 <= now);
    if v.iter().any(|e| e.0 == ship && e.1 == body) || v.len() >= 128 {
        return false;
    }
    v.push((ship, body, now));
    true
}
/// Crossings under way (v0.46): target point and when it started (game clock).
/// Climb anticipation (v0.61): the high guard and the ceiling look this far ahead along the ship's vertical speed
/// when it climbs. A heavy ship answers a vertical change about 2 s late: told to come down at y -1500 while climbing
/// at 160 u/s, an ally still reached y -1945.
pub(crate) const CLIMB_LOOKAHEAD: f32 = 1.5;
/// Momentum (v0.69): a locked missile closer than ELAN_MISSILE_SECONDS while the ship already flies faster than
/// ELAN_SPEED across its path (sine at least ELAN_CROSS): a course turning away from that motion is replaced by the
/// motion itself, while there is room for ELAN_ROOM_SECONDS more of it (an ally climbing across a missile at 130 u/s
/// was sent down, then up again, and was hit at a standstill).
pub(crate) const ELAN_MISSILE_SECONDS: f32 = 4.0;
pub(crate) const ELAN_SPEED: f32 = 80.0;
pub(crate) const ELAN_CROSS: f32 = 0.5;
pub(crate) const ELAN_ROOM_SECONDS: f32 = 1.5;
/// Beam side (v0.69): the side taken is kept for the whole chase, unless it has less room than this (units).
pub(crate) const BEAM_MIN_ROOM: f32 = 400.0;
/// Brake (v0.74): shells that hit a ship going on at its speed but none braking to a stop over BRAKE_STOP_SECONDS
/// (the shooter led it): brake hard, at least BRAKE_MIN_SPEED, sampled BRAKE_SAMPLES times over the shell horizon;
/// nothing relaunches the ship (MOVE, UNSTUCK, TURN) for BRAKE_HOLD_SECONDS. Never with a locked missile under
/// ELAN_MISSILE_SECONDS (a missile steers onto a ship that stops).
#[allow(dead_code)]
pub(crate) const BRAKE_MIN_SPEED: f32 = 60.0;
pub(crate) const BRAKE_STOP_SECONDS: f32 = 1.2;
pub(crate) const BRAKE_SAMPLES: u32 = 25;
pub(crate) const BRAKE_HOLD_SECONDS: f64 = 1.5;
/// v0.86: the acceleration assumed for speeding up (boosted) or sliding sideways when the shells are checked (u/s^2).
pub(crate) const MANEUVER_ACCEL: f32 = 80.0;
pub(crate) const BEAM_FOES_COS: f32 = 0.3;
/// v0.77, from the player's log: the engine boost starts this long before a locked missile's impact (was ~1.5 s: the
/// player meets missiles at ~165 u/s, the allies at ~100-137); the last 2 s pick the side the ship already moves to
/// from this speed (BREAK>V was 80); under fire, keep moving below this speed (100 otherwise).
pub(crate) const MISSILE_BOOST_SECONDS: f32 = 1.2; // v0.80: was 2.5 (the boost was spent, cooling down, at impact)
/// v0.88, from the player (boost 26 % of the time when aimed by three or more, the allies never): aimed by this many,
/// already moving at CROWD_BOOST_SPEED or more and with the course within CROWD_BOOST_COS of the motion, boost along.
pub(crate) const CROWD_BOOST_AIMED: u32 = 3;
pub(crate) const TURN_MISSILE_COS: f32 = 0.5; // v0.90b: 60 degrees (was 90: compounded every second, it turned an ally at 200 u/s round)
/// v0.90 (from the player: 15.8 %/min of damage within 400 units of the nearest enemy, ~6 %/min at 400-1100):
/// closer than this to the nearest enemy, a push off it, up to CLOSE_WEIGHT at contact.
/// v1.27.7: back to 450 (1.27.3-1.27.6 tried 600: allies' shell hits 17.0 / 18.1 / 18.0 / 18 % over 40-60 battles,
/// 18.9 at 450: no gain beyond the noise, and failures 45-54 % vs 39 %).
pub(crate) const CLOSE_DISTANCE: f32 = 450.0;
/// v1.27.5: back to 6 (1.27.4's 12 raised allies' shell hits 17.0 -> 18.1 % in 40 battles).
pub(crate) const CLOSE_WEIGHT: f32 = 6.0;
pub(crate) const CROWD_BOOST_SPEED: f32 = 60.0;
pub(crate) const CROWD_BOOST_COS: f32 = 0.7;
pub(crate) const CROWD_BOOST_MISSILE_GAP: f32 = 3.0;
/// v1.11.0 (Stereosourcil, log of 09/12 22:27): never under the enemies; on its own side and up. A course counts as "under
/// the enemies" when the ship is more than UNDER_FOES_DY below their centre and the course runs toward their x
/// (horizontal part at least UNDER_FOES_X) without climbing (vertical part above UNDER_FOES_CLIMB, y down). The way
/// out instead: away from their x and up, SIDE_UP_X / SIDE_UP_Y, when it has BEAM_MIN_ROOM and is under the high
/// guard. The ally of that log came in at the right edge under three enemies, the wall guard sent it down (away
/// from them in height), the beam and the flat break sent it left under them, it slowed from 175 to 57 u/s under
/// three missiles falling from above and lost 31 % of its parts.
pub(crate) const UNDER_FOES_DY: f32 = 300.0;
pub(crate) const UNDER_FOES_X: f32 = 0.3;
pub(crate) const UNDER_FOES_CLIMB: f32 = -0.5;
pub(crate) const SIDE_UP_X: f32 = 0.8;
pub(crate) const SIDE_UP_Y: f32 = -0.6;
/// v1.5: flares in the wide turn while the soonest missile is this close (seconds).
/// v1.30.0: no longer used (the flare volleys replace it, see FLARE_VOLLEY_SECONDS).
#[allow(dead_code)]
pub(crate) const MWIDE_FLARE_SECONDS: f32 = 2.0;
/// v1.16.2: flares from this far out (s) under two missiles, or one missile with FLARE_EARLY_AIMED guns aimed at us.
/// v1.16.4: 5 s (was 3; 01:33 log combat 6 +65.8 s, Stereosourcil: flares from 2.9 s on were "déjà trop près").
/// v1.30.0: no longer used (see FLARE_VOLLEY_SECONDS).
#[allow(dead_code)]
pub(crate) const FLARE_EARLY_SECONDS: f32 = 5.0;
#[allow(dead_code)]
pub(crate) const FLARE_EARLY_AIMED: u32 = 2;
/// Back to the middle (v0.65): falling back closer than this to a side edge pulls inward...
pub(crate) const CENTER_ROOM: f32 = 600.0;
/// Per ship: (slow since, hold until, escape x, escape y); NaN = not slow.
pub(crate) static UNSTUCK: Mutex<Option<HashMap<usize, (f64, f64, f32, f32)>>> = Mutex::new(None);
/// Per ship: the last push given (after smoothing) and when.
pub(crate) static SMOOTHED: Mutex<Option<HashMap<usize, (f64, f32, f32)>>> = Mutex::new(None);

/// The push actually applied: moves from the last one toward `(px, py)` at a rate of 1/SMOOTH_SECONDS, at once in an
/// emergency or after a pause (a new battle, a ship that had no push for a while).
pub(crate) fn smooth_push(ship: usize, now: f64, px: f32, py: f32, emergency: bool) -> (f32, f32) {
    let Ok(mut guard) = SMOOTHED.try_lock() else { return (px, py) };
    let map = guard.get_or_insert_with(HashMap::new);
    let (x, y) = match map.get(&ship) {
        Some(&(last, lx, ly)) if !emergency && now >= last && now - last < SMOOTH_RESET_S => {
            let k = (((now - last) / SMOOTH_SECONDS) as f32).clamp(0.0, 1.0);
            (lx + (px - lx) * k, ly + (py - ly) * k)
        }
        _ => (px, py),
    };
    if map.len() > 64 {
        map.retain(|_, v| (now - v.0).abs() < 5.0);
    }
    if x.is_finite() && y.is_finite() {
        map.insert(ship, (now, x, y));
        (x, y)
    } else {
        map.remove(&ship);
        (px, py)
    }
}

/// Overlay snapshot for a tick where this mod adds nothing: the stock steering, the state and the threats.
pub(crate) unsafe fn record_stock(creature: usize, hp: f32, retreat: bool, leaving: bool, missiles: u32, soonest: f32, shells: u32, reloading: u32) {
    if !overlay::enabled() {
        return;
    }
    let (vx, vy) = (fload(&STEER[0]), fload(&STEER[1]));
    let d = vx.hypot(vy);
    let (state, state_color) = overlay_state(retreat, leaving);
    overlay::record(
        creature,
        overlay::Snapshot {
            clock: read::<f64>(CLOCK),
            hp,
            state,
            state_color,
            escape: "",
            dir: if d > 1.0e-3 { (vx / d, vy / d) } else { (0.0, 0.0) },
            push: 0.0,
            top: [("", 0.0, 0); 3],
            dest: None,
            missiles,
            soonest_missile: soonest,
            shells,
            reloading,
            fire: leave::fire(creature).0,
            pos: (read::<f32>(creature + OFF_POS_X), read::<f32>(creature + OFF_POS_Y)),
        },
    );
}

pub(crate) fn overlay_state(retreat: bool, leaving: bool) -> (&'static str, u32) {
    if leaving {
        ("LEAVING", overlay::YELLOW)
    } else if retreat {
        ("FALLBACK", overlay::RED)
    } else {
        ("COMBAT", overlay::CYAN)
    }
}


/// What the rules of one tick hand to the later ones (one field per local of the former single function; a name
/// declared again later gets a `_2`, `_3` suffix).
#[derive(Default)]
pub(super) struct Steer {
    pub(super) creature: usize,
    // rule_start
    pub(super) leaving: bool,
    pub(super) profile: u32,
    pub(super) sx: f32,
    pub(super) sy: f32,
    pub(super) hp: f32,
    // rule_critical_damage
    pub(super) care: f32,
    pub(super) retreat: bool,
    pub(super) pressure: f32,
    pub(super) radius: f32,
    // rule_keep_away
    pub(super) kx: f32,
    pub(super) ky: f32,
    pub(super) rlx: f32,
    pub(super) rly: f32,
    pub(super) reload_near: u32,
    pub(super) reload_full: u32,
    pub(super) reload_rule: bool,
    // rule_aim_lines
    pub(super) ax: f32,
    pub(super) ay: f32,
    pub(super) enemies_near: u32,
    pub(super) aimed_at: u32,
    pub(super) aimers: Vec<(f32, f32, f32, f32)>,
    pub(super) shots: Vec<anticipate::Shot>,
    pub(super) pre_shots: Vec<anticipate::Shot>,
    pub(super) close_guns: Vec<(f32, f32, f32)>,
    /// v1.38.82: seconds to the next round of the enemies aiming at the ship
    pub(super) fire_in: f32,
    pub(super) line_fire: u32,
    pub(super) pf_vx: f32,
    pub(super) pf_vy: f32,
    pub(super) own_reach_2: f32,
    pub(super) dodge_range: f32,
    pub(super) dodge_tolerance: f32,
    pub(super) flank_range: f32,
    pub(super) crowd_range: f32,
    pub(super) foes: Vec<(f32, f32, f32)>,
    pub(super) foe_hot: Vec<bool>,
    pub(super) friends: Vec<(usize, f32, f32, f32)>,
    pub(super) reloading: u32,
    pub(super) enemy_pos: Vec<(f32, f32)>,
    pub(super) enemy_ships: Vec<usize>,
    pub(super) nearest_enemy: f32,
    pub(super) nearest_enemy_x: f32,
    pub(super) nearest_enemy_y: f32,
    // rule_between_two
    pub(super) fx: f32,
    pub(super) fy: f32,
    pub(super) sandwiched: u32,
    pub(super) gap_dir: Option<(f32, f32)>,
    // rule_crossfire
    pub(super) xfx: f32,
    pub(super) xfy: f32,
    pub(super) xfire_deg: f32,
    // rule_crowd
    pub(super) cx_: f32,
    pub(super) cy_: f32,
    pub(super) close_enemies: u32,
    pub(super) threats: Vec<(f32, f32, f32, f32, bool)>,
    // rule_missile_sidestep
    pub(super) mx: f32,
    pub(super) my: f32,
    pub(super) missiles_on_us: u32,
    pub(super) soonest_missile: f32,
    pub(super) missile_urgency: f32,
    pub(super) missiles_tracking: u32,
    pub(super) strays: u32,
    /// v1.38.47: an unlocked missile is about to pass under the ship (its own side is above the path).
    pub(super) stray_under: bool,
    /// v1.38.51: the soonest missile is not locked on the ship and its side is decided
    pub(super) first_stray: bool,
    /// v1.38.59: missiles not locked on the ship (body, seconds to their pass, distance then, the ship's side)
    pub(super) stray_sides: Vec<(usize, f32, f32, f32, f32)>,
    /// rule_stray_first: one of them holds the course
    pub(super) stray_first: bool,
    pub(super) loose: u32,
    pub(super) chase: Option<(f32, f32, f32)>,
    pub(super) msoon: Option<(usize, f32, f32, f32, f32, f32)>,
    pub(super) chasing: Vec<(f32, f32, f32, f32, f32)>,
    /// v1.38.29: the missile body of each `chasing` entry.
    pub(super) chasing_bodies: Vec<usize>,
    pub(super) m_vx: f32,
    pub(super) m_vy: f32,
    pub(super) first_axis: (f32, f32),
    pub(super) flipped: u32,
    // rule_shell_sidestep
    pub(super) bx: f32,
    pub(super) by: f32,
    pub(super) braking: bool,
    pub(super) brake_vec: (f32, f32),
    pub(super) accelerating: bool,
    pub(super) swerving: bool,
    pub(super) swerve_deg: f32,
    pub(super) shells_in: u32,
    pub(super) with_flight: u32,
    pub(super) shell_threat: f32,
    pub(super) brake_hold: bool,
    // rule_fall_back
    pub(super) gx: f32,
    pub(super) gy: f32,
    pub(super) regroup_weight: f32,
    // rule_open_space
    pub(super) ox: f32,
    pub(super) oy: f32,
    pub(super) open_at: Option<(f32, f32)>,
    pub(super) open_weight: f32,
    // rule_engage
    pub(super) missile_close: bool,
    pub(super) idle_far: bool,
    pub(super) open_diag: String,
    pub(super) crossing: bool,
    pub(super) cross_via: Option<(f32, f32)>,
    // rule_spacing
    pub(super) spx: f32,
    pub(super) spy: f32,
    pub(super) cpx: f32,
    pub(super) cpy: f32,
    pub(super) spacing_weight: f32,
    pub(super) spacing_d: f32,
    // rule_missile_room
    pub(super) rx: f32,
    pub(super) ry: f32,
    pub(super) room_weight: f32,
    // rule_dodge_along
    pub(super) dodged_along: u32,
    // rule_missile_box
    pub(super) toward_room: bool,
    // rule_break_commit
    pub(super) break_held: bool,
    pub(super) hold_released: bool,
    pub(super) foes_center: (f32, f32),
    pub(super) keeps_away: bool,
    pub(super) dodges: bool,
    pub(super) flank_weight: f32,
    // rule_ceiling_and_walls
    pub(super) wall_x: f32,
    pub(super) wall_y: f32,
    pub(super) vel_x: f32,
    pub(super) vel_y: f32,
    pub(super) climb_vy: f32,
    pub(super) ly: f32,
    pub(super) climb_braked: bool,
    pub(super) close_gun: Option<(f32, f32)>,
    pub(super) wall_up: bool,
    pub(super) crowd_weight: f32,
    // rule_min_altitude
    pub(super) low_weight: f32,
    pub(super) low: f32,
    pub(super) now_clock: f64,
    pub(super) boosting: bool,
    pub(super) kx_2: f32,
    pub(super) ky_2: f32,
    pub(super) ax_2: f32,
    pub(super) ay_2: f32,
    pub(super) fx_2: f32,
    pub(super) fy_2: f32,
    pub(super) cx_2: f32,
    pub(super) cy_2: f32,
    pub(super) gx_2: f32,
    pub(super) gy_2: f32,
    pub(super) wall_x_2: f32,
    pub(super) wall_y_2: f32,
    pub(super) sideways_low: bool,
    pub(super) sideways_high: bool,
    pub(super) sideways: bool,
    pub(super) keep_weight: f32,
    pub(super) missile_first: bool,
    // rule_retreat_room
    pub(super) slid: bool,
    pub(super) cornered: bool,
    pub(super) wall_slide: bool,
    // rule_high_guard
    pub(super) high_share: f32,
    pub(super) high_guarded: bool,
    // rule_wall_guard
    pub(super) wall_guarded: bool,
    // rule_back_to_middle
    pub(super) centered: bool,
    pub(super) open_safe: bool,
    pub(super) ox_2: f32,
    pub(super) oy_2: f32,
    // rule_crossing
    pub(super) fy_3: f32,
    pub(super) dodge_weight: f32,
    pub(super) missile_weight: f32,
    pub(super) shell_weight: f32,
    pub(super) ex: f32,
    pub(super) ey: f32,
    pub(super) missile_middle: bool,
    // rule_under_target
    pub(super) under_target: Option<(f32, f32)>,
    pub(super) over_active: bool,
    pub(super) now_f: f64,
    pub(super) heavy_pos: Vec<(f32, f32)>,
    /// rule_decoy_watch (decoy.rs): the enemy whose fire it draws, where, still closing in; rule_decoy: on its way in
    pub(super) decoy: Option<(usize, f32, f32, bool)>,
    pub(super) decoy_in: bool,
    /// ... that enemy is a rocket launcher (v1.38.96)
    pub(super) decoy_rockets: bool,
    /// how close it goes; rule_brave: its fall-back on pressure is off
    pub(super) decoy_stop: f32,
    /// rule_rearm (rearm.rs): going at a rocket launcher that reloads, u to go
    pub(super) rearm: bool,
    pub(super) rearm_left: f32,
    /// rule_clear_guns (clearguns.rs): sliding aside, its own hull in the way of its biggest guns, u to go (0 = not)
    pub(super) clear_guns: f32,
    /// PRESS goes to its target's least armoured side (weakside.rs)
    pub(super) weakside: bool,
    /// still to go before that place, a slow ally only
    pub(super) decoy_left: f32,
    pub(super) brave: bool,
    /// rule_brawl_watch (brawl.rs): the target and its place, the distance held, in contact, the enemies whose 37 / 57 mm
    /// are not dodged; rule_brawl: it steers
    pub(super) brawl: Option<(usize, f32, f32)>,
    pub(super) brawl_stop: f32,
    pub(super) brawl_contact: bool,
    pub(super) brawl_small: Vec<usize>,
    pub(super) brawl_in: bool,
    /// v1.38.89, ELIMINATION: on its target's weak side, emptying its magazines; the course and speed that hold it there
    pub(super) elimination: bool,
    pub(super) brawl_hold: Option<(f32, f32, f32)>,
    /// v1.38.90: the speed (u/s) of the way in or round the target, 0 = none
    pub(super) brawl_speed: f32,
    /// v1.38.91: its shell dodge turned toward the target
    pub(super) brawl_lean: bool,
    /// v1.38.93, TIGHT: turning against the way of a missile that passes
    pub(super) tight: bool,
    // rule_heavy_watch (heavy.rs): the 180 mm enemies, the way out from the nearest one, its guns loaded or nearly
    pub(super) heavies: Vec<heavy::Heavy>,
    pub(super) heavy_away: Option<(f32, f32)>,
    pub(super) heavy_loaded: bool,
    pub(super) heavy_light: bool,
    /// rule_heavy_slide: across the line of a 180 mm enemy instead of further out
    pub(super) heavy_slide: bool,
    pub(super) room_weight_2: f32,
    pub(super) px: f32,
    pub(super) py: f32,
    // rule_under_push
    pub(super) unx: f32,
    pub(super) uny: f32,
    // rule_close
    pub(super) clx: f32,
    pub(super) rgx: f32,
    pub(super) rgy: f32,
    pub(super) sdx: f32,
    pub(super) cly: f32,
    pub(super) heavy_close: bool,
    pub(super) heavy_hold: bool,
    /// v1.38.43 (slow.rs): the distance a slow ally keeps from every enemy, 0 = not slow
    pub(super) slow_hold: f32,
    pub(super) ctrace: Vec<(&'static str, f32, f32)>,
    // rule_beam
    pub(super) beam: bool,
    pub(super) beam_up: bool,
    // rule_align_target
    pub(super) align_target: Option<(f32, f32, f32)>,
    // rule_away
    pub(super) awx: f32,
    pub(super) awy: f32,
    pub(super) along_tag: &'static str,
    // rule_anticipation
    pub(super) anti: Option<anticipate::Plan>,
    pub(super) ex_2: f32,
    pub(super) ey_2: f32,
    // rule_align
    pub(super) alx: f32,
    pub(super) aly: f32,
    // rule_smoothing
    pub(super) emergency: bool,
    // rule_last_break
    pub(super) last_break: bool,
    pub(super) wide: Option<f32>,
    pub(super) mkeep: bool,
    pub(super) mbend: bool,
    pub(super) flare_note: Option<(u32, f32)>,
    pub(super) flare_hold: bool,
    // rule_breaks_and_flares
    pub(super) break_flat: bool,
    pub(super) break_up: bool,
    pub(super) break_with_motion: bool,
    pub(super) break_other: bool,
    pub(super) locked: bool,
    pub(super) lock_followed: bool,
    pub(super) break_window: f32,
    pub(super) emergency_2: bool,
    // rule_unstuck
    pub(super) unstuck: bool,
    // rule_keep_moving
    pub(super) moving: bool,
    pub(super) mvx: f32,
    pub(super) mvy: f32,
    // rule_stock_course
    pub(super) vx: f32,
    pub(super) vy: f32,
    pub(super) scale: f32,
    pub(super) nx: f32,
    pub(super) ny: f32,
    // rule_momentum
    pub(super) elan: bool,
    pub(super) turned: bool,
    pub(super) turned_fire: bool,
    pub(super) turn_freed: bool,
    // rule_approach
    pub(super) approach: bool,
    // rule_crowd_boost
    pub(super) crowd_boost: bool,
    pub(super) shot_due: bool,
    // rule_volley_start, rule_volley_hold
    pub(super) volley: Option<(f32, f32)>,
    pub(super) volley_in: Option<volley::Incoming>,
    pub(super) volley_on: bool,
    /// rule_aim_lines: a rocket launcher about to fire at the ship (seconds to its launch, its line)
    pub(super) rocket_aim: Option<(f32, volley::Incoming)>,
    /// rule_volley_start: a rocket is about to hit; rule_glide: gliding this tick
    pub(super) rocket_urgent: bool,
    pub(super) glide: bool,
    /// rule_volley_start: between two rockets of a salvo
    pub(super) rocket_wait: bool,
    // rule_strike
    pub(super) strike_on: bool,
    // rule_press: closing in with full magazines; reloading, kept further out
    pub(super) press: bool,
    pub(super) refilling: bool,
    // rule_isolated
    pub(super) isolated_on: bool,
    // rule_shell_tap
    pub(super) shell_tap: bool,
    pub(super) beam_shell: Option<(f32, f32, f32, f32)>,
    // rule_mbeam
    pub(super) mbeam: bool,
    /// v1.38.61: the way across the missiles all their rules keep (see `against`), None without a locked one near
    pub(super) one_side: Option<(f32, f32)>,
    /// v1.38.72: the beam goes on near an edge, too late to turn (arena::edge_way)
    pub(super) edge_kept: bool,
    // rule_salvo
    pub(super) salvo: bool,
    pub(super) mjink: bool,
    // rule_mbeam: away from the missiles
    pub(super) flee: bool,
    // rule_upturn
    pub(super) upturn: bool,
    // rule_cross
    pub(super) cross: bool,
    // rule_missile_guard
    pub(super) mguard: bool,
    pub(super) stray_level: bool,
    // rule_close_gun_guard
    pub(super) gguard: bool,
    // rule_own_missile_guard
    pub(super) ownm: bool,
    // rule_ground_guard
    pub(super) ground: bool,
    /// v1.38.62: thrust capped at full power, nothing being dodged (rule_easy_thrust)
    pub(super) easy: bool,
    // rule_sprint
    pub(super) sprint_on: bool,
    pub(super) sprint_level: bool,
    pub(super) threat_turn: bool,
    // rule_fast_thrust
    pub(super) fast_on: bool,
    pub(super) rules: [(&'static str, f32, f32, u32); 21],
}

pub(crate) unsafe fn artillery_steer(creature: usize) {
    let mut ctx = Steer { creature, ..Default::default() };
    let ctx = &mut ctx;
    if !rule_start(ctx) {
        return;
    }
    if !rule_critical_damage(ctx) {
        return;
    }
    decoy::rule_brave(ctx);
    brawl::rule_brawl_watch(ctx);
    rule_keep_away(ctx);
    rule_aim_lines(ctx);
    decoy::rule_decoy_watch(ctx);
    rule_heavy_watch(ctx);
    rule_between_two(ctx);
    rule_crossfire(ctx);
    rule_crowd(ctx);
    rule_missile_sidestep(ctx);
    rule_fire_suppression(ctx);
    rule_volley_start(ctx);
    rule_shell_sidestep(ctx);
    rule_fall_back(ctx);
    rule_open_space(ctx);
    rule_engage(ctx);
    rule_spacing(ctx);
    rule_missile_room(ctx);
    rule_dodge_along(ctx);
    rule_missile_box(ctx);
    rule_break_commit(ctx);
    rule_ceiling_and_walls(ctx);
    if !rule_min_altitude(ctx) {
        return;
    }
    rule_retreat_room(ctx);
    rule_high_guard(ctx);
    rule_wall_guard(ctx);
    rule_back_to_middle(ctx);
    rule_crossing(ctx);
    rule_under_target(ctx);
    rule_under_push(ctx);
    rule_close(ctx);
    rule_beam(ctx);
    rule_align_target(ctx);
    rule_away(ctx);
    rule_anticipation(ctx);
    rule_align(ctx);
    rule_smoothing(ctx);
    rule_last_break(ctx);
    rule_breaks_and_flares(ctx);
    rule_unstuck(ctx);
    rule_keep_moving(ctx);
    if !rule_stock_course(ctx) {
        return;
    }
    rule_momentum(ctx);
    rule_approach(ctx);
    rule_crowd_boost(ctx);
    rule_strike(ctx);
    press::rule_press(ctx);
    decoy::rule_decoy(ctx);
    brawl::rule_brawl(ctx);
    rearm::rule_rearm(ctx);
    rule_isolated(ctx);
    rule_heavy_slide(ctx);
    rule_target(ctx);
    clearguns::rule_clear_guns(ctx);
    rule_shell_tap(ctx);
    rule_volley_hold(ctx);
    rule_stray_first(ctx);
    // v1.38.70: an unlocked missile that arrives first keeps the course (rule_stray_first)
    ctx.tight = false;
    if !ctx.stray_first {
        rule_mbeam(ctx);
        rule_salvo(ctx);
        rule_missile_jink(ctx);
        rule_upturn(ctx);
        rule_cross(ctx);
        rule_tight_turn(ctx);
        rule_missile_guard(ctx);
    }
    brawl::rule_brawl_lean(ctx);
    rule_close_gun_guard(ctx);
    rule_own_missile_guard(ctx);
    rule_stray_level(ctx);
    rule_ground_guard(ctx);
    rule_glide(ctx);
    rule_sprint(ctx);
    rule_fast_thrust(ctx);
    rule_easy_thrust(ctx);
    decoy::rule_decoy_pace(ctx);
    rearm::rule_rearm_pace(ctx);
    clearguns::rule_clear_guns_pace(ctx);
    rule_dodge_free(ctx);
    rule_missile_side_log(ctx);
    rule_meng_log(ctx);
    rule_course_log(ctx);
}

pub(super) unsafe fn rule_start(ctx: &mut Steer) -> bool {
    let creature = ctx.creature;
    // A ship this module ordered out keeps only its emergency dodges and the minimum altitude (below).
    let leaving = creature >= 0x10000
        && read::<f32>(creature + OFF_SIDE) > 0.0
        && read::<u8>(creature + OFF_AI_FLAG) != 0
        && leave::leaving(creature);
    // a ship leaving the battle flies with the Standard sheet (no keep-away)
    let profile = if leaving {
        &STANDARD
    } else {
        if read::<i32>(creature + OFF_MODE) != 1 {
            return false;
        }
        let Some(profile) = managed(creature) else { return false };
        profile
    };
    let (sx, sy) = (read::<f32>(creature + OFF_POS_X), read::<f32>(creature + OFF_POS_Y));
    if !sx.is_finite() || !sy.is_finite() {
        return false;
    }
    let hp = health(creature);
    ctx.leaving = leaving;
    ctx.profile = profile.id;
    ctx.sx = sx;
    ctx.sy = sy;
    ctx.hp = hp;
    true
}

pub(super) unsafe fn rule_critical_damage(ctx: &mut Steer) -> bool {
    let creature = ctx.creature;
    let leaving = ctx.leaving;
    let hp = ctx.hp;
    // 12. Critical damage: out of the battle (the game flies it out from the next tick on).
    if !leaving && leave::maybe_order(creature, hp) {
        return false;
    }
    let (care, retreat, pressure) = caution(creature, hp);
    let radius = read::<f32>(creature + OFF_RADIUS).clamp(0.0, 600.0);
    ctx.care = care;
    ctx.retreat = retreat;
    ctx.pressure = pressure;
    ctx.radius = radius;
    true
}

pub(super) unsafe fn rule_fire_suppression(ctx: &mut Steer) {
    let creature = ctx.creature;
    let mut soonest_missile = ctx.soonest_missile;
    let mut chase = ctx.chase;
    // 36. Fire suppression (v0.99; v1.12.0: only a burning fuel tank within reach of a module, fss.rs); the
    // game's AI waited for 20 % of the parts burning.
    let missile_in = chase.map_or(soonest_missile, |c| c.0.min(soonest_missile));
    let now = read::<f64>(CLOCK);
    // v1.38.57: only once nothing comes at the ship any more
    let _ = fss::maybe_use(creature, now, || under_fire(ctx, now, missile_in));
    ctx.soonest_missile = soonest_missile;
    ctx.chase = chase;
}
