//! Shells and rockets: sidestep, dodge along, shot anticipation (ANTI), SHELLTAP, close gun guard.
//! Split out of lib.rs (v1.38.0): each function is one numbered rule of the steering tick, run in order by
//! steer::artillery_steer; what a rule leaves for the later ones is kept in `Steer`.

#![allow(unused_mut, unused_variables, unused_assignments)]

use super::*;

/// v1.32.0, SHELLTAP (Stereosourcil, 17/12: "pendant la glissade, quand je sens que les obus vont me toucher, j'ajuste
/// toujours en faisant des petits coups de boost"). His real games 12-17/12: with an enemy shell passing within 100 u in
/// the next 0.5 s he boosts 25 % of the time (allies 14 %), 54 % of those across the shell line with his slide. An
/// enemy shell whose path relative to the ship (own velocity included) passes within radius + SHELL_TAP_MARGIN in the
/// next SHELL_TAP_SECONDS: a SHELL_TAP_BOOST_SECONDS boost (boost::tap), course across the shell line toward the side
/// the ship will pass on (its slide), at most every SHELL_TAP_GAP. Not with a locked missile within MBEAM_SECONDS.
pub(crate) static SHELL_TAP: AtomicBool = AtomicBool::new(true);
pub(crate) const SHELL_TAP_SECONDS: f32 = 0.5;
pub(crate) const SHELL_TAP_MARGIN: f32 = 100.0;
/// Dodging along the heading: the heading must cross the projectile's path by at least this much (sin 30 deg).
pub(crate) const ALONG_MIN_CROSS: f32 = 0.5;
/// v1.14.1 (Stereosourcil's corrections, 11/12 20:11 log, +71 / +73 s: a slow missile from above, the shot anticipation took
/// the ally up toward it, then into the wall; hit at +74.7 s): a locked missile arriving within this many seconds makes
/// the shot anticipation pick the side away from it (anticipate.rs "missile").
pub(crate) const MISSILE_SIDE_SECONDS: f32 = 4.0;
/// v1.23.2 (autotest 14/12, 22:42 + 22:59 logs): under GGUARD allies were hit by 30 % of near shells at 83 u/s (18 % at
/// 112 u/s otherwise, same flight times). The cone edge followed the course's lean, which could turn the ship against
/// its own slide. Now the edge on the side the ship already slides across the gun line, from this speed (u/s).
pub(crate) const CLOSE_GUN_SLIDE: f32 = 40.0;
/// v1.23.4 (autotest 14/12, 23:15-23:48 logs): under GGUARD allies and the autopiloted player were both hit by 26 %
/// of near shells, even at 121 u/s: a course 60 deg off the gun still closes on it at half speed. GGUARD's final
/// course now stays this far (deg) from the gun: never closing on it (Stereosourcil 11/12: "éloignement de l'ennemi").
/// MBEAM's close-gun block keeps CLOSE_GUN_DEG.
/// v1.23.5: back to 60 (00:05 log, 90 deg: failures 16 / 30, missiles on allies 12 / 91 hit, GGUARD still 32 %).
pub(crate) const CLOSE_GUN_GUARD_DEG: f32 = 60.0;
/// Falling back (v0.59), a shell passing within this share of the dodge lane is dodged on the side of the flight.
pub(crate) const SHELL_FLIGHT_FLIP: f32 = 0.5;
pub(crate) const BRAKE_STRENGTH: f32 = 1.5;
/// v0.90: a swerve under shells needs this much room in its direction (v0.89's launch).
pub(crate) const LAUNCH_MIN_ROOM: f32 = 400.0;
/// v0.90 swerve (from the player's shell dodges): the headings tried, in degrees off the motion (both sides), from
/// SWERVE_MIN_SPEED (below it: eight compass directions); the one taken is held SWERVE_HOLD_SECONDS (the player
/// holds an input ~0.5-1 s) and boosted under SWERVE_BOOST_SPEED.
pub(crate) const SWERVE_ANGLES: [f32; 5] = [0.0, 25.0, 45.0, 70.0, 90.0];
pub(crate) const SWERVE_MIN_SPEED: f32 = 40.0;
pub(crate) const SWERVE_HOLD_SECONDS: f32 = 1.0;
pub(crate) const SWERVE_BOOST_SPEED: f32 = 180.0; // v0.95: was 120
/// v0.90b (frame rate): the swerve is checked again at most this often per ship (its heading is reused in between),
/// against at most SWERVE_MAX_SHELLS shells that can come within reach.
pub(crate) const SWERVE_EVAL_SECONDS: f32 = 0.1;
pub(crate) const SWERVE_MAX_SHELLS: usize = 48;
/// v1.28.0: share of the course taken by a slide before the reversal (keep slide / pre-slide; ANTI takes ANTICIPATE_SHARE).
pub(crate) const PRE_SLIDE_SHARE: f32 = 0.5;
/// v1.1: share of the course given to the push across the line of fire (the rest: the ship's other pushes), and the
/// least strength of that course.
pub(crate) const ANTICIPATE_SHARE: f32 = 0.8;
pub(crate) const ANTICIPATE_PUSH: f32 = 6.0;
/// v1.3: the shell swerve takes, among the headings that meet as few shells in flight, one within about 72 degrees of
/// the side the anticipation holds (cosine). Close-range shots of the 29/11 01:21 log, anticipation on: with the swerve
/// 44 % of hits and 14 u of aim error, without it 30 % and 20 u (the swerve took the course 78 % of the time, picking
/// the smallest turn and ignoring that side).
pub(crate) const ANTICIPATE_SWERVE_COS: f32 = 0.3;
/// v1.6: overdrive (boost.rs allow_overdrive) for a close shot this long before it, under this temperature; and while
/// breaking from missiles, under this temperature.
pub(crate) const OVERDRIVE_SHOT_SECONDS: f32 = 0.6;
/// v1.6.1 had 330 (engines at 500 degrees or more rose from 9 % to 14 % of the time under fire in the v1.6 log).
/// v1.7.2: back to the v1.6 value, 400: the heat past 400 comes from hits, not thrust (1.6 to 1.7.1 logs: 99 % of the
/// seconds at 400 or more within 8 s of a jump of 100 degrees or more in a second).
pub(crate) const OVERDRIVE_SHOT_TEMPERATURE: f32 = 400.0;
/// v0.74: per ship, until when a brake against shells holds the other moves off.
pub(crate) static BRAKE_UNTIL: Mutex<Option<HashMap<usize, f64>>> = Mutex::new(None);
/// v0.89: the start chosen under shells per ship: (held until, direction x, y).
/// v0.90b: (held until, direction x, y, next check, angle in degrees).
pub(crate) static LAUNCH: Mutex<Option<HashMap<usize, (f64, f32, f32, f64, f32)>>> = Mutex::new(None);


pub(super) unsafe fn rule_shell_sidestep(ctx: &mut Steer) {
    let creature = ctx.creature;
    let sy = ctx.sy;
    let sx = ctx.sx;
    let hp = ctx.hp;
    let retreat = ctx.retreat;
    let radius = ctx.radius;
    let mut kx = ctx.kx;
    let mut ky = ctx.ky;
    let mut ay = ctx.ay;
    let mut ax = ctx.ax;
    let mut aimed_at = ctx.aimed_at;
    let mut foes = std::mem::take(&mut ctx.foes);
    let mut friends = std::mem::take(&mut ctx.friends);
    let mut threats = std::mem::take(&mut ctx.threats);
    let mut missiles_on_us = ctx.missiles_on_us;
    let mut missiles_tracking = ctx.missiles_tracking;
    let mut chase = ctx.chase;
    // 4. Sidestep enemy shells and rockets whose straight-line path passes through the ship within the next moments.
    let (mut bx, mut by) = (0.0f32, 0.0f32);
    let mut braking = false;
    let mut brake_vec = (0.0f32, 0.0f32);
    let mut accelerating = false;
    let mut swerving = false;
    let mut swerve_deg = f32::NAN;
    let mut shells_in = 0u32;
    let mut with_flight = 0u32;
    let mut shell_threat = 0.0f32;
    let horizon = fload(&SHELL_HORIZON);
    if horizon > 0.0 && fload(&SHELL_WEIGHT) > 0.0 {
        // v0.65: the whole bounding radius (was half): a third of the damage came with no shell seen
        let lane = radius + fload(&SHELL_MARGIN);
        let now = read::<f64>(CLOCK);
        if let Ok(mut shells) = SHELLS.try_lock() {
            refresh_shells(&mut shells, now);
            // the shells that will hit: (unit velocity, strength, side out of the line)
            let mut hits: Vec<(f32, f32, f32, f32, f32, f32)> = Vec::new();
            // v1.33.0: rockets are slow: their path is taken relative to the ship's own motion
            let own_v = body_velocity(creature).unwrap_or((0.0, 0.0));
            for (si, &(x, y, vx, vy)) in shells.list.iter().enumerate() {
                if shells.owners.get(si).is_some_and(|o| ctx.brawl_small.contains(o)) {
                    continue;
                }
                let rocket = shells.rockets.get(si).copied().unwrap_or(false);
                let (rx, ry) = (sx - x, sy - y);
                let (vx, vy) = if rocket { (vx - own_v.0, vy - own_v.1) } else { (vx, vy) };
                let speed2 = vx * vx + vy * vy;
                if !(speed2 > 1.0) {
                    continue;
                }
                let t = (rx * vx + ry * vy) / speed2; // seconds to the closest approach
                let horizon = if rocket { ROCKET_HORIZON.max(horizon) } else { horizon };
                if !(t > 0.0 && t < horizon) {
                    continue;
                }
                let (cx, cy) = (rx - vx * t, ry - vy * t); // from the shell's closest point to the ship
                let miss = cx.hypot(cy);
                if !(miss < lane) {
                    continue;
                }
                shells_in += 1;
                // closer to the centre and sooner = stronger
                let strength = (1.0 - miss / lane) * (1.0 - 0.5 * t / horizon);
                shell_threat = shell_threat.max(strength);
                let speed = speed2.sqrt();
                let (dx, dy) = if miss > 1.0 {
                    (cx / miss, cy / miss) // further out of the line, on the side the ship is already on
                } else {
                    roomy_normal(vx / speed, vy / speed, sy)
                };
                let near_middle = miss < lane * SHELL_FLIGHT_FLIP;
                if hits.len() < 64 && speed > 1.0 {
                    hits.push((vx / speed, vy / speed, strength, dx, dy, if near_middle { 1.0 } else { 0.0 }));
                }
            }
            for &(svx, svy, strength, dx, dy, near_middle) in &hits {
                // Falling back (v0.59): a shell near the middle of the ship can be dodged either way; take the side the
                // flight goes to, or the dodges undo the flight (one ship fell back at 50 u/s for 17 s).
                let against = retreat && near_middle > 0.5 && (kx != 0.0 || ky != 0.0) && dx * kx + dy * ky < 0.0;
                with_flight += against as u32;
                let (dx, dy) = if against { (-dx, -dy) } else { (dx, dy) };
                bx += dx * strength;
                by += dy * strength;
                if threats.len() < 64 {
                    threats.push((svx, svy, dx * strength, dy * strength, false));
                }
            }
            // 4b. Swerve (v0.90), from the player's shell dodges (414 salvos in 9 logs): he turns about 40 degrees and
            // speeds up through the salvo (108 -> 140 u/s), where the allies turned ~86 degrees (orbit, square
            // sidestep) and slowed down (98 -> 63 u/s), hit 19 % of the time against 13 %. Every salvo that will hit
            // is checked against headings from straight on to 90 degrees off the motion (eight compass directions
            // when nearly stopped), each with the ship's real acceleration; the one meeting the fewest shells is
            // taken (then the smallest turn, never toward the enemy group), held SWERVE_HOLD_SECONDS and boosted
            // while slow. Braking only when it beats every heading. It replaces the orbit, the five-move check
            // (v0.86) and the launch (v0.89).
            let (bvx, bvy) = ship_velocity(creature, now, sx, sy);
            let bsp = bvx.hypot(bvy);
            let missile_soon = chase.map_or(false, |c| c.0 < ELAN_MISSILE_SECONDS);
            let braked_lately = BRAKE_UNTIL
                .try_lock()
                .ok()
                .and_then(|g| g.as_ref().and_then(|m| m.get(&creature).copied()))
                .map_or(false, |t| now < t && t - now <= BRAKE_HOLD_SECONDS);
            if !missile_soon && !braked_lately && shells_in > 0 && !shells.list.is_empty() {
                let (lvx, lvy) = if bsp.is_finite() { (bvx, bvy) } else { (0.0, 0.0) };
                let moving = bsp.is_finite() && bsp >= SWERVE_MIN_SPEED;
                // v0.90b (frame rate): a decision younger than SWERVE_EVAL_SECONDS is reused as it is
                let mut reuse: Option<(f32, f32, f32)> = None;
                if let Ok(g) = LAUNCH.try_lock() {
                    if let Some(&(until, dx, dy, next, deg)) = g.as_ref().and_then(|m| m.get(&creature)) {
                        if now < until && now < next && next - now <= SWERVE_EVAL_SECONDS as f64 && !ctx.volley.is_some_and(|(hx, hy)| dx * hx + dy * hy < 0.0) {
                            reuse = Some((dx, dy, deg));
                        }
                    }
                }
                if let Some((dx, dy, deg)) = reuse {
                    accelerating = true;
                    swerving = true;
                    swerve_deg = deg;
                    brake_vec = (dx * BRAKE_STRENGTH, dy * BRAKE_STRENGTH);
                    if !(bsp >= SWERVE_BOOST_SPEED) {
                        boost::last_moment(creature, now);
                    }
                } else {
                    // v0.90b (frame rate): only the shells that can come within reach over the horizon, each sampled
                    // once (as the game flies them: damped, falling), instead of every shell in the air for every
                    // heading tried
                    let n = BRAKE_SAMPLES as usize;
                    let times: Vec<(f32, f32, f32)> = (1..=BRAKE_SAMPLES)
                        .map(|k| {
                            let t = horizon * k as f32 / BRAKE_SAMPLES as f32;
                            let (f, g) = player::shell_factors(t);
                            (t, f, g)
                        })
                        .collect();
                    let reach = 0.5 * MANEUVER_ACCEL * horizon * horizon;
                    let mut paths: Vec<(f32, f32)> = Vec::new();
                    for &(x, y, vx, vy) in &shells.list {
                        let (rx_, ry_) = (x - sx, y - sy);
                        let (wx, wy) = (vx - lvx, vy - lvy);
                        let w2 = wx * wx + wy * wy;
                        let tc = if w2 > 1.0 { (-(rx_ * wx + ry_ * wy) / w2).clamp(0.0, horizon) } else { 0.0 };
                        let closest = (rx_ + wx * tc).hypot(ry_ + wy * tc);
                        // the damped shell falls short of its straight line by up to ~0.03 v h^2, and drops ~5 h^2
                        let slack = lane + reach + 0.03 * vx.hypot(vy) * horizon * horizon + 5.0 * horizon * horizon;
                        if closest < slack && paths.len() < SWERVE_MAX_SHELLS * n {
                            for &(_, f, g) in &times {
                                paths.push((x + vx * f, y + vy * f + g));
                            }
                        }
                    }
                    // shells meeting the ship when it accelerates along (ax, ay) (0, 0 = going on as it is)
                    let count = |ax: f32, ay: f32| -> u32 {
                        let mut hits = 0u32;
                        for path in paths.chunks(n) {
                            let mut closest = f32::INFINITY;
                            for (k, &(t, _, _)) in times.iter().enumerate() {
                                let push = 0.5 * MANEUVER_ACCEL * t * t;
                                let (ox, oy) = (sx + lvx * t + ax * push, sy + lvy * t + ay * push);
                                closest = closest.min((ox - path[k].0).hypot(oy - path[k].1));
                            }
                            hits += (closest < lane) as u32;
                        }
                        hits
                    };
                    let on_hits = count(0.0, 0.0);
                    let group = if foes.is_empty() {
                        None
                    } else {
                        let nf = foes.len() as f32;
                        let (gx_, gy_) = (foes.iter().map(|f| f.0).sum::<f32>() / nf - sx, foes.iter().map(|f| f.1).sum::<f32>() / nf - sy);
                        let g = gx_.hypot(gy_);
                        if g > 1.0 { Some((gx_ / g, gy_ / g)) } else { None }
                    };
                    let usable = |dx: f32, dy: f32| {
                        room_along(sx, sy, dx, dy) >= LAUNCH_MIN_ROOM
                            && !(dy > 0.3 && sy > GROUND_FLOOR_Y - SLIDE_ROOM)
                            && !(dy < -0.3 && sy < DODGE_HIGH_Y)
                            && !ctx.volley.is_some_and(|(hx, hy)| dx * hx + dy * hy < 0.0)
                    };
                    // v1.38.50: a 180 mm enemy first
                    // v1.38.70: nor on a path that leads to one
                    let toward = |dx: f32, dy: f32| {
                        let other = ctx.heavy_light && heavy::dodge_leads_to(&ctx.heavies, (sx, sy), (lvx, lvy), (dx, dy));
                        group.map_or(false, |(gx_, gy_)| dx * gx_ + dy * gy_ > BEAM_FOES_COS) as u32
                            + 2 * (other || ctx.heavy_away.is_some_and(|(ax_, ay_)| dx * ax_ + dy * ay_ < -BEAM_FOES_COS)) as u32
                    };
                    // v0.95: where the heading takes the ship in SWERVE_FRIEND_SECONDS, within SWERVE_FRIEND_CLEAR of a
                    // friendly ship (one salvo, two hits)
                    let near_friend = |dx: f32, dy: f32| -> u32 {
                        let t = SWERVE_FRIEND_SECONDS;
                        let push = 0.5 * MANEUVER_ACCEL * t * t;
                        let (ox, oy) = (sx + lvx * t + dx * push, sy + lvy * t + dy * push);
                        friends.iter().any(|&(_, fx_, fy_, d)| d < SPACING_RANGE && (ox - fx_).hypot(oy - fy_) < SWERVE_FRIEND_CLEAR) as u32
                    };
                    // v1.3: against the side the shot anticipation holds (it makes the enemy guns lead wrong)
                    // v1.38.45: the side of the volley comes first, and no heading goes back on it
                    let volley_dir = ctx.volley;
                    let anti_dir = volley_dir.or_else(|| anticipate::held(creature, now));
                    let against = |dx: f32, dy: f32| -> u32 {
                        anti_dir.map_or(0, |(ax_, ay_)| (dx * ax_ + dy * ay_ < ANTICIPATE_SWERVE_COS) as u32)
                    };
                    // (hits, near a friend, against the anticipation side, toward the group, turn rank, direction,
                    // angle in degrees)
                    let mut best: Option<(u32, u32, u32, u32, u32, f32, f32, f32)> = None;
                    let mut consider = |dx: f32, dy: f32, rank: u32, deg: f32| {
                        if !usable(dx, dy) {
                            return;
                        }
                        let key = (count(dx, dy), near_friend(dx, dy), against(dx, dy), toward(dx, dy), rank);
                        if best.map_or(true, |b| key < (b.0, b.1, b.2, b.3, b.4)) {
                            best = Some((key.0, key.1, key.2, key.3, key.4, dx, dy, deg));
                        }
                    };
                    // v1.3: the anticipation's own side is a candidate too
                    if let Some((ax_, ay_)) = anti_dir {
                        consider(ax_, ay_, SWERVE_ANGLES.len() as u32, f32::NAN);
                    }
                    if moving {
                        let (ux_, uy_) = (bvx / bsp, bvy / bsp);
                        for (rank, deg) in SWERVE_ANGLES.iter().enumerate() {
                            for sgn in [1.0f32, -1.0] {
                                if *deg == 0.0 && sgn < 0.0 {
                                    continue;
                                }
                                let a = (deg * sgn).to_radians();
                                let (c, s_) = (a.cos(), a.sin());
                                consider(ux_ * c - uy_ * s_, ux_ * s_ + uy_ * c, rank as u32, deg * sgn);
                            }
                        }
                    } else {
                        for k in 0..8 {
                            let a = k as f32 * std::f32::consts::FRAC_PI_4;
                            let (dx, dy) = (a.cos(), a.sin());
                            // flat starts first: a heavy ship answers sideways much faster than up or down
                            consider(dx, dy, (dy.abs() > 0.8) as u32, f32::NAN);
                        }
                    }
                    // a heading chosen less than SWERVE_HOLD_SECONDS ago is kept while it is still as good
                    let mut chosen: Option<(f32, f32, f32)> = None;
                    if let Ok(mut g) = LAUNCH.try_lock() {
                        let m = g.get_or_insert_with(HashMap::new);
                        if m.len() > 64 {
                            m.retain(|_, e| (now - e.0).abs() < 30.0);
                        }
                        if let Some(&(until, dx, dy, _, deg)) = m.get(&creature) {
                            if now < until
                                && until - now <= SWERVE_HOLD_SECONDS as f64
                                && usable(dx, dy)
                                && best.map_or(true, |b| (count(dx, dy), against(dx, dy)) <= (b.0, b.2))
                            {
                                chosen = Some((dx, dy, deg));
                                m.insert(creature, (until, dx, dy, now + SWERVE_EVAL_SECONDS as f64, deg));
                            }
                        }
                        if chosen.is_none() {
                            if let Some((_, _, _, _, _, dx, dy, deg)) = best {
                                m.insert(creature, (now + SWERVE_HOLD_SECONDS as f64, dx, dy, now + SWERVE_EVAL_SECONDS as f64, deg));
                                chosen = Some((dx, dy, deg));
                            }
                        }
                    }
                    // braking, only when it beats every heading (the player hardly ever brakes)
                    let mut brake_hits = u32::MAX;
                    if moving && on_hits > 0 {
                        brake_hits = 0;
                        for path in paths.chunks(n) {
                            let mut closest = f32::INFINITY;
                            for (k, &(t, _, _)) in times.iter().enumerate() {
                                let tb = if t < BRAKE_STOP_SECONDS { t - t * t / (2.0 * BRAKE_STOP_SECONDS) } else { 0.5 * BRAKE_STOP_SECONDS };
                                closest = closest.min((sx + bvx * tb - path[k].0).hypot(sy + bvy * tb - path[k].1));
                            }
                            brake_hits += (closest < lane) as u32;
                        }
                    }
                    let best_hits = best.map_or(on_hits, |b| b.0);
                    if moving && on_hits > 0 && brake_hits < best_hits {
                        braking = true;
                        brake_vec = (-bvx / bsp * BRAKE_STRENGTH, -bvy / bsp * BRAKE_STRENGTH);
                        if let Ok(mut g) = BRAKE_UNTIL.try_lock() {
                            let m = g.get_or_insert_with(HashMap::new);
                            if m.len() > 64 {
                                m.retain(|_, t| (now - *t).abs() < 30.0);
                            }
                            m.insert(creature, now + BRAKE_HOLD_SECONDS);
                        }
                        if let Ok(mut g) = LAUNCH.try_lock() {
                            if let Some(m) = g.as_mut() {
                                m.remove(&creature);
                            }
                        }
                    } else if let Some((dx, dy, deg)) = chosen {
                        accelerating = true;
                        swerving = true;
                        swerve_deg = deg;
                        brake_vec = (dx * BRAKE_STRENGTH, dy * BRAKE_STRENGTH);
                        if !(bsp >= SWERVE_BOOST_SPEED) {
                            boost::last_moment(creature, now);
                        }
                    }
                }
            }
        }
    }
    // v0.74: a brake decided in the last BRAKE_HOLD_SECONDS: nothing relaunches the ship meanwhile
    let mut brake_hold = braking;
    if !brake_hold {
        let now = read::<f64>(CLOCK);
        let mut until = f64::NEG_INFINITY;
        if let Ok(g) = BRAKE_UNTIL.try_lock() {
            if let Some(m) = g.as_ref() {
                if let Some(&t) = m.get(&creature) {
                    until = t;
                }
            }
        }
        brake_hold = now < until && until - now <= BRAKE_HOLD_SECONDS;
    }

    update_pressure(creature, read::<f64>(CLOCK), aimed_at, missiles_on_us, missiles_tracking, shells_in, hp);
    ctx.kx = kx;
    ctx.ky = ky;
    ctx.ay = ay;
    ctx.ax = ax;
    ctx.aimed_at = aimed_at;
    ctx.foes = foes;
    ctx.friends = friends;
    ctx.threats = threats;
    ctx.missiles_on_us = missiles_on_us;
    ctx.missiles_tracking = missiles_tracking;
    ctx.chase = chase;
    ctx.bx = bx;
    ctx.by = by;
    ctx.braking = braking;
    ctx.brake_vec = brake_vec;
    ctx.accelerating = accelerating;
    ctx.swerving = swerving;
    ctx.swerve_deg = swerve_deg;
    ctx.shells_in = shells_in;
    ctx.with_flight = with_flight;
    ctx.shell_threat = shell_threat;
    ctx.brake_hold = brake_hold;
}

pub(super) unsafe fn rule_dodge_along(ctx: &mut Steer) {
    let mut threats = std::mem::take(&mut ctx.threats);
    let mut my = ctx.my;
    let mut mx = ctx.mx;
    let mut bx = ctx.bx;
    let mut by = ctx.by;
    let mut braking = ctx.braking;
    let mut brake_vec = ctx.brake_vec;
    let mut accelerating = ctx.accelerating;
    let mut ox = ctx.ox;
    let mut oy = ctx.oy;
    let mut ry = ctx.ry;
    let mut rx = ctx.rx;
    // 18. Dodge by going where the ship is heading anyway (v0.39): to leave a projectile's lane any move across it
    // will do, not only the square sidestep. So when the heading (the maneuvering box, else the open-space point,
    // else the stock AI's own steering) crosses a threat's flight path at 30 degrees or more and points within 60
    // degrees of the sidestep, that threat is dodged by moving along the heading, as strongly, instead of sideways:
    // the dodge no longer drives it into a corner, nor away from where it is going.
    let mut dodged_along = 0u32;
    {
        let heading = if rx != 0.0 || ry != 0.0 {
            (rx, ry)
        } else if ox != 0.0 || oy != 0.0 {
            (ox, oy)
        } else {
            (fload(&STEER[0]), fload(&STEER[1]))
        };
        let h = heading.0.hypot(heading.1);
        if h > 1.0e-3 && h.is_finite() && !threats.is_empty() {
            let (hx, hy) = (heading.0 / h, heading.1 / h);
            let (mut nmx, mut nmy, mut nbx, mut nby) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
            for &(ux, uy, px_, py_, missile) in threats.iter() {
                let s = px_.hypot(py_);
                // Out of the lane on the side the sidestep picked (never across the lane through the projectile):
                // the heading must point within 60 degrees of the sidestep, and so cross the lane.
                let across = (ux * hy - uy * hx).abs();
                let same_side = s > 0.0 && (hx * px_ + hy * py_) / s >= ALONG_MIN_CROSS;
                // Never for a guided missile (v0.41): it follows a steady move; only a sharp break across its path
                // beats it, so it keeps the sidestep (a Lightning was hit dodging a missile "along", v0.39).
                let (cx, cy) = if !missile && across >= ALONG_MIN_CROSS && same_side {
                    dodged_along += 1;
                    (hx * s, hy * s)
                } else {
                    (px_, py_)
                };
                if missile {
                    nmx += cx;
                    nmy += cy;
                } else {
                    nbx += cx;
                    nby += cy;
                }
            }
            (mx, my, bx, by) = (nmx, nmy, nbx, nby);
        }
    }
    // v0.74: braking replaces the shell sidesteps (none of the shells hits a braking ship)
    if braking || accelerating {
        (bx, by) = brake_vec;
    }
    ctx.threats = threats;
    ctx.my = my;
    ctx.mx = mx;
    ctx.bx = bx;
    ctx.by = by;
    ctx.braking = braking;
    ctx.brake_vec = brake_vec;
    ctx.accelerating = accelerating;
    ctx.ox = ox;
    ctx.oy = oy;
    ctx.ry = ry;
    ctx.rx = rx;
    ctx.dodged_along = dodged_along;
}

pub(super) unsafe fn rule_anticipation(ctx: &mut Steer) {
    let creature = ctx.creature;
    let sy = ctx.sy;
    let sx = ctx.sx;
    let radius = ctx.radius;
    let mut shots = std::mem::take(&mut ctx.shots);
    let mut pre_shots = std::mem::take(&mut ctx.pre_shots);
    let pf_vy = ctx.pf_vy;
    let pf_vx = ctx.pf_vx;
    let mut nearest_enemy = ctx.nearest_enemy;
    let mut nearest_enemy_x = ctx.nearest_enemy_x;
    let mut nearest_enemy_y = ctx.nearest_enemy_y;
    let mut soonest_missile = ctx.soonest_missile;
    let mut msoon = ctx.msoon;
    let mut bx = ctx.bx;
    let mut by = ctx.by;
    let dodges = ctx.dodges;
    let ly = ctx.ly;
    let low_weight = ctx.low_weight;
    let low = ctx.low;
    let wall_y = ctx.wall_y_2;
    let wall_x = ctx.wall_x_2;
    let shell_weight = ctx.shell_weight;
    let mut ex = ctx.ex;
    let mut ey = ctx.ey;
    let mut px = ctx.px;
    let mut py = ctx.py;
    let mut align_target = ctx.align_target;
    let mut along_tag = ctx.along_tag;
    let anti_bad = |x: f32, y: f32| {
        (x > 0.3 && sx > ARENA_X - DODGE_WALL_MIN)
            || (x < -0.3 && sx < -ARENA_X + DODGE_WALL_MIN)
            || (y > 0.3 && down_blocked(sy, pf_vy))
            || (y < -0.3 && ly < DODGE_HIGH_Y)
    };
    // 37. Shot anticipation v2 (v1.1, anticipate.rs): from 1.4 s before an enemy shot, full thrust across its line of
    // fire until its volley is past; most of the course, the rest from the ship's other pushes (whose side it picks
    // when nothing else decides). Missiles first.
    let anti = if dodges && soonest_missile >= MISSILE_FLIGHT_SECONDS {
        let bad = &anti_bad;
        // v1.13.1: an enemy within CLOSE_DISTANCE, the side away from it first (anticipate.rs AWAY_MIN)
        let away = if nearest_enemy.is_finite() && nearest_enemy < CLOSE_DISTANCE && nearest_enemy > 1.0 && nearest_enemy_x.is_finite() {
            // v1.38.91: not from a brawler's own target
            let own = ctx.brawl.is_some_and(|b| b.1 == nearest_enemy_x && b.2 == nearest_enemy_y);
            (!own).then(|| ((sx - nearest_enemy_x) / nearest_enemy, (sy - nearest_enemy_y) / nearest_enemy))
        } else {
            None
        };
        // v1.14.1: the soonest locked missile within MISSILE_SIDE_SECONDS, the side away from it first
        let missile_from = msoon.and_then(|(_, mx_, my_, _, _, mt)| {
            let (dx, dy) = (sx - mx_, sy - my_);
            let d = dx.hypot(dy);
            (mt.is_finite() && mt < MISSILE_SIDE_SECONDS && d.is_finite() && d > 1.0).then(|| (dx / d, dy / d))
        });
        // v1.14.5: free room from the ship along a direction (to the walls, the ground or the ceiling)
        let room = |dx: f32, dy: f32| dodge_room_along(sx, sy, dx, dy);
        let now_r = read::<f64>(CLOCK);
        // v1.38.67: no reversal for a new burst with rockets about (one side per volley)
        let steady = ctx.rocket_aim.is_none() && !ctx.rocket_urgent && ctx.volley_in.map_or(true, |i| i.shells && !i.launch);
        // v1.38.70: a side that leads to a 180 mm enemy
        let heavies = if ctx.heavy_light { ctx.heavies.clone() } else { Vec::new() };
        // v1.38.71: or that ends near an edge
        let trap = |x: f32, y: f32| {
            if heavy::dodge_leads_to(&heavies, (sx, sy), (pf_vx, pf_vy), (x, y)) {
                2
            } else {
                dodge_ends_at_edge((sx, sy), (pf_vx, pf_vy), (x, y)) as u8
            }
        };
        let plan = anticipate::plan(creature, now_r, pf_vx, pf_vy, radius, &shots, (px, py), &bad, &room, away, ctx.heavy_away, brawl::to_place(ctx), missile_from, &pre_shots, steady, boost::shot_ready(creature, now_r), &trap);
        // v1.38.67: the reversal before a burst, VOLLEY takes the new side too
        let fresh = plan.as_ref().filter(|a| steady && a.started && a.shot.big && !a.shot.going && matches!(a.why, "reverse" | "gaining" | "braking" | "other 180 mm" | "edge ahead"));
        if let Some(a) = fresh.filter(|a| ctx.volley.is_some_and(|(hx, hy)| hx * a.dx + hy * a.dy < 0.0)) {
            volley::take(creature, now_r, (a.dx, a.dy));
            ctx.volley = Some((a.dx, a.dy));
        }
        if let Some(a) = plan.as_ref().filter(|a| a.recrossed) {
            if DEBUG_LOG.load(Ordering::Relaxed) {
                log::info!(
                    "hf_elite_pilots: RECROSS {creature:#x} t {now_r:.2} | gun {:#x} | new burst, steady slide reversed | speed {:.0}",
                    a.shot.gun,
                    pf_vx.hypot(pf_vy)
                );
            }
            // VOLLEY holds the same new side
            volley::take(creature, now_r, (a.dx, a.dy));
            ctx.volley = ctx.volley.map(|_| (a.dx, a.dy));
        }
        plan
    } else {
        None
    };
    if let Some(a) = &anti {
        let n = px.hypot(py);
        let (rx_, ry_) = if n > 1.0e-3 { (px / n, py / n) } else { (0.0, 0.0) };
        // v1.6.1 gave a close shot (flight under 0.7 s) the whole course (v1.6 log: 24 % of the close shots came while
        // the course ran along the line of fire, hit 50 % of the time). v1.7.2: back to the v1.6 share for every shot
        // (the 1.6.1 values, set for the engines' delay, were never measured on their own; see anticipate.rs LEAD).
        // v1.38.67: a slide that has to gain speed (proximity shells) gets it too
        let share = if a.soft && !a.fast { PRE_SLIDE_SHARE } else { ANTICIPATE_SHARE };
        // v1.13.3 (ANTI_ALONG): part of the push along the line of fire, away from the gun
        let (ux, uy) = (a.shot.ux, a.shot.uy);
        let (mut adx, mut ady) = (a.dx, a.dy);
        // v1.38.67: before a proximity burst from under PROX_DISTANCE, away from the gun
        let prox_near = a.soft && a.shot.prox && a.shot.along < anticipate::PROX_DISTANCE;
        if (!a.soft || prox_near) && ctx.brawl.is_none() && ux.is_finite() && uy.is_finite() && adx * ux + ady * uy < ANTI_ALONG && !anti_bad(ux, uy) {
            let close = a.shot.flight < anticipate::NEAR_FLIGHT && a.shot.tau < ANTI_ALONG_LEAD;
            let toward_point = align_target.is_some_and(|(tx, ty, _)| {
                let d = (tx - sx).hypot(ty - sy).max(1.0);
                ((tx - sx) * ux + (ty - sy) * uy) / d > 0.2
            });
            if close || toward_point || prox_near {
                along_tag = if close || prox_near { "away" } else { "align" };
                let (bx, by) = (adx + ux * ANTI_ALONG, ady + uy * ANTI_ALONG);
                let b = bx.hypot(by).max(1.0e-6);
                (adx, ady) = (bx / b, by / b);
            }
        }
        let (cx2, cy2) = (adx * share + rx_ * (1.0 - share), ady * share + ry_ * (1.0 - share));
        let c = cx2.hypot(cy2);
        if c > 1.0e-3 {
            let mag = n.max(ANTICIPATE_PUSH);
            px = cx2 / c * mag;
            py = cy2 / c * mag;
        }
        let now_a = read::<f64>(CLOCK);
        // v1.28.0: a slide before the reversal (soft) gets no full power, overdrive or boost
        if a.fast {
            boost::full_power(creature, now_a, 0.2);
        }
        if !a.soft {
        boost::full_power(creature, now_a, 0.2);
        // v1.6: the last OVERDRIVE_SHOT_SECONDS before a close shot (flight under 0.7 s), the sprint's engines may
        // go past full power (the player boosted in 70 % of these moments, the allies 20 %), engines under
        // OVERDRIVE_SHOT_TEMPERATURE
        if a.boost && shots.iter().any(|sh| sh.flight < anticipate::NEAR_FLIGHT && sh.tau >= 0.0 && sh.tau < OVERDRIVE_SHOT_SECONDS) {
            boost::allow_overdrive(creature, now_a, 0.1, OVERDRIVE_SHOT_TEMPERATURE);
        }
        // not enough with full thrust alone (a near gun, a short flight): a short boost (v1.2: allowed up to 260
        // degrees, cut at 320, boost.rs)
        // v1.8.0: also when the side against the slide is blocked and it accelerates its slide instead
        if a.boost && (a.expected < a.need || a.accel) {
            boost::request_for_shot(creature, now_a);
        }
        }
        if a.started && DEBUG_LOG.load(Ordering::Relaxed) {
            log::info!(
                "hf_elite_pilots: ANTI {creature:#x} t {now_a:.2} | gun {:#x} shot in {:.2} s, flight {:.2} s, line {:+.2} {:+.2} | push {:+.2} {:+.2} ({}) | expected error {:.0} u, wanted {:.0} u | calibre {}{}{}{}",
                a.shot.gun,
                a.shot.tau,
                a.shot.flight,
                a.shot.ux,
                a.shot.uy,
                a.dx,
                a.dy,
                a.why,
                a.expected,
                a.need,
                a.shot.key,
                if a.shot.prox { " proximity" } else { "" },
                if a.shot.going { ", burst under way" } else { "" },
                if a.cross.is_finite() { format!(" | crossfire: second line at {:.0} deg, push across both", a.cross) } else { String::new() }
            );
        }
    }
    // v1.9.1: while the anticipation pushes, the shell sidestep (4.) no longer pushes against its side: one decision
    // per shot. Log of 09/12 21:50, ally 0x9d6dc070 at t 654: anticipation "accelerate" (+0.80 +0.60), shell
    // sidestep 6.0 toward +0.93 -0.36; the final course kept 58 % of the push across the line, its speed across went
    // from 76 to 85 u/s in 1.2 s instead of the 70 u of error planned, the shell hit an engine (135 -> 739 degrees),
    // the engines locked and two missiles finished the ship.
    let (mut ex, mut ey) = (ex, ey);
    if let Some(a) = &anti {
        let (sx_, sy_) = (bx * shell_weight, by * shell_weight);
        let against = sx_ * a.dx + sy_ * a.dy;
        if against < 0.0 {
            ex -= against * a.dx;
            ey -= against * a.dy;
        }
    }
    px += ex + wall_x * BOUNDARY_WEIGHT;
    py += ey + wall_y * BOUNDARY_WEIGHT - low * low_weight;
    ctx.shots = shots;
    ctx.pre_shots = pre_shots;
    ctx.nearest_enemy = nearest_enemy;
    ctx.nearest_enemy_x = nearest_enemy_x;
    ctx.nearest_enemy_y = nearest_enemy_y;
    ctx.soonest_missile = soonest_missile;
    ctx.msoon = msoon;
    ctx.bx = bx;
    ctx.by = by;
    ctx.px = px;
    ctx.py = py;
    ctx.align_target = align_target;
    ctx.along_tag = along_tag;
    ctx.anti = anti;
    ctx.ex_2 = ex;
    ctx.ey_2 = ey;
}

pub(super) unsafe fn rule_shell_tap(ctx: &mut Steer) {
    let creature = ctx.creature;
    let leaving = ctx.leaving;
    let sy = ctx.sy;
    let sx = ctx.sx;
    let radius = ctx.radius;
    let pf_vy = ctx.pf_vy;
    let mut msoon = ctx.msoon;
    let mut ry = ctx.ry;
    let mut rx = ctx.rx;
    let dodges = ctx.dodges;
    let vel_y = ctx.vel_y;
    let vel_x = ctx.vel_x;
    let ly = ctx.ly;
    let mut ctrace = std::mem::take(&mut ctx.ctrace);
    let mut vx = ctx.vx;
    let mut vy = ctx.vy;
    let mut ny = ctx.ny;
    let mut nx = ctx.nx;
    let anti_bad = |x: f32, y: f32| {
        (x > 0.3 && sx > ARENA_X - DODGE_WALL_MIN)
            || (x < -0.3 && sx < -ARENA_X + DODGE_WALL_MIN)
            || (y > 0.3 && down_blocked(sy, pf_vy))
            || (y < -0.3 && ly < DODGE_HIGH_Y)
    };
    // 54. v1.32.0, SHELLTAP (see SHELL_TAP_SECONDS): small boosts across a shell about to pass through the ship.
    let mut shell_tap = false;
    let missile_soon = msoon.is_some_and(|m| m.5.is_finite() && m.5 < MBEAM_SECONDS);
    // v1.33.0: under a missile (MBEAM) the shell about to hit is kept for MBEAM: (miss, seconds, side x, y)
    let mut beam_shell: Option<(f32, f32, f32, f32)> = None;
    if SHELL_TAP.load(Ordering::Relaxed) && dodges && !leaving && vel_x.is_finite() && vel_y.is_finite() {
        let now_t = read::<f64>(CLOCK);
        let lane = radius + SHELL_TAP_MARGIN;
        // the most dangerous shell: (relative miss, seconds, side x, y, line x, y)
        let mut worst: Option<(f32, f32, f32, f32, f32, f32)> = None;
        if let Ok(shells) = SHELLS.try_lock() {
            for (i, &(x, y, vx, vy)) in shells.list.iter().enumerate() {
                if shells.owners.get(i).is_some_and(|o| ctx.brawl_small.contains(o)) {
                    continue;
                }
                let (rx, ry) = (sx - x, sy - y);
                let (wx, wy) = (vx - vel_x, vy - vel_y);
                let w2 = wx * wx + wy * wy;
                if !(w2 > 1.0) {
                    continue;
                }
                let t = (rx * wx + ry * wy) / w2;
                if !(t > 0.0 && t < SHELL_TAP_SECONDS) {
                    continue;
                }
                let (cx, cy) = (rx - wx * t, ry - wy * t);
                let miss = cx.hypot(cy);
                if !(miss < lane) || worst.is_some_and(|w| w.0 <= miss) {
                    continue;
                }
                let v = vx.hypot(vy).max(1.0);
                let (lx, ly) = (vx / v, vy / v);
                // the side the ship passes on; dead centre: its slide across the line
                let (mut dx, mut dy) = (-ly, lx);
                let side = if miss > 1.0 { cx * dx + cy * dy } else { vel_x * dx + vel_y * dy };
                if side < 0.0 {
                    (dx, dy) = (-dx, -dy);
                }
                worst = Some((miss, t, dx, dy, lx, ly));
            }
        }
        if let Ok(mut g) = SHELL_TAPS.try_lock() {
            let m = g.get_or_insert_with(HashMap::new);
            if m.len() > 64 {
                m.retain(|_, e| (now_t - e.1).abs() < 10.0);
            }
            let e = m.get(&creature).copied().filter(|e| now_t >= e.0 - 10.0 && now_t - e.1 < 10.0);
            if let Some((until, next, cx, cy, lx, ly, v0)) = e {
                if now_t < until {
                    shell_tap = true;
                    let n = nx.hypot(ny);
                    let n = if n.is_finite() && n > 1.0e-3 { n } else { 1.0 };
                    nx = cx * n;
                    ny = cy * n;
                } else if until > 0.0 {
                    if DEBUG_LOG.load(Ordering::Relaxed) {
                        let v1 = vel_x * cx + vel_y * cy;
                        log::info!(
                            "hf_elite_pilots: SHELLTAP end {creature:#x} t {now_t:.2} | across {v0:+.0} -> {v1:+.0} u/s (line {lx:+.2} {ly:+.2})"
                        );
                    }
                    m.insert(creature, (0.0, next, cx, cy, lx, ly, v0));
                }
            }
            let next_ok = e.map_or(true, |e| now_t >= e.1);
            if missile_soon {
                // v1.33.0: MBEAM owns the course; it taps along its beam (see MBEAM_TAP_COS)
                if next_ok {
                    beam_shell = worst.map(|w| (w.0, w.1, w.2, w.3));
                }
            } else if !shell_tap && next_ok {
                if let Some((miss, t, dx, dy, lx, ly)) = worst {
                    let (dx, dy) = if anti_bad(dx, dy) && !anti_bad(-dx, -dy) && miss < radius * 0.5 { (-dx, -dy) } else { (dx, dy) };
                    // v1.38.45: never against the side of the volley
                    let (dx, dy) = if ctx.volley.is_some_and(|(hx, hy)| dx * hx + dy * hy < 0.0) { (-dx, -dy) } else { (dx, dy) };
                    if !anti_bad(dx, dy) && boost::tap(creature, now_t, SHELL_TAP_BOOST_SECONDS) {
                        boost::full_power(creature, now_t, SHELL_TAP_BOOST_SECONDS);
                        let v0 = vel_x * dx + vel_y * dy;
                        m.insert(
                            creature,
                            (now_t + SHELL_TAP_BOOST_SECONDS, now_t + SHELL_TAP_BOOST_SECONDS + SHELL_TAP_GAP, dx, dy, lx, ly, v0),
                        );
                        let n = nx.hypot(ny);
                        let n = if n.is_finite() && n > 1.0e-3 { n } else { 1.0 };
                        nx = dx * n;
                        ny = dy * n;
                        shell_tap = true;
                        if DEBUG_LOG.load(Ordering::Relaxed) {
                            log::info!(
                                "hf_elite_pilots: SHELLTAP {creature:#x} t {now_t:.2} | shell in {t:.2} s, miss {miss:.0} u (lane {lane:.0}) | across {v0:+.0} u/s, side {dx:+.2} {dy:+.2}"
                            );
                        }
                    }
                }
            }
        }
    }
    ctrace.push(("shelltap", nx, ny));
    ctx.msoon = msoon;
    ctx.ry = ry;
    ctx.rx = rx;
    ctx.ctrace = ctrace;
    ctx.vx = vx;
    ctx.vy = vy;
    ctx.ny = ny;
    ctx.nx = nx;
    ctx.shell_tap = shell_tap;
    ctx.beam_shell = beam_shell;
}

/// The enemy shells and rockets in the air; None when their list is busy.
/// v1.38.88: without those of the ships in `skip` (a brawler in contact: the 37 / 57 mm).
unsafe fn rounds_flying(now: f64, skip: &[usize]) -> Option<Vec<volley::Round>> {
    let mut shells = SHELLS.try_lock().ok()?;
    refresh_shells(&mut shells, now);
    let shells = &*shells;
    let round = |(i, &(x, y, vx, vy)): (usize, &(f32, f32, f32, f32))| {
        let rocket = shells.rockets.get(i).copied().unwrap_or(false);
        let from = || shells.owners.get(i).and_then(|&o| body_velocity(o)).unwrap_or((0.0, 0.0));
        volley::Round { x, y, vx, vy, rocket: rocket.then(from) }
    };
    let kept = |i: usize| !shells.owners.get(i).is_some_and(|o| skip.contains(o));
    Some(shells.list.iter().enumerate().filter(|r| kept(r.0)).map(round).collect())
}

/// v1.38.57 (fss.rs): what threatens the ship now.
pub(super) unsafe fn under_fire(ctx: &Steer, now: f64, missile_in: f32) -> fss::Threat {
    let coming = match (body_velocity(ctx.creature), rounds_flying(now, &[])) {
        (Some(v), Some(rounds)) => {
            volley::incoming((ctx.sx, ctx.sy), v, ctx.radius + SHELL_TAP_MARGIN, fss::SHELL_SECONDS, ROCKET_HORIZON, rounds.into_iter()).is_some()
        }
        // unknown: not safe
        _ => true,
    };
    if coming || missile_in < fss::MISSILE_SECONDS {
        fss::Threat::Fire
    } else if !ctx.shots.is_empty() || ctx.rocket_aim.is_some() {
        fss::Threat::Aimed
    } else {
        fss::Threat::None
    }
}

/// v1.38.45, VOLLEY (see volley.rs): what comes at the ship, and the side held against it. Rockets leaving toward it
/// start one at once, across their line; v1.38.55: a launcher about to fire too (GLIDE, see glide.rs).
pub(super) unsafe fn rule_volley_start(ctx: &mut Steer) {
    let creature = ctx.creature;
    let (sx, sy) = (ctx.sx, ctx.sy);
    let now = read::<f64>(CLOCK);
    let Some((vx, vy)) = body_velocity(creature) else { return };
    // a missile about to arrive: its rules have the course (rule_volley_hold lets go too)
    if ctx.leaving || ctx.msoon.is_some_and(|m| m.5.is_finite() && m.5 < MBEAM_SECONDS) {
        return;
    }
    let lane = ctx.radius + SHELL_TAP_MARGIN;
    let horizon = fload(&SHELL_HORIZON);
    if !(horizon > 0.0 && fload(&SHELL_WEIGHT) > 0.0) {
        return;
    }
    let Some(rounds) = rounds_flying(now, &ctx.brawl_small) else { return };
    let inc = volley::incoming((sx, sy), (vx, vy), lane, horizon, ROCKET_HORIZON, rounds.iter().copied());
    // a shell gun about to fire comes first (ANTI)
    ctx.rocket_aim = ctx.rocket_aim.filter(|_| ctx.dodges && ctx.shots.is_empty());
    if !glide::aim_counts(creature, now, ctx.rocket_aim.is_some(), inc.is_some()) {
        ctx.rocket_aim = None;
    }
    let aim = ctx.rocket_aim.map(|(_, i)| i);
    let seen = inc.or(aim);
    // v1.38.89: the side goes on until the launcher's salvo is over
    ctx.rocket_wait = seen.is_none()
        && volley::wait_next(creature, now, || ctx.enemy_ships.iter().any(|&e| live_ship(e) && foes::info(e, now).rockets && rockets_left(e) && aims_near(e, (sx, sy))));
    let mut side = volley::held(creature, now, seen.as_ref());
    let bad = |x: f32, y: f32| volley_blocked(sx, sy, vy, x, y);
    if let (Some((hx, hy)), true) = (side, seen.is_some() || ctx.rocket_wait) {
        if bad(hx, hy) {
            // the only change of side: a wall, the ground or the ceiling
            side = (!bad(-hx, -hy)).then_some((-hx, -hy));
            match side {
                Some(d) => volley::take(creature, now, d),
                None => volley::drop_side(creature),
            }
            if DEBUG_LOG.load(Ordering::Relaxed) {
                log::info!("hf_elite_pilots: VOLLEY {creature:#x} t {now:.2} | {hx:+.2} {hy:+.2} blocked at {sx:.0} {sy:.0}, now {side:?}");
            }
        }
    }
    if let (None, Some(i)) = (side, seen.as_ref().filter(|i| i.launch || i.count == 0)) {
        let enemies = &ctx.enemy_pos;
        let room = |x: f32, y: f32| {
            let foe = enemies.iter().any(|&(ex, ey)| {
                let (dx, dy) = (ex - sx, ey - sy);
                let d = dx.hypot(dy);
                d < VOLLEY_ENEMY_NEAR && dx * x + dy * y > 0.5 * d
            });
            // v1.38.50: nor toward a 180 mm enemy
            let heavy = ctx.heavy_away.is_some_and(|(ax, ay)| x * ax + y * ay < -BEAM_FOES_COS)
                || (ctx.heavy_light && heavy::dodge_leads_to(&ctx.heavies, (sx, sy), (vx, vy), (x, y)));
            if foe || heavy { 0.0 } else { dodge_room_along(sx, sy, x, y) }
        };
        side = volley::launch_side(i, (vx, vy), &bad, &room);
        if let Some((dx, dy)) = side {
            volley::take(creature, now, (dx, dy));
            if DEBUG_LOG.load(Ordering::Relaxed) {
                log::info!(
                    "hf_elite_pilots: VOLLEY {creature:#x} t {now:.2} | {} rocket(s) leaving, first in {:.2} s, line {:+.2} {:+.2} | side {dx:+.2} {dy:+.2}, slide {:+.0} u/s",
                    i.count, i.soonest, i.line.0, i.line.1, vx * dx + vy * dy
                );
            }
        }
    }
    let push = side.map_or((0.0, 0.0), |(x, y)| (x * glide::ACCEL, y * glide::ACCEL));
    let hull = ctx.radius + glide::URGENT_MARGIN;
    let hit = rounds.iter().any(|r| volley::rocket_hits(r, (sx, sy), (vx, vy), push, hull, glide::URGENT_SECONDS));
    ctx.rocket_urgent = glide::urgent(creature, now, hit);
    ctx.volley = side;
    ctx.volley_in = inc;
}

/// v1.38.93 (20:39 log, battle 4 +54.1 s: the slide went on 2 s and 500 u up for a salvo fired at someone else, 1835 u
/// away): the launcher `e` aims within SALVO_COS (20 degrees) of `s`.
unsafe fn aims_near(e: usize, s: (f32, f32)) -> bool {
    aims_at((read::<f32>(e + OFF_AI_AIM), read::<f32>(e + OFF_AI_AIM + 4)), (s.0 - read::<f32>(e + OFF_POS_X), s.1 - read::<f32>(e + OFF_POS_Y)))
}

const SALVO_COS: f32 = 0.94;

fn aims_at(aim: (f32, f32), to: (f32, f32)) -> bool {
    aim.0 * to.0 + aim.1 * to.1 > SALVO_COS * aim.0.hypot(aim.1) * to.0.hypot(to.1)
}

/// No way there for a dodge: a side edge, the ground or the ceiling (as `anti_bad`).
pub(super) fn volley_blocked(sx: f32, sy: f32, vy: f32, x: f32, y: f32) -> bool {
    (x > 0.3 && sx > ARENA_X - DODGE_WALL_MIN)
        || (x < -0.3 && sx < -ARENA_X + DODGE_WALL_MIN)
        || (y > 0.3 && down_blocked(sy, vy))
        || (y < -0.3 && sy < DODGE_HIGH_Y)
}

/// v1.38.45: an enemy this close on a side makes it the worse one at a rocket launch.
pub(crate) const VOLLEY_ENEMY_NEAR: f32 = 500.0;

/// v1.38.45: the course stays on the side of the volley. A volley of shells takes the side the course has when they
/// come (as before); from then on nothing turns it round but a wall or a missile.
pub(super) unsafe fn rule_volley_hold(ctx: &mut Steer) {
    let creature = ctx.creature;
    let missile_soon = ctx.msoon.is_some_and(|m| m.5.is_finite() && m.5 < MBEAM_SECONDS);
    let n = ctx.nx.hypot(ctx.ny);
    if ctx.leaving || !ctx.dodges || !(n.is_finite() && n > 1.0e-3) {
        return;
    }
    if missile_soon {
        // the missile rules have the course; the side is taken afresh after them
        volley::drop_side(creature);
        ctx.volley = None;
        return;
    }
    let now = read::<f64>(CLOCK);
    let (cx, cy) = (ctx.nx / n, ctx.ny / n);
    let (vx, vy) = (ctx.vel_x, ctx.vel_y);
    if ctx.volley.is_none() {
        let Some(i) = ctx.volley_in.filter(|i| i.line != (0.0, 0.0)) else { return };
        let (px, py) = (-i.line.1, i.line.0);
        let lean = cx * px + cy * py;
        let slide = vx * px + vy * py;
        // a course along the line picks no side: the slide does
        let s = if lean.abs() >= 0.3 || !slide.is_finite() { lean } else { slide };
        let (dx, dy) = if s >= 0.0 { (px, py) } else { (-px, -py) };
        let bad = |x: f32, y: f32| volley_blocked(ctx.sx, ctx.sy, vy, x, y);
        let (dx, dy) = if bad(dx, dy) && !bad(-dx, -dy) { (-dx, -dy) } else { (dx, dy) };
        if bad(dx, dy) {
            return;
        }
        volley::take(creature, now, (dx, dy));
        ctx.volley = Some((dx, dy));
        if DEBUG_LOG.load(Ordering::Relaxed) {
            log::info!(
                "hf_elite_pilots: VOLLEY {creature:#x} t {now:.2} | {} round(s), first in {:.2} s, line {:+.2} {:+.2} | side {dx:+.2} {dy:+.2}, slide {:+.0} u/s",
                i.count, i.soonest, i.line.0, i.line.1, vx * dx + vy * dy
            );
        }
    }
    let Some((hx, hy)) = ctx.volley else { return };
    if cx * hx + cy * hy < volley::KEEP_COS {
        ctx.nx = hx * n;
        ctx.ny = hy * n;
        ctx.volley_on = true;
    }
    if let Some(i) = ctx.volley_in {
        // v1.38.55: against rockets alone, only when one is about to hit (else rule_glide)
        if i.shells || ctx.rocket_urgent {
            boost::full_power(creature, now, 0.2);
        }
        if ctx.rocket_urgent {
            boost::request_for_shot(creature, now);
        }
    }
    let (nx, ny) = (ctx.nx, ctx.ny);
    ctx.ctrace.push(("volley", nx, ny));
}

/// v1.38.70: an unlocked missile passing at least this much sooner (s) than the soonest locked one comes first.
const STRAY_BEFORE: f32 = 0.3;

/// v1.38.59: per ship, the unlocked missile it dodges, the side taken, last tick.
static STRAY_FIRST: Mutex<Option<HashMap<usize, (usize, f32, f32, f64)>>> = Mutex::new(None);

/// v1.38.59, STRAYFIRST (Stereosourcil's correction, 30/12 18:20 log: "Meme si le missile ne le suivait pas, pourquoi ne
/// l'a t'il pas evite?"): VOLLEY and SHELLTAP gave way to a missile locked on the ship only. One locked on the player was
/// about to pass on A2; its side was right, the 57 mm shells' side was the opposite one and held until the hit (-21 %).
/// A missile about to pass on the ship (within its radius + SHELL_TAP_MARGIN at the present speeds, < STRAY_HORIZON) now
/// has the course until it has passed, on the side first taken; the shells are dodged on the side that agrees with it.
/// A locked missile's rules, run after this one, still come first; v1.38.70: only when it arrives first. In the
/// 31/12 16:44 log (t 252.2) MBEAM took the course back for a locked missile 2.9 s away, the power fell, and the
/// unlocked one, 1 s away, hit: destroyed. While this rule holds the course, the locked missiles' rules wait.
pub(super) unsafe fn rule_stray_first(ctx: &mut Steer) {
    let creature = ctx.creature;
    let n = ctx.nx.hypot(ctx.ny);
    let locked = ctx.msoon.map(|m| m.5).filter(|t| t.is_finite() && *t < MBEAM_SECONDS);
    if ctx.leaving || !ctx.dodges || ctx.stray_sides.is_empty() || !(n.is_finite() && n > 1.0e-3) {
        return;
    }
    let now = read::<f64>(CLOCK);
    let Ok(mut g) = STRAY_FIRST.try_lock() else { return };
    let m = g.get_or_insert_with(HashMap::new);
    if m.len() > 64 {
        m.retain(|_, e| (now - e.3).abs() < 10.0);
    }
    let held = m.get(&creature).copied().filter(|e| now >= e.3 && now - e.3 < 0.5);
    let is_held = |body: usize| held.is_some_and(|h| h.0 == body);
    let lane = ctx.radius + SHELL_TAP_MARGIN;
    let first = ctx.stray_sides.iter().filter(|s| s.2 < lane || is_held(s.0)).min_by(|a, b| a.1.total_cmp(&b.1)).copied();
    let Some((body, t, miss, fresh_x, fresh_y)) = first else { return };
    if !before_locked(t, locked, is_held(body)) {
        return;
    }
    let bad = |x: f32, y: f32| volley_blocked(ctx.sx, ctx.sy, ctx.vel_y, x, y);
    let kept = held.filter(|h| h.0 == body && !bad(h.1, h.2)).map(|h| (h.1, h.2));
    let (dx, dy) = kept.unwrap_or((fresh_x, fresh_y));
    if bad(dx, dy) {
        return;
    }
    m.insert(creature, (body, dx, dy, now));
    drop(g);
    // the shells on the same side as the missile, now and after it
    let shells = ctx.volley;
    if let Some((hx, hy)) = shells.filter(|&(hx, hy)| hx * dx + hy * dy < 0.0 && !bad(-hx, -hy)) {
        volley::take(creature, now, (-hx, -hy));
        ctx.volley = Some((-hx, -hy));
    }
    let (cx, cy) = stray_course((ctx.nx / n, ctx.ny / n), (dx, dy), ctx.volley);
    ctx.nx = cx * n;
    ctx.ny = cy * n;
    ctx.stray_first = true;
    boost::full_power(creature, now, 0.2);
    if !is_held(body) && DEBUG_LOG.load(Ordering::Relaxed) {
        log::info!(
            "hf_elite_pilots: STRAYFIRST {creature:#x} t {now:.2} | missile {body:#x} passes in {t:.2} s at {miss:.0} u | side {dx:+.2} {dy:+.2}, course {cx:+.2} {cy:+.2} | shells {shells:.2?} -> {:.2?}",
            ctx.volley
        );
    }
    ctx.ctrace.push(("strayfirst", ctx.nx, ctx.ny));
}

/// v1.38.70: the missile passing in `t` s comes before the soonest locked one (s).
fn before_locked(t: f32, locked: Option<f32>, held: bool) -> bool {
    locked.map_or(true, |l| t + if held { 0.0 } else { STRAY_BEFORE } <= l)
}

/// The course kept when it already leads to the missile's side; else that side, leaning to the shells' when it agrees.
fn stray_course((cx, cy): (f32, f32), (dx, dy): (f32, f32), shells: Option<(f32, f32)>) -> (f32, f32) {
    if cx * dx + cy * dy >= volley::KEEP_COS {
        return (cx, cy);
    }
    let (hx, hy) = shells.filter(|&(hx, hy)| hx * dx + hy * dy > 0.0).unwrap_or((0.0, 0.0));
    let (x, y) = (dx + 0.5 * hx, dy + 0.5 * hy);
    let l = x.hypot(y).max(1.0e-6);
    (x / l, y / l)
}

/// v1.38.55, GLIDE (see glide.rs): against rockets alone, the ship slides across their line gaining speed gently, from
/// before the launch. Any missile, shell or guard rule holding the course comes first, and a rocket about to hit takes
/// full power (rule_volley_hold).
pub(super) unsafe fn rule_glide(ctx: &mut Steer) {
    let creature = ctx.creature;
    let now = read::<f64>(CLOCK);
    if let Some(line) = glide::note(creature, now) {
        if DEBUG_LOG.load(Ordering::Relaxed) {
            log::info!("hf_elite_pilots: {line}");
        }
    }
    let Some(side) = ctx.volley else { return };
    let rockets = ctx.volley_in.map_or(ctx.rocket_aim.is_some() || ctx.rocket_wait, |i| !i.shells);
    let missile = ctx.last_break || (ctx.missiles_on_us > 0 && ctx.soonest_missile < ctx.break_window);
    let guarded = ctx.mbeam || ctx.salvo || ctx.mjink || ctx.flee || ctx.upturn || ctx.cross || ctx.tight || ctx.mguard || ctx.stray_first || ctx.stray_level || ctx.gguard || ctx.ownm || ctx.ground;
    if !rockets || missile || guarded || ctx.rocket_urgent || ctx.leaving || !ctx.dodges || !ctx.shots.is_empty() || !sprint::enabled() || !boost::hooked() {
        return;
    }
    let (Some(v), Some(ratio)) = (body_velocity(creature), glide::ratio(creature)) else { return };
    let shot_in = if ctx.volley_in.is_none() { ctx.rocket_aim.map(|a| a.0) } else { None };
    // between two rockets of a salvo it goes on speeding up
    let flying = ctx.volley_in.is_some() || ctx.rocket_wait;
    let across = v.0 * side.0 + v.1 * side.1;
    // v1.38.89: short taps of the boost when it gains too little
    let mut tapping = false;
    if flying {
        let (wanted, under_way) = glide::tap(creature, now, across);
        tapping = under_way;
        if wanted && boost::tap_from(creature, now, glide::TAP_SECONDS, glide::TAP_TEMPERATURE) {
            glide::tapped(creature, now);
            tapping = true;
            if DEBUG_LOG.load(Ordering::Relaxed) {
                log::info!("hf_elite_pilots: GLIDETAP {creature:#x} t {now:.2} | across {across:.0} u/s | {:.0} deg", boost::temperature(creature).unwrap_or(f32::NAN));
            }
        }
    }
    let accel = if tapping { glide::TAP_ACCEL } else { glide::ACCEL };
    let Some((x, y, speed)) = glide::course(v, side, flying, accel, ratio) else { return };
    let n = ctx.nx.hypot(ctx.ny);
    let n = if n.is_finite() && n > 1.0e-3 { n } else { 1.0 };
    (ctx.nx, ctx.ny) = (x * n, y * n);
    ctx.glide = true;
    ctx.ctrace.push(("glide", x * n, y * n));
    if let Some(line) = glide::order(creature, now, speed, across, shot_in) {
        if DEBUG_LOG.load(Ordering::Relaxed) {
            log::info!("hf_elite_pilots: {line}");
        }
    }
}

pub(super) unsafe fn rule_close_gun_guard(ctx: &mut Steer) {
    let sx = ctx.sx;
    let sy = ctx.sy;
    let vel_y = ctx.vel_y;
    let vel_x = ctx.vel_x;
    let close_gun = ctx.close_gun;
    let mut ctrace = std::mem::take(&mut ctx.ctrace);
    let mut ny = ctx.ny;
    let mut nx = ctx.nx;
    // 46. v1.14.2, close gun guard (see CLOSE_GUN_DEG): the course never points at a gun about to fire from close by.
    let mut gguard = false;
    if let Some((gx_, gy_)) = close_gun {
        let (tx, ty) = (gx_ - sx, gy_ - sy);
        let d = tx.hypot(ty);
        let n = nx.hypot(ny);
        if d.is_finite() && d > 1.0 && n.is_finite() && n > 1.0e-3 {
            let (ux, uy) = (tx / d, ty / d);
            let (cx, cy) = (nx / n, ny / n);
            let edge = CLOSE_GUN_GUARD_DEG.to_radians();
            if cx * ux + cy * uy > edge.cos() {
                // v1.23.2: the side the ship slides to across the gun line (see CLOSE_GUN_SLIDE), else the side the
                // course already leans to; dead ahead: right
                let slide = if vel_x.is_finite() && vel_y.is_finite() { vel_x * uy - vel_y * ux } else { 0.0 };
                let side = if slide.abs() >= CLOSE_GUN_SLIDE && !ctx.volley_on {
                    if slide > 0.0 { 1.0 } else { -1.0 }
                } else if cx * uy - cy * ux > 0.0 {
                    1.0
                } else {
                    -1.0
                };
                let (c, sn) = (edge.cos(), edge.sin() * side);
                nx = (ux * c + uy * sn) * n;
                ny = (-ux * sn + uy * c) * n;
                gguard = true;
            }
        }
    }
    ctrace.push(("gguard", nx, ny));
    ctx.ctrace = ctrace;
    ctx.ny = ny;
    ctx.nx = nx;
    ctx.gguard = gguard;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_missile_first() {
        // 31/12 16:44 log, t 252.2: the unlocked one 1 s away, the locked one 2.85 s
        assert!(before_locked(1.0, Some(2.85), false) && before_locked(1.0, None, false));
        // the locked one first, or both together: its rules, unless the other is being dodged already
        assert!(!before_locked(1.0, Some(0.8), true) && !before_locked(1.0, Some(1.2), false) && before_locked(1.0, Some(1.2), true));
    }

    #[test]
    fn salvos_for_someone_else() {
        // 20:39 log, t 430.6: rockets leave at -48 +76 from 893 -651, the ally is at -747 -1486
        assert!(!aims_at((-48.0, 76.0), (-1640.0, -835.0)) && aims_at((-0.9, -0.5), (-1640.0, -835.0)) && !aims_at((0.0, 0.0), (1.0, 0.0)));
    }

    #[test]
    fn stray_missile_comes_before_the_shells() {
        // 30/12 18:20 log, t 15.3: A2 slides toward the path of the player's missile, side of the shells +0.75 +0.66
        let (t, miss) = passing((318.0, -378.0), (256.0, -108.0), (85.0, 70.0)).unwrap();
        assert!(t < 2.1 && miss < 60.0);
        let side = (-0.39, -0.92);
        let (x, y) = stray_course((0.75, 0.66), side, Some((-0.75, -0.66)));
        assert!(x * side.0 + y * side.1 > 0.95);
        // Stereosourcil's own course there
        assert!(x * -0.335 + y * -0.942 > 0.9);
        // a course already on that side stays; a missile going away is no threat
        assert_eq!(stray_course((0.0, -1.0), side, None), (0.0, -1.0));
        assert!(passing((-318.0, 378.0), (256.0, -108.0), (0.0, 0.0)).is_none());
    }
}
