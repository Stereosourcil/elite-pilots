//! Missiles: sidestep, room, commitment, beam, last-second break, flares, MBEAM, SALVO, missile and own missile guards.
//! Split out of lib.rs (v1.38.0): each function is one numbered rule of the steering tick, run in order by
//! steer::artillery_steer; what a rule leaves for the later ones is kept in `Steer`.

#![allow(unused_mut, unused_variables, unused_assignments)]

use super::*;

/// Both sides blocked: the blocked axis is taken out of the side kept, if this much is left.
pub(crate) const MBEAM_KEEP: f32 = 0.3;
/// v1.14.4 (log 11/12 21:28: an ally destroyed at 100 % after MBEAM turned it 180 degrees 0.6 s before the missile,
/// 140 -> 58 u/s; another hit at 74 u/s after a turn 2.5 s before): within this many seconds of the missile the side
/// is never changed; a blocked axis is only taken out. Stereosourcil's own turnarounds all ended 2 s or more before impact.
pub(crate) const MBEAM_LOCK_SECONDS: f32 = 2.0;
/// v1.16.5 (Stereosourcil, 4 corrections on the 10:14 log, 2 allies lost: MBEAM followed the slide down into the missile's
/// way, or toward the enemies; "il fallait remonter", "partir à droite... ça éloigne des ennemis"): a new missile's
/// side is (after the blocked sides) the one away from the nearest enemy within MBEAM_FOE_DISTANCE when the two sides
/// differ by at least MBEAM_FOE_COS along it, else the upper one when the beam is at least MBEAM_UP_MIN vertical, else
/// the slide. Inside the lock a fresh choice keeps a slide of MBEAM_LOCK_SLIDE u/s or more (no turnaround then).
pub(crate) const MBEAM_FOE_DISTANCE: f32 = 1500.0;
pub(crate) const MBEAM_FOE_COS: f32 = 0.25;
pub(crate) const MBEAM_UP_MIN: f32 = 0.3;
/// v1.21.8 (Stereosourcil, 20:48 log combat 1 +18.6 s: "prends aussi en compte la direction et où était le missile"): a new
/// MBEAM side goes first behind the missile's aim: the side opposite the way its heading leads the line of sight, when
/// that lead is at least this sine (~10 degrees) and the missile flies at MBEAM_LEAD_MIN_SPEED or more. A homing
/// missile aiming ahead of the ship has to turn the whole way back (why "behind its aim").
pub(crate) const MBEAM_LEAD_SIN: f32 = 0.17;
pub(crate) const MBEAM_LEAD_MIN_SPEED: f32 = 50.0;
/// v1.17.2: no longer used (a fresh choice inside the lock keeps the slide again, as in 1.14.4).
#[allow(dead_code)]
pub(crate) const MBEAM_LOCK_SLIDE: f32 = 150.0;
/// v1.23.1 (autotest 14/12 22:42 log, 15 battles): missiles come from above (launched near y -1900). Allies' MBEAM
/// beams pointing down (side y > 0.3) were hit 7 / 38, up 2 / 30; at the missile's end a ship going down was hit
/// 9 / 39 (player 7 / 36), going up 1 / 27 (player 2 / 24). A fresh or salvo side pointing down more than this
/// (y grows downward) takes the other side when that one is not blocked (why "not down").
/// v1.23.6 (Stereosourcil, 15/12: "il faut que ce soit relatif, pas nécessairement en haut"): the test battle's enemies come
/// from above and launch fast, so "down" there meant "running away along the missile's arrival". The limit now applies
/// along the direction from the missile's launch point (where it was first seen) to the ship, whatever its
/// orientation; world down only when the launch point is unknown (why "not away").
/// v1.24.2: 1.23.6 was dead: the beam is square to the missile -> ship line, which runs from the launch point, so its
/// part along launch -> ship stayed near 0 ("not away" 2 times in 30 battles of the 09:56 log, "not down" 33-43 per 15
/// before; allies' missiles hit 18 / 166 vs 14 / 229). Now vertical and relative: a side going more than this toward
/// the launch point's opposite height (down when the launch point is above the ship, up when below, MBEAM_ORIGIN_DY
/// 100 u of height gap at least) takes the other side; world down when the launch point is unknown or level.
/// v1.24.3 (Stereosourcil, 15/12): back to 1.23.1's world "not down". 1.24.2 (10:39 + 10:45 logs, 30 battles): allies hit by
/// 22 % of missiles (night 6 %), 18 % with free engines (night 3 %); 46 of 61 "not away" flips sent the ally down
/// (launch point stored below it). Missiles pass under their target more often than over it (MTRACK 4090 / 2635), so
/// the launch height does not explain why "not down" works: the launch-point code (MISSILE_ORIGINS) is removed.
pub(crate) const MBEAM_DOWN_MAX: f32 = 0.5;
// v1.23.3 (autotest 14/12 23:15 log): 31 of 44 GGUARD starts came while MBEAM's side pointed at a close gun about to
// fire (allies then hit by 28 % of near shells at 83 u/s). A side within CLOSE_GUN_DEG of `close_gun` counts as
// blocked for MBEAM, like the enemy group (why "enemy group").
/// v1.17.2 (11:11 log: A2 under 5 missiles took a new side for each one in its last 1.5 s, down-right, up, up-left,
/// down-right, its slide fell from 211 u/s to nothing and it was destroyed; its first side was 9 degrees off Stereosourcil's
/// course): a new missile within this long (s) of the last MBEAM tick belongs to the same salvo and keeps its beam
/// direction (the side of the new missile's beam nearer to it).
pub(crate) const MBEAM_SALVO_GAP: f64 = 0.5;
/// v1.30.0 (Stereosourcil, 22:04 log combat 2, 22:06:58: A1 slid +145 u/s across the missile, MBEAM chose "behind its aim" 2.97 s
/// out, the ship braked 185 -> 63 u/s and was hit at 32 u/s, 100 -> 69 %): a fresh side that reverses the slide is only
/// taken when the turnaround can end before the missile, 2 x |slide| / MBEAM_TURN_DECEL + MBEAM_TURN_MARGIN seconds
/// (stop, then the same speed the other way; that ship braked ~117 u/s per second); else the slide is kept, unless an
/// edge blocks it (why "too late to turn").
/// v1.38.11 (Stereosourcil, 20/12 12:31 log combat 5 +15 s: "il aurait du poursuivre sur sa glissade. Faire demi tour
/// [...] est très risqué"; A1 sliding 85 u/s across, missile at 2.98 s, turned "behind its aim", braked ~85 u/s per
/// second, 100 -> 40 u/s, hit 100 -> 56 %): 80 u/s per second and 1 s of margin (were 110 and 0.5).
pub(crate) const MBEAM_TURN_DECEL: f32 = 80.0;
pub(crate) const MBEAM_TURN_MARGIN: f32 = 1.0;
/// v1.34.0, MBEAM hold (Stereosourcil, 18:37 log, A2 hit by a salvo's 2nd missile at 49.86 s: the beam turned 45 deg
/// in its last second following the missile's line of sight and A2 fell from 152 to 50 u/s): a ship already crossing
/// the missile's line at this speed (u/s) toward the beam side keeps flying straight along its velocity at full power.
pub(crate) const MBEAM_HOLD_ACROSS: f32 = 100.0;
/// v1.35.1 (Stereosourcil's correction, 19:00 log combat 1 +11.0 s, A1: "missile verouillé très proche, danger soudain,
/// partir en travers en larguant des flares"): MBEAM took the left ("slide" at -3 u/s) toward the wall, then the 1.31.1
/// curve bent it down toward the missile coming from below (61 deg from it); his course was the other side, right
/// and up. Under this slide (u/s) the side is the one with more room (dodge_room_along, MBEAM_ROOM_GAP u more), else
/// the one away from the missile's height.
pub(crate) const MBEAM_SLIDE_MIN: f32 = 40.0;
pub(crate) const MBEAM_ROOM_GAP: f32 = 150.0;
/// v1.35.1: the curve never closes on the missile by more than this (sine, about 12 deg).
pub(crate) const MBEAM_CURVE_CLOSING: f32 = 0.2;
/// v1.34.0: per ship, (missile body, last tick held, hold start, across speed at the start), for the MBEAM hold lines.
pub(crate) static MBEAM_HOLDS: Mutex<Option<HashMap<usize, (usize, f64, f64, f32)>>> = Mutex::new(None);
/// v1.31.1 (Stereosourcil's correction, 17/12 17:35 log combat 3 +8.7 s: "il se dirige proche d'un ennemi"): a side is
/// blocked when the ship's path that way (own velocity + MBEAM_TURN_DECEL across, every 0.25 s up to
/// MBEAM_FOE_PATH_SECONDS) comes within MBEAM_FOE_CLEAR of an enemy and closer than it is now (by MBEAM_FOE_CLOSER).
/// Replaces the enemy-group centre test, which sat in empty space between enemies on both sides.
pub(crate) const MBEAM_FOE_PATH_SECONDS: f32 = 2.5;
pub(crate) const MBEAM_FOE_CLEAR: f32 = 400.0;
pub(crate) const MBEAM_FOE_CLOSER: f32 = 50.0;
/// v1.31.1 (same correction: "continuer son sens de glissade en faisant un virage, pas un demi-tour serré"): at
/// MBEAM_CURVE_SPEED or more, the beam course stays within MBEAM_CURVE_DEG of the velocity, turned toward the chosen
/// side; recomputed each tick, it makes a curve that keeps the speed instead of a square brake.
pub(crate) const MBEAM_CURVE_SPEED: f32 = 100.0;
pub(crate) const MBEAM_CURVE_DEG: f32 = 60.0;
/// v1.38.29 (same correction as FLARE_BEHIND_COS): a hold goes on although the missile's line has turned behind the
/// ship (cosine MBEAM_BEHIND_COS from its velocity) while the two straight paths pass at least the ship's radius +
/// MBEAM_BEHIND_MISS apart.
pub(crate) const MBEAM_BEHIND_COS: f32 = 0.3;
pub(crate) const MBEAM_BEHIND_MISS: f32 = 100.0;
/// v1.38.38 (Stereosourcil's correction, 26/12 22:28 log combat 2 +15.5 s, A2: "le mieux dans cette situation est d'aller dans
/// cette direction en laissant une queue de flare pour que le missile soit laché"): the hold follows the velocity, which
/// drifted until it closed on the missile 49 degrees off square; hit 1.5 s later, destroyed. A held line closing by more
/// than MBEAM_SQUARE_START (sine) with MBEAM_SQUARE_SECONDS left at least turns back square to the missile,
/// MBEAM_SQUARE_AWAY degrees away from it (his course), until it closes by less than MBEAM_SQUARE_END. Only that case:
/// in 45 logs a course closing a little was not hit more often.
pub(crate) const MBEAM_SQUARE_START: f32 = 0.5;
pub(crate) const MBEAM_SQUARE_END: f32 = 0.1;
pub(crate) const MBEAM_SQUARE_SECONDS: f32 = 2.0;
pub(crate) const MBEAM_SQUARE_AWAY: f32 = 5.0;
/// Per ship: (the missile, last tick).
pub(crate) static MBEAM_SQUARES: Mutex<Option<HashMap<usize, (usize, f64)>>> = Mutex::new(None);
/// v1.38.39, FLEE (Stereosourcil, 26/12: "moi j'esquive en travers les missiles quand je peux. Mais si c'est compliqué à
/// cause de la situation qui n'est pas favorable je préfère partir dans la direction la plus opposée possible en laissant
/// une petite trainée de flare"). 45 logs, one missile, crossing under 80 u/s 2.5 s before it: the player was hit 6 %
/// when flying away from it 1.5 s before (n 135), 15 % when neither crossing nor away, 9 % when crossing by then.
/// Not crossing (under FLEE_ACROSS u/s) and not closing by more than FLEE_CLOSING u/s, from FLEE_SECONDS s at least,
/// away from the locked missiles (nearer ones count more) when both sides are blocked, when the beam would fly at
/// another missile (FLEE_OTHER_COS), or when the ship already flies away at FLEE_AWAY u/s and has no time left to gain
/// FLEE_ACROSS (FLEE_ACCEL u/s per second) FLEE_MARGIN s before the missile. Its flares: the tail.
pub(crate) const FLEE_ACROSS: f32 = 80.0;
pub(crate) const FLEE_CLOSING: f32 = 30.0;
pub(crate) const FLEE_SECONDS: f32 = 1.2;
pub(crate) const FLEE_OTHER_COS: f32 = 0.64;
pub(crate) const FLEE_AWAY: f32 = 60.0;
pub(crate) const FLEE_ACCEL: f32 = 50.0;
pub(crate) const FLEE_MARGIN: f32 = 1.0;
/// Opposite missiles: under this length of their mean direction (1 = all from the same side) there is no way out.
pub(crate) const FLEE_MEAN_MIN: f32 = 0.35;
/// Degrees off the straight way out, tried in this order when it is blocked.
pub(crate) const FLEE_TURNS: [f32; 5] = [0.0, 20.0, -20.0, 40.0, -40.0];
pub(crate) static MISSILE_FLEE: AtomicBool = AtomicBool::new(true);
/// Per ship: (the missile, last tick, start).
pub(crate) static MBEAM_FLEES: Mutex<Option<HashMap<usize, (usize, f64, f64)>>> = Mutex::new(None);
/// ship -> (missile body, side +1/-1, time, beam x, beam y): the side kept for one missile; v1.17.2: the beam's world
/// direction is kept for the whole salvo
pub(crate) static MBEAM_SIDES: Mutex<Option<HashMap<usize, (usize, f32, f64, f32, f32)>>> = Mutex::new(None);
pub(crate) static MISSILE_BEAM: AtomicBool = AtomicBool::new(true);
// v0.21 also turned half the blocked push back toward the middle: it sent retreating ships back at the enemies
// (5 losses in 10 fights), so v0.22 slides along the boundary only, as v0.20 did.
/// Several missiles at once (v0.42): the soonest one decides the break, the others count for this share.
pub(crate) const MISSILE_OTHERS_SHARE: f32 = 0.3;
/// A missile break leading toward the enemy group takes the other side of the missile's path while the ship is
/// within this (sine of the angle) of the path; further off, crossing the path would be worse.
pub(crate) const MISSILE_FLIP_OFF_PATH: f32 = 0.35;
/// A locked missile's sidestep builds up over its last this-many seconds before impact.
pub(crate) const MISSILE_BREAK_SECONDS: f32 = 2.0;
/// Closing speeds below this count as this (a missile turning around is still a threat).
pub(crate) const MISSILE_MIN_CLOSING: f32 = 200.0;
/// v1.21.3: the missile sidestep takes the side the ship will be on at impact, looking at most this far ahead.
pub(crate) const MISSILE_SIDE_LOOKAHEAD_MAX: f32 = 3.0;
/// v1.14.1: a locked missile arriving within MISSILE_GUARD_SECONDS, the final course is never within
/// MISSILE_GUARD_DEG of the direction to it (at +73.9 s the course went straight up at the missile, 0.9 s away); it is
/// turned to the edge of that cone, on the side it already leans. The ground guard still comes after. Log: MGUARD.
pub(crate) const MISSILE_GUARD_SECONDS: f32 = 2.0;
pub(crate) const MISSILE_GUARD_DEG: f32 = 60.0;
/// v1.21.5 (OWNM): after its own missile launch, this long (s) with the course kept this far (deg) from its target.
pub(crate) const OWN_MISSILE_SECONDS: f64 = 1.5;
pub(crate) const OWN_MISSILE_DEG: f32 = 60.0;
/// Waypoint the game stores after every steering stage, hf_ai's included (read only, for the log; v0.59).
/// Stray missiles (v0.58): an enemy missile locked on another ship counts when its straight path passes within
/// half the ship's size plus STRAY_MARGIN in the next STRAY_HORIZON seconds.
/// v1.38.10 (Stereosourcil, 20/12: "arrêter que les alliés cherchent à esquiver de justesse les projectiles, ajouter une
/// plus grande marge"): the whole radius (as the shells since v0.65) plus 200 u (was half the radius plus 150).
pub(crate) const STRAY_HORIZON: f32 = 2.0;
pub(crate) const STRAY_MARGIN: f32 = 200.0;
/// v1.35.2: a missile not locked on the ship: under this offset (u) from its path the side follows the slide.
pub(crate) const STRAY_SIDE_MIN: f32 = 10.0;
/// v1.38.9 (Stereosourcil, 20/12 12:17 log: "A2 n'aurait pas du se prendre le missile il était même pas verouillé sur
/// lui"; A2 0x85da3950 39 u on one side of a missile locked on the player, sliding across at 144 u/s, 69 u on the other
/// side at impact: held to its own side, it braked to 17 u/s and was hit on the path). When the ship will be at least
/// this far (u) on the other side at impact, its slide included, it goes on to that side instead of braking back.
pub(crate) const STRAY_CARRY_MIN: f32 = 30.0;
/// v1.38.47 (Stereosourcil, 27/12 11:47 log, last battle: A1 at y -1917, an ally's missile due to pass 100 u under it; high
/// up every dodge was turned downward and the ceiling pushed down too, so A1 dived 220 u into the path, -17 % and on
/// fire): an unlocked missile whose own-side dodge points up at least this much passes under the ship. Above the
/// ceiling limit the ship then stays level until it has passed (STRAYLVL), unless a locked missile is due within
/// STRAY_LEVEL_LOCKED s.
pub(crate) const STRAY_UNDER_UP: f32 = -0.5;
pub(crate) const STRAY_LEVEL_LOCKED: f32 = 2.0;
/// Sinking faster than this (u/s), the level course leans up by STRAY_LEVEL_LIFT to stop the fall.
pub(crate) const STRAY_LEVEL_SINK: f32 = 10.0;
pub(crate) const STRAY_LEVEL_LIFT: f32 = 0.5;
/// v1.35.3: a friendly missile is dodged like a stray, except the ship's own launch of the last this many seconds while
/// it is within ALLIED_MISSILE_OWN_DISTANCE u.
pub(crate) const ALLIED_MISSILE_OWN_SECONDS: f64 = 0.5;
pub(crate) const ALLIED_MISSILE_OWN_DISTANCE: f32 = 300.0;
/// Last-second break (v0.67): a locked missile closer than this (seconds) takes the whole push, along its sidestep
/// (OPEN and the flight diluted it: a break of 9 against 6 + 3 sent an ally straight on into the missile).
pub(crate) const LAST_BREAK_SECONDS: f32 = 1.0;
/// Beam (v0.68): a locked missile still more than this (seconds) away turns the whole course across its flight path
/// (an ally fled straight ahead of three chasing missiles for 10 s, x 400 to x 1100, and took 27 %).
pub(crate) const BEAM_SECONDS: f32 = 2.0;
/// Beam: an enemy group on one side costs that side this much room (units).
pub(crate) const BEAM_FOES_PENALTY: f32 = 400.0;
/// Commitment (v0.68): the missile sidestep keeps its side this long; a flip only for a missile reaching the ship
/// BREAK_SWITCH_LEAD s sooner than the one that chose it (it swung up/down every second under three missiles).
pub(crate) const BREAK_COMMIT_SECONDS: f64 = 1.5;
pub(crate) const BREAK_SWITCH_LEAD: f64 = 0.7;
/// Horizontal break (v0.68): in the last second, a break crossing the missile's path at least this much (sine of the
/// angle) is turned flat; otherwise it leans halfway toward flat while crossing at least BREAK_FLAT_MIN_CROSS (a heavy
/// ship answers sideways much faster than up or down).
pub(crate) const BREAK_FLAT_CROSS: f32 = 0.75;
pub(crate) const BREAK_FLAT_MIN_CROSS: f32 = 0.5;
/// Missile breaks (v0.69): never upward once the climb lookahead is above this (was the ceiling, from the position:
/// an ally broke up from y -880 and still climbed at 150 u/s into the ceiling when the missiles came).
pub(crate) const MISSILE_UP_LIMIT_Y: f32 = -1300.0;
/// v0.72: a missile sidestep with less room than this toward its side takes the other side while the missile is
/// still at least MISSILE_CROSS_SECONDS away; the flat last-second break needs BREAK_FLAT_MIN_ROOM (was 350).
pub(crate) const MISSILE_SIDE_MIN_ROOM: f32 = 600.0;
pub(crate) const MISSILE_CROSS_SECONDS: f32 = 1.2;
pub(crate) const BREAK_FLAT_MIN_ROOM: f32 = 600.0;
/// v0.73: below this speed the last-second break starts EARLY_BREAK_SECONDS before impact; the beam never takes the
/// side whose direction points to the enemy group (cosine above BEAM_FOES_COS).
pub(crate) const EARLY_BREAK_SPEED: f32 = 60.0;
pub(crate) const EARLY_BREAK_SECONDS: f32 = 2.0;
pub(crate) const BREAK_MOTION_SPEED: f32 = 40.0;
/// v0.80: the missile dodge keeps its side, and goes the way the ship moves, from this long before impact (the player
/// holds one direction from 2.5 s to 1 s, then boosts).
pub(crate) const MISSILE_HOLD_SECONDS: f32 = 2.5;
/// v0.88: the missile hold (MHOLD) lets its side go once that side crosses the soonest missile's path at less than this
/// sine (30 degrees): the hold was on in 61 % of the missile hits against 23 % of the dodges.
pub(crate) const HOLD_MIN_CROSS: f32 = 0.5;
/// v0.90 missile lock, from the player's missile dodges (301 in 9 logs): those he dodged ended square across the
/// missile's path (sine 0.82, against 0.54 for those that hit), after one clear turn. From MISSILE_LOCK_SECONDS
/// before impact the break takes the whole course, its direction chosen once and kept until the missile is gone
/// (unless it loses its room or stops crossing the path at LOCK_MIN_CROSS); the boost still waits for
/// MISSILE_BOOST_SECONDS. With a missile locked, the course never turns more than 90 degrees from the motion
/// (TURN at cosine TURN_MISSILE_COS).
/// v0.94 (closed-loop dodge study, 1000 situations in the arena, missile model checked on 41 real MTRACK tracks): from
/// 3.5 s (was 2.5: 8 % hit at a 60-unit radius against 15 %), the side kept but the direction square across the
/// missile's CURRENT path every frame (MISSILE_LOCK_FOLLOW; a fixed direction: 16 %), never switched to the side the
/// ship already moves to (MISSILE_MOTION_SIDE; with it: 55 %, the v0.93 dodge 61 %), no lean toward the missile
/// (MISSILE_LEAN). In the logs: 0 hits in 6 missiles met moving away from their path, 5 in 22 met crossing it.
pub(crate) const MISSILE_LOCK_SECONDS: f32 = 3.5;
pub(crate) const MISSILE_LOCK_FOLLOW: bool = true;
pub(crate) const MISSILE_MOTION_SIDE: bool = false;
pub(crate) const MISSILE_LEAN: f32 = 0.0; // v0.80-v0.93: -0.2 (toward the missile)
pub(crate) const LOCK_MIN_CROSS: f32 = 0.5;
pub(crate) const LOCK_SAME_MISSILE: f64 = 1.0;
/// v1.5 (MWIDE), from the player: with 3 locked missiles or more he flies at 149 u/s (103 without) on turns of 417
/// units of radius (17 degrees/s), the allies at 115 u/s on 285 units (21 degrees/s); per missile he was hit 3-4 %
/// whatever their number, the allies 5.7 % with one, 9.2 % with two, 13 % with four or more. Two locked missiles or
/// more due within MWIDE_SECONDS: the course leads the motion by MWIDE_LEAD_SIN/COS (30 degrees) on one side, chosen
/// once (room, away from the enemy group and the missiles) and kept while that side stays clear (a flip at most every
/// MWIDE_FLIP_SECONDS), with the sprint; the episode ends MWIDE_GAP_SECONDS after the last tick with two.
pub(crate) const MWIDE_SECONDS: f32 = 4.0;
/// v1.11.0 (MDASH, Stereosourcil: "j'aurais foncé tout droit en larguant les flares"): under two locked missiles or more, one
/// straight line at full power (sprint, boost, overdrive) with the flares, in place of v1.5's wide turn (MWIDE), which
/// flipped its side twice in 2 s in that log while the ship slowed from 175 to 57 u/s. The line is the current
/// heading when it is clear, else the own-side-up way out, else the clearest of the headings turned by up to 90
/// degrees; it is kept while clear and changed at most every MWIDE_FLIP_SECONDS.
pub(crate) const MDASH_TURNS: [f32; 6] = [30.0, -30.0, 60.0, -60.0, 90.0, -90.0];
/// v1.21.4: MDASH's line never heads within acos(MDASH_GUN_COS) (60 degrees) of a gun firing within MDASH_GUN_SECONDS.
pub(crate) const MDASH_GUN_SECONDS: f32 = 1.5;
pub(crate) const MDASH_GUN_COS: f32 = 0.5;
pub(crate) const MWIDE_FLIP_SECONDS: f64 = 1.0;
pub(crate) const MWIDE_GAP_SECONDS: f64 = 1.0;
/// v1.16.4: no flare once the soonest missile is closer than this (s): a decoy dropped beside the ship pulls the
/// missile into it (01:33 log: A2 dropped 18 flares down to 1.0 s, the missile swung to them and hit, 90 -> 68 %).
pub(crate) const FLARE_LATE_SECONDS: f32 = 1.5;
/// v1.38.29 (Stereosourcil's correction, 26/12 19:39 log combat 2 +10.6 s, A1 at 166 u/s with one missile behind it and the
/// next 0.5 s later: "c'était trop tard pour faire demi-tour, fallait continuer avec des flares"): inside
/// FLARE_LATE_SECONDS the flares may still go, down to FLARE_BEHIND_LAST seconds, when the ship flies away from the
/// soonest missile (FLARE_BEHIND_SPEED u/s, within acos(FLARE_BEHIND_COS)): they stay behind it, not beside it. With
/// that missile this close the next one counts as not dodgeable.
pub(crate) const FLARE_BEHIND_COS: f32 = 0.5;
pub(crate) const FLARE_BEHIND_SPEED: f32 = 100.0;
pub(crate) const FLARE_BEHIND_LAST: f32 = 0.4;
/// v1.38.85 (Stereosourcil's correction, 01/01 10:35 log combat 9 +49.7 s: A1's engines locked at 547 deg, a missile first
/// seen at 1.56 s, crossed at 119 u/s so taken as dodgeable: no flare, hit 100 -> 83 %): with its engines locked a ship
/// cannot dodge. Every missile then counts as not dodgeable, its flares go at once (a tail does not wait for
/// FLARE_TAIL_FROM) and may still go down to FLARE_LOCKED_LAST seconds (not closer: see FLARE_LATE_SECONDS).
pub(crate) const FLARE_LOCKED_LAST: f32 = 1.2;

/// The last moment (s before the missile) for a flare that is not behind the ship.
fn flare_last(engines_locked: bool) -> f32 {
    if engines_locked {
        FLARE_LOCKED_LAST
    } else {
        FLARE_LATE_SECONDS
    }
}

/// Whether the ship can dodge a missile without flares: `across` u/s over its line, `gap` s after the one before.
fn flare_dodgeable(engines_locked: bool, across: f32, dodge_speed: f32, gap: f32) -> bool {
    !engines_locked && across >= dodge_speed && gap >= FLARE_DODGE_GAP
}

/// v1.38.95, CLOSELAUNCH (Stereosourcil's correction, 01/01 21:03 log, battle 3 +107.8 s: "dans cette situation il aurait
/// fallu s'écarter plus du missile, en laissant quelques flares"; launched at 290 u, 1.45 s away when first seen, the ally
/// went square across it and its first flares left 2.7 s later): against a missile first seen under CLOSE_SECONDS the
/// course leans CLOSE_LEAN degrees away from it, on the side kept, and its flares go as soon as it is behind the ship
/// (see FLARE_BEHIND_COS), however fast the ship crosses. Not started while the ship closes on it faster than
/// CLOSE_CLOSING u/s, nor toward another missile; over once it is further than CLOSE_END s.
const CLOSE_SECONDS: f32 = 1.5;
const CLOSE_END: f32 = 2.5;
const CLOSE_LEAN: f32 = 45.0;
const CLOSE_CLOSING: f32 = 60.0;
/// A missile not seen for this long (s) is a new one.
const CLOSE_FORGET: f64 = 1.0;

#[derive(Clone, Copy)]
struct Seen {
    body: usize,
    /// Seconds to the ship when it was first seen; time of the last look.
    first: f32,
    last: f64,
    leaning: bool,
}

/// Per ship, the missiles that follow it.
static SEEN: Mutex<Option<HashMap<usize, Vec<Seen>>>> = Mutex::new(None);

/// Notes the missiles (seconds, body) following `ship` now.
fn note_seen(ship: usize, now: f64, missiles: impl Iterator<Item = (f32, usize)>) {
    let Ok(mut g) = SEEN.try_lock() else { return };
    let m = g.get_or_insert_with(HashMap::new);
    if m.len() > 64 {
        m.retain(|_, v| v.iter().any(|e| (now - e.last).abs() < 10.0));
    }
    let v = m.entry(ship).or_default();
    v.retain(|e| now >= e.last && now - e.last < CLOSE_FORGET);
    for (t, body) in missiles.filter(|e| e.1 != 0 && e.0.is_finite()) {
        match v.iter_mut().find(|e| e.body == body) {
            Some(e) => e.last = now,
            None => v.push(Seen { body, first: t, last: now, leaning: false }),
        }
    }
}

/// For a missile first seen close: whether the ship leans away from it already.
fn close_launch(ship: usize, body: usize) -> Option<bool> {
    let g = SEEN.try_lock().ok()?;
    let e = g.as_ref()?.get(&ship)?.iter().find(|e| e.body == body)?;
    (e.first < CLOSE_SECONDS).then_some(e.leaning)
}

fn set_leaning(ship: usize, body: usize, on: bool) {
    if let Ok(mut g) = SEEN.try_lock() {
        if let Some(e) = g.as_mut().and_then(|m| m.get_mut(&ship)).and_then(|v| v.iter_mut().find(|e| e.body == body)) {
            e.leaning = on;
        }
    }
}

/// Square to the missile's line on the side `p`, leaning away from it; `u` from the missile to the ship (unit vectors).
fn lean_away(p: (f32, f32), u: (f32, f32)) -> (f32, f32) {
    let (s, c) = CLOSE_LEAN.to_radians().sin_cos();
    (p.0 * c + u.0 * s, p.1 * c + u.1 * s)
}

/// v1.38.29: per ship, the missiles (body, time) that already had their volley. The volley of a first missile used to
/// cover, by its end time, one launched after it (same log: 8 flares at 113.60 s, none for the missile that hit).
pub(crate) static FLARE_COVERED: Mutex<Option<HashMap<usize, Vec<(usize, f64)>>>> = Mutex::new(None);
pub(crate) const FLARE_COVERED_SECONDS: f64 = 10.0;

fn flare_covered(creature: usize, now: f64) -> Vec<usize> {
    let Ok(mut g) = FLARE_COVERED.try_lock() else { return Vec::new() };
    let Some(v) = g.get_or_insert_with(HashMap::new).get_mut(&creature) else { return Vec::new() };
    v.retain(|e| now >= e.1 && now - e.1 < FLARE_COVERED_SECONDS);
    v.iter().map(|e| e.0).collect()
}

fn flare_cover(creature: usize, bodies: &[usize], now: f64) {
    if let Ok(mut g) = FLARE_COVERED.try_lock() {
        let m = g.get_or_insert_with(HashMap::new);
        if m.len() > 64 {
            m.retain(|_, v| v.iter().any(|e| (now - e.1).abs() < FLARE_COVERED_SECONDS));
        }
        m.entry(creature).or_default().extend(bodies.iter().map(|&b| (b, now)));
    }
}

pub(crate) const FLARE_VOLLEY_MAX: u32 = 40;
pub(crate) static FLARE_VOLLEY: AtomicU32 = AtomicU32::new(8);
pub(crate) static FLARE_DODGE_SPEED: AtomicU32 = AtomicU32::new(0x42c8_0000); // 100.0
/// v1.30.0: per ship, (end of the volley's missiles on the game clock, flares fired, flares wanted).
pub(crate) static FLARE_VOLLEYS: Mutex<Option<HashMap<usize, (f64, u32, u32)>>> = Mutex::new(None);
/// v1.38.38 (same correction as MBEAM_SQUARE_START: "une queue de flare"): a volley with at least FLARE_TAIL_MIN seconds
/// left goes out one release at a time from FLARE_TAIL_FROM seconds before its missile, every FLARE_TAIL_GAP s (shared
/// between the missiles of the group), a tail behind the ship instead of one packet. A later volley stays a packet.
pub(crate) const FLARE_TAIL_MIN: f32 = 2.25;
pub(crate) const FLARE_TAIL_FROM: f32 = 3.0;
pub(crate) const FLARE_TAIL_GAP: f64 = 0.25;
/// Per ship: (the volley's end in FLARE_VOLLEYS, next release, time between two).
pub(crate) static FLARE_TAILS: Mutex<Option<HashMap<usize, (f64, f64, f64)>>> = Mutex::new(None);
/// v1.35.0, SALVO (Stereosourcil's correction, 18:37 log combat 1 +76.8 s, A1 under 3 missiles 100-250 u apart: "booster
/// dans la direction que j'ai choisi. 3 missiles certes, mais ils sont proches, il aurait esquivé les 3 en même temps.
/// Pour être encore plus sûr, quelques flares"). A1 fled down-left along its slide into the missiles' height band and
/// was hit (100 -> 69 %); his course went up, square across their common heading, on the side of their mean line A1
/// was already on (about 140 u). Locked missiles due within SALVO_HORIZON s, at least SALVO_MIN of them, all within
/// SALVO_SPREAD u of the soonest one and SALVO_HEADING_DEG of its heading, the soonest due within SALVO_START s: course
/// square to their mean heading, side = where the ship is from their mean line (SALVO_OFFSET_MIN u; closer: its slide),
/// never into an edge / the ground or toward an enemy within SALVO_FOE_DISTANCE (other side then), one boost even if
/// it reverses, SALVO_FLARES flares. The direction is kept until the group has passed.
pub(crate) const SALVO_HORIZON: f32 = 3.0;
pub(crate) const SALVO_MIN: usize = 2;
pub(crate) const SALVO_SPREAD: f32 = 350.0;
pub(crate) const SALVO_HEADING_DEG: f32 = 30.0;
pub(crate) const SALVO_START: f32 = 2.0;
pub(crate) const SALVO_OFFSET_MIN: f32 = 30.0;
pub(crate) const SALVO_FOE_DISTANCE: f32 = 600.0;
pub(crate) const SALVO_FOE_COS: f32 = 0.7;
pub(crate) const SALVO_BOOST_SECONDS: f64 = 1.0;
/// Highest engine temperature the salvo boost starts from (the shot boost: 260; it stops at 320 either way).
pub(crate) const SALVO_BOOST_MAX_START: f32 = 300.0;
pub(crate) const SALVO_FLARES: u32 = 3;
/// Per ship: (until, course x, y, last tick).
pub(crate) static SALVOS: Mutex<Option<HashMap<usize, (f64, f32, f32, f64)>>> = Mutex::new(None);
/// v1.38.12 (MJINK, Stereosourcil, 20/12 log 12:51 combat 5: A1 slid at 169 u/s into the path of a missile locked on it,
/// 147 u from its line 1.16 s out, and was hit: "il aurait juste fallu qu'il fasse un net petit coup vers le haut"):
/// from MJINK_SECONDS_MAX down to MJINK_SECONDS_MIN before a locked missile arrives, a ship whose motion would leave it
/// within radius + MJINK_MARGIN of the line (passing in front of it) jinks sharply away, square across the line on the
/// side it is on, at full power with a boost, held until the missile has passed.
pub(crate) const MJINK_SECONDS_MAX: f32 = 1.5;
pub(crate) const MJINK_SECONDS_MIN: f32 = 0.6;
pub(crate) const MJINK_MARGIN: f32 = 150.0;
/// The jink is held this long after the missile's expected arrival.
pub(crate) const MJINK_HOLD_AFTER: f64 = 0.3;
/// v1.38.13 (Stereosourcil, 13:15 log: "Coup net un peu plus long vu que 2 missiles se suivent"): MJINK also runs during
/// a SALVO; the locked missiles arriving within MJINK_GROUP_GAP of the first are covered by the same jink, held until
/// the last has passed (+ MJINK_HOLD_AFTER), at most MJINK_HOLD_MAX.
pub(crate) const MJINK_GROUP_GAP: f32 = 1.0;
/// v1.38.15 (13:43 log, 18 MJINKs: approaching the line under 100 u/s, 1 hit in 9; faster, the jink reversed the slide
/// into a near stop in front of the missile, 150 -> 5 u/s at t 192.4, hit at t 220.6 and 500.8; the player jinks only
/// from a slow approach and finishes a fast crossing accelerating): only from an approach under MJINK_MAX_APPROACH,
/// and never when the slide already ends more than radius + MJINK_CLEAR past the line.
/// v1.38.16 (14:18 test log, 47 MJINKs: from -80 to -100 u/s the ship still nearly stopped at impact, 143 -> 31,
/// 87 -> 1, 114 -> 4 u/s, hit each time; the player reverses from -13 to -50 u/s): limit lowered from 100 to 60.
pub(crate) const MJINK_MAX_APPROACH: f32 = 60.0;
pub(crate) const MJINK_CLEAR: f32 = 100.0;
pub(crate) const MJINK_HOLD_MAX: f64 = 2.5;
/// Per ship: (until, course x, y, missile body).
pub(crate) static MJINKS: Mutex<Option<HashMap<usize, (f64, f32, f32, usize)>>> = Mutex::new(None);
/// v1.38.26 (Stereosourcil, 26/12 17:41 log combat 16 +32.2 s: "Pourquoi fait il demi tour à ce moment? Il était bien parti
/// pour esquiver le missile!"): MJINK sent A1 down, away from the line; its hold ran out 1.2 s before the missile, which
/// came later than expected, and MBEAM took back the side it had kept from before (up): 160 -> 100 u/s in front of the
/// missile, destroyed. While the jink is held, the beam's side for that missile is the jink's, and the beam that
/// follows is square, without the lean toward the missile. Per ship: (missile body, last tick of the jink).
pub(crate) static MJINK_SIDES: Mutex<Option<HashMap<usize, (usize, f64)>>> = Mutex::new(None);
/// The jink's side counts for this long after it (s).
pub(crate) const MJINK_SIDE_SECONDS: f64 = 3.0;
/// v1.38.35, UPTURN (Stereosourcil's correction, 26/12 21:41 log combat 3 +8.1 s, A1: "Esquive sans flaire facile, en
/// faisant un petit coup vers le haut (je dois preciser que la propulsion vers le haut est beaucoup plus reactive est
/// puissante)"): A1 fell at 230 u/s with a missile coming from below, MBEAM kept the dive ("too late to turn"), the
/// ground guard then reversed it 0.45 s before the missile (closest 47 u). 45 logs of December, ships falling faster
/// than 100 u/s 1.3 s before a missile at their height or below: hit 5 % (player) / 8 % (allies) when they turned up by
/// 80 u/s or more, 17 / 17 % when they kept falling, 26 / 34 % when they only slowed. So a firm turn up with a boost, or
/// none: falling at this speed (u/s) or more, on the upper side of the missile's line, when the ground guard would
/// break the dive before the missile is past.
pub(crate) const UPTURN_FALL_SPEED: f32 = 120.0;
/// The missile due in this many seconds at least (else too late), MBEAM_SECONDS at most.
pub(crate) const UPTURN_SECONDS_MIN: f32 = 1.0;
/// Sideways part of the course, away from the missile (his: 0.26).
pub(crate) const UPTURN_LEAN: f32 = 0.26;
pub(crate) const UPTURN_BOOST_SECONDS: f64 = 0.8;
/// Hottest engine at the start (degrees).
pub(crate) const UPTURN_MAX_START: f32 = 200.0;
pub(crate) const UPTURN_HOLD_AFTER: f64 = 0.2;
/// v1.38.35, DIP (Stereosourcil, 26/12: "j'aime en general plonger legerement en bas pour preparer le coup vers le haut, dans
/// la mesure du possible"). Same 45 logs, ~9300 missiles: falling at 80-140 u/s, then up before the missile: hit 8 %
/// (player) / 10 % (allies), all missiles 16 / 19 %; median: 85-95 u/s down from 4 to 2 s before it, level 1 s before.
/// A locked missile flying within ~45 degrees of level, due in DIP_SECONDS_MIN..DIP_SECONDS_MAX s, alone, no shot nor
/// enemy below, room above the ground: down at about DIP_SPEED, then UPTURN from DIP_TURN_SECONDS.
pub(crate) const DIP_SECONDS_MAX: f32 = 3.8;
pub(crate) const DIP_SECONDS_MIN: f32 = 2.6;
pub(crate) const DIP_TURN_SECONDS: f32 = 2.0;
pub(crate) const DIP_SPEED: f32 = 95.0;
/// Under this fall speed (u/s) at the turn there is no dive to leave: MBEAM goes on.
pub(crate) const DIP_MIN_FALL: f32 = 30.0;
/// The missile's heading: horizontal part at least this.
pub(crate) const DIP_LEVEL: f32 = 0.7;
/// Not when the ship already climbs faster than this (u/s): a dodge up is under way.
pub(crate) const DIP_MAX_CLIMB: f32 = 30.0;
/// Room under the ship at the start, above GROUND_FLOOR_Y (the dip, then the stop).
pub(crate) const DIP_ROOM: f32 = 450.0;
/// Another missile this close behind the first one (s): no dip.
pub(crate) const DIP_ALONE_GAP: f32 = 1.0;
/// v1.38.65 (Stereosourcil on A2, 30/12 21:46 log: this first missile "etait esquivable en faisant un coup vers le haut"):
/// the dip was dropped for a shot due 1.2 s later, whose own dodge went up too. Same logs 26-30/12, dips dropped for a
/// shot: first missile hit 9 of 29 when the shot's push went up, 5 of 27 down; dips followed by the turn up, 12 %. So a
/// shot whose push goes up at least this much starts the turn up at once.
pub(crate) const DIP_SHOT_UP: f32 = 0.5;
pub(crate) static MISSILE_DIP: AtomicBool = AtomicBool::new(true);
/// Per ship: (the missile, start, last tick).
pub(crate) static DIPS: Mutex<Option<HashMap<usize, (usize, f64, f64)>>> = Mutex::new(None);
/// Per ship: (held until, the missile, the course's sideways part).
pub(crate) static UPTURNS: Mutex<Option<HashMap<usize, (f64, usize, f32)>>> = Mutex::new(None);
/// The jink must point at least this much (cosine) along the beam to set its side.
pub(crate) const MJINK_SIDE_COS: f32 = 0.1;
/// v1.5 (MKEEP / MBEND), one missile, from 309 ally missiles: 1.5 s before it arrived, a ship already crossing its path
/// that kept its heading was hit 1.7 % of the time, 10.5 % when the dodge turned it; moving along the path or toward
/// it: 8.5 % keeping within 45 degrees, 14.5 % turning more. From MKEEP_SECONDS, at MKEEP_MIN_SPEED or more: crossing
/// the missile's path (sine MKEEP_CROSS) and not toward it, the motion is kept; else the break turns at most 45 degrees
/// off the motion.
pub(crate) const MKEEP_SECONDS: f32 = 1.5;
pub(crate) const MKEEP_MIN_SPEED: f32 = 60.0;
pub(crate) const MKEEP_CROSS: f32 = 0.5;
pub(crate) const MBEND_COS: f32 = 0.707;
pub(crate) const MBEND_SIN: f32 = 0.707;
/// v1.5: room wanted along these headings (seconds at the ship's speed, + 150, at least BEAM_MIN_ROOM), and never
/// within this cosine of the enemy group's direction.
pub(crate) const MKEEP_ROOM_SECONDS: f32 = 1.2;
pub(crate) const MKEEP_FOES_COS: f32 = 0.85;
/// v1.5: per ship, the wide turn: (since, last tick with two missiles, side, last flip).
/// v1.11.0 (MDASH): (since, last tick with two missiles, line x, line y, last change).
pub(crate) static WIDE: Mutex<Option<HashMap<usize, (f64, f64, f32, f32, f64)>>> = Mutex::new(None);
/// v0.68: per ship, the missile sidestep kept: (chosen at, expected impact clock of the missile that chose it, x, y).
pub(crate) static BREAK_DIR: Mutex<Option<HashMap<usize, (f64, f64, f32, f32)>>> = Mutex::new(None);
/// v0.69: per ship, the beam side kept during a missile chase: (last used at, x, y).
pub(crate) static BEAM_SIDE: Mutex<Option<HashMap<usize, (f64, f32, f32)>>> = Mutex::new(None);
/// v0.90: the missile escape locked per ship: (chosen at, expected impact, direction x, y).
pub(crate) static ESCAPE: Mutex<Option<HashMap<usize, (f64, f64, f32, f32)>>> = Mutex::new(None);


pub(super) unsafe fn rule_missile_sidestep(ctx: &mut Steer) {
    let creature = ctx.creature;
    let sy = ctx.sy;
    let sx = ctx.sx;
    let radius = ctx.radius;
    let mut foes = std::mem::take(&mut ctx.foes);
    let mut gap_dir = ctx.gap_dir;
    let mut threats = std::mem::take(&mut ctx.threats);
    // 3. Sidestep guided missiles locked on this ship.
    let (mut mx, mut my) = (0.0f32, 0.0f32);
    let mut missiles_on_us = 0u32;
    let mut soonest_missile = f32::INFINITY;
    let mut missile_urgency = 0.0f32;
    // Locked on this ship at any distance (missile room, v0.32); the sidestep only counts those within range.
    let mut missiles_tracking = 0u32;
    let mut strays = 0u32;
    // v1.0: missiles that let go of this ship and whose straight line still crosses it
    let mut loose = 0u32;
    // v0.68: (seconds to impact, flight axis x/y) of the soonest missile locked on this ship, at any distance
    let mut chase: Option<(f32, f32, f32)> = None;
    // v1.3: the soonest locked missile (body, x, y, vx, vy, seconds) for the MSIDE line
    let mut msoon: Option<(usize, f32, f32, f32, f32, f32)> = None;
    // v0.71: (seconds to impact, flight axis x/y, position x/y) of each locked missile under ELAN_MISSILE_SECONDS
    let mut chasing: Vec<(f32, f32, f32, f32, f32)> = Vec::new();
    let mut chasing_bodies: Vec<usize> = Vec::new();
    // v0.69: where a climbing ship will be in CLIMB_LOOKAHEAD s, for the missile breaks
    let (m_vx, m_vy) = ship_velocity(creature, read::<f64>(CLOCK), sx, sy);
    let early_ly = sy + (if m_vy.is_finite() { m_vy.min(0.0) } else { 0.0 }) * CLIMB_LOOKAHEAD;
    let m_speed = m_vx.hypot(m_vy);
    // v0.68: flight axis of the missile that decides the break
    let mut first_axis = (0.0f32, 0.0f32);
    // (seconds to impact, flight direction x/y, sidestep x/y) of each missile within range
    let mut breaks: Vec<(f32, f32, f32, f32, f32)> = Vec::new();
    let mut flipped = 0u32;
    let mut stray_under = false;
    // v1.38.51: for each entry of `breaks`, a missile not locked on the ship whose side is decided (keep_side)
    let mut breaks_stray: Vec<bool> = Vec::new();
    ctx.stray_sides.clear();
    let foes_mid = if foes.is_empty() {
        (f32::NAN, f32::NAN)
    } else {
        let n = foes.len() as f32;
        (foes.iter().map(|f| f.0).sum::<f32>() / n, foes.iter().map(|f| f.1).sum::<f32>() / n)
    };
    let missile_range = fload(&MISSILE_RANGE);
    if missile_range > 0.0 {
        let now = read::<f64>(CLOCK);
        if let Ok(mut missiles) = MISSILES.try_lock() {
            refresh_missiles(&mut missiles, now);
            for (k, &(target, x, y, vx, vy, enemy)) in missiles.list.iter().enumerate() {
                let locked = target == creature || (plausible(target) && read::<usize>(target + OFF_NODE_OWNER) == creature);
                let (dx, dy) = (sx - x, sy - y);
                let d = dx.hypot(dy);
                // v1.38.69: when and how far a missile not locked on the ship passes, at the present speeds of both
                let pass = if locked { None } else { passing((dx, dy), (vx, vy), if m_speed.is_finite() { (m_vx, m_vy) } else { (0.0, 0.0) }) };
                if !locked {
                    // Stray (v0.58): an enemy missile locked on someone else whose straight path crosses this ship
                    // soon (one shot at the player went through an ally that never saw it).
                    // v1.0: or one that targeted a friendly ship in the last MISSILE_MEMORY_SECONDS (this one: it
                    // let go of it and flies on straight); the side flag alone is 0 on missiles.
                    let body = missiles.bodies.get(k).copied().unwrap_or(0);
                    let memory = if body != 0 { missiles.recent.iter().find(|e| e.0 == body).map(|e| e.1) } else { None };
                    let speed2 = vx * vx + vy * vy;
                    // v1.35.3: a friendly missile too (an ally was hit by another ally's missile, 18/12 17:14 log),
                    // except this ship's own just launched (ALLIED_MISSILE_OWN_SECONDS)
                    let allied = !enemy && memory.is_none();
                    if allied && d < ALLIED_MISSILE_OWN_DISTANCE && missiles::recent_launch(creature, now, ALLIED_MISSILE_OWN_SECONDS).is_some() {
                        continue;
                    }
                    // only ship missiles flying at an enemy ship (not interceptors chasing a missile)
                    if allied && !(live_ship(target) && read::<f32>(target + OFF_SIDE) < 0.0) {
                        continue;
                    }
                    if !(speed2 > 1.0) || !d.is_finite() {
                        continue;
                    }
                    let t = (dx * vx + dy * vy) / speed2;
                    // v1.38.69 (Stereosourcil's correction, 31/12 12:52 log combat 5 +7.0 s: "il a vu depuis longtemps qu'un
                    // missile arrivait"): the ship was taken as standing still, so A1, sliding at 200 u/s into the
                    // path of a missile locked on the player, saw it 0.9 s before the hit. Now its own speed counts too.
                    let crosses = pass.is_some_and(|p| p.0 < STRAY_HORIZON && p.1 < radius + STRAY_MARGIN);
                    let miss = (dx - vx * t).hypot(dy - vy * t);
                    if !(t > 0.0 && t < STRAY_HORIZON && miss < radius + STRAY_MARGIN) && !crosses {
                        continue;
                    }
                    if memory == Some(creature) {
                        loose += 1;
                    } else {
                        strays += 1;
                    }
                } else if d.is_finite() {
                    missiles_tracking += 1;
                    // v0.68: the soonest locked missile at any distance, and its flight axis (for the beam)
                    if d >= 1.0 {
                        let sp = vx.hypot(vy);
                        let cl = if sp > 1.0 { (vx * dx + vy * dy) / d } else { 0.0 };
                        let t = d / cl.max(MISSILE_MIN_CLOSING);
                        let (ax_, ay_) = if sp > 50.0 { (vx / sp, vy / sp) } else { (dx / d, dy / d) };
                        // v0.71: every locked missile coming soon, with its position (for the momentum checks)
                        if t < ELAN_MISSILE_SECONDS && chasing.len() < 32 {
                            chasing.push((t, ax_, ay_, x, y));
                            chasing_bodies.push(missiles.bodies.get(k).copied().unwrap_or(0));
                        }
                        if chase.map_or(true, |c| t < c.0) {
                            chase = Some((t, ax_, ay_));
                            msoon = Some((missiles.bodies.get(k).copied().unwrap_or(0), x, y, vx, vy, t));
                        }
                    }
                }
                if !d.is_finite() || d < 1.0 || d > missile_range {
                    continue;
                }
                missiles_on_us += 1;
                let speed = vx.hypot(vy);
                // seconds before it reaches the ship at its current closing speed
                let closing = if speed > 1.0 { (vx * dx + vy * dy) / d } else { 0.0 };
                // v1.38.69: the real pass time of a missile not locked on the ship (the closing speed said 1.55 s for 0.95 s,
                // and the side chosen, "carried across", was the wrong one)
                let time_to_hit = pass.map_or(d / closing.max(MISSILE_MIN_CLOSING), |p| p.0);
                if time_to_hit < soonest_missile {
                    soonest_missile = time_to_hit;
                }
                // a little from the start, hard in the last moments: a missile is beaten by a late, sharp break
                let far = 1.0 - d / missile_range;
                let urgency = (1.0 - time_to_hit / MISSILE_BREAK_SECONDS).clamp(0.0, 1.0);
                missile_urgency = missile_urgency.max(urgency);
                let strength = 0.4 * far + 1.2 * urgency;
                // across the missile's own flight path, on the side the ship is already on
                // v1.21.3 (Stereosourcil's correction, 18:15 log combat 2 +8.4 s: A2 43 u left of a straight missile's path,
                // sliding right at 71 u/s, broke left, stopped at 6 u/s and was hit 2 s later): the side where the
                // ship will be at impact, its own slide included (up to MISSILE_SIDE_LOOKAHEAD_MAX s).
                // v1.35.2 (Stereosourcil, 18/12 17:04 log, A2 0x41d818e0 destroyed at 8.2 s by a missile locked on the
                // player: 75 u on one side of its path, the impact-point side fell on the path, roomy_normal took the
                // far side and A2 crossed right in front of it). A missile not locked on this ship flies straight:
                // dodge to the side the ship is on now; cross only when already clear by the stray margin at impact.
                let unlocked_side = if !locked && speed > 50.0 {
                    let (ux, uy) = (vx / speed, vy / speed);
                    let now_off = ux * dy - uy * dx;
                    let ahead = time_to_hit.clamp(0.0, MISSILE_SIDE_LOOKAHEAD_MAX);
                    let pred = if m_vx.is_finite() && m_vy.is_finite() { ux * (dy + m_vy * ahead) - uy * (dx + m_vx * ahead) } else { now_off };
                    let slide = if m_vx.is_finite() && m_vy.is_finite() { ux * m_vy - uy * m_vx } else { 0.0 };
                    let clear = radius + STRAY_MARGIN;
                    let (sign, why) = if pred.signum() != now_off.signum() && pred.abs() >= clear {
                        (pred.signum(), "crossed clear")
                    } else if pred.signum() != now_off.signum() && pred.abs() >= STRAY_CARRY_MIN {
                        (pred.signum(), "carried across")
                    } else if now_off.abs() >= STRAY_SIDE_MIN {
                        (now_off.signum(), "own side")
                    } else if slide.abs() >= 1.0 {
                        (slide.signum(), "slide")
                    } else {
                        (0.0, "room")
                    };
                    let allied = !enemy && !missiles.recent.iter().any(|e| e.0 == missiles.bodies.get(k).copied().unwrap_or(0));
                    note_stray_side(creature, missiles.bodies.get(k).copied().unwrap_or(0), why, now_off, pred, time_to_hit, allied);
                    Some((ux, uy, sign))
                } else {
                    None
                };
                let (mut nx, mut ny) = if let Some((ux, uy, sign)) = unlocked_side {
                    if sign != 0.0 {
                        (-uy * sign, ux * sign)
                    } else {
                        roomy_normal(ux, uy, sy)
                    }
                } else if speed > 50.0 {
                    let (ux, uy) = (vx / speed, vy / speed);
                    let ahead = time_to_hit.clamp(0.0, MISSILE_SIDE_LOOKAHEAD_MAX);
                    let side = if m_vx.is_finite() && m_vy.is_finite() {
                        ux * (dy + m_vy * ahead) - uy * (dx + m_vx * ahead)
                    } else {
                        ux * dy - uy * dx
                    };
                    if side.abs() > 0.05 * d {
                        let sign = side.signum();
                        (-uy * sign, ux * sign)
                    } else {
                        roomy_normal(ux, uy, sy)
                    }
                } else {
                    roomy_normal(dx / d, dy / d, sy)
                };
                // v1.35.2: a side kept against a straight missile is never flipped across its path below; into the
                // ground or the ceiling it only loses its vertical part (with some sideways part left).
                let keep_side = unlocked_side.is_some_and(|u| u.2 != 0.0);
                if keep_side && ny < STRAY_UNDER_UP && time_to_hit < STRAY_HORIZON {
                    stray_under = true;
                }
                if keep_side {
                    if ((sy > -500.0 && ny > 0.0) || ((sy < CEILING_Y || early_ly < MISSILE_UP_LIMIT_Y) && ny < -0.2)) && nx.abs() >= 0.3 {
                        (nx, ny) = (nx.signum(), 0.0);
                    }
                }
                // Never toward the launchers (v0.42): while the missile still flies roughly at the ship, a break that
                // leads toward the enemy group takes the other side of its path (as perpendicular, as good).
                if keep_side {
                } else if let Some((gx_, gy_)) = gap_dir {
                    // surrounded: break on the side of the way out (v0.50)
                    if nx * gx_ + ny * gy_ < 0.0 {
                        (nx, ny) = (-nx, -ny);
                    }
                } else if foes_mid.0.is_finite() && speed > 50.0 {
                    let (ux, uy) = (vx / speed, vy / speed);
                    let off_path = (ux * dy - uy * dx).abs() / d;
                    // never flipped up when already high nor down when already low (v0.44): with the enemies below,
                    // "away from them" sent a ship up into the ceiling, where it was destroyed
                    let flip_ok = !(-ny < 0.0 && sy < SIDEWAYS_HIGH_Y) && !(-ny > 0.0 && sy > SIDEWAYS_LOW_Y);
                    if flip_ok && off_path < MISSILE_FLIP_OFF_PATH && nx * (foes_mid.0 - sx) + ny * (foes_mid.1 - sy) > 0.0 {
                        (nx, ny) = (-nx, -ny);
                        flipped += 1;
                    }
                }
                // never break into the ground or the ceiling (v0.69: upward, from where the climb will take it)
                if keep_side {
                } else if (sy > -500.0 && ny > 0.0) || ((sy < CEILING_Y || early_ly < MISSILE_UP_LIMIT_Y) && ny < -0.2) {
                    (nx, ny) = (-nx, -ny);
                }
                // v0.72: not toward a wall: with little room on that side and much more on the other, cross over
                // while the missile is still far enough (an ally broke toward the side wall at 400 units, stopped)
                if time_to_hit >= MISSILE_CROSS_SECONDS && !keep_side {
                    let here = room_along(sx, sy, nx, ny);
                    if here < MISSILE_SIDE_MIN_ROOM && room_along(sx, sy, -nx, -ny) > 2.0 * here.max(1.0) {
                        (nx, ny) = (-nx, -ny);
                    }
                }
                // v0.77: in the last MISSILE_BREAK_SECONDS, of the two sides across its path the one the ship already
                // moves to (the player's way: at speed and across, never a reversal; the allies broke the other way at
                // 1 s and stood still), unless that side leads to the enemy group or into a wall, the ground or high up
                // v0.94: off (MISSILE_MOTION_SIDE): taking the side the ship moves to crosses the missile's path
                if MISSILE_MOTION_SIDE && !keep_side && time_to_hit < MISSILE_HOLD_SECONDS && m_speed.is_finite() && m_speed >= BREAK_MOTION_SPEED && nx * m_vx + ny * m_vy < 0.0 {
                    let (cx, cy) = (-nx, -ny);
                    let toward = foes_mid.0.is_finite() && {
                        let (gx_, gy_) = (foes_mid.0 - sx, foes_mid.1 - sy);
                        let g = gx_.hypot(gy_);
                        g > 1.0 && (cx * gx_ + cy * gy_) / g > BEAM_FOES_COS
                    };
                    // v0.78: the room it needs grows with its speed (1 s of its course on top)
                    let blocked = room_along(sx, sy, cx, cy) < MISSILE_SIDE_MIN_ROOM + m_speed
                        || (sy > -500.0 && cy > 0.0)
                        || ((sy < CEILING_Y || early_ly < MISSILE_UP_LIMIT_Y) && cy < -0.2);
                    if !toward && !blocked {
                        (nx, ny) = (cx, cy);
                    }
                }
                let (ux, uy) = if speed > 50.0 { (vx / speed, vy / speed) } else { (-dx / d, -dy / d) };
                // v0.80: across, leaning a little TOWARD the missile (was away): the player crosses missiles nearly head-on
                // v0.94: square across (MISSILE_LEAN 0; positive leans away from the missile)
                breaks_stray.push(keep_side);
                if keep_side {
                    // v1.38.59: where it passes with the ship's present speed, for rule_stray_first
                    let own = if m_speed.is_finite() { (m_vx, m_vy) } else { (0.0, 0.0) };
                    if let Some((t, miss)) = passing((dx, dy), (vx, vy), own) {
                        ctx.stray_sides.push((missiles.bodies.get(k).copied().unwrap_or(0), t, miss, nx, ny));
                    }
                }
                breaks.push((time_to_hit, ux, uy, (nx + dx / d * MISSILE_LEAN) * strength, (ny + dy / d * MISSILE_LEAN) * strength));
            }
        }
    }
    // The soonest missile decides the break (v0.42): summing every missile's sidestep let a salvo from several
    // directions cancel out into a soft drift, toward the launchers. The others count for MISSILE_OTHERS_SHARE.
    let mut first_stray = false;
    if !breaks.is_empty() {
        let first = breaks.iter().enumerate().min_by(|a, b| a.1 .0.partial_cmp(&b.1 .0).unwrap_or(std::cmp::Ordering::Equal)).map(|(i, _)| i).unwrap_or(0);
        first_axis = (breaks[first].1, breaks[first].2);
        first_stray = breaks_stray[first];
        for (i, &(_, ux, uy, px_, py_)) in breaks.iter().enumerate() {
            let k = if i == first { 1.0 } else { MISSILE_OTHERS_SHARE };
            mx += px_ * k;
            my += py_ * k;
            if threats.len() < 64 {
                threats.push((ux, uy, px_ * k, py_ * k, true));
            }
        }
    }
    ctx.foes = foes;
    ctx.gap_dir = gap_dir;
    ctx.threats = threats;
    ctx.mx = mx;
    ctx.my = my;
    ctx.missiles_on_us = missiles_on_us;
    ctx.soonest_missile = soonest_missile;
    ctx.missile_urgency = missile_urgency;
    ctx.missiles_tracking = missiles_tracking;
    ctx.strays = strays;
    ctx.stray_under = stray_under;
    ctx.first_stray = first_stray;
    ctx.loose = loose;
    ctx.chase = chase;
    ctx.msoon = msoon;
    note_seen(creature, read::<f64>(CLOCK), chasing.iter().map(|c| c.0).zip(chasing_bodies.iter().copied()));
    ctx.chasing = chasing;
    ctx.chasing_bodies = chasing_bodies;
    ctx.m_vx = m_vx;
    ctx.m_vy = m_vy;
    ctx.first_axis = first_axis;
    ctx.flipped = flipped;
}

pub(super) unsafe fn rule_missile_room(ctx: &mut Steer) {
    let leaving = ctx.leaving;
    let sx = ctx.sx;
    let sy = ctx.sy;
    let mut missiles_tracking = ctx.missiles_tracking;
    // 16. Missile room (v0.32): a missile is following the ship, even from far: go where there is room to break.
    let (mut rx, mut ry) = (0.0f32, 0.0f32);
    let room_weight = fload(&ROOM_WEIGHT);
    if room_weight > 0.0 && !leaving && missiles_tracking > 0 {
        let (tx, ty) = (sx.clamp(-ROOM_X, ROOM_X), sy.clamp(ROOM_HIGH_Y, ROOM_LOW_Y));
        let (dx, dy) = (tx - sx, ty - sy);
        let d = dx.hypot(dy);
        if d > 1.0 {
            let k = (d / ROOM_RAMP).min(1.0);
            rx = dx / d * k;
            ry = dy / d * k;
        }
    }
    ctx.missiles_tracking = missiles_tracking;
    ctx.rx = rx;
    ctx.ry = ry;
    ctx.room_weight = room_weight;
}

pub(super) unsafe fn rule_missile_box(ctx: &mut Steer) {
    let mut gap_dir = ctx.gap_dir;
    let mut my = ctx.my;
    let mut mx = ctx.mx;
    let mut chase = ctx.chase;
    let mut first_axis = ctx.first_axis;
    let mut ry = ctx.ry;
    let mut rx = ctx.rx;
    // 17. A missile sidestep that leads away from the maneuvering box (v0.38) would pin the ship in a corner: the
    // sidestep goes toward the box instead, as strong, with an engine boost once the missile is close.
    let mut toward_room = false;
    // Not when surrounded (v0.51): the sidestep keeps to the side of the way out.
    // v0.69: never when the box lies toward the missile (an ally broke up into a missile coming down on it)
    let room_into_missile = {
        let (ux, uy) = if first_axis != (0.0, 0.0) { first_axis } else { chase.map_or((0.0, 0.0), |c| (c.1, c.2)) };
        let r = rx.hypot(ry);
        r > 1.0e-3 && -(rx * ux + ry * uy) / r > 0.5
    };
    if (rx != 0.0 || ry != 0.0) && gap_dir.is_none() && !room_into_missile {
        let s = mx.hypot(my);
        if s > 0.0 && mx * rx + my * ry < 0.0 {
            let r = rx.hypot(ry);
            mx = rx / r * s;
            my = ry / r * s;
            toward_room = true;
        }
    }
    ctx.gap_dir = gap_dir;
    ctx.my = my;
    ctx.mx = mx;
    ctx.chase = chase;
    ctx.first_axis = first_axis;
    ctx.ry = ry;
    ctx.rx = rx;
    ctx.toward_room = toward_room;
}

/// v1.38.59: (seconds, distance) when a missile (velocity v) passes a ship at d from it moving at s; None once past.
pub(crate) fn passing((dx, dy): (f32, f32), (vx, vy): (f32, f32), (sx, sy): (f32, f32)) -> Option<(f32, f32)> {
    let (wx, wy) = (vx - sx, vy - sy);
    let w2 = wx * wx + wy * wy;
    let t = (dx * wx + dy * wy) / w2;
    (w2 > 1.0 && t > 0.0).then(|| (t, (dx - wx * t).hypot(dy - wy * t)))
}

/// v1.38.51 (Stereosourcil, 27/12 13:19 log, last battle, 0x8a7312a0): a missile let go of the ship 1.8 s before passing;
/// its slide carried it 80 u clear, but the side held since the missile was locked was the opposite one: it braked from
/// 82 to 35 u/s on the missile's path and was hit (tank on fire). Once the soonest missile flies straight, the side held
/// gives way to the one chosen for it, when that side goes with the ship's slide (never a turn back).
pub(crate) fn stray_frees_hold(first_stray: bool, (vx, vy): (f32, f32), (nx, ny): (f32, f32)) -> bool {
    first_stray && vx * nx + vy * ny > 0.0
}

pub(super) unsafe fn rule_break_commit(ctx: &mut Steer) {
    let creature = ctx.creature;
    let profile = sheet(ctx.profile);
    let sx = ctx.sx;
    let sy = ctx.sy;
    let retreat = ctx.retreat;
    let mut foes = std::mem::take(&mut ctx.foes);
    let mut my = ctx.my;
    let mut mx = ctx.mx;
    let mut soonest_missile = ctx.soonest_missile;
    let mut first_axis = ctx.first_axis;
    // 29. Commitment (v0.68): the missile sidestep keeps its side for BREAK_COMMIT_SECONDS; it only flips for a
    // missile reaching the ship BREAK_SWITCH_LEAD s sooner than the one that chose it.
    let mut break_held = false;
    let mut hold_released = false;
    {
        let now = read::<f64>(CLOCK);
        let s = mx.hypot(my);
        if let Ok(mut g) = BREAK_DIR.try_lock() {
            let m = g.get_or_insert_with(HashMap::new);
            if m.len() > 64 {
                m.retain(|_, v| (now - v.0).abs() < 30.0);
            }
            if s > 1.0e-3 && soonest_missile.is_finite() {
                let impact = now + soonest_missile as f64;
                let e = m.entry(creature).or_insert((f64::NEG_INFINITY, f64::INFINITY, 0.0, 0.0));
                let fresh = now >= e.0 && now - e.0 < BREAK_COMMIT_SECONDS;
                let flips = mx * e.2 + my * e.3 < 0.0;
                // v0.72: the side is kept for the whole volley (refreshed while a missile is under
                // MISSILE_BREAK_SECONDS); it only changes when it has no room left, or when a much sooner missile
                // comes from the very side it leads to (it swapped sides in the last second under four missiles)
                let volley = soonest_missile < MISSILE_HOLD_SECONDS; // v0.80: from 2.5 s (was 2)
                let no_room = room_along(sx, sy, e.2, e.3) < BEAM_MIN_ROOM;
                let into_new = -(e.2 * first_axis.0 + e.3 * first_axis.1) > 0.5;
                // v0.88: the kept side no longer cuts across the soonest missile's path
                let off_path = (first_axis.0 != 0.0 || first_axis.1 != 0.0)
                    && (e.2 * first_axis.1 - e.3 * first_axis.0).abs() < HOLD_MIN_CROSS;
                let stray_free = stray_frees_hold(ctx.first_stray, (ctx.m_vx, ctx.m_vy), (mx, my));
                let must_switch = stray_free || no_room || off_path || (impact < e.1 - BREAK_SWITCH_LEAD && into_new);
                if fresh && flips && (off_path || stray_free) && !no_room {
                    hold_released = true;
                }
                if fresh && flips && !must_switch {
                    // keep the side already taken, at today's strength
                    mx = e.2 * s;
                    my = e.3 * s;
                    break_held = true;
                    if volley {
                        e.0 = now;
                    }
                } else if !fresh || flips {
                    *e = (now, impact, mx / s, my / s);
                } else if volley {
                    e.0 = now;
                    e.1 = impact;
                }
            }
        }
    }
    let foes_center = if foes.is_empty() {
        (f32::NAN, f32::NAN)
    } else {
        let n = foes.len() as f32;
        (foes.iter().map(|f| f.0).sum::<f32>() / n, foes.iter().map(|f| f.1).sum::<f32>() / n)
    };

    // Artillerie: everything. Standard: dodging (when enabled) and getting underneath, plus the keep-away while
    // falling back.
    let keeps_away = profile.keeps_away || retreat;
    let dodges = keeps_away || (profile.dodges)();
    let flank_weight = fload(&FLANK_WEIGHT);
    ctx.foes = foes;
    ctx.my = my;
    ctx.mx = mx;
    ctx.soonest_missile = soonest_missile;
    ctx.first_axis = first_axis;
    ctx.break_held = break_held;
    ctx.hold_released = hold_released;
    ctx.foes_center = foes_center;
    ctx.keeps_away = keeps_away;
    ctx.dodges = dodges;
    ctx.flank_weight = flank_weight;
}

pub(super) unsafe fn rule_beam(ctx: &mut Steer) {
    let creature = ctx.creature;
    let leaving = ctx.leaving;
    let sy = ctx.sy;
    let sx = ctx.sx;
    let mut soonest_missile = ctx.soonest_missile;
    let mut chase = ctx.chase;
    let foes_center = ctx.foes_center;
    let dodges = ctx.dodges;
    let ly = ctx.ly;
    let close_gun = ctx.close_gun;
    let now_clock = ctx.now_clock;
    let mut px = ctx.px;
    let mut py = ctx.py;
    let mut ctrace = std::mem::take(&mut ctx.ctrace);
    let under_foes = |cx: f32, cy: f32| -> bool {
        close_gun.is_none()
            && foes_center.0.is_finite()
            && sy > foes_center.1 + UNDER_FOES_DY
            && cx * (foes_center.0 - sx).signum() >= UNDER_FOES_X
            && cy > UNDER_FOES_CLIMB
    };
    let side_up = || -> Option<(f32, f32)> {
        if close_gun.is_some() || !foes_center.0.is_finite() || ly < HIGH_GUARD_Y || sy <= foes_center.1 + UNDER_FOES_DY {
            return None;
        }
        let side = if (sx - foes_center.0).abs() > 1.0 { (sx - foes_center.0).signum() } else { -sx.signum() };
        let n = SIDE_UP_X.hypot(SIDE_UP_Y);
        let (cx, cy) = (side * SIDE_UP_X / n, SIDE_UP_Y / n);
        (room_along(sx, sy, cx, cy) >= BEAM_MIN_ROOM).then_some((cx, cy))
    };
    // 30. Beam (v0.68): a locked missile still more than BEAM_SECONDS away: the part of the course along its flight
    // axis (fleeing ahead of it, or heading into it) is turned across it, on the side with the most room (an enemy
    // group on a side costs it BEAM_FOES_PENALTY). A missile that has to turn loses speed and misses more often.
    // v0.69: after the get-under push (it went past it), and the side taken is kept for the whole chase.
    let mut beam = false;
    let mut beam_up = false;
    if dodges && !leaving {
        if let Some((t, ux, uy)) = chase {
            if t >= BEAM_SECONDS && soonest_missile >= BEAM_SECONDS {
                let along = px * ux + py * uy;
                let p = px.hypot(py);
                if p > 1.0e-3 && along.abs() > 0.3 * p {
                    let score = |nx: f32, ny: f32| {
                        let mut r = room_along(sx, sy, nx, ny);
                        if foes_center.0.is_finite() && nx * (foes_center.0 - sx) + ny * (foes_center.1 - sy) > 0.0 {
                            r -= BEAM_FOES_PENALTY;
                        }
                        r
                    };
                    let (n1x, n1y) = (-uy, ux);
                    let mut pick = if score(n1x, n1y) >= score(-n1x, -n1y) { (n1x, n1y) } else { (-n1x, -n1y) };
                    if let Ok(mut g) = BEAM_SIDE.try_lock() {
                        let m = g.get_or_insert_with(HashMap::new);
                        if m.len() > 64 {
                            m.retain(|_, v| (now_clock - v.0).abs() < 30.0);
                        }
                        if let Some(&(at, kx_, ky_)) = m.get(&creature) {
                            if now_clock >= at && now_clock - at < 3.0 {
                                // the candidate on the side kept, unless that side has no room left
                                let kept = if n1x * kx_ + n1y * ky_ >= 0.0 { (n1x, n1y) } else { (-n1x, -n1y) };
                                if room_along(sx, sy, kept.0, kept.1) >= BEAM_MIN_ROOM {
                                    pick = kept;
                                }
                            }
                        }
                        // v0.73: never the side leading to the enemy group, unless the other one has no room
                        // (the beam sent an ally toward the launchers, and its break then had to reverse)
                        if foes_center.0.is_finite() {
                            let (gx_, gy_) = (foes_center.0 - sx, foes_center.1 - sy);
                            let g = gx_.hypot(gy_);
                            if g > 1.0
                                && (pick.0 * gx_ + pick.1 * gy_) / g > BEAM_FOES_COS
                                && room_along(sx, sy, -pick.0, -pick.1) >= BEAM_MIN_ROOM
                            {
                                pick = (-pick.0, -pick.1);
                            }
                        }
                        // v1.11.0: never under the enemies: on its own side and up when that still crosses the path
                        if under_foes(pick.0, pick.1) {
                            if let Some(u) = side_up() {
                                if (u.0 * uy - u.1 * ux).abs() >= 0.5 {
                                    pick = u;
                                    beam_up = true;
                                }
                            }
                        }
                        m.insert(creature, (now_clock, pick.0, pick.1));
                    }
                    let (nx, ny) = pick;
                    let a = along.abs();
                    px = px - along * ux + nx * a;
                    py = py - along * uy + ny * a;
                    beam = true;
                }
            }
        }
    }
    ctrace.push(("beam30", px, py));
    // Near the ceiling, never push further up.
    if ly < CEILING_Y && py < 0.0 {
        py = 0.0;
    }
    // Near a side edge, never push further out.
    if (sx > EDGE_X && px > 0.0) || (sx < -EDGE_X && px < 0.0) {
        px = 0.0;
    }
    ctx.soonest_missile = soonest_missile;
    ctx.chase = chase;
    ctx.px = px;
    ctx.py = py;
    ctx.ctrace = ctrace;
    ctx.beam = beam;
    ctx.beam_up = beam_up;
}

pub(super) unsafe fn rule_last_break(ctx: &mut Steer) {
    // 28. Last-second break (v0.67): a locked missile under LAST_BREAK_SECONDS away takes the whole push.
    let mut last_break = false;
    // v1.5: the missile flight rules taken this tick (log tags)
    let mut wide: Option<f32> = None;
    let mut mkeep = false;
    let mut mbend = false;
    let mut flare_note: Option<(u32, f32)> = None;
    // v1.17.1 (Stereosourcil, 01:33 log combat 6 +65.8 s: the flares dropped beside A2 drew the missile into it; hf_ai's
    // ai_flares, allies true, bursts at 400 u, about 1.7 s, and its flares took 30 -> 12 there while this mod dropped
    // 3): inside FLARE_LATE_SECONDS of a locked missile no launcher of the ship fires, this mod's or hf_ai's call.
    let mut flare_hold = false;
    // v1.30.0, flare volleys (see FLARE_VOLLEY_SECONDS): replace 1.16.2's flares from 5 s out under two missiles and
    ctx.last_break = last_break;
    ctx.wide = wide;
    ctx.mkeep = mkeep;
    ctx.mbend = mbend;
    ctx.flare_note = flare_note;
    ctx.flare_hold = flare_hold;
}

pub(super) unsafe fn rule_breaks_and_flares(ctx: &mut Steer) {
    let creature = ctx.creature;
    let leaving = ctx.leaving;
    let sy = ctx.sy;
    let sx = ctx.sx;
    let mut shots = std::mem::take(&mut ctx.shots);
    let mut my = ctx.my;
    let mut mx = ctx.mx;
    let mut soonest_missile = ctx.soonest_missile;
    let mut missiles_tracking = ctx.missiles_tracking;
    let mut msoon = ctx.msoon;
    let mut chasing = std::mem::take(&mut ctx.chasing);
    let m_vy = ctx.m_vy;
    let m_vx = ctx.m_vx;
    let mut first_axis = ctx.first_axis;
    let mut bx = ctx.bx;
    let mut by = ctx.by;
    let mut crossing = ctx.crossing;
    let foes_center = ctx.foes_center;
    let dodges = ctx.dodges;
    let vel_y = ctx.vel_y;
    let vel_x = ctx.vel_x;
    let ly = ctx.ly;
    let close_gun = ctx.close_gun;
    let now_clock = ctx.now_clock;
    let mut kx = ctx.kx_2;
    let mut ky = ctx.ky_2;
    let missile_weight = ctx.missile_weight;
    let now_f = ctx.now_f;
    let mut px = ctx.px;
    let mut py = ctx.py;
    let emergency = ctx.emergency;
    let mut last_break = ctx.last_break;
    let mut wide = ctx.wide;
    let mut mkeep = ctx.mkeep;
    let mut mbend = ctx.mbend;
    let mut flare_note = ctx.flare_note;
    let mut flare_hold = ctx.flare_hold;
    let under_foes = |cx: f32, cy: f32| -> bool {
        close_gun.is_none()
            && foes_center.0.is_finite()
            && sy > foes_center.1 + UNDER_FOES_DY
            && cx * (foes_center.0 - sx).signum() >= UNDER_FOES_X
            && cy > UNDER_FOES_CLIMB
    };
    let side_up = || -> Option<(f32, f32)> {
        if close_gun.is_some() || !foes_center.0.is_finite() || ly < HIGH_GUARD_Y || sy <= foes_center.1 + UNDER_FOES_DY {
            return None;
        }
        let side = if (sx - foes_center.0).abs() > 1.0 { (sx - foes_center.0).signum() } else { -sx.signum() };
        let n = SIDE_UP_X.hypot(SIDE_UP_Y);
        let (cx, cy) = (side * SIDE_UP_X / n, SIDE_UP_Y / n);
        (room_along(sx, sy, cx, cy) >= BEAM_MIN_ROOM).then_some((cx, cy))
    };
    // 1.5's flares in the wide turn. 1.17.1's late hold stays (no volley fires inside FLARE_LATE_SECONDS).
    if flares::enabled() && missiles_tracking > 0 {
        let now_f = read::<f64>(CLOCK);
        let dodge_speed = fload(&FLARE_DODGE_SPEED);
        let engines_locked = boost::engine_locked(creature);
        let last = flare_last(engines_locked);
        let mut order: Vec<(f32, f32, f32, usize)> =
            chasing.iter().enumerate().map(|(i, c)| (c.0, c.3, c.4, ctx.chasing_bodies.get(i).copied().unwrap_or(0))).collect();
        order.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        let mut prev_t = f32::NEG_INFINITY;
        // the first missile that cannot be dodged: (seconds, speed across its line), the missiles arriving with it,
        // the dodgeable ones before it
        let mut need: Option<(f32, f32)> = None;
        let (mut group, mut dodged) = (0u32, 0u32);
        // v1.38.29: the missiles of the volley, those that had theirs, and the ship flying away from a missile
        let mut group_bodies: Vec<usize> = Vec::new();
        let covered = flare_covered(creature, now_f);
        let behind = |x: f32, y: f32| {
            let (dx_, dy_) = (sx - x, sy - y);
            let d = dx_.hypot(dy_);
            let v = m_vx.hypot(m_vy);
            d > 1.0 && v.is_finite() && v >= FLARE_BEHIND_SPEED && (m_vx * dx_ + m_vy * dy_) / (d * v) >= FLARE_BEHIND_COS
        };
        let late_ok = order.first().is_some_and(|o| o.0 >= FLARE_BEHIND_LAST && o.0 < FLARE_LATE_SECONDS && behind(o.1, o.2));
        for &(t, x, y, body) in &order {
            let (dx_, dy_) = (sx - x, sy - y);
            let d = dx_.hypot(dy_);
            let across = if d > 1.0 && m_vx.is_finite() && m_vy.is_finite() { ((m_vx * dy_ - m_vy * dx_) / d).abs() } else { 0.0 };
            let next_after_late = late_ok && prev_t.is_finite();
            // v1.38.95: one launched close by gets its flares once it is behind, however fast it is crossed
            let close_behind = late_ok && !prev_t.is_finite() && close_launch(creature, body).is_some();
            let dodgeable = flare_dodgeable(engines_locked, across, dodge_speed, t - prev_t) && !next_after_late && !close_behind;
            prev_t = t;
            if body != 0 && covered.contains(&body) {
                continue;
            }
            match need {
                None if dodgeable => dodged += 1,
                None => {
                    need = Some((t, across));
                    group = 1;
                    group_bodies.push(body);
                }
                Some((n, _)) if t - n < FLARE_DODGE_GAP => {
                    group += 1;
                    group_bodies.push(body);
                }
                _ => {}
            }
        }
        let per = FLARE_VOLLEY.load(Ordering::Relaxed);
        let mut firing = false;
        if let Ok(mut g) = FLARE_VOLLEYS.try_lock() {
            let m = g.get_or_insert_with(HashMap::new);
            if m.len() > 64 {
                m.retain(|_, v| now_f - v.0 < 30.0);
            }
            let mut volley = m.get(&creature).copied();
            let going = volley.is_some_and(|v| v.1 < v.2 && now_f < v.0);
            // a tail under way does not make the next missile wait for its flares
            let on_tail = going
                && FLARE_TAILS
                    .try_lock()
                    .ok()
                    .and_then(|t| t.as_ref().and_then(|t| t.get(&creature).copied()))
                    .is_some_and(|t| volley.is_some_and(|v| v.0 == t.0));
            if !going || on_tail {
                if let Some((n, across)) = need {
                    if n < FLARE_VOLLEY_SECONDS && (n >= last || late_ok) && per > 0 {
                        let want = (per * group).min(FLARE_VOLLEY_MAX);
                        let end = now_f + (n + FLARE_DODGE_GAP) as f64;
                        volley = Some((end, 0, want));
                        let is_tail = !late_ok && n >= FLARE_TAIL_MIN;
                        if let Ok(mut t) = FLARE_TAILS.try_lock() {
                            let t = t.get_or_insert_with(HashMap::new);
                            if t.len() > 64 {
                                t.retain(|_, v| now_f - v.0 < 30.0);
                            }
                            if is_tail {
                                let first = if on_tail || engines_locked { now_f } else { now_f + (n - FLARE_TAIL_FROM).max(0.0) as f64 };
                                t.insert(creature, (end, first, FLARE_TAIL_GAP / group.max(1) as f64));
                            } else {
                                t.remove(&creature);
                            }
                        }
                        flare_cover(creature, &group_bodies, now_f);
                        if DEBUG_LOG.load(Ordering::Relaxed) {
                            log::info!(
                                "hf_elite_pilots: FLAREVOLLEY {creature:#x} t {now_f:.2} | missile in {n:.2} s, crossed at {across:.0} u/s | {group} missile(s) with it, {dodged} dodgeable before | {want} flares{}{}{}",
                                if late_ok { " | late, the first missile is behind" } else { "" },
                                if is_tail { " | tail" } else { "" },
                                if engines_locked { " | engines locked" } else { "" }
                            );
                        }
                    }
                }
            }
            if let Some(mut v) = volley {
                if v.1 < v.2 && now_f < v.0 && (soonest_missile >= last || late_ok) {
                    let tail = FLARE_TAILS.try_lock().ok().and_then(|t| t.as_ref().and_then(|t| t.get(&creature).copied())).filter(|t| t.0 == v.0);
                    firing = true;
                    if tail.is_some_and(|t| now_f < t.1) {
                        // between two flares of the tail: ready again just in time for the next one
                        let wait = tail.map_or(0.0, |t| (t.1 - now_f) as f32);
                        flare_hold = flares::hold_for(creature, wait) > 0;
                    } else {
                        let (tried, fired, left) = if tail.is_some() { flares::release_up_to(creature, 1) } else { flares::release(creature) };
                        v.1 += fired;
                        if tried > 0 || fired > 0 {
                            flare_note = Some((fired, left));
                        }
                        if let (Some(t), true) = (tail, fired > 0) {
                            if let Ok(mut g) = FLARE_TAILS.try_lock() {
                                g.get_or_insert_with(HashMap::new).insert(creature, (t.0, now_f + t.2, t.2));
                            }
                        }
                    }
                }
                m.insert(creature, v);
            }
        }
        if !firing {
            flare_hold = flares::hold(creature) > 0;
        }
    }
    let mut break_flat = false;
    let mut break_up = false;
    let mut break_with_motion = false;
    let mut break_other = false;
    let mut locked = false;
    let mut lock_followed = false;
    // v0.73: a ship nearly at a standstill breaks from EARLY_BREAK_SECONDS (a heavy ship needs that long to get going;
    // one hovered 10 s under contradicting pushes and was hit in place)
    let vel_speed = vel_x.hypot(vel_y);
    // v0.90: from MISSILE_LOCK_SECONDS (was LAST_BREAK_SECONDS, EARLY_BREAK_SECONDS when nearly stopped)
    let break_window = MISSILE_LOCK_SECONDS.max(if vel_speed.is_finite() && vel_speed < EARLY_BREAK_SPEED { EARLY_BREAK_SECONDS } else { LAST_BREAK_SECONDS });
    if dodges && soonest_missile < break_window {
        let (mut dx, mut dy) = (mx, my);
        // v0.73: already fast: of the two sides across the missile, the one going its way (it reversed in the last
        // 0.8 s, stopped and was hit), unless that side has no room
        // v0.94: off (MISSILE_MOTION_SIDE)
        if MISSILE_MOTION_SIDE && vel_speed.is_finite() && vel_speed >= BREAK_MOTION_SPEED && dx * vel_x + dy * vel_y < 0.0 {
            let n = dx.hypot(dy);
            if n > 1.0e-3 && room_along(sx, sy, -dx / n, -dy / n) >= MISSILE_SIDE_MIN_ROOM + vel_speed {
                (dx, dy) = (-dx, -dy);
                break_with_motion = true;
            }
        }
        // v0.68: turned flat (or halfway) when that still crosses the missile's path: sideways answers faster
        let n0 = dx.hypot(dy);
        let (ux, uy) = first_axis;
        if n0 > 1.0e-3 && (ux != 0.0 || uy != 0.0) {
            let mut side = if dx.abs() > 0.1 * n0 {
                dx.signum()
            } else if room_along(sx, sy, 1.0, 0.0) >= room_along(sx, sy, -1.0, 0.0) {
                1.0
            } else {
                -1.0
            };
            let flat_room = room_along(sx, sy, side, 0.0) >= BREAK_FLAT_MIN_ROOM;
            // v0.88: no room flat on its side: flat the other way when that has room, still crosses the missile's
            // path and does not lead to the enemy group (a vertical break was in 28 % of the hits, 5 % of the dodges)
            if !flat_room
                && uy.abs() >= BREAK_FLAT_MIN_CROSS
                && room_along(sx, sy, -side, 0.0) >= BREAK_FLAT_MIN_ROOM
                && !(foes_center.0.is_finite() && {
                    let (gx_, gy_) = (foes_center.0 - sx, foes_center.1 - sy);
                    let g = gx_.hypot(gy_);
                    g > 1.0 && -side * gx_ / g > BEAM_FOES_COS
                })
            {
                side = -side;
                (dx, dy) = (side * n0, 0.0);
                break_other = true;
            }
            if break_other {
                break_flat = true;
            } else if flat_room && uy.abs() >= BREAK_FLAT_CROSS {
                (dx, dy) = (side * n0, 0.0);
                break_flat = true;
            } else if flat_room {
                let (hx, hy) = (dx / n0 + side * 0.5, dy / n0);
                let h = hx.hypot(hy);
                if h > 1.0e-3 && (ux * hy - uy * hx).abs() / h >= BREAK_FLAT_MIN_CROSS {
                    (dx, dy) = (hx / h * n0, hy / h * n0);
                    break_flat = true;
                }
            }
        }
        if sy > LOW_Y {
            dy = -dy.abs();
        } else if ly < CEILING_Y || (ly < MISSILE_UP_LIMIT_Y && dy < -0.2 * n0) {
            dy = dy.abs(); // v0.69: not up while the climb is already taking it high
        }
        if sx > EDGE_X {
            dx = -dx.abs();
        } else if sx < -EDGE_X {
            dx = dx.abs();
        }
        // v1.11.0: the break never takes the ship under the enemies: on its own side and up instead
        {
            let n = dx.hypot(dy);
            if n > 1.0e-3 && under_foes(dx / n, dy / n) {
                if let Some(u) = side_up() {
                    (dx, dy) = (u.0 * n, u.1 * n);
                    break_up = true;
                }
            }
        }
        // v0.90: the direction is chosen once per missile and kept (LOCK) while it still has room and still cuts
        // across the missile's path; a missile due more than LOCK_SAME_MISSILE s off the locked one starts afresh
        let n0 = dx.hypot(dy);
        if n0 > 1.0e-3 {
            let impact = now_clock + soonest_missile as f64;
            if let Ok(mut g) = ESCAPE.try_lock() {
                let m = g.get_or_insert_with(HashMap::new);
                if m.len() > 64 {
                    m.retain(|_, e| (now_clock - e.0).abs() < 30.0);
                }
                let mut kept = None;
                if let Some(&(since, at, lock_x, lock_y)) = m.get(&creature) {
                    let same = now_clock >= since && now_clock - since < 2.0 * MISSILE_LOCK_SECONDS as f64 && (impact - at).abs() < LOCK_SAME_MISSILE;
                    let (ux, uy) = first_axis;
                    let crosses = (ux == 0.0 && uy == 0.0) || (lock_x * uy - lock_y * ux).abs() >= LOCK_MIN_CROSS;
                    let blocked = room_along(sx, sy, lock_x, lock_y) < BEAM_MIN_ROOM
                        || (sy > LOW_Y && lock_y > 0.0)
                        || ((ly < CEILING_Y || ly < MISSILE_UP_LIMIT_Y) && lock_y < -0.2);
                    // v1.11.0: a side locked under the enemies is not kept
                    if same && crosses && !blocked && !under_foes(lock_x, lock_y) {
                        kept = Some((since, at, lock_x, lock_y));
                    }
                }
                match kept {
                    Some((since, at, lock_x, lock_y)) => {
                        // v0.94: the side is kept, the direction follows the missile (this frame's break, square
                        // across its current path) while it stays on that side
                        let (fx_, fy_) = (dx / n0, dy / n0);
                        let (kx, ky) = if MISSILE_LOCK_FOLLOW && fx_ * lock_x + fy_ * lock_y > 0.0 { (fx_, fy_) } else { (lock_x, lock_y) };
                        if (kx - lock_x).abs() + (ky - lock_y).abs() > 0.05 {
                            lock_followed = true;
                        }
                        (dx, dy) = (kx * n0, ky * n0);
                        locked = true;
                        // the impact estimate follows the missile
                        m.insert(creature, (since, 0.5 * (at + impact), kx, ky));
                    }
                    None => {
                        // v0.90b: never chosen toward the enemy group when the other side is clear (an ally broke
                        // right into the launchers 300 units away and was destroyed)
                        let (mut fx_, mut fy_) = (dx / n0, dy / n0);
                        if foes_center.0.is_finite() {
                            let (gx_, gy_) = (foes_center.0 - sx, foes_center.1 - sy);
                            let g = gx_.hypot(gy_);
                            let other_ok = room_along(sx, sy, -fx_, -fy_) >= BEAM_MIN_ROOM
                                && !(sy > LOW_Y && -fy_ > 0.0)
                                && !((ly < CEILING_Y || ly < MISSILE_UP_LIMIT_Y) && -fy_ < -0.2)
                                && !(sx > EDGE_X && -fx_ > 0.0)
                                && !(sx < -EDGE_X && -fx_ < 0.0);
                            if g > 1.0 && (fx_ * gx_ + fy_ * gy_) / g > BEAM_FOES_COS && -(fx_ * gx_ + fy_ * gy_) / g <= BEAM_FOES_COS && other_ok {
                                (fx_, fy_) = (-fx_, -fy_);
                                (dx, dy) = (fx_ * n0, fy_ * n0);
                            }
                        }
                        m.insert(creature, (now_clock, impact, fx_, fy_));
                    }
                }
            }
        }
        // v1.5: several missiles (MWIDE: a wide committed turn at speed) or the last MKEEP_SECONDS of one (MKEEP: the
        // motion kept when it already crosses the missile's path; MBEND: else at most 45 degrees off the motion)
        if MISSILE_FLIGHT_RULES.load(Ordering::Relaxed) && !leaving && vel_speed.is_finite() && vel_speed >= MKEEP_MIN_SPEED {
            let (hx, hy) = (vel_x / vel_speed, vel_y / vel_speed);
            let n1 = dx.hypot(dy).max(1.0e-3);
            let need_room = (vel_speed * MKEEP_ROOM_SECONDS + 150.0).max(BEAM_MIN_ROOM);
            let clear = |cx: f32, cy: f32| -> bool {
                let toward_foes = foes_center.0.is_finite() && {
                    let (gx_, gy_) = (foes_center.0 - sx, foes_center.1 - sy);
                    let g = gx_.hypot(gy_);
                    g > 1.0 && (cx * gx_ + cy * gy_) / g > MKEEP_FOES_COS
                };
                !toward_foes
                    && dodge_room_along(sx, sy, cx, cy) >= need_room
                    && !(cy > 0.3 && sy > GROUND_FLOOR_Y - SLIDE_ROOM)
                    && !(cy < -0.3 && ly < DODGE_HIGH_Y)
            };
            let soon = chasing.iter().filter(|c| c.0 < MWIDE_SECONDS).count();
            let wide_state = WIDE.try_lock().ok().and_then(|g| g.as_ref().and_then(|m| m.get(&creature).copied()));
            // an episode under way goes on through a short gap (one missile gone, the next one coming)
            let wide_going = wide_state.is_some_and(|w| now_clock >= w.1 && now_clock - w.1 < MWIDE_GAP_SECONDS);
            if soon >= 2 || (wide_going && soon >= 1) {
                // v1.11.0 (MDASH): one straight line at full power, never under the enemies
                // v1.21.4 (Stereosourcil's correction, 19:00 log combat 3 +7.9 s: "passer en travers des missiles en direction
                // des ennemis qui s'apprêtent à tirer, c'est beaucoup trop dangereux. Mieux vaut s'écarter et laisser une
                // petite traînée de flares"): never a line toward a gun firing within MDASH_GUN_SECONDS
                let toward_gun = |cx: f32, cy: f32| {
                    shots.iter().any(|g| g.tau.is_finite() && g.tau < MDASH_GUN_SECONDS && -(cx * g.ux + cy * g.uy) > MDASH_GUN_COS)
                };
                let clear_dash = |cx: f32, cy: f32| clear(cx, cy) && !under_foes(cx, cy) && !toward_gun(cx, cy);
                // a line's worth: its room, minus heading for the enemy group or for the missiles
                let worth = |cx: f32, cy: f32| -> f32 {
                    let mut v = dodge_room_along(sx, sy, cx, cy).min(1500.0);
                    if foes_center.0.is_finite() {
                        let (gx_, gy_) = (foes_center.0 - sx, foes_center.1 - sy);
                        let g = gx_.hypot(gy_);
                        if g > 1.0 {
                            v -= 600.0 * ((cx * gx_ + cy * gy_) / g).max(0.0);
                        }
                    }
                    for c in chasing.iter().filter(|c| c.0 < MWIDE_SECONDS) {
                        let (mdx, mdy) = (c.3 - sx, c.4 - sy);
                        let md = mdx.hypot(mdy);
                        if md > 1.0 {
                            v -= 400.0 * ((cx * mdx + cy * mdy) / md).max(0.0);
                        }
                    }
                    v
                };
                let choose = || -> Option<(f32, f32)> {
                    if clear_dash(hx, hy) {
                        return Some((hx, hy));
                    }
                    if let Some(u) = side_up() {
                        if clear_dash(u.0, u.1) {
                            return Some(u);
                        }
                    }
                    MDASH_TURNS
                        .iter()
                        .map(|&deg| {
                            let (c, sn) = (deg.to_radians().cos(), deg.to_radians().sin());
                            (hx * c - hy * sn, hx * sn + hy * c)
                        })
                        .filter(|&(cx, cy)| clear_dash(cx, cy))
                        .max_by(|p, q| worth(p.0, p.1).partial_cmp(&worth(q.0, q.1)).unwrap_or(std::cmp::Ordering::Equal))
                };
                let (since, mut line, mut changed) = match wide_state {
                    Some(w) if wide_going => (w.0, Some((w.2, w.3)), w.4),
                    _ => (now_clock, None, f64::NEG_INFINITY),
                };
                let may_change = !(now_clock >= changed && now_clock - changed < MWIDE_FLIP_SECONDS);
                if line.map_or(true, |l| !clear_dash(l.0, l.1) && may_change) {
                    if let Some(c) = choose() {
                        if line.is_some() {
                            changed = now_clock;
                        }
                        line = Some(c);
                    }
                }
                if let Some((wx, wy)) = line {
                    if clear(wx, wy) {
                        (dx, dy) = (wx * n1, wy * n1);
                        wide = Some(1.0);
                        boost::request(creature, now_clock);
                    }
                    if let Ok(mut g) = WIDE.try_lock() {
                        let m = g.get_or_insert_with(HashMap::new);
                        if m.len() > 64 {
                            m.retain(|_, w| (now_clock - w.1).abs() < 30.0);
                        }
                        // the last tick with two missiles or more (the episode ends MWIDE_GAP_SECONDS after it)
                        let last_two = if soon >= 2 { now_clock } else { wide_state.map_or(now_clock, |w| w.1) };
                        m.insert(creature, (since, last_two, wx, wy, changed));
                    }
                }
                // v1.5 (FLARES): its own flares here; v1.30.0: the flare volleys do it (see FLARE_VOLLEY_SECONDS)
            } else if soonest_missile < MKEEP_SECONDS {
                if let Some((_, mx_, my_, mvx_, mvy_, _)) = msoon {
                    let ms = mvx_.hypot(mvy_);
                    let crossing = ms > 50.0 && (hx * mvy_ - hy * mvx_).abs() / ms >= MKEEP_CROSS && hx * (mx_ - sx) + hy * (my_ - sy) <= 0.0;
                    if crossing && clear(hx, hy) {
                        (dx, dy) = (hx * n1, hy * n1);
                        mkeep = true;
                    } else {
                        let (bx, by) = (dx / n1, dy / n1);
                        if hx * bx + hy * by < MBEND_COS {
                            let turn = if hx * by - hy * bx >= 0.0 { 1.0 } else { -1.0 };
                            let (rx_, ry_) = (hx * MBEND_COS - hy * MBEND_SIN * turn, hx * MBEND_SIN * turn + hy * MBEND_COS);
                            if clear(rx_, ry_) {
                                (dx, dy) = (rx_ * n1, ry_ * n1);
                                mbend = true;
                            }
                        }
                    }
                }
            }
        }
        let n = dx.hypot(dy);
        if n > 1.0e-3 {
            let mag = px.hypot(py).max(missile_weight.max(1.0));
            px = dx / n * mag;
            py = dy / n * mag;
            last_break = true;
            // v1.38.60 (Stereosourcil, 30/12: "j'aime pas trop cette vieille regle"): full power only until the boost.
            // v1.6 let the sprint's engines go to 1.6 during the whole break (3.5 s): 19:12 log, t 56.8-58.1, 154 -> 262
            // degrees for a missile not locked on the ship, then no boost left against the two that were (100 % -> lost)
            // v0.90: the boost keeps to the last MISSILE_BOOST_SECONDS (the player boosts 1.2 to 1.5 s before)
            if soonest_missile < MISSILE_BOOST_SECONDS {
                boost::last_moment(creature, now_clock);
            }
        }
    }
    // v0.90: the locked break is not smoothed either
    let emergency = emergency || last_break;
    ctx.shots = shots;
    ctx.my = my;
    ctx.mx = mx;
    ctx.soonest_missile = soonest_missile;
    ctx.missiles_tracking = missiles_tracking;
    ctx.msoon = msoon;
    ctx.chasing = chasing;
    ctx.first_axis = first_axis;
    ctx.bx = bx;
    ctx.by = by;
    ctx.crossing = crossing;
    ctx.kx_2 = kx;
    ctx.ky_2 = ky;
    ctx.px = px;
    ctx.py = py;
    ctx.last_break = last_break;
    ctx.wide = wide;
    ctx.mkeep = mkeep;
    ctx.mbend = mbend;
    ctx.flare_note = flare_note;
    ctx.flare_hold = flare_hold;
    ctx.break_flat = break_flat;
    ctx.break_up = break_up;
    ctx.break_with_motion = break_with_motion;
    ctx.break_other = break_other;
    ctx.locked = locked;
    ctx.lock_followed = lock_followed;
    ctx.break_window = break_window;
    ctx.emergency_2 = emergency;
}

/// v1.38.72: a turn against a slide of `slide` u/s across the line would end after the missile, due in `mt` s.
fn too_late_to_turn(mt: f32, slide: f32) -> bool {
    mt < 2.0 * slide.abs() / MBEAM_TURN_DECEL + MBEAM_TURN_MARGIN
}

/// v1.38.72: per ship, the last tick the beam kept its way near an edge (for the EDGEKEEP line).
static EDGE_KEEPS: Mutex<Option<HashMap<usize, f64>>> = Mutex::new(None);

pub(super) unsafe fn rule_mbeam(ctx: &mut Steer) {
    let creature = ctx.creature;
    let leaving = ctx.leaving;
    let sy = ctx.sy;
    let sx = ctx.sx;
    let pf_vy = ctx.pf_vy;
    let mut foes = std::mem::take(&mut ctx.foes);
    let mut enemy_pos = std::mem::take(&mut ctx.enemy_pos);
    let mut msoon = ctx.msoon;
    let mut bx = ctx.bx;
    let mut by = ctx.by;
    let mut spy = ctx.spy;
    let dodges = ctx.dodges;
    let vel_y = ctx.vel_y;
    let vel_x = ctx.vel_x;
    let ly = ctx.ly;
    let close_gun = ctx.close_gun;
    let mut ctrace = std::mem::take(&mut ctx.ctrace);
    let mut ex = ctx.ex_2;
    let mut ey = ctx.ey_2;
    let mut locked = ctx.locked;
    let mut ny = ctx.ny;
    let mut nx = ctx.nx;
    let mut shell_tap = ctx.shell_tap;
    let mut beam_shell = ctx.beam_shell;
    let anti_bad = |x: f32, y: f32| {
        (x > 0.3 && sx > ARENA_X - DODGE_WALL_MIN)
            || (x < -0.3 && sx < -ARENA_X + DODGE_WALL_MIN)
            || (y > 0.3 && down_blocked(sy, pf_vy))
            || (y < -0.3 && ly < DODGE_HIGH_Y)
    };
    ctx.one_side = None;
    ctx.edge_kept = false;
    // 48. v1.14.3, MBEAM (see MBEAM_SECONDS): square across the soonest locked missile's line, Stereosourcil's way.
    let mut mbeam = false;
    let mut fleeing = false;
    if MISSILE_BEAM.load(Ordering::Relaxed) && dodges && !leaving {
        if let Some((body, mx_, my_, mvx_, mvy_, mt)) = msoon {
            let (dx, dy) = (sx - mx_, sy - my_);
            let d = dx.hypot(dy);
            if mt.is_finite() && mt < MBEAM_SECONDS && d.is_finite() && d > 1.0 {
                let (ux, uy) = (dx / d, dy / d); // from the missile to the ship
                let perp = |side: f32| (-uy * side, ux * side);
                // v1.31.1: the path that way comes close to an enemy (see MBEAM_FOE_CLEAR)
                let (pvx, pvy) = if vel_x.is_finite() && vel_y.is_finite() { (vel_x, vel_y) } else { (0.0, 0.0) };
                let brawl_at = ctx.brawl.map(|b| (b.1, b.2));
                let brawled = |x: f32, y: f32| brawl_at == Some((x, y));
                let toward_group = |x: f32, y: f32| {
                    enemy_pos.iter().any(|&(ex, ey)| {
                        let now_d = (ex - sx).hypot(ey - sy);
                        if !now_d.is_finite() {
                            return false;
                        }
                        // v1.38.91: a brawler may come this close to its target
                        let clear = if brawled(ex, ey) { brawl::PASS_CLEAR } else { MBEAM_FOE_CLEAR };
                        let mut t = 0.25f32;
                        while t <= MBEAM_FOE_PATH_SECONDS + 1.0e-3 {
                            let a = 0.5 * MBEAM_TURN_DECEL * t * t;
                            let (qx, qy) = (sx + pvx * t + x * a, sy + pvy * t + y * a);
                            let dd = (ex - qx).hypot(ey - qy);
                            if dd < clear && dd < now_d - MBEAM_FOE_CLOSER {
                                return true;
                            }
                            t += 0.25;
                        }
                        false
                    })
                };
                // v1.23.3: toward a close gun about to fire is blocked too (see MBEAM_DOWN_MAX's note)
                let toward_gun = |x: f32, y: f32| {
                    close_gun.map_or(false, |(gx_, gy_)| {
                        let (tx, ty) = (gx_ - sx, gy_ - sy);
                        let g = tx.hypot(ty);
                        g > 1.0 && (x * tx + y * ty) / g > CLOSE_GUN_DEG.to_radians().cos()
                    })
                };
                let blocked = |side: f32| {
                    let (x, y) = perp(side);
                    anti_bad(x, y) || toward_group(x, y) || toward_gun(x, y)
                };
                let now_b = read::<f64>(CLOCK);
                let slide = if vel_x.is_finite() && vel_y.is_finite() { vel_x * -uy + vel_y * ux } else { 0.0 };
                let locked = mt < MBEAM_LOCK_SECONDS;
                let mut side = if slide >= 0.0 { 1.0 } else { -1.0 };
                let mut why: Option<&'static str> = Some("new missile");
                // v1.38.72: the slide leads to an edge, too late to turn, and there is a way on (see edge_way)
                let slide_side = side;
                let (sdx, sdy) = perp(slide_side);
                let edge_on =
                    if anti_bad(sdx, sdy) && too_late_to_turn(mt, slide) { edge_way(mt, (sx, sy), (pvx, pvy), (sdx, sdy)) } else { None };
                // v1.16.5: away from the nearest enemy, else up, else the slide (see MBEAM_FOE_DISTANCE)
                if !locked {
                    let (px1, py1) = perp(1.0);
                    let near = foes
                        .iter()
                        .filter(|f| f.2.is_finite() && f.2 > 1.0 && f.2 < MBEAM_FOE_DISTANCE)
                        .min_by(|a, b| a.2.partial_cmp(&b.2).unwrap_or(std::cmp::Ordering::Equal));
                    let toward = near.map_or(0.0, |f| (px1 * (f.0 - sx) + py1 * (f.1 - sy)) / f.2);
                    let mv = mvx_.hypot(mvy_);
                    let lead = if mv.is_finite() && mv >= MBEAM_LEAD_MIN_SPEED { (mvx_ * px1 + mvy_ * py1) / mv } else { 0.0 };
                    if lead.abs() >= MBEAM_LEAD_SIN {
                        side = if lead > 0.0 { -1.0 } else { 1.0 };
                        why = Some("behind its aim");
                    } else if toward.abs() >= MBEAM_FOE_COS && near.is_some_and(|f| brawled(f.0, f.1) && f.2 > brawl::LEAN_FROM) {
                        // v1.38.91: a brawler, the side toward its target (the blocked sides come after)
                        side = if toward > 0.0 { 1.0 } else { -1.0 };
                        why = Some("toward target");
                    } else if toward.abs() >= MBEAM_FOE_COS {
                        side = if toward > 0.0 { -1.0 } else { 1.0 };
                        why = Some("away from enemy");
                    } else if py1.abs() >= MBEAM_UP_MIN {
                        side = if py1 < 0.0 { 1.0 } else { -1.0 };
                        why = Some("up");
                    } else if slide.abs() < MBEAM_SLIDE_MIN {
                        // v1.35.1: no real slide: the side with more room, else away from the missile's height
                        let (r1, r2) = (dodge_room_along(sx, sy, px1, py1), dodge_room_along(sx, sy, -px1, -py1));
                        if (r1 - r2).abs() >= MBEAM_ROOM_GAP {
                            side = if r1 > r2 { 1.0 } else { -1.0 };
                            why = Some("more room");
                        } else {
                            // y grows downward: uy > 0 = the missile is above the ship
                            side = if py1 * uy > 0.0 { 1.0 } else { -1.0 };
                            why = Some("away from its height");
                        }
                    } else {
                        why = Some("slide");
                    }
                }
                if let Ok(mut g) = MBEAM_SIDES.try_lock() {
                    let m = g.get_or_insert_with(HashMap::new);
                    if m.len() > 64 {
                        m.retain(|_, v| (now_b - v.2).abs() < 5.0);
                    }
                    if let Some(&(b, s_, at, bx, by)) = m.get(&creature) {
                        if now_b >= at && now_b - at < MBEAM_SALVO_GAP {
                            if b == body {
                                side = s_;
                                why = None;
                            } else {
                                // v1.17.2: same salvo, same way
                                let (px1, py1) = perp(1.0);
                                side = if px1 * bx + py1 * by >= 0.0 { 1.0 } else { -1.0 };
                                why = Some("salvo");
                            }
                        }
                    }
                    // v1.23.1: never steeply down when the other side is free (see MBEAM_DOWN_MAX)
                    // v1.24.3: 1.23.6 / 1.24.2's launch-point version removed (see MBEAM_DOWN_MAX)
                    let spy = perp(side).1;
                    if !locked && why.is_some() && spy > MBEAM_DOWN_MAX && !blocked(-side) {
                        side = -side;
                        why = Some("not down");
                    }
                    // v1.14.4: a fresh choice inside the lock keeps the slide (no turnaround); later, never changed
                    if edge_on.is_some() && side == slide_side {
                        // v1.38.72: it goes on that way
                    } else if !locked && blocked(side) && !blocked(-side) {
                        side = -side;
                        why = Some(if anti_bad(perp(-side).0, perp(-side).1) { "edge" } else { "enemy close" });
                    } else if !locked && anti_bad(perp(side).0, perp(side).1) && !anti_bad(perp(-side).0, perp(-side).1) {
                        // v1.21.8 (Stereosourcil's correction, 20:48 log combat 1 +18.6 s, "pas droit vers les missiles"): an
                        // edge is a hard block, the enemy group only a soft one. A1 at x 1460 kept "away from enemy"
                        // into the wall (the other side led toward the group), its x was taken out and it climbed
                        // straight at the missiles; it takes the side toward the group instead.
                        side = -side;
                        why = Some("edge");
                    }
                    // v1.30.0: no turnaround that ends after the missile (see MBEAM_TURN_DECEL)
                    let slide_free = edge_on.is_some() || !anti_bad(sdx, sdy);
                    if !locked
                        && why.is_some()
                        && side != slide_side
                        && too_late_to_turn(mt, slide)
                        && slide_free
                    {
                        side = slide_side;
                        why = Some("too late to turn");
                    }
                    // v1.38.29: nor inside the lock, when the salvo's kept beam has turned against the ship's way
                    // (the first missile passed behind it; see FLARE_BEHIND_COS)
                    if locked
                        && why == Some("salvo")
                        && side != slide_side
                        && slide.abs() >= MBEAM_HOLD_ACROSS
                        && slide_free
                    {
                        side = slide_side;
                        why = Some("salvo, too late to turn");
                    }
                    let (bx_, by_) = perp(side);
                    m.insert(creature, (body, side, now_b, bx_, by_));
                } else if edge_on.is_some() && side == slide_side {
                } else if !locked && blocked(side) && !blocked(-side) {
                    side = -side;
                } else if !locked && anti_bad(perp(side).0, perp(side).1) && !anti_bad(perp(-side).0, perp(-side).1) {
                    side = -side;
                }
                if let Some(w) = why {
                    if DEBUG_LOG.load(Ordering::Relaxed) {
                        let (px_, py_) = perp(side);
                        log::info!(
                            "hf_elite_pilots: MBEAM {creature:#x} t {now_b:.2} side {px_:+.2} {py_:+.2} ({w}) | missile in {mt:.2} s at {d:.0} u | slide {slide:+.0} u/s{}",
                            if locked { " | locked" } else { "" }
                        );
                    }
                }
                let (mut cx, mut cy) = perp(side);
                ctx.one_side = Some((cx, cy));
                let edge_on = edge_on.filter(|_| side == slide_side);
                if anti_bad(cx, cy) {
                    // both sides blocked: the blocked axis out of the side kept
                    let (kx_, ky_) = (if anti_bad(cx, 0.0) { 0.0 } else { cx }, if anti_bad(0.0, cy) { 0.0 } else { cy });
                    let k = kx_.hypot(ky_);
                    if k >= MBEAM_KEEP {
                        (cx, cy) = (kx_ / k, ky_ / k);
                    }
                }
                // v1.31.1: a curve from the velocity, not a square turn (see MBEAM_CURVE_SPEED)
                let pv = pvx.hypot(pvy);
                if pv >= MBEAM_CURVE_SPEED && mt >= MBEAM_LEAN_SECONDS {
                    let (vx1, vy1) = (pvx / pv, pvy / pv);
                    let ang = (vx1 * cy - vy1 * cx).atan2(vx1 * cx + vy1 * cy);
                    let lim = MBEAM_CURVE_DEG.to_radians();
                    if ang.abs() > lim {
                        let r = lim * ang.signum();
                        let (qx, qy) = (vx1 * r.cos() - vy1 * r.sin(), vx1 * r.sin() + vy1 * r.cos());
                        // never within 30 degrees of the missile (MGUARD keeps its own 60-degree cone later)
                        // v1.35.1: nor closing on it (see MBEAM_CURVE_CLOSING)
                        if qx * ux + qy * uy > -0.87 && qx * ux + qy * uy >= -MBEAM_CURVE_CLOSING && !anti_bad(qx, qy) {
                            (cx, cy) = (qx, qy);
                        }
                    }
                }
                // v1.34.0, hold the line (see MBEAM_HOLD_ACROSS): straight along the velocity, no lean, while it
                // crosses fast enough toward the side and that way is free (no edge, enemy, close gun, nor the missile)
                let across = slide * side;
                // v1.38.26: the course after a jink from this missile (see MJINK_SIDES)
                let after_jink = MJINK_SIDES
                    .try_lock()
                    .ok()
                    .and_then(|g| g.as_ref().and_then(|m| m.get(&creature).copied()))
                    .is_some_and(|(b, at)| b == body && now_b >= at && now_b - at < MJINK_SIDE_SECONDS);
                // v1.38.29: the hold of the last tick on this missile, and whether it may go on (see MBEAM_BEHIND_COS)
                let last = MBEAM_HOLDS
                    .try_lock()
                    .ok()
                    .and_then(|g| g.as_ref().and_then(|m| m.get(&creature).copied()))
                    .filter(|e| e.0 == body && now_b >= e.1 && now_b - e.1 < 0.3);
                let passes_behind = last.is_some() && mt < MBEAM_LOCK_SECONDS && pv >= MBEAM_HOLD_ACROSS && {
                    let (wx, wy) = (mvx_ - pvx, mvy_ - pvy);
                    let w2 = wx * wx + wy * wy;
                    let t = if w2 > 1.0 { ((dx * wx + dy * wy) / w2).max(0.0) } else { 0.0 };
                    let miss = (dx - wx * t).hypot(dy - wy * t);
                    (pvx * ux + pvy * uy) / pv >= MBEAM_BEHIND_COS && miss >= ctx.radius + MBEAM_BEHIND_MISS
                };
                let held = pv.is_finite() && pv > 1.0 && (across >= MBEAM_HOLD_ACROSS || passes_behind) && {
                    let (vx1, vy1) = (pvx / pv, pvy / pv);
                    vx1 * ux + vy1 * uy > -0.87 && !anti_bad(vx1, vy1) && !toward_group(vx1, vy1) && !toward_gun(vx1, vy1)
                };
                // v1.38.38: the line has turned toward the missile (see MBEAM_SQUARE_START)
                let square = {
                    let closing = if pv.is_finite() && pv > 1.0 { -(pvx * ux + pvy * uy) / pv } else { 0.0 };
                    let a = MBEAM_SQUARE_AWAY.to_radians();
                    let (px1, py1) = perp(side);
                    let (qx, qy) = (px1 * a.cos() + ux * a.sin(), py1 * a.cos() + uy * a.sin());
                    let free = !anti_bad(qx, qy) && !toward_group(qx, qy) && !toward_gun(qx, qy);
                    match MBEAM_SQUARES.try_lock() {
                        Ok(mut g) => {
                            let m = g.get_or_insert_with(HashMap::new);
                            if m.len() > 64 {
                                m.retain(|_, e| (now_b - e.1).abs() < 10.0);
                            }
                            let was = m.get(&creature).is_some_and(|e| e.0 == body && now_b >= e.1 && now_b - e.1 < 0.3);
                            let on = free
                                && if was { closing > MBEAM_SQUARE_END } else { held && closing > MBEAM_SQUARE_START && mt >= MBEAM_SQUARE_SECONDS };
                            if on {
                                m.insert(creature, (body, now_b));
                            } else {
                                m.remove(&creature);
                            }
                            if on != was && DEBUG_LOG.load(Ordering::Relaxed) {
                                log::info!(
                                    "hf_elite_pilots: MBEAM square {}{creature:#x} t {now_b:.2} | missile in {mt:.2} s at {d:.0} u | closing {:.0} deg off square, across {across:+.0} u/s, speed {pv:.0} | square course {qx:+.2} {qy:+.2}",
                                    if on { "" } else { "end " },
                                    closing.clamp(-1.0, 1.0).asin().to_degrees()
                                );
                            }
                            on.then_some((qx, qy))
                        }
                        Err(_) => None,
                    }
                };
                let held = held && square.is_none();
                // v1.38.39: no good way across: away from the missiles (see FLEE_ACROSS)
                let mut flee: Option<(f32, f32)> = None;
                if MISSILE_FLEE.load(Ordering::Relaxed) {
                    if let Ok(mut g) = MBEAM_FLEES.try_lock() {
                        let m = g.get_or_insert_with(HashMap::new);
                        if m.len() > 64 {
                            m.retain(|_, e| (now_b - e.1).abs() < 10.0);
                        }
                        let was = m.get(&creature).copied().filter(|e| e.0 == body && now_b >= e.1 && now_b - e.1 < 0.3);
                        let away = pvx * ux + pvy * uy;
                        let (qx, qy) = perp(side);
                        let why = if held || square.is_some() || slide.abs() >= FLEE_ACROSS || away < -FLEE_CLOSING {
                            ""
                        } else if was.is_some() {
                            "going on"
                        } else if mt < FLEE_SECONDS {
                            ""
                        } else if blocked(1.0) && blocked(-1.0) {
                            "both sides blocked"
                        } else if ctx.chasing.iter().any(|c| {
                            let (ox, oy) = (c.3 - sx, c.4 - sy);
                            let o = ox.hypot(oy);
                            c.0 < MBEAM_SECONDS && o > 1.0 && (qx * ox + qy * oy) / o > FLEE_OTHER_COS
                        }) {
                            "another missile that way"
                        } else if away >= FLEE_AWAY && (FLEE_ACROSS - slide.abs()) / FLEE_ACCEL > mt - FLEE_MARGIN {
                            "no time to cross"
                        } else {
                            ""
                        };
                        if !why.is_empty() {
                            let (mut fx, mut fy, mut w) = (0.0f32, 0.0f32, 0.0f32);
                            for c in ctx.chasing.iter().filter(|c| c.0.is_finite() && c.0 < MBEAM_SECONDS) {
                                let (ox, oy) = (sx - c.3, sy - c.4);
                                let o = ox.hypot(oy);
                                if o > 1.0 {
                                    let k = 1.0 / c.0.max(0.3);
                                    (fx, fy, w) = (fx + ox / o * k, fy + oy / o * k, w + k);
                                }
                            }
                            let f = fx.hypot(fy);
                            if w > 0.0 && f / w >= FLEE_MEAN_MIN {
                                let (fx, fy) = (fx / f, fy / f);
                                flee = FLEE_TURNS
                                    .iter()
                                    .map(|a| a.to_radians())
                                    .map(|a| (fx * a.cos() - fy * a.sin(), fx * a.sin() + fy * a.cos()))
                                    .find(|&(x, y)| !anti_bad(x, y) && !toward_group(x, y) && !toward_gun(x, y));
                            }
                        }
                        let debug = DEBUG_LOG.load(Ordering::Relaxed);
                        if let Some((x, y)) = flee {
                            if was.is_none() && debug {
                                log::info!(
                                    "hf_elite_pilots: FLEE {creature:#x} t {now_b:.2} | {why} | missile in {mt:.2} s at {d:.0} u | away {away:+.0} u/s, across {:.0} u/s | course {x:+.2} {y:+.2}",
                                    slide.abs()
                                );
                            }
                            m.insert(creature, (body, now_b, was.map_or(now_b, |e| e.2)));
                        } else if let Some(e) = was {
                            m.remove(&creature);
                            if debug {
                                log::info!(
                                    "hf_elite_pilots: FLEE end {creature:#x} t {now_b:.2} | after {:.2} s | missile in {mt:.2} s | away {away:+.0} u/s, across {:.0} u/s",
                                    now_b - e.2,
                                    slide.abs()
                                );
                            }
                        }
                    }
                }
                // v1.38.95, CLOSELAUNCH (see CLOSE_SECONDS)
                let lean = close_launch(creature, body).filter(|_| flee.is_none()).and_then(|on| {
                    let (qx, qy) = lean_away(perp(side), (ux, uy));
                    let away = pvx * ux + pvy * uy;
                    let other = ctx.chasing.iter().zip(&ctx.chasing_bodies).any(|(c, &b)| {
                        let (ox, oy) = (c.3 - sx, c.4 - sy);
                        b != body && c.0 < MBEAM_SECONDS && qx * ox + qy * oy > FLEE_OTHER_COS * ox.hypot(oy)
                    });
                    let go = mt < CLOSE_END
                        && (on || away > -CLOSE_CLOSING)
                        && !other
                        && !anti_bad(qx, qy)
                        && !toward_group(qx, qy)
                        && !toward_gun(qx, qy);
                    if go != on {
                        set_leaning(creature, body, go);
                        if DEBUG_LOG.load(Ordering::Relaxed) {
                            log::info!(
                                "hf_elite_pilots: CLOSELAUNCH {}{creature:#x} t {now_b:.2} | missile in {mt:.2} s at {d:.0} u | away {away:+.0} u/s, across {:.0} u/s | course {qx:+.2} {qy:+.2}",
                                if go { "" } else { "end " },
                                slide.abs()
                            );
                        }
                    }
                    go.then_some((qx, qy))
                });
                let held = held && lean.is_none();
                // the later rules against the same missile leave this course alone too
                fleeing = flee.is_some() || lean.is_some();
                if let Some(q) = flee.or(lean) {
                    (cx, cy) = q;
                } else if let Some(q) = square {
                    (cx, cy) = q;
                } else if held {
                    (cx, cy) = (pvx / pv, pvy / pv);
                } else if let Some(q) = edge_on {
                    (cx, cy) = q;
                    ctx.edge_kept = true;
                    ctx.one_side = Some(q);
                    if let Ok(mut g) = EDGE_KEEPS.try_lock() {
                        let m = g.get_or_insert_with(HashMap::new);
                        if m.len() > 64 {
                            m.retain(|_, e| (now_b - *e).abs() < 10.0);
                        }
                        let was = m.insert(creature, now_b);
                        if !was.is_some_and(|e| now_b >= e && now_b - e < 0.5) && DEBUG_LOG.load(Ordering::Relaxed) {
                            log::info!(
                                "hf_elite_pilots: EDGEKEEP {creature:#x} t {now_b:.2} | at {sx:.0} {sy:.0}, {pv:.0} u/s | missile in {mt:.2} s, across {:.0} u/s: too late to turn | course {cx:+.2} {cy:+.2}",
                                slide.abs()
                            );
                        }
                    }
                } else if mt < MBEAM_LEAN_SECONDS && !after_jink {
                    let a = MBEAM_LEAN_DEG.to_radians();
                    let (lx_, ly_) = (cx * a.cos() - ux * a.sin(), cy * a.cos() - uy * a.sin());
                    let l = lx_.hypot(ly_).max(1.0e-6);
                    (cx, cy) = (lx_ / l, ly_ / l);
                }
                if let Ok(mut g) = MBEAM_HOLDS.try_lock() {
                    let m = g.get_or_insert_with(HashMap::new);
                    if m.len() > 64 {
                        m.retain(|_, e| (now_b - e.1).abs() < 10.0);
                    }
                    let debug = DEBUG_LOG.load(Ordering::Relaxed);
                    if held && last.is_none() && debug {
                        log::info!(
                            "hf_elite_pilots: MBEAM hold {creature:#x} t {now_b:.2} | missile in {mt:.2} s at {d:.0} u | across {across:+.0} u/s, speed {pv:.0} | course {cx:+.2} {cy:+.2}"
                        );
                    } else if !held && debug {
                        if let Some((_, _, t0, a0)) = last {
                            log::info!(
                                "hf_elite_pilots: MBEAM hold end {creature:#x} t {now_b:.2} | held {:.2} s | across {a0:+.0} -> {across:+.0} u/s | missile in {mt:.2} s",
                                now_b - t0
                            );
                        }
                    }
                    if held {
                        let t0 = last.map_or(now_b, |e| e.2);
                        let a0 = last.map_or(across, |e| e.3);
                        m.insert(creature, (body, now_b, t0, a0));
                    } else {
                        m.remove(&creature);
                    }
                }
                let n = nx.hypot(ny);
                let n = if n.is_finite() && n > 1.0e-3 { n } else { 1.0 };
                nx = cx * n;
                ny = cy * n;
                boost::full_power(creature, now_b, 0.2);
                mbeam = true;
                // v1.33.0 (Stereosourcil, 18:05 log combat 2 t 56.96: a rocket of an RSZO salvo hit A1 on its beam,
                // engines 185 -> 1816 deg, the missile then hit): a shell or rocket about to pass through the ship
                // gets a short boost along the beam when the beam carries the ship across its line, never a turn.
                if let Some((miss, t, sdx, sdy)) = beam_shell {
                    if cx * sdx + cy * sdy >= MBEAM_TAP_COS && boost::tap(creature, now_b, SHELL_TAP_BOOST_SECONDS) {
                        boost::full_power(creature, now_b, SHELL_TAP_BOOST_SECONDS);
                        shell_tap = true;
                        if let Ok(mut g) = SHELL_TAPS.try_lock() {
                            let m = g.get_or_insert_with(HashMap::new);
                            let v0 = vel_x * sdx + vel_y * sdy;
                            m.insert(creature, (0.0, now_b + SHELL_TAP_BOOST_SECONDS + SHELL_TAP_GAP, sdx, sdy, 0.0, 0.0, v0));
                        }
                        if DEBUG_LOG.load(Ordering::Relaxed) {
                            log::info!(
                                "hf_elite_pilots: SHELLTAP {creature:#x} t {now_b:.2} | beam | shell in {t:.2} s, miss {miss:.0} u | beam {cx:+.2} {cy:+.2} side {sdx:+.2} {sdy:+.2}"
                            );
                        }
                    }
                }
            }
        }
    }
    ctrace.push(("mbeam", nx, ny));
    ctx.foes = foes;
    ctx.enemy_pos = enemy_pos;
    ctx.msoon = msoon;
    ctx.bx = bx;
    ctx.by = by;
    ctx.spy = spy;
    ctx.ctrace = ctrace;
    ctx.ex_2 = ex;
    ctx.ey_2 = ey;
    ctx.locked = locked;
    ctx.ny = ny;
    ctx.nx = nx;
    ctx.shell_tap = shell_tap;
    ctx.beam_shell = beam_shell;
    ctx.mbeam = mbeam;
    ctx.flee = fleeing;
}

/// v1.38.61, ONE SIDE (Stereosourcil, 30/12: "On avait deja parle du probleme d'hesitation"; 19:30 log, t 115.7-116.4: MBEAM
/// up, SALVO down, CROSS up, MJINK down in 0.8 s, 188 -> 69 u/s, hit, destroyed). Each rule kept its own side only. The
/// side MBEAM keeps for this salvo (it changes it for an edge, an enemy, or a missile with time left to turn) is now read
/// by the three rules after it: a fresh SALVO and CROSS take it, a jink against it is dropped, unless that way is blocked.
/// 759 missile episodes, 26-30/12: no reversal, hit 7 %; one, 15 %; two or more, 19 %. UPTURN and its dip stay as they
/// are: going down then up is their purpose.
pub(crate) fn against(one: Option<(f32, f32)>, (x, y): (f32, f32)) -> bool {
    one.is_some_and(|(ox, oy)| ox * x + oy * y < 0.0)
}

/// The way (x, y) just taken against the salvo becomes the side of this tick's next rules and of MBEAM.
unsafe fn share_side(ctx: &mut Steer, now: f64, (x, y): (f32, f32)) {
    ctx.one_side = Some((x, y));
    if let Some((body, mx_, my_, _, _, _)) = ctx.msoon {
        let side = if y * (ctx.sx - mx_) - x * (ctx.sy - my_) >= 0.0 { 1.0 } else { -1.0 }; // on MBEAM's perp(1) = (-uy, ux)
        if let Ok(mut g) = MBEAM_SIDES.try_lock() {
            g.get_or_insert_with(HashMap::new).insert(ctx.creature, (body, side, now, x, y));
        }
    }
}

pub(super) unsafe fn rule_salvo(ctx: &mut Steer) {
    let creature = ctx.creature;
    let leaving = ctx.leaving;
    let sy = ctx.sy;
    let sx = ctx.sx;
    let pf_vy = ctx.pf_vy;
    let mut enemy_pos = std::mem::take(&mut ctx.enemy_pos);
    let mut missiles_tracking = ctx.missiles_tracking;
    let mut chasing = std::mem::take(&mut ctx.chasing);
    let dodges = ctx.dodges;
    let vel_y = ctx.vel_y;
    let vel_x = ctx.vel_x;
    let ly = ctx.ly;
    let cx_ = ctx.cx_2;
    let cy_ = ctx.cy_2;
    let mut ctrace = std::mem::take(&mut ctx.ctrace);
    let mut ex = ctx.ex_2;
    let mut ey = ctx.ey_2;
    let mut ny = ctx.ny;
    let mut nx = ctx.nx;
    let anti_bad = |x: f32, y: f32| {
        (x > 0.3 && sx > ARENA_X - DODGE_WALL_MIN)
            || (x < -0.3 && sx < -ARENA_X + DODGE_WALL_MIN)
            || (y > 0.3 && down_blocked(sy, pf_vy))
            || (y < -0.3 && ly < DODGE_HIGH_Y)
    };
    // 55. v1.35.0, SALVO (see SALVO_HORIZON): one straight boost across a bunched missile salvo.
    let mut salvo = false;
    if MISSILE_BEAM.load(Ordering::Relaxed) && dodges && !leaving && sx.is_finite() && sy.is_finite() {
        let now_v = read::<f64>(CLOCK);
        let mut group: Vec<(f32, f32, f32, f32, f32)> = chasing.iter().copied().filter(|c| c.0.is_finite() && c.0 < SALVO_HORIZON).collect();
        group.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        let lead = group.first().copied();
        if let Some(l) = lead {
            let cos_max = SALVO_HEADING_DEG.to_radians().cos();
            group.retain(|c| (c.3 - l.3).hypot(c.4 - l.4) <= SALVO_SPREAD && c.1 * l.1 + c.2 * l.2 >= cos_max);
        }
        let kept = SALVOS.try_lock().ok().and_then(|g| g.as_ref().and_then(|m| m.get(&creature).copied()));
        let kept = kept.filter(|k| now_v < k.0 && now_v >= k.3 && now_v - k.3 < 0.5 && missiles_tracking > 0);
        let mut chosen: Option<(f32, f32)> = kept.map(|k| (k.1, k.2));
        let mut fresh = None;
        if chosen.is_none() && group.len() >= SALVO_MIN && lead.is_some_and(|l| l.0 <= SALVO_START) {
            let n = group.len() as f32;
            let (hx, hy) = (group.iter().map(|c| c.1).sum::<f32>(), group.iter().map(|c| c.2).sum::<f32>());
            let h = hx.hypot(hy);
            let (cx_, cy_) = (group.iter().map(|c| c.3).sum::<f32>() / n, group.iter().map(|c| c.4).sum::<f32>() / n);
            if h > 1.0e-3 {
                let (hx, hy) = (hx / h, hy / h);
                let (px1, py1) = (-hy, hx);
                let offset = (sx - cx_) * px1 + (sy - cy_) * py1;
                let slide = if vel_x.is_finite() && vel_y.is_finite() { vel_x * px1 + vel_y * py1 } else { 0.0 };
                // v1.38.11 (Stereosourcil, 20/12 12:31 log combat 1 +31 s: "Il aurait du continuer sur ce cap. C'est trop tard
                // pour changer d'avis!"; A2 76 u on one side, sliding across at 74 u/s, first missile in 1.85 s, sent back
                // to its own side, 202 -> 130 u/s and hit): where the slide puts it when the first missile arrives, as
                // STRAY_CARRY_MIN, decides first.
                let first_t = lead.map_or(0.0, |l| l.0.max(0.0));
                let carried = offset + slide * first_t;
                let carry = offset.abs() >= SALVO_OFFSET_MIN && carried.signum() != offset.signum() && carried.abs() >= STRAY_CARRY_MIN;
                let mut side = if carry {
                    carried.signum()
                } else if offset.abs() >= SALVO_OFFSET_MIN {
                    offset.signum()
                } else if slide >= 0.0 {
                    1.0
                } else {
                    -1.0
                };
                let foe_way = |x: f32, y: f32| {
                    enemy_pos.iter().any(|&(ex, ey)| {
                        let (tx, ty) = (ex - sx, ey - sy);
                        let d = tx.hypot(ty);
                        d.is_finite() && d > 1.0 && d < SALVO_FOE_DISTANCE && (x * tx + y * ty) / d > SALVO_FOE_COS
                    })
                };
                let bad = |sd: f32| anti_bad(px1 * sd, py1 * sd) || foe_way(px1 * sd, py1 * sd);
                let mut why = if carry { "carried across" } else if offset.abs() >= SALVO_OFFSET_MIN { "own side" } else { "slide" };
                if against(ctx.one_side, (px1 * side, py1 * side)) {
                    side = -side;
                    why = "one side";
                }
                let last_t = group.iter().map(|c| c.0).fold(0.0f32, f32::max);
                let mut way = None;
                if bad(side) && !bad(-side) {
                    // v1.38.72: an edge that way, too late to turn: see edge_way
                    if slide * side > 0.0 && too_late_to_turn(first_t, slide) && !foe_way(px1 * side, py1 * side) {
                        way = edge_way(last_t, (sx, sy), (vel_x, vel_y), (px1 * side, py1 * side));
                    }
                    if way.is_some() {
                        why = "edge, too late to turn";
                    } else {
                        side = -side;
                        why = "blocked";
                    }
                }
                let until = now_v + last_t as f64 + 0.3;
                chosen = way.or(Some((px1 * side, py1 * side)));
                fresh = Some((until, offset, slide * side, why, group.len()));
            }
        }
        if let Some((dx, dy)) = chosen {
            let n = nx.hypot(ny);
            let n = if n.is_finite() && n > 1.0e-3 { n } else { 1.0 };
            nx = dx * n;
            ny = dy * n;
            salvo = true;
            boost::full_power(creature, now_v, 0.2);
            let until = fresh.map_or(kept.map_or(now_v + 1.0, |k| k.0), |f| f.0);
            if let Ok(mut g) = SALVOS.try_lock() {
                let m = g.get_or_insert_with(HashMap::new);
                if m.len() > 64 {
                    m.retain(|_, e| (now_v - e.3).abs() < 10.0);
                }
                m.insert(creature, (until, dx, dy, now_v));
            }
            if let Some((_, offset, across, why, count)) = fresh {
                share_side(ctx, now_v, (dx, dy));
                let boosted = boost::tap_from(creature, now_v, SALVO_BOOST_SECONDS, SALVO_BOOST_MAX_START);
                if boosted {
                    boost::full_power(creature, now_v, SALVO_BOOST_SECONDS);
                    boost::allow_overdrive(creature, now_v, SALVO_BOOST_SECONDS, SALVO_BOOST_MAX_START + 20.0);
                }
                // a few flares: a flare volley of SALVO_FLARES (fired by 30.'s volley code from the next tick, never
                // inside FLARE_LATE_SECONDS)
                let mut flares_asked = 0;
                if flares::enabled() {
                    if let Ok(mut g) = FLARE_VOLLEYS.try_lock() {
                        let m = g.get_or_insert_with(HashMap::new);
                        let tail = FLARE_TAILS.try_lock().ok().and_then(|t| t.as_ref().and_then(|t| t.get(&creature).map(|t| t.0)));
                        let going = m.get(&creature).is_some_and(|v| v.1 < v.2 && now_v < v.0 && tail != Some(v.0));
                        if !going {
                            m.insert(creature, (until, 0, SALVO_FLARES));
                            flare_cover(creature, &ctx.chasing_bodies, now_v);
                            flares_asked = SALVO_FLARES;
                        }
                    }
                }
                if DEBUG_LOG.load(Ordering::Relaxed) {
                    let first = lead.map_or(f32::NAN, |l| l.0);
                    log::info!(
                        "hf_elite_pilots: SALVO {creature:#x} t {now_v:.2} | {count} missiles, first in {first:.2} s | course {dx:+.2} {dy:+.2} ({why}), offset {offset:+.0} u, across {across:+.0} u/s | boost {} | flares {flares_asked}",
                        if boosted { "yes" } else { "no" }
                    );
                }
            }
        }
    }
    ctrace.push(("salvo", nx, ny));
    ctx.enemy_pos = enemy_pos;
    ctx.missiles_tracking = missiles_tracking;
    ctx.chasing = chasing;
    ctx.ctrace = ctrace;
    ctx.ex_2 = ex;
    ctx.ey_2 = ey;
    ctx.ny = ny;
    ctx.nx = nx;
    ctx.salvo = salvo;
}

pub(super) unsafe fn rule_missile_jink(ctx: &mut Steer) {
    let creature = ctx.creature;
    let (sx, sy) = (ctx.sx, ctx.sy);
    let (pf_vx, pf_vy) = (ctx.pf_vx, ctx.pf_vy);
    let ly = ctx.ly;
    let radius = ctx.radius;
    let mut ctrace = std::mem::take(&mut ctx.ctrace);
    let mut nx = ctx.nx;
    let mut ny = ctx.ny;
    // 44b. v1.38.12, MJINK (see MJINK_SECONDS_MAX): a sharp jink away from the line of a locked missile about to arrive.
    let bad = |x: f32, y: f32| {
        (x > 0.3 && sx > ARENA_X - DODGE_WALL_MIN)
            || (x < -0.3 && sx < -ARENA_X + DODGE_WALL_MIN)
            || (y > 0.3 && down_blocked(sy, pf_vy))
            || (y < -0.3 && ly < DODGE_HIGH_Y)
    };
    let now = read::<f64>(CLOCK);
    let n = nx.hypot(ny);
    let n = if n.is_finite() && n > 1.0e-3 { n } else { 1.0 };
    let mut held = None;
    if let Ok(mut g) = MJINKS.try_lock() {
        let m = g.get_or_insert_with(HashMap::new);
        if m.len() > 64 {
            m.retain(|_, e| now < e.0 + 5.0);
        }
        match m.get(&creature).copied() {
            Some(e) if now < e.0 && e.0 - now < 5.0 => held = Some(e),
            Some(e) => {
                m.remove(&creature);
                if let Some((body, _, _, _, _, mt)) = ctx.msoon {
                    if body == e.3 && DEBUG_LOG.load(Ordering::Relaxed) {
                        log::info!("hf_elite_pilots: MJINK end {creature:#x} t {now:.2} | the missile still comes, in {mt:.2} s: the beam keeps the jink's side");
                    }
                }
            }
            None => {}
        }
    }
    let mut fresh = None;
    if held.is_none() && ctx.dodges && !ctx.leaving && pf_vx.is_finite() && pf_vy.is_finite() {
        if let Some((body, mx_, my_, mvx_, mvy_, mt)) = ctx.msoon {
            let ms = mvx_.hypot(mvy_);
            if mt.is_finite() && (MJINK_SECONDS_MIN..=MJINK_SECONDS_MAX).contains(&mt) && ms > 50.0 {
                let (ux, uy) = (mvx_ / ms, mvy_ / ms);
                let off = ux * (sy - my_) - uy * (sx - mx_);
                let side = if off >= 0.0 { 1.0 } else { -1.0 };
                let (qx, qy) = (-uy * side, ux * side); // square across the line, away from it
                let across = pf_vx * qx + pf_vy * qy;
                let at_impact = off.abs() + across * mt;
                // passing in front: neither clear on its side nor clear across
                if across < 0.0
                    && across > -MJINK_MAX_APPROACH
                    && at_impact < radius + MJINK_MARGIN
                    && at_impact > -(radius + MJINK_CLEAR)
                    && !bad(qx, qy)
                    && (!against(ctx.one_side, (qx, qy)) || ctx.one_side.is_some_and(|(x, y)| bad(x, y) && !ctx.edge_kept))
                {
                    let last = ctx.chasing.iter().map(|c| c.0).filter(|&t| t.is_finite() && t >= mt && t - mt < MJINK_GROUP_GAP).fold(mt, f32::max);
                    let count = ctx.chasing.iter().filter(|c| c.0.is_finite() && c.0 >= mt - 0.05 && c.0 - mt < MJINK_GROUP_GAP).count().max(1);
                    let until = now + (last as f64 + MJINK_HOLD_AFTER).min(MJINK_HOLD_MAX);
                    fresh = Some((until, qx, qy, body, off.abs(), across, at_impact, mt, count));
                }
            }
        }
    }
    let mut jink = false;
    if let Some((until, qx, qy, body, off, across, at_impact, mt, count)) = fresh {
        if let Ok(mut g) = MJINKS.try_lock() {
            g.get_or_insert_with(HashMap::new).insert(creature, (until, qx, qy, body));
        }
        let boosted = boost::tap_from(creature, now, until - now, SALVO_BOOST_MAX_START);
        if boosted {
            boost::allow_overdrive(creature, now, until - now, SALVO_BOOST_MAX_START + 20.0);
        }
        if DEBUG_LOG.load(Ordering::Relaxed) {
            log::info!(
                "hf_elite_pilots: MJINK {creature:#x} t {now:.2} | missile in {mt:.2} s, {count} missile(s), held {:.2} s | offset {off:.0} u, across {across:+.0} u/s, at impact {at_impact:+.0} u | course {qx:+.2} {qy:+.2} | boost {}",
                until - now,
                if boosted { "yes" } else { "no" }
            );
        }
        held = Some((until, qx, qy, body));
    }
    if let Some((until, qx, qy, jbody)) = held {
        // v1.38.26: the beam's side for this missile becomes the jink's (see MJINK_SIDES)
        if let Some((body, mx_, my_, _, _, _)) = ctx.msoon {
            let (dx, dy) = (sx - mx_, sy - my_);
            let d = dx.hypot(dy);
            let along = (qy * dx - qx * dy) / d.max(1.0); // on MBEAM's perp(1) = (-uy, ux)
            if body == jbody && along.abs() >= MJINK_SIDE_COS {
                if let Ok(mut g) = MBEAM_SIDES.try_lock() {
                    g.get_or_insert_with(HashMap::new).insert(creature, (body, along.signum(), now, qx, qy));
                }
                if let Ok(mut g) = MJINK_SIDES.try_lock() {
                    let m = g.get_or_insert_with(HashMap::new);
                    if m.len() > 64 {
                        m.retain(|_, e| (now - e.1).abs() < 5.0);
                    }
                    m.insert(creature, (body, now));
                }
            }
        }
        nx = qx * n;
        ny = qy * n;
        ctx.one_side = Some((qx, qy));
        boost::full_power(creature, now, (until - now).clamp(0.05, MJINK_HOLD_MAX));
        jink = true;
    }
    ctrace.push(("mjink", nx, ny));
    ctx.ctrace = ctrace;
    ctx.nx = nx;
    ctx.ny = ny;
    ctx.mjink = jink;
}

/// Whether a shot's push (its vertical part) turns the dip into the turn up now, the missile due in `mt` seconds.
fn shot_turns_up(push_y: f32, mt: f32) -> bool {
    push_y <= -DIP_SHOT_UP && (UPTURN_SECONDS_MIN..DIP_SECONDS_MAX).contains(&mt)
}

/// v1.38.35: the light dive before UPTURN. Sets the course while it lasts; true once it is time to turn up.
unsafe fn missile_dip(ctx: &mut Steer, now: f64) -> bool {
    let creature = ctx.creature;
    let (sx, sy, vy) = (ctx.sx, ctx.sy, ctx.vel_y);
    let Ok(mut g) = DIPS.try_lock() else { return false };
    let m = g.get_or_insert_with(HashMap::new);
    if m.len() > 64 {
        m.retain(|_, e| (now - e.2).abs() < 10.0);
    }
    let kept = m.get(&creature).copied().filter(|e| now >= e.2 && now - e.2 < 0.3);
    let debug = DEBUG_LOG.load(Ordering::Relaxed);
    let mut why = "the missile is gone";
    if let Some((body, mx_, my_, mvx_, mvy_, mt)) = ctx.msoon.filter(|s| s.5.is_finite() && kept.map_or(true, |e| e.0 == s.0)) {
        if kept.is_some() && mt <= DIP_TURN_SECONDS {
            m.remove(&creature);
            return true;
        }
        let ms = mvx_.hypot(mvy_);
        let away = if sx >= mx_ { 1.0 } else { -1.0 };
        let wall = (away > 0.0 && sx > ARENA_X - DODGE_WALL_MIN) || (away < 0.0 && sx < -ARENA_X + DODGE_WALL_MIN);
        let window = if kept.is_some() { mt < DIP_SECONDS_MAX + 1.0 } else { (DIP_SECONDS_MIN..DIP_SECONDS_MAX).contains(&mt) };
        let near = ctx.chasing.iter().filter(|c| c.0.is_finite() && c.0 < mt + DIP_ALONE_GAP).count();
        let foe_below = ctx.enemy_pos.iter().any(|&(ex, ey)| {
            let (tx, ty) = (ex - sx, ey - sy);
            let d = tx.hypot(ty);
            d.is_finite() && d > 1.0 && d < SALVO_FOE_DISTANCE && ty / d > SALVO_FOE_COS
        });
        // room for what is left of the dip, and for the stop
        let left = (mt - DIP_TURN_SECONDS).max(0.0) * DIP_SPEED;
        let room = if kept.is_some() { left + 200.0 } else { DIP_ROOM };
        why = if !MISSILE_DIP.load(Ordering::Relaxed) || !ctx.dodges || ctx.leaving || !vy.is_finite() || !window {
            "off"
        } else if ctx.flee || ctx.salvo || ctx.mjink || near > 1 {
            "other missiles"
        } else if ctx.anti.as_ref().is_some_and(|a| !a.soft) {
            "a shot comes"
        } else if foe_below {
            "enemy below"
        } else if sy + room > GROUND_FLOOR_Y {
            "ground"
        } else if kept.is_none() && (!(ms > 100.0) || mvx_.abs() < DIP_LEVEL * ms || vy < -DIP_MAX_CLIMB) {
            "not this missile"
        } else {
            ""
        };
        if let (Some(e), "a shot comes", Some(a)) = (kept, why, ctx.anti.as_ref()) {
            if shot_turns_up(a.dy, mt) {
                m.remove(&creature);
                if debug {
                    log::info!(
                        "hf_elite_pilots: DIP {creature:#x} t {now:.2} | after {:.2} s, up now: a shot in {:.2} s is dodged up too (push {:+.2} {:+.2}) | missile in {mt:.2} s",
                        now - e.1,
                        a.shot.tau,
                        a.dx,
                        a.dy
                    );
                }
                return true;
            }
        }
        if why.is_empty() {
            if kept.is_none() && debug {
                log::info!("hf_elite_pilots: DIP {creature:#x} t {now:.2} | missile in {mt:.2} s from {mx_:.0} {my_:.0} | ship at y {sy:.0}, falling {vy:+.0} u/s");
            }
            m.insert(creature, (body, kept.map_or(now, |e| e.1), now));
            // down until about DIP_SPEED, then more and more level: no swing
            let cy = ((DIP_SPEED + 20.0 - vy) / 60.0).clamp(0.2, 0.96);
            let cx = if wall { 0.0 } else { (1.0 - cy * cy).sqrt() * away };
            let n = ctx.nx.hypot(ctx.ny);
            let n = if n.is_finite() && n > 1.0e-3 { n } else { 1.0 };
            ctx.nx = cx * n;
            ctx.ny = cy * n;
            boost::full_power(creature, now, 0.2);
            return false;
        }
    }
    if let Some(e) = kept {
        m.remove(&creature);
        if debug {
            log::info!("hf_elite_pilots: DIP {creature:#x} t {now:.2} | dropped after {:.2} s ({why})", now - e.1);
        }
    }
    false
}

pub(super) unsafe fn rule_upturn(ctx: &mut Steer) {
    // 44c. v1.38.35, UPTURN (see UPTURN_FALL_SPEED): out of a dive that the ground would cut short, away from the missile.
    let creature = ctx.creature;
    let (sx, sy) = (ctx.sx, ctx.sy);
    let (vx, vy) = (ctx.vel_x, ctx.vel_y);
    let now = read::<f64>(CLOCK);
    let mut held = None;
    if let Ok(mut g) = UPTURNS.try_lock() {
        let m = g.get_or_insert_with(HashMap::new);
        if m.len() > 64 {
            m.retain(|_, e| (now - e.0).abs() < 10.0);
        }
        if let Some(e) = m.get(&creature).copied() {
            // until the missile has passed, or let go
            if now < e.0 && e.0 - now < 5.0 && ctx.dodges && !ctx.leaving && ctx.chasing_bodies.contains(&e.1) {
                held = Some((e.0, e.2));
            } else {
                m.remove(&creature);
                if DEBUG_LOG.load(Ordering::Relaxed) {
                    log::info!("hf_elite_pilots: UPTURN end {creature:#x} t {now:.2} | falling {vy:+.0} u/s, y {sy:.0}");
                }
            }
        }
    }
    // the dip that prepares the turn (see DIP_SECONDS_MAX)
    let dipped = if held.is_none() { missile_dip(ctx, now) } else { false };
    if held.is_none() && (ctx.mbeam || dipped) && !ctx.flee && !ctx.salvo && !ctx.mjink && ctx.dodges && !ctx.leaving && vx.is_finite() && vy >= if dipped { DIP_MIN_FALL } else { UPTURN_FALL_SPEED } {
        if let Some((body, mx_, my_, mvx_, mvy_, mt)) = ctx.msoon {
            let ms = mvx_.hypot(mvy_);
            // v1.38.65: a dip cut short by a shot turns up a little earlier
            let latest = if dipped { DIP_SECONDS_MAX } else { MBEAM_SECONDS };
            if mt.is_finite() && (UPTURN_SECONDS_MIN..latest).contains(&mt) && ms > 50.0 {
                // the ship's side of the missile's line, and the way across it on that side
                let off = (mvx_ * (sy - my_) - mvy_ * (sx - mx_)) / ms;
                let up_side = off * mvx_ < 0.0;
                // the ground guard (GROUND_LOOKAHEAD) would break the dive before the missile is past
                let ground = sy + vy * (mt + GROUND_LOOKAHEAD) > GROUND_FLOOR_Y;
                // up, a little away from the missile, not into a wall
                let away = if sx >= mx_ { 1.0 } else { -1.0 };
                let wall = (away > 0.0 && sx > ARENA_X - DODGE_WALL_MIN) || (away < 0.0 && sx < -ARENA_X + DODGE_WALL_MIN);
                let cx = if wall { 0.0 } else { UPTURN_LEAN * away };
                let cy = -(1.0 - cx * cx).sqrt();
                let foe_above = ctx.enemy_pos.iter().any(|&(ex, ey)| {
                    let (tx, ty) = (ex - sx, ey - sy);
                    let d = tx.hypot(ty);
                    d.is_finite() && d > 1.0 && d < SALVO_FOE_DISTANCE && (cx * tx + cy * ty) / d > SALVO_FOE_COS
                });
                if (dipped || (up_side && ground)) && !foe_above && ctx.ly >= DODGE_HIGH_Y {
                    // a turn without the boost only slows a fast fall (hit most): cold engines or nothing, except after a dip
                    let boosted = boost::tap_from(creature, now, UPTURN_BOOST_SECONDS, UPTURN_MAX_START);
                    if boosted {
                        boost::allow_overdrive(creature, now, UPTURN_BOOST_SECONDS, UPTURN_MAX_START + 20.0);
                        // Stereosourcil: no flares for this one
                        flare_cover(creature, &[body], now);
                    }
                    if boosted || dipped {
                        let until = now + mt as f64 + UPTURN_HOLD_AFTER;
                        if let Ok(mut g) = UPTURNS.try_lock() {
                            g.get_or_insert_with(HashMap::new).insert(creature, (until, body, cx));
                        }
                        held = Some((until, cx));
                    }
                    if DEBUG_LOG.load(Ordering::Relaxed) && (boosted || dipped) {
                        log::info!(
                            "hf_elite_pilots: UPTURN {creature:#x} t {now:.2} | missile in {mt:.2} s, ship {:.0} u {} its line | falling {vy:+.0} u/s at y {sy:.0} | course {cx:+.2} {cy:+.2} | {} | boost {}",
                            off.abs(),
                            if up_side { "above" } else { "below" },
                            if dipped { "after a dip" } else { "dive toward the ground" },
                            if boosted { "yes" } else { "no" }
                        );
                    }
                }
            }
        }
    }
    let mut upturn = false;
    if let Some((until, cx)) = held {
        let n = ctx.nx.hypot(ctx.ny);
        let n = if n.is_finite() && n > 1.0e-3 { n } else { 1.0 };
        let cy = -(1.0 - cx * cx).sqrt();
        ctx.nx = cx * n;
        ctx.ny = cy * n;
        boost::full_power(creature, now, (until - now).clamp(0.05, 0.2));
        upturn = true;
        // the beam goes on up, and its hold on the old way ends
        if let Some((body, mx_, my_, _, _, _)) = ctx.msoon {
            let (dx, dy) = (sx - mx_, sy - my_);
            let side = if cy * dx - cx * dy >= 0.0 { 1.0 } else { -1.0 }; // on MBEAM's perp(1) = (-uy, ux)
            if let Ok(mut g) = MBEAM_SIDES.try_lock() {
                g.get_or_insert_with(HashMap::new).insert(creature, (body, side, now, cx, cy));
            }
        }
        if let Ok(mut g) = MBEAM_HOLDS.try_lock() {
            g.get_or_insert_with(HashMap::new).remove(&creature);
        }
    }
    ctx.ctrace.push(("upturn", ctx.nx, ctx.ny));
    ctx.upturn = upturn;
}

/// v1.38.41, CROSS (Stereosourcil, 26/12: "le pire c'est qu'il s'est pris un missile qui était laché en ligne droite"; A2,
/// 22:28 log, 51.8 s): MBEAM's hold kept a good crossing speed on a line that met the missile's exactly. 45 logs, locked
/// missiles about 1.2 s out, both straight paths passing under 60 u apart, ship crossing at 80 u/s or more: hit 56 % with
/// the crossing speed kept, 26-28 % with 20-50 u/s more, 11-12 % with over 50 more, 28-38 % braking by over 50 (the
/// player and the allies alike). Under CROSS_SECONDS_MAX with the two paths passing within CROSS_MISS u: full power
/// square to the missile, the way the ship already goes, with the boost when the engines allow it; full power the other
/// way when that one is blocked. Held until the missile has passed, even if it lets go: it still comes straight.
pub(crate) const CROSS_SECONDS_MAX: f32 = 1.5;
pub(crate) const CROSS_SECONDS_MIN: f32 = 0.4;
pub(crate) const CROSS_MISS: f32 = 80.0;
pub(crate) const CROSS_ACROSS_MIN: f32 = 40.0;
pub(crate) const CROSS_HOLD_AFTER: f64 = 0.2;
/// v1.38.42 (22:57 log, t 77.64: crossing well at 160 u/s, an ally braked for an enemy still 600 u away and was hit): an
/// enemy blocks a way only when the ship's path that way comes within this of it, and closer than now, until
/// CROSS_FOE_AFTER s after the pass.
pub(crate) const CROSS_FOE_CLEAR: f32 = 200.0;
pub(crate) const CROSS_FOE_AFTER: f32 = 0.5;
pub(crate) static MISSILE_CROSS: AtomicBool = AtomicBool::new(true);
/// Per ship: (until, course x, course y, the missile).
pub(crate) static CROSSES: Mutex<Option<HashMap<usize, (f64, f32, f32, usize)>>> = Mutex::new(None);

/// v1.38.93, TIGHT (Stereosourcil's correction, 01/01 20:39 log, battle 4 +50.4 s: "l'esquive est bien mais après le
/// missile a failli réussir à pivoter et à le toucher. Il aurait du sur la fin faire un virage plus serré pour garantir
/// que le missile le perde. Même pas besoin d'un boost"): a missile about to pass (within TIGHT_SECONDS, at least the
/// ship's radius + TIGHT_MISS away at the present speeds) can no longer be brought onto the ship by its thrust; the
/// course turns against the missile's way (TIGHT_BACK), on the side it has, for TIGHT_HOLD s. No boost asked.
const TIGHT_SECONDS: f32 = 0.35;
const TIGHT_MISS: f32 = 45.0;
const TIGHT_BACK: f32 = 0.85;
const TIGHT_HOLD: f64 = 1.0;
/// v1.38.94 (01/01 21:03 log, battle 3: the turn braked A2 from 217 to 85 u/s, the next missile, 2.5 s behind, hit it):
/// not with another missile this soon (s), nor against the ship's own speed (cosine; his turn: -0.09, that one: -0.19
/// then -0.63).
const TIGHT_OTHER: f32 = 3.5;
const TIGHT_BRAKE: f32 = -0.15;
const TIGHT_FOE: f32 = 250.0;

/// Per ship: missile, start, course.
static TIGHTS: Mutex<Option<HashMap<usize, (usize, f64, f32, f32)>>> = Mutex::new(None);

/// The course once the missile (`r` from it to the ship, velocity `m`) can no longer hit the ship (velocity `v`).
fn tight_turn(r: (f32, f32), m: (f32, f32), v: (f32, f32), radius: f32) -> Option<(f32, f32)> {
    let w = (m.0 - v.0, m.1 - v.1);
    let (w2, speed) = (w.0 * w.0 + w.1 * w.1, m.0.hypot(m.1));
    if !(w2 > 1.0 && speed > 50.0 && r.0.is_finite() && r.1.is_finite()) {
        return None;
    }
    let t = (r.0 * w.0 + r.1 * w.1) / w2;
    let (mx, my) = (r.0 - w.0 * t, r.1 - w.1 * t);
    if !(t > 0.0 && t <= TIGHT_SECONDS && mx.hypot(my) >= radius + TIGHT_MISS) {
        return None;
    }
    let (bx, by) = (-m.0 / speed, -m.1 / speed);
    // the side the ship passes on
    let side = if mx * -by + my * bx >= 0.0 { 1.0 } else { -1.0 };
    let k = (1.0 - TIGHT_BACK * TIGHT_BACK).sqrt() * side;
    let (x, y) = (bx * TIGHT_BACK - by * k, by * TIGHT_BACK + bx * k);
    (x * v.0 + y * v.1 >= TIGHT_BRAKE * v.0.hypot(v.1)).then_some((x, y))
}

/// After the other rules against locked missiles, before the guards.
pub(super) unsafe fn rule_tight_turn(ctx: &mut Steer) {
    ctx.tight = false;
    let n = ctx.nx.hypot(ctx.ny);
    if ctx.leaving || !ctx.dodges || !(n.is_finite() && n > 1.0e-3) {
        return;
    }
    let (ship, now, s) = (ctx.creature, read::<f64>(CLOCK), (ctx.sx, ctx.sy));
    let Ok(mut g) = TIGHTS.try_lock() else { return };
    let m = g.get_or_insert_with(HashMap::new);
    if m.len() > 64 {
        m.retain(|_, e| (now - e.1).abs() < 10.0);
    }
    let held = m.get(&ship).copied().filter(|e| now >= e.1 && now - e.1 < TIGHT_HOLD);
    let body = held.map(|e| e.0).or(ctx.msoon.map(|q| q.0));
    let other = ctx.chasing.iter().zip(&ctx.chasing_bodies).any(|(c, &b)| c.0 < TIGHT_OTHER && Some(b) != body);
    let free = |x: f32, y: f32| {
        !volley_blocked(s.0, s.1, ctx.vel_y, x, y)
            && !ctx.enemy_pos.iter().any(|e| {
                let (ex, ey) = (e.0 - s.0, e.1 - s.1);
                let d = ex.hypot(ey);
                d < TIGHT_FOE && ex * x + ey * y > 0.7 * d
            })
    };
    let fresh = || {
        let (b, mx, my, mvx, mvy, _) = ctx.msoon?;
        let (x, y) = tight_turn((s.0 - mx, s.1 - my), (mvx, mvy), (ctx.vel_x, ctx.vel_y), ctx.radius)?;
        Some((b, now, x, y))
    };
    let Some(e) = held.or_else(fresh).filter(|e| !other && free(e.2, e.3)) else { return };
    m.insert(ship, e);
    if held.is_none() && DEBUG_LOG.load(Ordering::Relaxed) {
        log::info!("hf_elite_pilots: TIGHT {ship:#x} t {now:.2} | missile {:#x} about to pass | v {:+.0} {:+.0} | course {:+.2} {:+.2}", e.0, ctx.vel_x, ctx.vel_y, e.2, e.3);
    }
    (ctx.nx, ctx.ny) = (e.2 * n, e.3 * n);
    ctx.tight = true;
    ctx.ctrace.push(("tight", ctx.nx, ctx.ny));
}

/// v1.38.93: the side OWNM took, kept until the launch is over (20:39 log, t 439.8-440.2: the target dead ahead, the side
/// changed at every tick). Per ship: side, last tick.
static OWNM_SIDES: Mutex<Option<HashMap<usize, (f32, f64)>>> = Mutex::new(None);

fn ownm_side(ship: usize, now: f64, fresh: f32) -> f32 {
    let Ok(mut g) = OWNM_SIDES.try_lock() else { return fresh };
    let m = g.get_or_insert_with(HashMap::new);
    if m.len() > 64 {
        m.retain(|_, e| (now - e.1).abs() < 10.0);
    }
    let side = m.get(&ship).filter(|e| now >= e.1 && now - e.1 < 0.5).map_or(fresh, |e| e.0);
    m.insert(ship, (side, now));
    side
}

pub(super) unsafe fn rule_cross(ctx: &mut Steer) {
    // 44d. v1.38.41, CROSS (see CROSS_SECONDS_MAX)
    let creature = ctx.creature;
    let (sx, sy) = (ctx.sx, ctx.sy);
    let (vx, vy) = (ctx.vel_x, ctx.vel_y);
    let now = read::<f64>(CLOCK);
    ctx.cross = false;
    if !MISSILE_CROSS.load(Ordering::Relaxed) || !ctx.dodges || ctx.leaving || ctx.mjink || ctx.upturn || ctx.flee {
        return;
    }
    let mut held = None;
    if let Ok(mut g) = CROSSES.try_lock() {
        let m = g.get_or_insert_with(HashMap::new);
        if m.len() > 64 {
            m.retain(|_, e| (now - e.0).abs() < 10.0);
        }
        held = m.get(&creature).copied().filter(|e| now < e.0 && e.0 - now < 3.0);
    }
    if held.is_none() && vx.is_finite() && vy.is_finite() {
        if let Some((body, mx_, my_, mvx_, mvy_, mt)) = ctx.msoon {
            let (dx, dy) = (sx - mx_, sy - my_);
            let d = dx.hypot(dy);
            // the missile seen from the ship: its closest pass when both go on straight
            let (rvx, rvy) = (mvx_ - vx, mvy_ - vy);
            let rr = rvx * rvx + rvy * rvy;
            if d.is_finite() && d > 1.0 && rr.is_finite() && rr > 1.0 && mt.is_finite() {
                let t = (dx * rvx + dy * rvy) / rr;
                let miss = (rvx * t - dx).hypot(rvy * t - dy);
                let (ux, uy) = (dx / d, dy / d);
                let slide = vx * -uy + vy * ux;
                if (CROSS_SECONDS_MIN..=CROSS_SECONDS_MAX).contains(&t) && miss < CROSS_MISS && slide.abs() >= CROSS_ACROSS_MIN {
                    let side = if slide >= 0.0 { 1.0 } else { -1.0 };
                    let (px, py) = (-uy * side, ux * side);
                    let at_edge = |x: f32, y: f32| {
                        (x > 0.3 && sx > ARENA_X - DODGE_WALL_MIN)
                            || (x < -0.3 && sx < -ARENA_X + DODGE_WALL_MIN)
                            || (y > 0.3 && down_blocked(sy, vy))
                            || (y < -0.3 && ctx.ly < DODGE_HIGH_Y)
                    };
                    let foe_on = |x: f32, y: f32| {
                        ctx.enemy_pos.iter().any(|&(ex, ey)| {
                            let e = (ex - sx).hypot(ey - sy);
                            e.is_finite()
                                && (1..=8).any(|i| {
                                    let s = (t + CROSS_FOE_AFTER) * i as f32 / 8.0;
                                    let a = 0.5 * MBEAM_TURN_DECEL * s * s;
                                    let p = (ex - (sx + vx * s + x * a)).hypot(ey - (sy + vy * s + y * a));
                                    p < CROSS_FOE_CLEAR && p < e
                                })
                        })
                    };
                    let blocked = |x: f32, y: f32| at_edge(x, y) || foe_on(x, y);
                    let turn = against(ctx.one_side, (px, py));
                    // v1.38.72: an edge that way, too late to turn: on along it (see edge_way)
                    let along = if !turn && at_edge(px, py) && too_late_to_turn(t, slide) {
                        edge_way(t, (sx, sy), (vx, vy), (px, py)).filter(|&(x, y)| !foe_on(x, y))
                    } else {
                        None
                    };
                    let way = if turn && !blocked(-px, -py) {
                        Some((-px, -py, "braking, one side"))
                    } else if !blocked(px, py) {
                        Some((px, py, "faster"))
                    } else if let Some((x, y)) = along {
                        Some((x, y, "faster, on near the edge"))
                    } else if !blocked(-px, -py) {
                        Some((-px, -py, "braking, that way is blocked"))
                    } else {
                        None
                    };
                    if let Some((cx, cy, how)) = way {
                        let until = now + t as f64 + CROSS_HOLD_AFTER;
                        let boosted = boost::tap_from(creature, now, until - now, SALVO_BOOST_MAX_START);
                        if boosted {
                            boost::allow_overdrive(creature, now, until - now, SALVO_BOOST_MAX_START + 20.0);
                        }
                        if let Ok(mut g) = CROSSES.try_lock() {
                            g.get_or_insert_with(HashMap::new).insert(creature, (until, cx, cy, body));
                        }
                        held = Some((until, cx, cy, body));
                        if DEBUG_LOG.load(Ordering::Relaxed) {
                            log::info!(
                                "hf_elite_pilots: CROSS {creature:#x} t {now:.2} | missile in {t:.2} s at {d:.0} u, the two paths pass {miss:.0} u apart | across {:.0} u/s, {how} | course {cx:+.2} {cy:+.2} | boost {}",
                                slide.abs(),
                                if boosted { "yes" } else { "no" }
                            );
                        }
                    }
                }
            }
        }
    }
    if let Some((until, cx, cy, body)) = held {
        let n = ctx.nx.hypot(ctx.ny);
        let n = if n.is_finite() && n > 1.0e-3 { n } else { 1.0 };
        ctx.nx = cx * n;
        ctx.ny = cy * n;
        boost::full_power(creature, now, (until - now).clamp(0.05, 0.2));
        ctx.cross = true;
        // the beam goes on the same way, and its hold on the old line ends
        if let Some((_, mx_, my_, _, _, _)) = ctx.msoon.filter(|s| s.0 == body) {
            let side = if cy * (sx - mx_) - cx * (sy - my_) >= 0.0 { 1.0 } else { -1.0 }; // on MBEAM's perp(1) = (-uy, ux)
            if let Ok(mut g) = MBEAM_SIDES.try_lock() {
                g.get_or_insert_with(HashMap::new).insert(creature, (body, side, now, cx, cy));
            }
        }
        if let Ok(mut g) = MBEAM_HOLDS.try_lock() {
            g.get_or_insert_with(HashMap::new).remove(&creature);
        }
    }
    ctx.ctrace.push(("cross", ctx.nx, ctx.ny));
}

pub(super) unsafe fn rule_missile_guard(ctx: &mut Steer) {
    let sx = ctx.sx;
    let sy = ctx.sy;
    let mut msoon = ctx.msoon;
    let gx = ctx.gx_2;
    let gy = ctx.gy_2;
    let mut ctrace = std::mem::take(&mut ctx.ctrace);
    let mut ny = ctx.ny;
    let mut nx = ctx.nx;
    // 45. v1.14.1, missile guard (see MISSILE_GUARD_SECONDS): the course never points at a missile about to arrive.
    let mut mguard = false;
    if let Some((_, mx_, my_, _, _, mt)) = msoon {
        let (tx, ty) = (mx_ - sx, my_ - sy);
        let d = tx.hypot(ty);
        let n = nx.hypot(ny);
        if mt.is_finite() && mt < MISSILE_GUARD_SECONDS && d.is_finite() && d > 1.0 && n.is_finite() && n > 1.0e-3 {
            let (ux, uy) = (tx / d, ty / d);
            let (cx, cy) = (nx / n, ny / n);
            let cos = cx * ux + cy * uy;
            let edge = MISSILE_GUARD_DEG.to_radians();
            if cos > edge.cos() {
                // the side the course already leans to (left or right of the missile direction); dead ahead: right
                let side = if cx * uy - cy * ux > 0.0 { 1.0 } else { -1.0 };
                let (c, sn) = (edge.cos(), edge.sin() * side);
                // the missile direction turned by +-MISSILE_GUARD_DEG
                let (gx, gy) = (ux * c + uy * sn, -ux * sn + uy * c);
                nx = gx * n;
                ny = gy * n;
                mguard = true;
            }
        }
    }
    ctrace.push(("mguard", nx, ny));
    ctx.msoon = msoon;
    ctx.ctrace = ctrace;
    ctx.ny = ny;
    ctx.nx = nx;
    ctx.mguard = mguard;
}

/// The level course (same length) of a ship over a missile's path: its own way along x, else the way it moves, never
/// toward a side edge without room. `None` when the course does not go down and the ship does not sink.
fn level_course(nx: f32, ny: f32, sx: f32, vx: f32, vy: f32) -> Option<(f32, f32)> {
    let n = nx.hypot(ny);
    let sinking = vy > STRAY_LEVEL_SINK;
    if !(n.is_finite() && n > 1.0e-3) || !(ny > 0.0 || sinking) {
        return None;
    }
    let mut dir = if nx.abs() > 0.3 * n {
        nx.signum()
    } else if vx.abs() > 20.0 {
        vx.signum()
    } else {
        -sx.signum()
    };
    if ARENA_X - sx * dir < DODGE_WALL_MIN {
        dir = -dir;
    }
    let up = if sinking { STRAY_LEVEL_LIFT } else { 0.0 };
    let d = 1.0f32.hypot(up);
    Some((dir / d * n, -up / d * n))
}

pub(super) unsafe fn rule_stray_level(ctx: &mut Steer) {
    // 51b. v1.38.47, STRAYLVL (see STRAY_UNDER_UP): high up, no dive across a missile passing under the ship.
    let mut stray_level = false;
    let locked_soon = ctx.msoon.is_some_and(|m| m.5 < STRAY_LEVEL_LOCKED);
    if ctx.stray_under && ctx.ly < CEILING_Y && !ctx.leaving && !locked_soon {
        if let Some((x, y)) = level_course(ctx.nx, ctx.ny, ctx.sx, ctx.vel_x, ctx.vel_y) {
            (ctx.nx, ctx.ny) = (x, y);
            stray_level = true;
        }
    }
    ctx.ctrace.push(("straylvl", ctx.nx, ctx.ny));
    ctx.stray_level = stray_level;
}

pub(super) unsafe fn rule_own_missile_guard(ctx: &mut Steer) {
    let creature = ctx.creature;
    let sx = ctx.sx;
    let sy = ctx.sy;
    let mut ctrace = std::mem::take(&mut ctx.ctrace);
    let mut ny = ctx.ny;
    let mut nx = ctx.nx;
    // 51. v1.21.5, own missile guard (Stereosourcil: "le plus important c'est que l'allié n'aille pas dans la direction de son
    // propre missile pendant un court moment, en direction de l'ennemi que son missile a verrouillé"; 19:44 log: an
    // ally lost 19 % 1.3 s after a launch, no enemy missile or shell near): for OWN_MISSILE_SECONDS after its launch,
    // the course stays OWN_MISSILE_DEG away from the direction of the launch's target. Before the ground guard only.
    let mut ownm = false;
    if let Some(target) = missiles::recent_launch(creature, read::<f64>(CLOCK), OWN_MISSILE_SECONDS) {
        let t = if live_ship(target) {
            target
        } else if plausible(target) {
            read::<usize>(target + OFF_NODE_OWNER)
        } else {
            0
        };
        if live_ship(t) {
            let (tx, ty) = (read::<f32>(t + OFF_POS_X) - sx, read::<f32>(t + OFF_POS_Y) - sy);
            let d = tx.hypot(ty);
            let n = nx.hypot(ny);
            if d.is_finite() && d > 1.0 && n.is_finite() && n > 1.0e-3 {
                let (ux, uy) = (tx / d, ty / d);
                let (cx, cy) = (nx / n, ny / n);
                let edge = OWN_MISSILE_DEG.to_radians();
                if cx * ux + cy * uy > edge.cos() {
                    // the side the course already leans to; dead ahead: right
                    let side = ownm_side(creature, read::<f64>(CLOCK), if cx * uy - cy * ux > 0.0 { 1.0 } else { -1.0 });
                    let (c, sn) = (edge.cos(), edge.sin() * side);
                    nx = (ux * c + uy * sn) * n;
                    ny = (-ux * sn + uy * c) * n;
                    ownm = true;
                }
            }
        }
    }
    ctrace.push(("ownm", nx, ny));
    ctx.ctrace = ctrace;
    ctx.ny = ny;
    ctx.nx = nx;
    ctx.ownm = ownm;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 01/01 10:35 log, A1: missile at 1.56 s crossed at 119 u/s.
    #[test]
    fn locked_engines_call_for_flares() {
        assert!(flare_dodgeable(false, 119.0, 100.0, f32::INFINITY));
        assert!(!flare_dodgeable(true, 119.0, 100.0, f32::INFINITY));
        // free engines: as before
        assert!(!flare_dodgeable(false, 90.0, 100.0, f32::INFINITY));
        assert!(!flare_dodgeable(false, 119.0, 100.0, 0.5));
        assert_eq!(flare_last(false), FLARE_LATE_SECONDS);
        // a missile seen at 1.4 s still gets its flares, one at 1.0 s does not
        assert!(1.4 >= flare_last(true) && 1.0 < flare_last(true));
    }

    /// 27/12 11:47 log, A1 over an ally's missile: course -0.46 +0.89 at y -1917, then the fall already started.
    #[test]
    fn stray_side_replaces_the_held_one_only_with_the_slide() {
        // 13:19 log: sliding down at 84 u/s, the side for the straight missile is right and down
        assert!(stray_frees_hold(true, (23.0, 79.0), (0.90, 0.44)));
        // that side against the slide: the held one stays, no turn back
        assert!(!stray_frees_hold(true, (23.0, 79.0), (-0.90, -0.44)));
        // the missile still follows the ship
        assert!(!stray_frees_hold(false, (23.0, 79.0), (0.90, 0.44)));
        assert!(!stray_frees_hold(true, (f32::NAN, 79.0), (0.90, 0.44)));
    }

    #[test]
    fn a_tight_turn_once_the_missile_passes() {
        // 01/01 20:39 log, t 426.54: his course 0.85 -0.53
        let (x, y) = tight_turn((-87.0, -50.0), (-258.0, -1.0), (-97.0, -127.0), 37.0).unwrap();
        assert!(x * 0.848 + y * -0.53 > 0.99, "{x} {y}");
        // half a second before: still too early; a missile on its way to the hull: never
        assert!(tight_turn((-167.0, 26.0), (-269.0, 81.0), (-84.0, -85.0), 37.0).is_none());
        assert!(tight_turn((-60.0, 0.0), (-260.0, 0.0), (0.0, -20.0), 37.0).is_none());
        // already past
        assert!(tight_turn((60.0, -100.0), (-260.0, 0.0), (0.0, -100.0), 37.0).is_none());
    }

    #[test]
    fn a_missile_launched_close_by() {
        // 01/01 21:03 log, t 106.38: side -0.11 -0.99, the missile on the left; his course 0.56 -0.83
        let (x, y) = lean_away((-0.11, -0.99), (0.99, -0.11));
        assert!(x * 0.563 + y * -0.827 > 0.99, "{x} {y}");
        let see = |now: f64, t: f32, b: usize| note_seen(0xe1, now, [(t, b)].into_iter());
        see(10.0, 1.45, 7);
        assert_eq!(close_launch(0xe1, 7), Some(false));
        set_leaning(0xe1, 7, true);
        see(10.5, 1.8, 7);
        assert_eq!(close_launch(0xe1, 7), Some(true));
        // seen from far: never, even once it is near
        see(11.0, 3.0, 8);
        see(11.9, 1.0, 8);
        assert_eq!(close_launch(0xe1, 8), None);
        // unseen for a while: a new one
        see(13.5, 3.0, 7);
        assert_eq!(close_launch(0xe1, 7), None);
    }

    #[test]
    fn no_tight_turn_against_its_own_speed() {
        // 01/01 21:03 log, t 109.7: climbing at 172 u/s, the missile beside it on the same way
        assert!(tight_turn((-75.0, -5.0), (-57.0, -224.0), (-82.0, -151.0), 10.0).is_none());
        // the same missile geometry, the ship still: the turn is there
        assert!(tight_turn((-87.0, -50.0), (-258.0, -1.0), (0.0, -127.0), 37.0).is_some());
        // and with the ship running the missile's way: it would only brake
        assert!(tight_turn((-87.0, -50.0), (-258.0, -1.0), (-120.0, -40.0), 10.0).is_none());
    }

    #[test]
    fn one_side_for_its_own_missile() {
        assert_eq!(ownm_side(0xd1, 10.0, 1.0), 1.0);
        assert_eq!(ownm_side(0xd1, 10.02, -1.0), 1.0);
        assert_eq!(ownm_side(0xd1, 12.0, -1.0), -1.0);
    }

    #[test]
    fn no_dive_over_a_passing_missile() {
        let (x, y) = level_course(-0.46, 0.89, 431.0, -108.0, -1.0).unwrap();
        assert!(x < -0.9 && y == 0.0);
        let (x, y) = level_course(-0.54, 0.84, 313.0, -116.0, 79.0).unwrap();
        assert!(x < -0.8 && y < -0.3);
        // already level or climbing: left alone
        assert!(level_course(-1.0, -0.1, 431.0, -108.0, -1.0).is_none());
        // no run into the side edge
        assert!(level_course(0.9, 0.4, 1400.0, 50.0, 0.0).unwrap().0 < 0.0);
        assert!(level_course(-0.9, 0.4, -1400.0, -50.0, 0.0).unwrap().0 > 0.0);
    }

    #[test]
    fn a_shot_dodged_up_turns_the_dip_up() {
        // A2, 30/12 21:46 log, t 155.84: push -0.30 -0.95, missile in 2.9 s
        assert!(shot_turns_up(-0.95, 2.9));
        // a shot dodged down or level: the dip is dropped, as before
        assert!(!shot_turns_up(0.95, 2.9) && !shot_turns_up(-0.2, 2.9));
        // the missile is still far, or unknown
        assert!(!shot_turns_up(-0.95, 4.5) && !shot_turns_up(-0.95, f32::NAN) && !shot_turns_up(f32::NAN, 2.9));
    }

    #[test]
    fn missile_rules_keep_one_side() {
        // 30/12 19:30 log, t 115.68-116.42: MBEAM's way, then what SALVO, CROSS and MJINK chose
        let beam = Some((-0.38, -0.93));
        assert!(against(beam, (0.23, 0.97)));
        assert!(!against(beam, (-0.36, -0.93)));
        assert!(against(beam, (0.29, 0.96)));
        // no missile locked near: every rule is free
        assert!(!against(None, (0.29, 0.96)));
    }
}
