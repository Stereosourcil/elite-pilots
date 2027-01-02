//! How the course is flown: smoothing, unstuck, keep moving, stock course, momentum, approach, crowd boost, sprint, fast thrust.
//! Split out of lib.rs (v1.38.0): each function is one numbered rule of the steering tick, run in order by
//! steer::artillery_steer; what a rule leaves for the later ones is kept in `Steer`.

#![allow(unused_mut, unused_variables, unused_assignments)]

use super::*;

/// v0.95 (more boost; the enemy gun aim breaks above ~225 u/s: the player took 10.5-11.7 %/min under shells below
/// 225 u/s, 2.2 at 225-260, 0 above): under fire (aimed at or shells coming), going the way the course leads and below
/// FAST_BOOST_MAX_SPEED, boost along (was only aimed at by three or more), never toward the enemy group (log: FBOOST).
pub(crate) const FAST_BOOST_MAX_SPEED: f32 = 260.0;
/// Boost when a locked missile's urgency (0 at 2 s from impact, 1 at impact) or a shell's threat (1 = dead centre,
/// right now) is above these.
pub(crate) const BOOST_MISSILE_URGENCY: f32 = 0.25; // v0.55: was 0.4 (1.2 s); a chasing missile held at 1.2 s
/// v1.14.2 (Stereosourcil, same log, A1 +99.5 s: "plus de vitesse l'aurait sauvé"): a sprint for a shot is no longer cut for
/// a course toward the enemy group unless an enemy lies within SPRINT_FOE_AHEAD_DISTANCE ahead (within ~60 degrees of
/// the course). 51 of 91 sprints were cut there, 13 only by heat; allies' top speeds 162 u/s (p90), player 217.
pub(crate) const SPRINT_FOE_AHEAD_DISTANCE: f32 = 450.0;
pub(crate) const SPRINT_FOE_AHEAD_COS: f32 = 0.5;
/// v0.71: momentum never leads toward the enemy group (cosine above this) nor within this distance of an enemy, and
/// in the last second it only stands when it already crosses the missile's path at this sine (60 degrees) or more.
pub(crate) const ELAN_FOES_COS: f32 = 0.3;
pub(crate) const ELAN_ENEMY_DISTANCE: f32 = 800.0;
pub(crate) const ELAN_BREAK_CROSS: f32 = 0.87;
/// Turn, don't brake (v0.69): under fire and faster than ELAN_SPEED, a course more than ~120 degrees from the motion
/// (cosine below TURN_COS) is turned to 90 degrees from it, on the side asked for: a heavy ship reversing stands
/// still for about 2 s (39 % of the hits came in the 3 s after such a reversal, against 23 % of the time otherwise).
pub(crate) const TURN_COS: f32 = -0.5;
/// Keep moving (v0.69): a ship already sliding faster than this across the line to the enemy keeps that side.
pub(crate) const MOVE_KEEP_SIDE_SPEED: f32 = 20.0;
pub(crate) const KEEP_MOVING_FIRE_SPEED: f32 = 220.0; // v0.78: was 140; v1.20.1 tuning: was 120; v1.20.3: was 170; v1.20.4 tried 270 (worse)
/// v0.82: keep-moving speed with three shooters or more.
pub(crate) const KEEP_MOVING_CROWD_SPEED: f32 = 240.0; // v1.20.1 tuning: was 140; v1.20.3: was 190; v1.20.4 tried 290 (worse)
/// v0.90: momentum (ELAN, v0.69) is off: 12 times in 9 logs, and the missile lock (LOCK) now holds the course.
pub(crate) const ELAN_ENABLED: bool = false;
/// v1.27.8 (log only): SPRINTNO while a locked missile is due within this long, at most one line per ship per
/// SPRINTNO_SECONDS of game time.
pub(crate) const SPRINTNO_HORIZON: f32 = 3.0;
pub(crate) const SPRINTNO_SECONDS: f64 = 0.25;
pub(crate) static SPRINTNO_LAST: Mutex<Option<HashMap<usize, f64>>> = Mutex::new(None);
/// v0.97 (19 logs, under fire at 80 u/s or more, out of the shell swerve: a course more than 90 degrees off the motion lost
/// 36 u/s in 2 s and left the ship under 80 u/s 43 % of the time, against +1 u/s and 11 % within 30 degrees; slow under
/// shells the allies took 36.6 %/min, ~20 between 80 and 200 u/s, the player 15.5 overall and turning 15 deg/s against 22):
/// aimed at or with shells coming, the course stays within 60 degrees of the motion (TURN_MISSILE_COS), as with a missile
/// locked; the swerve's own heading, a decided brake, the last-second break and a wall without room are left alone.
pub(crate) const TURN_FIRE_ENABLED: bool = true;
/// v1.14.5 (correction +67.8 s, "il aurait dû partir plus tôt vers le bas": the 60-degree turn limit under fire,
/// TURNF, turned ANTI's way down into a climb for 1.3 s; hit, fire, retreat): a shot due within this many seconds
/// frees ANTI's side from the turn limit.
pub(crate) const ANTI_TURN_FREE_SECONDS: f32 = 1.25;
/// v0.89, from the player (he opens high and crosses flat at 200-250 u/s, more than 1300 units out): aimed at by
/// APPROACH_AIMED or more within APPROACH_DISTANCE of the enemy group, a course aimed at the group (cosine above
/// APPROACH_COS) is turned to APPROACH_TURN_COS from it (60 degrees), on the side it already slides to.
pub(crate) const APPROACH_AIMED: u32 = 2;
pub(crate) const APPROACH_DISTANCE: f32 = 1600.0;
pub(crate) const APPROACH_COS: f32 = 0.8;
pub(crate) const APPROACH_TURN_COS: f32 = 0.5;
/// v1.4, sprint: room wanted along the course, at least this many seconds at the ship's speed (or at least
/// SPRINT_ROOM_MIN_SPEED) plus 150, and never under BEAM_MIN_ROOM.
pub(crate) const SPRINT_ROOM_SECONDS: f32 = 1.2;
pub(crate) const SPRINT_ROOM_MIN_SPEED: f32 = 100.0;
/// v1.38.71: a locked missile this close (s) when an edge cuts the sprint: the speed is kept (see rule_sprint).
const HOLD_SPEED_SECONDS: f32 = 2.0;
/// v1.4.1, sprint: a course this close to the enemy group's direction never starts one (cos, ~41 degrees) and cuts one
/// under way (~32 degrees); v1.4 used BEAM_FOES_COS (72 degrees).
pub(crate) const SPRINT_FOES_START_COS: f32 = 0.75;
pub(crate) const SPRINT_FOES_CUT_COS: f32 = 0.85;
/// v1.38.14 (Stereosourcil, 20/12: the 12:51 log's A1 crossed a locked missile's line at 170 u/s on 0.08 thrust, its
/// sprint cut "foes" six times, and was hit; the player crosses accelerating, at full thrust and no boost): a missile
/// sprint whose course crosses the soonest locked missile's line (leaning at least CROSS_SPRINT_COS toward it) is no
/// longer cut for pointing at the enemy group, only with an enemy close ahead. No boost is added (kept for dodges).
pub(crate) const CROSS_SPRINT_COS: f32 = 0.5;
/// v1.16.3 (Stereosourcil, 01:08 log combat 4: A2 fell from 164 to 87 u/s turning 5 times in 1.3 s just as 22 shells and 3
/// missiles came, then hit engines locked it at 30-80 u/s for 9 s under 3 guns: "il doit pas attendre d'être touché
/// avant de prendre de la vitesse"): a sprint as soon as a missile is locked within THREAT_SPRINT_MISSILE_SECONDS or
/// THREAT_SPRINT_AIMED guns aim at the ship, started below THREAT_SPRINT_SPEED (kept while the threat lasts).
pub(crate) const THREAT_SPRINT_MISSILE_SECONDS: f32 = 4.0;
pub(crate) const THREAT_SPRINT_AIMED: u32 = 2; // v1.20.8 tried 3 (hit worse, failures 16 / 30)
/// v1.38.82 (Stereosourcil, 31/12: "parfois les alliés boost vraiment pour rien"; 27-31 % of the sprint time had nothing to
/// dodge): the guns count only when one of them fires within this long (s), and never toward a 180 mm enemy with
/// proximity shells nearer than its distance + THREAT_HEAVY_MARGIN (20:27 log, t 39-43: 190 u/s straight at one).
pub(crate) const THREAT_FIRE_SECONDS: f32 = 2.0;
pub(crate) const THREAT_HEAVY_MARGIN: f32 = 800.0;
pub(crate) const THREAT_HEAVY_COS: f32 = 0.3;
pub(crate) const THREAT_SPRINT_SPEED: f32 = 150.0; // v1.20.6 tried 200 (worse)
/// v1.16.3: during that sprint the course turns at most THREAT_TURN_DEG per THREAT_TURN_SECONDS from the last tick's
/// (MBEAM, the last-second break and the missile / gun / ground guards are not limited).
pub(crate) const THREAT_TURN_DEG: f32 = 60.0;
pub(crate) const THREAT_TURN_SECONDS: f32 = 0.5;
/// Per ship: (clock, final course x, y) of the last tick, for the threat-sprint turn limit.
/// v1.33.0 (CTRACE): each allied ship's last final course (clock, x, y), to log the stages of a sharp reversal.
pub(crate) static CTRACE_LAST: Mutex<Option<HashMap<usize, (f64, f32, f32)>>> = Mutex::new(None);
/// v1.33.0: a final course turned more than this (cosine) from the previous tick's is traced (CTRACE, debug_log).
pub(crate) const CTRACE_COS: f32 = -0.3;
pub(crate) static THREAT_COURSE: Mutex<Option<HashMap<usize, (f64, f32, f32)>>> = Mutex::new(None);
/// Keep moving (v0.65): within KEEP_MOVING_RANGE of an enemy, a ship slower than KEEP_MOVING_SPEED for
/// KEEP_MOVING_AFTER seconds slides sideways to the nearest enemy, switching sides every 2 to 3.5 s. Allies were
/// below 80 u/s a third of the time but in more than half of the seconds before a hit.
pub(crate) const KEEP_MOVING_SPEED: f32 = 200.0; // v1.20.4 tried 250 (worse); v1.20.3: was 150; v1.20.1 tuning (12:51 log: shells hit 27 % at 50-100 u/s, 21 % at 100-150, 16 % at 150-200): was 100
pub(crate) const KEEP_MOVING_AFTER: f64 = 1.0;
pub(crate) const KEEP_MOVING_RANGE: f32 = 2200.0;
pub(crate) const KEEP_MOVING_WEIGHT: f32 = 3.0; // v1.20.2 tried 5.0 (hit 21.9 %, worse than 20.5 %): back to 3.0 in 1.20.3; v1.20.7 tried 2.0 (worse)
pub(crate) const KEEP_MOVING_SHARE: f32 = 0.8;
pub(crate) static SLOW_SINCE: Mutex<Option<HashMap<usize, f64>>> = Mutex::new(None);

/// Unstuck (v0.63): falling back under fire, a ship slower than UNSTUCK_SPEED for UNSTUCK_AFTER seconds commits to
/// one escape direction for UNSTUCK_HOLD seconds. Shell dodges from every side cancelled each other and its flight:
/// an ally fell back at 20-40 u/s, 250 units from three enemies, and lost 28 % of its parts in 4 s.
pub(crate) const UNSTUCK_SPEED: f32 = 50.0;
pub(crate) const UNSTUCK_AFTER: f64 = 1.5;
pub(crate) const UNSTUCK_HOLD: f64 = 2.0;
/// While held, the push keeps at least this share of its strength along the escape direction...
pub(crate) const UNSTUCK_FORWARD: f32 = 0.8;
/// ...and at most this share sideways (dodges still shift it, they no longer reverse it).
pub(crate) const UNSTUCK_SIDE: f32 = 0.6;


pub(super) unsafe fn rule_smoothing(ctx: &mut Steer) {
    let mut missile_urgency = ctx.missile_urgency;
    let mut braking = ctx.braking;
    let mut accelerating = ctx.accelerating;
    let mut shell_threat = ctx.shell_threat;
    let anti = std::mem::take(&mut ctx.anti);
    // 19. Smoothing (v0.40): a heavy ship cannot follow a push that swings every frame; it only zig-zags. The push
    // turns toward its new value over about SMOOTH_SECONDS. Last-moment dodges (a missile about to hit, a shell
    // headed for the middle of the ship) are not delayed.
    let emergency = missile_urgency > BOOST_MISSILE_URGENCY
        || shell_threat > BOOST_SHELL_THREAT
        || braking
        || accelerating
        || anti.as_ref().is_some_and(|a| !a.soft);
    ctx.missile_urgency = missile_urgency;
    ctx.braking = braking;
    ctx.accelerating = accelerating;
    ctx.shell_threat = shell_threat;
    ctx.anti = anti;
    ctx.emergency = emergency;
}

pub(super) unsafe fn rule_unstuck(ctx: &mut Steer) {
    let creature = ctx.creature;
    let leaving = ctx.leaving;
    let sx = ctx.sx;
    let sy = ctx.sy;
    let retreat = ctx.retreat;
    let mut aimed_at = ctx.aimed_at;
    let mut soonest_missile = ctx.soonest_missile;
    let mut swerving = ctx.swerving;
    let mut shells_in = ctx.shells_in;
    let mut brake_hold = ctx.brake_hold;
    let foes_center = ctx.foes_center;
    let vel_y = ctx.vel_y;
    let vel_x = ctx.vel_x;
    let ly = ctx.ly;
    let now_clock = ctx.now_clock;
    let mut ky = ctx.ky_2;
    let mut kx = ctx.kx_2;
    let ox = ctx.ox_2;
    let oy = ctx.oy_2;
    let mut px = ctx.px;
    let mut py = ctx.py;
    // 25. Unstuck (v0.63): falling back under fire but barely moving = commit to one way out for a while.
    let mut unstuck = false;
    {
        let under_fire = shells_in > 0 || aimed_at > 0;
        let speed = vel_x.hypot(vel_y);
        if let Ok(mut g) = UNSTUCK.try_lock() {
            let m = g.get_or_insert_with(HashMap::new);
            if m.len() > 64 {
                m.retain(|_, v| (now_clock - v.1).abs() < 30.0 || (now_clock - v.0).abs() < 30.0);
            }
            if !retreat || leaving {
                m.remove(&creature);
            } else {
                let e = m.entry(creature).or_insert((f64::NAN, f64::NEG_INFINITY, 0.0, 0.0));
                if now_clock < e.1 {
                    unstuck = true;
                } else if under_fire && !brake_hold && !swerving && speed.is_finite() && speed < UNSTUCK_SPEED {
                    if !e.0.is_finite() || now_clock < e.0 {
                        e.0 = now_clock;
                    } else if now_clock - e.0 >= UNSTUCK_AFTER {
                        // the way out: toward the open space if there is one, else the flight, else away from the group
                        let (mut dx, mut dy) = if ox.hypot(oy) > 1.0e-3 {
                            (ox, oy)
                        } else if kx.hypot(ky) > 1.0e-3 {
                            (kx, ky)
                        } else if foes_center.0.is_finite() {
                            (sx - foes_center.0, sy - foes_center.1)
                        } else {
                            (0.0, 0.0)
                        };
                        // never into the ground, the ceiling or a side edge
                        if (dy > 0.0 && sy > GROUND_FLOOR_Y - SLIDE_ROOM) || (dy < 0.0 && ly < DODGE_HIGH_Y) {
                            dy = 0.0;
                        }
                        if (dx > 0.0 && sx > EDGE_X) || (dx < 0.0 && sx < -EDGE_X) {
                            dx = 0.0;
                        }
                        let n = dx.hypot(dy);
                        if n > 1.0e-3 {
                            *e = (f64::NAN, now_clock + UNSTUCK_HOLD, dx / n, dy / n);
                            unstuck = true;
                        }
                    }
                } else {
                    e.0 = f64::NAN;
                }
                if unstuck && !swerving {
                    let (dx, dy) = (e.2, e.3);
                    // only a missile about to hit comes first
                    if soonest_missile >= MISSILE_FLIGHT_SECONDS {
                        let mag = px.hypot(py);
                        if mag > 1.0e-3 {
                            let along = px * dx + py * dy;
                            let (mut lx, mut ly_) = (px - along * dx, py - along * dy);
                            let side = lx.hypot(ly_);
                            if side > mag * UNSTUCK_SIDE {
                                let k = mag * UNSTUCK_SIDE / side;
                                lx *= k;
                                ly_ *= k;
                            }
                            let forward = along.max(mag * UNSTUCK_FORWARD);
                            px = dx * forward + lx;
                            py = dy * forward + ly_;
                        }
                    } else {
                        unstuck = false;
                    }
                }
            }
        }
    }
    ctx.aimed_at = aimed_at;
    ctx.soonest_missile = soonest_missile;
    ctx.swerving = swerving;
    ctx.shells_in = shells_in;
    ctx.brake_hold = brake_hold;
    ctx.ky_2 = ky;
    ctx.kx_2 = kx;
    ctx.px = px;
    ctx.py = py;
    ctx.unstuck = unstuck;
}

pub(super) unsafe fn rule_keep_moving(ctx: &mut Steer) {
    let creature = ctx.creature;
    let leaving = ctx.leaving;
    let sy = ctx.sy;
    let sx = ctx.sx;
    let mut aimed_at = ctx.aimed_at;
    let mut nearest_enemy = ctx.nearest_enemy;
    let mut nearest_enemy_x = ctx.nearest_enemy_x;
    let mut nearest_enemy_y = ctx.nearest_enemy_y;
    let mut soonest_missile = ctx.soonest_missile;
    let mut shells_in = ctx.shells_in;
    let mut brake_hold = ctx.brake_hold;
    let missile_close = ctx.missile_close;
    let foes_center = ctx.foes_center;
    let vel_y = ctx.vel_y;
    let vel_x = ctx.vel_x;
    let ly = ctx.ly;
    let now_clock = ctx.now_clock;
    let mut px = ctx.px;
    let mut py = ctx.py;
    let mut unstuck = ctx.unstuck;
    // 27. Keep moving (v0.65): a slow ship within reach of an enemy is an easy target; slide sideways to it.
    let mut moving = false;
    let (mut mvx, mut mvy) = (0.0f32, 0.0f32);
    // v0.78: never against a shell dodge (at 0.8 x the whole push it cancelled the dodges: allies stood at 4-40 u/s
    // under 15 shells)
    // v0.82: nor with a locked missile under ELAN_MISSILE_SECONDS (it pushed two allies up against their flight at
    // 13-55 u/s while missiles came; the player holds one way then)
    if !leaving && !unstuck && !brake_hold && shells_in == 0 && !missile_close && soonest_missile >= MISSILE_FLIGHT_SECONDS && nearest_enemy < KEEP_MOVING_RANGE {
        let speed = vel_x.hypot(vel_y);
        if let Ok(mut g) = SLOW_SINCE.try_lock() {
            let m = g.get_or_insert_with(HashMap::new);
            if m.len() > 64 {
                m.retain(|_, t| (now_clock - *t).abs() < 30.0);
            }
            // v0.77: under fire it keeps a higher speed (the player flies at ~165 u/s when threatened)
            // v0.82: faster still with three shooters or more (the player then backs off at ~146 u/s)
            let wanted = if aimed_at >= 3 {
                KEEP_MOVING_CROWD_SPEED
            } else if aimed_at > 0 || shells_in > 0 {
                KEEP_MOVING_FIRE_SPEED
            } else {
                KEEP_MOVING_SPEED
            };
            if speed.is_finite() && speed < wanted {
                let since = *m.entry(creature).or_insert(now_clock);
                moving = now_clock >= since && now_clock - since >= KEEP_MOVING_AFTER;
                if now_clock < since {
                    m.insert(creature, now_clock);
                }
            } else {
                m.remove(&creature);
            }
        }
        if moving {
            let (dx, dy) = (nearest_enemy_x - sx, nearest_enemy_y - sy);
            let d = dx.hypot(dy);
            if d.is_finite() && d > 1.0 {
                // v0.69: the side it already slides to, if any (it swapped sides from one second to the next 136
                // times in 480, and stood still); the alternating side only when it is not sliding yet
                let slide = if vel_x.is_finite() && vel_y.is_finite() { (-dy * vel_x + dx * vel_y) / d } else { 0.0 };
                // v0.82: first the side the main push already goes to (never against the flight or the open space)
                let main = (-dy * px + dx * py) / d;
                let p_len = px.hypot(py);
                let sign = if p_len > 0.5 && main.abs() > 0.2 * p_len {
                    main.signum()
                } else if slide.abs() >= MOVE_KEEP_SIDE_SPEED {
                    slide.signum()
                } else {
                    // v1.8.0: the side going up (was the weave's random side)
                    if dx > 0.0 { -1.0 } else { 1.0 }
                };
                let bad = |x: f32, y: f32| {
                    (x > 0.3 && sx > ARENA_X - WALL_GUARD_MIN)
                        || (x < -0.3 && sx < -ARENA_X + WALL_GUARD_MIN)
                        || (y > 0.3 && sy > GROUND_FLOOR_Y - SLIDE_ROOM)
                        || (y < -0.3 && ly < HIGH_GUARD_Y)
                };
                let (mut ux, mut uy) = (-dy / d * sign, dx / d * sign);
                // v0.76: never the side leading to the enemy group (it slid an ally to 90 units of their x, above
                // them, and it lost 23 % at once), unless the other side is blocked
                let toward_group = foes_center.0.is_finite() && {
                    let (gx_, gy_) = (foes_center.0 - sx, foes_center.1 - sy);
                    let g = gx_.hypot(gy_);
                    g > 1.0 && (ux * gx_ + uy * gy_) / g > BEAM_FOES_COS
                };
                if bad(ux, uy) || (toward_group && !bad(-ux, -uy)) {
                    ux = -ux;
                    uy = -uy;
                }
                if bad(ux, uy) {
                    moving = false;
                } else {
                    let mag = KEEP_MOVING_WEIGHT.max(px.hypot(py) * KEEP_MOVING_SHARE);
                    mvx = ux * mag;
                    mvy = uy * mag;
                    px += mvx;
                    py += mvy;
                }
            } else {
                moving = false;
            }
        }
    }
    ctx.aimed_at = aimed_at;
    ctx.nearest_enemy = nearest_enemy;
    ctx.nearest_enemy_x = nearest_enemy_x;
    ctx.nearest_enemy_y = nearest_enemy_y;
    ctx.soonest_missile = soonest_missile;
    ctx.shells_in = shells_in;
    ctx.brake_hold = brake_hold;
    ctx.px = px;
    ctx.py = py;
    ctx.unstuck = unstuck;
    ctx.moving = moving;
    ctx.mvx = mvx;
    ctx.mvy = mvy;
}

pub(super) unsafe fn rule_stock_course(ctx: &mut Steer) -> bool {
    let creature = ctx.creature;
    let leaving = ctx.leaving;
    let sx = ctx.sx;
    let sy = ctx.sy;
    let hp = ctx.hp;
    let retreat = ctx.retreat;
    let mut reloading = ctx.reloading;
    let mut missiles_on_us = ctx.missiles_on_us;
    let mut soonest_missile = ctx.soonest_missile;
    let mut shells_in = ctx.shells_in;
    let foes_center = ctx.foes_center;
    let now_clock = ctx.now_clock;
    let high_share = ctx.high_share;
    let mut high_guarded = ctx.high_guarded;
    let mut px = ctx.px;
    let mut py = ctx.py;
    let mut ctrace = std::mem::take(&mut ctx.ctrace);
    let emergency = ctx.emergency_2;
    let side_dir = |hint: f32| -> f32 {
        let mut dir = if hint.abs() > 0.05 {
            hint.signum()
        } else if foes_center.0.is_finite() && (sx - foes_center.0).abs() > 50.0 {
            (sx - foes_center.0).signum()
        } else {
            -sx.signum()
        };
        let room = if dir > 0.0 { ARENA_X - sx } else { sx + ARENA_X };
        if room < SIDEWAYS_MIN_ROOM {
            dir = -dir;
        }
        dir
    };
    // 24. Weave (v0.58, v0.67, v0.89): removed in v1.8.0 (the course swung up and down at random every 1-3.5 s;
    // a timed answer to each shot replaces it, anticipate.rs).
    (px, py) = smooth_push(creature, now_clock, px, py, emergency);
    if px.hypot(py) < 1.0e-3 {
        record_stock(creature, hp, retreat, leaving, missiles_on_us, soonest_missile, shells_in, reloading);
        return false;
    }
    let (mut vx, mut vy) = (fload(&STEER[0]), fload(&STEER[1]));
    // The stock stand-off backs away from its target: with the enemies below, that is up (v0.53).
    if !leaving && high_share > 0.0 && vy < 0.0 && foes_center.1.is_finite() && foes_center.1 > sy {
        let lost = -vy * high_share;
        vy += lost;
        vx += side_dir(vx) * lost;
        high_guarded = true;
    }
    // The vector is normalized right after: only its direction counts, so the push is scaled to its length.
    let scale = vx.hypot(vy).max(1.0e-3);
    px *= scale;
    py *= scale;
    // v1.38.6, NOAPPROACH (see placement::RANGE_APPROACH_MARGIN): the game's own course loses its part toward the
    // nearest enemy (the length kept in `scale`, so the pushes weigh the same)
    let profile = sheet(ctx.profile);
    if !leaving && !retreat && profile.holds_range && ctx.own_reach_2 > 0.0 && ctx.nearest_enemy_x.is_finite() {
        let wanted = (profile.standoff)(ctx.own_reach_2, f32::NAN, ctx.care, false).unwrap_or(0.0);
        let (ex, ey) = (ctx.nearest_enemy_x - sx, ctx.nearest_enemy_y - sy);
        let d = ex.hypot(ey);
        if wanted.is_finite() && d > 1.0 && d < wanted + RANGE_APPROACH_MARGIN {
            let toward = (vx * ex + vy * ey) / d;
            if toward > 0.0 {
                vx -= ex / d * toward;
                vy -= ey / d * toward;
            }
        }
    }
    // v1.38.20, HEAVYHOLD (see placement::heavy_wanted): the same toward each 180 mm enemy, fading out from the held
    // distance to RANGE_APPROACH_MARGIN outside it, so the ally still closes in to fire
    if !leaving && !retreat && profile.goes_close {
        for &heavy::Heavy { x: hx, y: hy, wanted, .. } in &ctx.heavies {
            let (ex, ey) = (hx - sx, hy - sy);
            let d = ex.hypot(ey);
            if d.is_finite() && d > 1.0 && d < wanted + RANGE_APPROACH_MARGIN {
                let toward = (vx * ex + vy * ey) / d;
                if toward > 0.0 {
                    let share = (1.0 - (d - wanted) / RANGE_APPROACH_MARGIN).clamp(0.0, 1.0);
                    vx -= ex / d * toward * share;
                    vy -= ey / d * toward * share;
                }
            }
        }
    }
    // v1.38.43 (slow.rs): the same for a slow ally, toward each enemy
    if !leaving && !retreat && ctx.slow_hold > 0.0 {
        let hold = ctx.slow_hold;
        let now = read::<f64>(CLOCK);
        for (&e, &(ex, ey)) in ctx.enemy_ships.iter().zip(&ctx.enemy_pos) {
            if rearm::open(ctx.creature, e, now) {
                continue;
            }
            let wanted = if placement::drawn(ctx.decoy, (ex, ey)) { ctx.decoy_stop } else { hold };
            let (ex, ey) = (ex - sx, ey - sy);
            let d = ex.hypot(ey);
            if d.is_finite() && d > 1.0 && d < wanted + RANGE_APPROACH_MARGIN {
                let toward = (vx * ex + vy * ey) / d;
                if toward > 0.0 {
                    let share = (1.0 - (d - wanted) / RANGE_APPROACH_MARGIN).clamp(0.0, 1.0);
                    vx -= ex / d * toward * share;
                    vy -= ey / d * toward * share;
                }
            }
        }
    }
    let (mut nx, mut ny) = (vx + px, vy + py);
    ctrace.push(("stock", vx, vy));
    ctrace.push(("sum", nx, ny));
    ctx.reloading = reloading;
    ctx.missiles_on_us = missiles_on_us;
    ctx.soonest_missile = soonest_missile;
    ctx.shells_in = shells_in;
    ctx.high_guarded = high_guarded;
    ctx.px = px;
    ctx.py = py;
    ctx.ctrace = ctrace;
    ctx.vx = vx;
    ctx.vy = vy;
    ctx.scale = scale;
    ctx.nx = nx;
    ctx.ny = ny;
    true
}

pub(super) unsafe fn rule_momentum(ctx: &mut Steer) {
    let leaving = ctx.leaving;
    let sy = ctx.sy;
    let sx = ctx.sx;
    let mut aimed_at = ctx.aimed_at;
    let mut nearest_enemy = ctx.nearest_enemy;
    let mut missiles_tracking = ctx.missiles_tracking;
    let mut chase = ctx.chase;
    let mut chasing = std::mem::take(&mut ctx.chasing);
    let mut swerving = ctx.swerving;
    let mut shells_in = ctx.shells_in;
    let mut shell_threat = ctx.shell_threat;
    let mut brake_hold = ctx.brake_hold;
    let foes_center = ctx.foes_center;
    let dodges = ctx.dodges;
    let vel_y = ctx.vel_y;
    let vel_x = ctx.vel_x;
    let mut ctrace = std::mem::take(&mut ctx.ctrace);
    let anti = std::mem::take(&mut ctx.anti);
    let mut last_break = ctx.last_break;
    let mut ny = ctx.ny;
    let mut nx = ctx.nx;
    // 31. Momentum (v0.69) and 32. turn, don't brake (v0.69), on the final course (stock steering included).
    let mut elan = false;
    let mut turned = false;
    let mut turned_fire = false;
    let mut turn_freed = false;
    let anti_free = anti.as_ref().is_some_and(|a| !a.soft && a.shot.tau.is_finite() && a.shot.tau < ANTI_TURN_FREE_SECONDS);
    {
        let speed = vel_x.hypot(vel_y);
        let n = nx.hypot(ny);
        if dodges && !leaving && speed.is_finite() && speed >= ELAN_SPEED && n > 1.0e-3 && n.is_finite() {
            let (hx, hy) = (vel_x / speed, vel_y / speed);
            let cosv = (nx * hx + ny * hy) / n;
            let room_ahead = room_along(sx, sy, hx, hy) > speed * ELAN_ROOM_SECONDS + 150.0;
            // v0.71: across EVERY locked missile coming soon and toward none of them (with seven missiles, crossing
            // the soonest drove an ally into the others), never toward the enemy group nor close to an enemy (it
            // flew straight into the launchers, against its retreat), and in the last second only when it already
            // cuts the missile's path nearly square (else the break decides)
            let toward_foes = foes_center.0.is_finite() && {
                let (gx_, gy_) = (foes_center.0 - sx, foes_center.1 - sy);
                let g = gx_.hypot(gy_);
                g > 1.0 && (hx * gx_ + hy * gy_) / g > ELAN_FOES_COS
            };
            // v0.97: under fire, out of the shell swerve, the 60-degree limit too
            let fire_turn = TURN_FIRE_ENABLED && !swerving && (aimed_at > 0 || shells_in > 0);
            let tight = chase.is_some() || fire_turn;
            let turn_limit = if tight { TURN_MISSILE_COS } else { TURN_COS };
            let crossing_missile = !chasing.is_empty()
                && !toward_foes
                && !(nearest_enemy < ELAN_ENEMY_DISTANCE)
                && chasing.iter().all(|&(_, ux, uy, mx_, my_)| {
                    (hx * uy - hy * ux).abs() >= ELAN_CROSS && hx * (mx_ - sx) + hy * (my_ - sy) <= 0.0
                })
                && (!last_break
                    || chase.map_or(false, |(_, ux, uy)| (hx * uy - hy * ux).abs() >= ELAN_BREAK_CROSS));
            if ELAN_ENABLED && crossing_missile && cosv < 0.0 && room_ahead {
                // already crossing the missile's path fast: keep going
                (nx, ny) = (hx * n, hy * n);
                elan = true;
            } else if anti_free && cosv < turn_limit {
                // v1.14.5: a shot due soon, ANTI's side goes as asked (no 60-degree limit)
                turn_freed = true;
            } else if (aimed_at > 0 || shells_in > 0 || missiles_tracking > 0)
                && cosv < turn_limit
                // v0.93: with a missile locked, even a heavy salvo does not reverse the course (12 shells turned an
                // ally climbing at 224 u/s round; stopped dead, the missile hit it 2 s later)
                && (shell_threat <= BOOST_SHELL_THREAT || chase.is_some())
                && !last_break
                && !brake_hold
            {
                // a reversal becomes a 90-degree turn toward the side asked for
                let along = nx * hx + ny * hy;
                let (mut qx, mut qy) = (nx - along * hx, ny - along * hy);
                let q = qx.hypot(qy);
                if q < 1.0e-3 * n {
                    (qx, qy) = if room_along(sx, sy, -hy, hx) >= room_along(sx, sy, hy, -hx) { (-hy, hx) } else { (hy, -hx) };
                } else {
                    (qx, qy) = (qx / q, qy / q);
                }
                if room_along(sx, sy, qx, qy) >= BEAM_MIN_ROOM {
                    // v0.90b: with a missile locked, only as far as TURN_MISSILE_COS (60 degrees) off the motion
                    // v0.97: also under fire (fire_turn)
                    let c = if tight { TURN_MISSILE_COS } else { 0.0 };
                    let sn = (1.0 - c * c).max(0.0).sqrt();
                    (nx, ny) = ((hx * c + qx * sn) * n, (hy * c + qy * sn) * n);
                    turned = true;
                    turned_fire = fire_turn && chase.is_none();
                }
            }
        }
    }
    ctrace.push(("turn", nx, ny));
    ctx.aimed_at = aimed_at;
    ctx.nearest_enemy = nearest_enemy;
    ctx.missiles_tracking = missiles_tracking;
    ctx.chase = chase;
    ctx.chasing = chasing;
    ctx.swerving = swerving;
    ctx.shells_in = shells_in;
    ctx.shell_threat = shell_threat;
    ctx.brake_hold = brake_hold;
    ctx.ctrace = ctrace;
    ctx.anti = anti;
    ctx.last_break = last_break;
    ctx.ny = ny;
    ctx.nx = nx;
    ctx.elan = elan;
    ctx.turned = turned;
    ctx.turned_fire = turned_fire;
    ctx.turn_freed = turn_freed;
}

pub(super) unsafe fn rule_approach(ctx: &mut Steer) {
    let leaving = ctx.leaving;
    let sx = ctx.sx;
    let sy = ctx.sy;
    let mut aimed_at = ctx.aimed_at;
    let mut braking = ctx.braking;
    let mut accelerating = ctx.accelerating;
    let foes_center = ctx.foes_center;
    let vel_y = ctx.vel_y;
    let vel_x = ctx.vel_x;
    let mut ctrace = std::mem::take(&mut ctx.ctrace);
    let mut last_break = ctx.last_break;
    let mut ny = ctx.ny;
    let mut nx = ctx.nx;
    let mut elan = ctx.elan;
    // 34. Approach (v0.89): aimed at by two or more near the enemy group, never a course straight at it (two allies
    // dived 6-10 s at three shooters and lost a third of their parts to one shot): 60 degrees off it instead, on the
    // side the ship already slides to (or the roomier one).
    let mut approach = false;
    if !leaving && !last_break && !elan && !braking && !accelerating && aimed_at >= APPROACH_AIMED && foes_center.0.is_finite() {
        let (gx_, gy_) = (foes_center.0 - sx, foes_center.1 - sy);
        let g = gx_.hypot(gy_);
        let n = nx.hypot(ny);
        if g > 1.0 && g < APPROACH_DISTANCE && n.is_finite() && n > 1.0e-3 && (nx * gx_ + ny * gy_) / (n * g) > APPROACH_COS {
            let (ux, uy) = (gx_ / g, gy_ / g);
            let (qx, qy) = (-uy, ux);
            let slide = vel_x * qx + vel_y * qy;
            let first = if slide.is_finite() && slide.abs() >= MOVE_KEEP_SIDE_SPEED {
                slide.signum()
            } else if room_along(sx, sy, qx, qy) >= room_along(sx, sy, -qx, -qy) {
                1.0
            } else {
                -1.0
            };
            let sin = (1.0 - APPROACH_TURN_COS * APPROACH_TURN_COS).sqrt();
            let ok = |dx: f32, dy: f32| {
                room_along(sx, sy, dx, dy) >= BEAM_MIN_ROOM
                    && !(dy > 0.3 && sy > GROUND_FLOOR_Y - SLIDE_ROOM)
                    && !(dy < -0.3 && sy < HIGH_GUARD_Y)
            };
            for sign in [first, -first] {
                let (dx, dy) = (ux * APPROACH_TURN_COS + qx * sign * sin, uy * APPROACH_TURN_COS + qy * sign * sin);
                if ok(dx, dy) {
                    (nx, ny) = (dx * n, dy * n);
                    approach = true;
                    break;
                }
            }
        }
    }
    ctrace.push(("approach", nx, ny));
    ctx.aimed_at = aimed_at;
    ctx.braking = braking;
    ctx.accelerating = accelerating;
    ctx.ctrace = ctrace;
    ctx.last_break = last_break;
    ctx.ny = ny;
    ctx.nx = nx;
    ctx.elan = elan;
    ctx.approach = approach;
}

pub(super) unsafe fn rule_crowd_boost(ctx: &mut Steer) {
    let creature = ctx.creature;
    let leaving = ctx.leaving;
    let sx = ctx.sx;
    let sy = ctx.sy;
    let mut aimed_at = ctx.aimed_at;
    let mut enemy_ships = std::mem::take(&mut ctx.enemy_ships);
    let mut soonest_missile = ctx.soonest_missile;
    let mut shells_in = ctx.shells_in;
    let missile_close = ctx.missile_close;
    let foes_center = ctx.foes_center;
    let dodges = ctx.dodges;
    let vel_y = ctx.vel_y;
    let vel_x = ctx.vel_x;
    let now_clock = ctx.now_clock;
    let mut ctrace = std::mem::take(&mut ctx.ctrace);
    let anti = std::mem::take(&mut ctx.anti);
    let mut ny = ctx.ny;
    let mut nx = ctx.nx;
    // 33. Crowd boost (v0.88): aimed at by three or more and already going the way the course leads: boost along.
    // v0.95 (FAST_BOOST_MAX_SPEED): also aimed at by one or with shells coming, below FAST_BOOST_MAX_SPEED, never
    // toward the enemy group
    let mut crowd_boost = false;
    let fired_at = aimed_at >= 1 || shells_in > 0;
    // v1.4: with the sprint, only for a shot due or shells coming (78 % of the allies' boosts were outside the 0.3-1.2 s
    // before a shell arrived, 34 % of them these ones; their engines were at 300 degrees or more 21 % of the time under
    // fire, which refused the boost when a shot came)
    // v1.38.67: not for the 37 and 57 mm alone
    let shot_due = !sprint::enabled() || anti.as_ref().is_some_and(|a| !a.soft && a.boost) || shells_in > 0;
    if dodges && !leaving && shot_due && (aimed_at >= CROWD_BOOST_AIMED || fired_at) && !missile_close && soonest_missile > CROWD_BOOST_MISSILE_GAP {
        let speed = vel_x.hypot(vel_y);
        let n = nx.hypot(ny);
        if speed.is_finite() && speed >= CROWD_BOOST_SPEED && speed < FAST_BOOST_MAX_SPEED && n.is_finite() && n > 1.0e-3 {
            let (hx, hy) = (vel_x / speed, vel_y / speed);
            let into_group = foes_center.0.is_finite() && {
                let (gx_, gy_) = (foes_center.0 - sx, foes_center.1 - sy);
                let g = gx_.hypot(gy_);
                g > 1.0 && (hx * gx_ + hy * gy_) / g > BEAM_FOES_COS
            };
            if !into_group && (nx * hx + ny * hy) / n >= CROWD_BOOST_COS && room_along(sx, sy, hx, hy) > speed * ELAN_ROOM_SECONDS + 150.0 {
                crowd_boost = boost::request(creature, now_clock) || boost::active(creature, now_clock);
            }
        }
    }
    // v1.25.2: enemy firing rhythm, log only (see GunWatch)
    if DEBUG_LOG.load(Ordering::Relaxed) {
        watch_enemy_guns(&enemy_ships, now_clock as f64);
    }
    ctrace.push(("crowd", nx, ny));
    ctx.aimed_at = aimed_at;
    ctx.enemy_ships = enemy_ships;
    ctx.soonest_missile = soonest_missile;
    ctx.shells_in = shells_in;
    ctx.ctrace = ctrace;
    ctx.anti = anti;
    ctx.ny = ny;
    ctx.nx = nx;
    ctx.crowd_boost = crowd_boost;
    ctx.shot_due = shot_due;
}

/// v1.38.82: the course (nx, ny) leads to a 180 mm enemy with proximity shells (see THREAT_FIRE_SECONDS).
fn toward_heavy(heavies: &[heavy::Heavy], (sx, sy): (f32, f32), (nx, ny): (f32, f32)) -> bool {
    let n = nx.hypot(ny);
    heavies.iter().any(|h| {
        let (dx, dy) = (h.x - sx, h.y - sy);
        let d = dx.hypot(dy);
        d < h.wanted + THREAT_HEAVY_MARGIN && dx * nx + dy * ny > THREAT_HEAVY_COS * d * n
    })
}

pub(super) unsafe fn rule_sprint(ctx: &mut Steer) {
    let creature = ctx.creature;
    let leaving = ctx.leaving;
    let sy = ctx.sy;
    let sx = ctx.sx;
    let mut aimed_at = ctx.aimed_at;
    let mut foes = std::mem::take(&mut ctx.foes);
    let mut missiles_on_us = ctx.missiles_on_us;
    let mut soonest_missile = ctx.soonest_missile;
    let foes_center = ctx.foes_center;
    let dodges = ctx.dodges;
    let vel_y = ctx.vel_y;
    let vel_x = ctx.vel_x;
    let ly = ctx.ly;
    let mut ctrace = std::mem::take(&mut ctx.ctrace);
    let anti = std::mem::take(&mut ctx.anti);
    let mut ex = ctx.ex_2;
    let mut ey = ctx.ey_2;
    let mut last_break = ctx.last_break;
    let break_window = ctx.break_window;
    let mut ny = ctx.ny;
    let mut nx = ctx.nx;
    let mut strike_on = ctx.strike_on;
    let mut mbeam = ctx.mbeam;
    let mut mguard = ctx.mguard;
    let mut gguard = ctx.gguard;
    let mut ground = ctx.ground;
    // 39. Sprint (v1.4, sprint.rs): for a shot due (the anticipation holds a side) or a locked missile in the break
    // window, the cruise governor's wanted speed goes up to SPRINT_SPEED, so the ship keeps gaining speed along its
    // course as the player does (straight across the line of fire, accelerating); never toward the enemy group, into
    // an edge or the ground, nor with hot or locked engines. The retreat is not touched (leaving ships never sprint).
    let mut sprint_on = false;
    let mut sprint_level = false;
    let threat_now = (missiles_on_us > 0 && soonest_missile < THREAT_SPRINT_MISSILE_SECONDS) || (aimed_at >= THREAT_SPRINT_AIMED && ctx.fire_in <= THREAT_FIRE_SECONDS);
    let to_heavy = toward_heavy(&ctx.heavies, (sx, sy), (nx, ny));
    let mut threat_turn = false;
    if sprint::enabled() && boost::hooked() {
        let now_s = read::<f64>(CLOCK);
        let temp_s = boost::temperature(creature);
        let speed_s = vel_x.hypot(vel_y);
        if let Some(line) = sprint::note(creature, now_s, speed_s, temp_s) {
            if DEBUG_LOG.load(Ordering::Relaxed) {
                log::info!("hf_elite_pilots: {line}");
            }
        }
        // v1.27.8 (log only): why no sprint runs while a locked missile comes (SPRINTNO line)
        let mut why_not: &'static str = "no why";
        if dodges && !leaving {
            let why = if ctx.glide {
                // v1.38.55: the slow slide against rockets sets its own speed
                None
            } else if missiles_on_us > 0 && soonest_missile < break_window {
                Some("missile")
            } else if anti.as_ref().is_some_and(|a| !a.soft) {
                Some("shot")
            } else if strike_on {
                // v1.38.82: at its own speed ("le boost seulement pour esquiver"; v1.17.0: at full speed)
                None
            } else if threat_now && !to_heavy && (sprint::active(creature, now_s) || speed_s < THREAT_SPRINT_SPEED) {
                // v1.16.3: speed before the volley comes
                Some("threat")
            } else {
                None
            };
            // v1.11.0: near the ground a course going down (near the high guard, going up) no longer stops the sprint:
            // that part is taken out of the course and the ship sprints level (log of 09/12 22:27: a course 0.37 down at
            // y -500 cut both sprints and the ally slowed from 175 to 57 u/s under three missiles)
            // v1.21.6 (Stereosourcil's corrections, 20:16 log combat 1 +79.0 s / combat 2 +117.6 s, "pourquoi suit-il la
            // trajectoire du missile ??", both hit by the missile): at y -1270..-1380 the beam's climb was flattened
            // here by the old high limit (HIGH_GUARD_Y -1300) into a level run along the missile's line. Never while
            // MBEAM holds the course (it removes blocked axes itself), and the dodges' limit DODGE_HIGH_Y above.
            if why.is_some() && !mbeam {
                let n = nx.hypot(ny);
                let flat = (ny > 0.0 && down_blocked(sy, vel_y)) || (ny < 0.0 && ly < DODGE_HIGH_Y);
                if flat && n.is_finite() && nx.abs() > 1.0e-3 {
                    nx = nx.signum() * n;
                    ny = 0.0;
                    sprint_level = true;
                }
            }
            let n = nx.hypot(ny);
            // v1.38.14: the course crosses the soonest locked missile's line (see CROSS_SPRINT_COS)
            let crossing = why == Some("missile")
                && n.is_finite()
                && n > 1.0e-3
                && ctx.msoon.is_some_and(|(_, mx_, my_, mvx_, mvy_, _)| {
                    let ms = mvx_.hypot(mvy_);
                    if !(ms > 50.0) {
                        return false;
                    }
                    let (ux, uy) = (mvx_ / ms, mvy_ / ms);
                    let off = ux * (sy - my_) - uy * (sx - mx_);
                    let side = if off >= 0.0 { 1.0 } else { -1.0 };
                    let (qx, qy) = (-uy * side, ux * side); // away from the line
                    (nx * qx + ny * qy) / n <= -CROSS_SPRINT_COS
                });
            let mut kept_foes = false;
            // v1.4.1: only a course pointing at the enemy group stops it (within ~37 degrees; the v1.4 log's
            // anticipation toward them within 72 degrees was hit 17 % of the time, 39 % otherwise), with a margin so it
            // does not flicker (nearly every v1.4 sprint was cut, after 0.8 s in the median)
            let foes_cos = if sprint::active(creature, now_s) { SPRINT_FOES_CUT_COS } else { SPRINT_FOES_START_COS };
            // v1.14.2: why the way is not clear, for the SPRINT line ("cut (foes)"...)
            let cut: Option<&'static str> = if !(n.is_finite() && n > 1.0e-3) {
                Some("no course")
            } else {
                let (dx, dy) = (nx / n, ny / n);
                let toward_foes = foes_center.0.is_finite() && {
                    let (gx_, gy_) = (foes_center.0 - sx, foes_center.1 - sy);
                    let g = gx_.hypot(gy_);
                    g > 1.0 && (dx * gx_ + dy * gy_) / g > foes_cos
                };
                // v1.14.2: a shot's sprint is cut toward the group only with an enemy close ahead
                let foe_ahead = foes.iter().any(|f| {
                    let (ex, ey) = (f.0 - sx, f.1 - sy);
                    let e = ex.hypot(ey);
                    e.is_finite() && e > 1.0 && e < SPRINT_FOE_AHEAD_DISTANCE && (dx * ex + dy * ey) / e > SPRINT_FOE_AHEAD_COS
                });
                kept_foes = toward_foes && crossing && !foe_ahead;
                let room = (if speed_s.is_finite() { speed_s.max(SPRINT_ROOM_MIN_SPEED) } else { SPRINT_ROOM_MIN_SPEED }) * SPRINT_ROOM_SECONDS + 150.0;
                // v1.27.6: 1.27.5 also let missile sprints run toward the group (cut only with an enemy ahead): no
                // gain in 40 battles (missiles hit allies 12 %, 11-15 % before; shells 18 %): reverted
                if toward_foes && why != Some("strike") && ((why != Some("shot") && !crossing) || foe_ahead) {
                    Some("foes")
                // v1.22.1 (21:41 log, A 0x44337060 t 288.7: a missile sprint at 252 u/s climbing past y -1500 was cut
                // "room" by CEILING_Y -1650, the governor braked to 170 u/s and the missile hit, 100 -> 63 %): the room
                // counts up to the real ceiling (dodge_room_along, -2000)
                } else if dodge_room_along(sx, sy, dx, dy) < room.max(BEAM_MIN_ROOM) {
                    Some("room")
                } else if dy > 0.3 && down_blocked(sy, vel_y) {
                    Some("ground")
                } else if dy < -0.3 && ly < DODGE_HIGH_Y {
                    Some("high")
                } else {
                    None
                }
            };
            let cut = cut.or_else(|| {
                if temp_s.is_some_and(|t| t >= sprint::STOP_TEMPERATURE) {
                    Some("hot")
                } else if boost::engine_locked(creature) {
                    Some("locked")
                } else {
                    None
                }
            });
            if let Some(c) = cut {
                sprint::block(creature, now_s, c);
                why_not = c;
                // v1.38.71 (31/12 17:32 log, t 119.5-121: the sprint cut "room", the governor braked 207 -> 138 u/s with
                // the missile 1.6 s away, hit): the speed is kept, without gaining any, while the missile passes before
                // the ship has to stop for the edge
                let cool = temp_s.is_some_and(|t| t < sprint::STOP_TEMPERATURE) && !boost::engine_locked(creature);
                if why == Some("missile")
                    && matches!(c, "room" | "high")
                    && cool
                    && soonest_missile < HOLD_SPEED_SECONDS
                    && n.is_finite()
                    && n > 1.0e-3
                    && room_to_stop_after(soonest_missile.max(0.0) + 0.2, (sx, sy), (vel_x, vel_y), (nx / n, ny / n))
                {
                    why_not = "speed kept";
                    if sprint::hold(creature, now_s, speed_s) && DEBUG_LOG.load(Ordering::Relaxed) {
                        log::info!("hf_elite_pilots: HOLDSPEED {creature:#x} t {now_s:.2} | {c} | missile in {soonest_missile:.2} s | {speed_s:.0} u/s kept");
                    }
                }
            } else if let Some(w) = why {
                let was_sprinting = sprint::active(creature, now_s);
                sprint::ask(creature, now_s, w, speed_s, temp_s);
                if kept_foes && !was_sprinting && DEBUG_LOG.load(Ordering::Relaxed) {
                    log::info!("hf_elite_pilots: XSPRINT {creature:#x} t {now_s:.2} | crossing a missile's line toward the enemy group: sprint kept (no boost) | speed {speed_s:.0}");
                }
                why_not = if w == "missile" { "asked" } else { w };
            }
        } else {
            sprint::block(creature, now_s, if leaving { "leaving" } else { "no dodge" });
            why_not = if leaving { "leaving" } else { "no dodge" };
        }
        sprint_on = sprint::active(creature, now_s);
        // v1.27.8 (16/12 night logs, 3 400 missile tracks: a missile within 600 u 1.5 s before its end hit allies 19 %
        // with no sprint, 1 % with one; a sprint cut before it starts leaves no SPRINT line): one line per
        // SPRINTNO_SECONDS while a locked missile comes within SPRINTNO_HORIZON and no sprint runs, with the reason
        if !sprint_on && missiles_on_us > 0 && soonest_missile < SPRINTNO_HORIZON && DEBUG_LOG.load(Ordering::Relaxed) {
            if let Ok(mut g) = SPRINTNO_LAST.try_lock() {
                let m = g.get_or_insert_with(HashMap::new);
                if m.len() > 64 && !m.contains_key(&creature) {
                    m.clear();
                }
                let last = m.get(&creature).copied().unwrap_or(f64::NEG_INFINITY);
                if !(now_s >= last && now_s - last < SPRINTNO_SECONDS) {
                    m.insert(creature, now_s);
                    log::info!(
                        "hf_elite_pilots: SPRINTNO {creature:#x} t {now_s:.2} | {why_not} | missiles {missiles_on_us} soonest {soonest_missile:.2} s window {break_window:.2} | speed {speed_s:.0} temp {:.0} locked {}",
                        temp_s.unwrap_or(f32::NAN),
                        boost::engine_locked(creature) as u8
                    );
                }
            }
        }
        // v1.16.3: no speed-killing swings during the threat sprint: the course turns at most THREAT_TURN_DEG per
        // THREAT_TURN_SECONDS from the last tick's final course
        let n = nx.hypot(ny);
        if let Ok(mut g) = THREAT_COURSE.try_lock() {
            let m = g.get_or_insert_with(HashMap::new);
            if m.len() > 64 && !m.contains_key(&creature) {
                m.clear();
            }
            if sprint_on && threat_now && !mbeam && !last_break && !mguard && !gguard && !ground && ctx.volley.is_none() && n.is_finite() && n > 1.0e-3 {
                if let Some(&(t0, px_, py_)) = m.get(&creature) {
                    let dt = (now_s - t0) as f32;
                    if dt > 0.0 && dt < 0.5 {
                        let max = (THREAT_TURN_DEG.to_radians() * dt / THREAT_TURN_SECONDS).min(std::f32::consts::PI);
                        let (a0, a1) = (py_.atan2(px_), ny.atan2(nx));
                        let mut d = a1 - a0;
                        while d > std::f32::consts::PI {
                            d -= 2.0 * std::f32::consts::PI;
                        }
                        while d < -std::f32::consts::PI {
                            d += 2.0 * std::f32::consts::PI;
                        }
                        if d.abs() > max {
                            let a = a0 + max * d.signum();
                            (nx, ny) = (a.cos() * n, a.sin() * n);
                            threat_turn = true;
                        }
                    }
                }
            }
            if n.is_finite() && n > 1.0e-3 {
                m.insert(creature, (now_s, nx / n, ny / n));
            }
        }
    }
    ctrace.push(("sprint", nx, ny));
    if DEBUG_LOG.load(Ordering::Relaxed) {
        let now_c = read::<f64>(CLOCK);
        let n = nx.hypot(ny);
        if n.is_finite() && n > 1.0e-3 {
            let (fx_, fy_) = (nx / n, ny / n);
            if let Ok(mut g) = CTRACE_LAST.try_lock() {
                let m = g.get_or_insert_with(HashMap::new);
                if m.len() > 64 {
                    m.retain(|_, e| (now_c - e.0).abs() < 10.0);
                }
                if let Some(&(t0, ox_, oy_)) = m.get(&creature) {
                    if now_c >= t0 && now_c - t0 < 0.5 && fx_ * ox_ + fy_ * oy_ < CTRACE_COS {
                        let mut stages = String::new();
                        let mut last = (f32::NAN, f32::NAN);
                        for &(name, x, y) in ctrace.iter() {
                            let l = x.hypot(y);
                            let d = if l.is_finite() && l > 1.0e-3 { (x / l, y / l) } else { (0.0, 0.0) };
                            // only the stages that changed the direction (always the first of each kind)
                            if name == "pushes" || name == "stock" || name == "sum" || (d.0 - last.0).hypot(d.1 - last.1) > 0.05 {
                                stages.push_str(&format!(" {name} {:+.2} {:+.2}", d.0, d.1));
                            }
                            if name != "pushes" && name != "beam30" && name != "stock" {
                                last = d;
                            }
                        }
                        log::info!(
                            "hf_elite_pilots: CTRACE {creature:#x} t {now_c:.2} | was {ox_:+.2} {oy_:+.2} now {fx_:+.2} {fy_:+.2} |{stages}"
                        );
                    }
                }
                m.insert(creature, (now_c, fx_, fy_));
            }
        }
    }
    ctx.aimed_at = aimed_at;
    ctx.foes = foes;
    ctx.missiles_on_us = missiles_on_us;
    ctx.soonest_missile = soonest_missile;
    ctx.ctrace = ctrace;
    ctx.anti = anti;
    ctx.ex_2 = ex;
    ctx.ey_2 = ey;
    ctx.last_break = last_break;
    ctx.ny = ny;
    ctx.nx = nx;
    ctx.strike_on = strike_on;
    ctx.mbeam = mbeam;
    ctx.mguard = mguard;
    ctx.gguard = gguard;
    ctx.ground = ground;
    ctx.sprint_on = sprint_on;
    ctx.sprint_level = sprint_level;
    ctx.threat_turn = threat_turn;
}

pub(super) unsafe fn rule_fast_thrust(ctx: &mut Steer) {
    let creature = ctx.creature;
    let leaving = ctx.leaving;
    let sy = ctx.sy;
    let sx = ctx.sx;
    let hp = ctx.hp;
    let retreat = ctx.retreat;
    let mut rly = ctx.rly;
    let mut rlx = ctx.rlx;
    let mut reloading = ctx.reloading;
    let mut gap_dir = ctx.gap_dir;
    let mut xfy = ctx.xfy;
    let mut xfx = ctx.xfx;
    let mut missiles_on_us = ctx.missiles_on_us;
    let mut soonest_missile = ctx.soonest_missile;
    let mut missiles_tracking = ctx.missiles_tracking;
    let mut braking = ctx.braking;
    let mut swerving = ctx.swerving;
    let mut shells_in = ctx.shells_in;
    let regroup_weight = ctx.regroup_weight;
    let mut open_at = ctx.open_at;
    let open_weight = ctx.open_weight;
    let mut spx = ctx.spx;
    let mut spy = ctx.spy;
    let mut cpy = ctx.cpy;
    let mut cpx = ctx.cpx;
    let spacing_weight = ctx.spacing_weight;
    let mut ry = ctx.ry;
    let mut rx = ctx.rx;
    let dodges = ctx.dodges;
    let flank_weight = ctx.flank_weight;
    let crowd_weight = ctx.crowd_weight;
    let low_weight = ctx.low_weight;
    let low = ctx.low;
    let fx = ctx.fx_2;
    let cx_ = ctx.cx_2;
    let mut ky = ctx.ky_2;
    let mut kx = ctx.kx_2;
    let cy_ = ctx.cy_2;
    let wall_y = ctx.wall_y_2;
    let ay = ctx.ay_2;
    let ax = ctx.ax_2;
    let wall_x = ctx.wall_x_2;
    let gx = ctx.gx_2;
    let gy = ctx.gy_2;
    let sideways = ctx.sideways;
    let mut keep_weight = ctx.keep_weight;
    let mut slid = ctx.slid;
    let mut cornered = ctx.cornered;
    let ox = ctx.ox_2;
    let oy = ctx.oy_2;
    let fy = ctx.fy_3;
    let dodge_weight = ctx.dodge_weight;
    let mut over_active = ctx.over_active;
    let now_f = ctx.now_f;
    let room_weight = ctx.room_weight_2;
    let mut px = ctx.px;
    let mut py = ctx.py;
    let mut uny = ctx.uny;
    let mut unx = ctx.unx;
    let mut cly = ctx.cly;
    let mut clx = ctx.clx;
    let mut awy = ctx.awy;
    let mut awx = ctx.awx;
    let anti = std::mem::take(&mut ctx.anti);
    let mut ex = ctx.ex_2;
    let mut ey = ctx.ey_2;
    let mut aly = ctx.aly;
    let mut alx = ctx.alx;
    let mut last_break = ctx.last_break;
    let mut mvy = ctx.mvy;
    let mut mvx = ctx.mvx;
    let scale = ctx.scale;
    let mut ny = ctx.ny;
    let mut nx = ctx.nx;
    // 40. Fast thrust (v1.7, fastthrust.rs): during a dodge the engines follow the new push at once (the game smooths
    // the AI's engine force over 6 ticks: an ally gained +6 to +17 u/s in the 0.5 s after a reversal, the player +30).
    // Not while leaving (the retreat is left as it is). v1.7.1: whatever the engine temperature (1.7 stopped at 400
    // degrees: in the 1.6 and 1.7 logs 99 % of the seconds at 400 or more came within 8 s of a jump of 100 degrees or
    // more in a second, a hit, and none from a climb under thrust; the cut fell right after a hit, as the rest of the
    // volley came: half the shells flying 0.4-0.7 s, hit 42 % against 22 % with the fast thrust through the window).
    let mut fast_on = false;
    if fastthrust::enabled() {
        let now_f = read::<f64>(CLOCK);
        if let Some(line) = fastthrust::note(creature, now_f) {
            if DEBUG_LOG.load(Ordering::Relaxed) {
                log::info!("hf_elite_pilots: {line}");
            }
        }
        let why = if !dodges || leaving || ctx.glide {
            None
        } else if last_break {
            Some("missile")
        } else if let Some(a) = &anti {
            Some(a.why)
        } else if swerving {
            Some("swerve")
        } else if braking {
            Some("shellbrake")
        } else {
            None
        };
        if let Some(w) = why {
            fastthrust::ask(creature, now_f, w);
        }
        fast_on = fastthrust::active(creature, now_f);
    }
    if nx.is_finite() && ny.is_finite() {
        STEER[0].store(nx.to_bits(), Ordering::Relaxed);
        STEER[1].store(ny.to_bits(), Ordering::Relaxed);
    }
    // Every rule's push, for the overlay and the log (v0.52).
    let rules = [
        ("FALLBACK", kx * keep_weight, ky * keep_weight, overlay::RED),
        ("RELOAD", rlx, rly, overlay::RED),
        ("AIM", ax * dodge_weight, ay * dodge_weight, overlay::ORANGE),
        ("DODGE", ex, ey, overlay::ORANGE),
        ("ROOM", rx * room_weight, ry * room_weight, overlay::ORANGE),
        (if gap_dir.is_some() { "GAP" } else { "FLANK" }, fx * flank_weight, fy * flank_weight, overlay::CYAN),
        ("XFIRE", xfx * XFIRE_WEIGHT, xfy * XFIRE_WEIGHT, overlay::CYAN),
        ("ALIGN", alx, aly, overlay::CYAN),
        ("AWAY", awx, awy, overlay::RED),
        ("CROWD", cx_ * crowd_weight, cy_ * crowd_weight, overlay::CYAN),
        ("OPEN", ox * open_weight, oy * open_weight, overlay::CYAN),
        ("SPACE", spx * spacing_weight, spy * spacing_weight, overlay::CYAN),
        ("SPREAD", cpx * CLOSE_SPACING_WEIGHT, cpy * CLOSE_SPACING_WEIGHT, overlay::CYAN),
        ("REGROUP", gx * regroup_weight, gy * regroup_weight, overlay::CYAN),
        (if over_active { "OVER" } else { "UNDER" }, unx, uny, overlay::CYAN),
        ("LOW", 0.0, -low * low_weight, overlay::CYAN),
        ("EDGE", wall_x * BOUNDARY_WEIGHT, wall_y * BOUNDARY_WEIGHT, overlay::CYAN),
        ("MOVE", mvx, mvy, overlay::ORANGE),
        ("CLOSE", clx, cly, overlay::RED),
        ("RANGE", ctx.rgx, ctx.rgy, overlay::RED),
        ("SIDE", ctx.sdx, 0.0, overlay::RED),
    ];
    if overlay::enabled() {
        let d = nx.hypot(ny);
        let dest = match open_at {
            Some((tx, ty)) if !sideways => Some((tx, ty, "OPEN")),
            _ if rx != 0.0 || ry != 0.0 => {
                Some((sx.clamp(-ROOM_X, ROOM_X), sy.clamp(ROOM_HIGH_Y, ROOM_LOW_Y), "ROOM"))
            }
            _ => None,
        };
        let (state, state_color) = overlay_state(retreat, leaving);
        overlay::record(
            creature,
            overlay::Snapshot {
                clock: read::<f64>(CLOCK),
                hp,
                state,
                state_color,
                escape: if sideways { "SIDEWAYS" } else if slid { "SLIDE" } else if cornered { "CORNER" } else { "" },
                dir: if d > 1.0e-3 && d.is_finite() { (nx / d, ny / d) } else { (0.0, 0.0) },
                push: (px / scale).hypot(py / scale),
                top: overlay::strongest(&rules),
                dest,
                missiles: missiles_on_us.max(missiles_tracking),
                soonest_missile,
                shells: shells_in,
                reloading,
                fire: leave::fire(creature).0,
                pos: (sx, sy),
            },
        );
    }
    ctx.rly = rly;
    ctx.rlx = rlx;
    ctx.reloading = reloading;
    ctx.gap_dir = gap_dir;
    ctx.xfy = xfy;
    ctx.xfx = xfx;
    ctx.missiles_on_us = missiles_on_us;
    ctx.soonest_missile = soonest_missile;
    ctx.missiles_tracking = missiles_tracking;
    ctx.braking = braking;
    ctx.swerving = swerving;
    ctx.shells_in = shells_in;
    ctx.open_at = open_at;
    ctx.spx = spx;
    ctx.spy = spy;
    ctx.cpy = cpy;
    ctx.cpx = cpx;
    ctx.ry = ry;
    ctx.rx = rx;
    ctx.ky_2 = ky;
    ctx.kx_2 = kx;
    ctx.keep_weight = keep_weight;
    ctx.slid = slid;
    ctx.cornered = cornered;
    ctx.over_active = over_active;
    ctx.px = px;
    ctx.py = py;
    ctx.uny = uny;
    ctx.unx = unx;
    ctx.cly = cly;
    ctx.clx = clx;
    ctx.awy = awy;
    ctx.awx = awx;
    ctx.anti = anti;
    ctx.ex_2 = ex;
    ctx.ey_2 = ey;
    ctx.aly = aly;
    ctx.alx = alx;
    ctx.last_break = last_break;
    ctx.mvy = mvy;
    ctx.mvx = mvx;
    ctx.ny = ny;
    ctx.nx = nx;
    ctx.fast_on = fast_on;
    ctx.rules = rules;
}
