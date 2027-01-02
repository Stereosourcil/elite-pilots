//! The arena edges: ceiling, side walls, minimum altitude, retreat room, high / wall guards, back to the middle, ground guard.
//! Split out of lib.rs (v1.38.0): each function is one numbered rule of the steering tick, run in order by
//! steer::artillery_steer; what a rule leaves for the later ones is kept in `Steer`.

#![allow(unused_mut, unused_variables, unused_assignments)]

use super::*;

/// The push back from the ceiling, at full strength, is this many times the side edges' (v0.53: a ship stayed
/// pinned at y -1990 for 5 s despite it).
pub(crate) const CEILING_STRENGTH: f32 = 2.0;
/// Wall guard (v0.54): with less than WALL_GUARD_ROOM to a side edge, the flight's push toward it fades, to nothing
/// at WALL_GUARD_MIN, and turns vertical, away from the group's height. A Standard ally fled into the left wall
/// (x -1000, enemies at x -200) and died there to three missiles with no room left.
pub(crate) const WALL_GUARD_ROOM: f32 = 1100.0; // v0.65: was 1000
/// Fleeing sideways higher than this, part of the flight goes back down toward the middle (v0.35): with no
/// vertical part at all the stock AI kept the ship pinned under the ceiling (y -1950..-1987) for seconds.
#[allow(dead_code)]
pub(crate) const SIDEWAYS_CEILING_Y: f32 = -1650.0;
pub(crate) const SIDEWAYS_DESCENT: f32 = 0.6;
/// Descent share at SIDEWAYS_HIGH_Y, growing to SIDEWAYS_DESCENT at CEILING_Y (v0.44).
pub(crate) const SIDEWAYS_DESCENT_MIN: f32 = 0.15;
/// Sliding along a side wall goes away from the group vertically once it is at least this much higher or lower.
pub(crate) const WALL_SLIDE_MIN_DY: f32 = 100.0;
/// v1.12.1 ground guard: at its current fall speed, the ship would pass GROUND_FLOOR_Y within this many seconds.
pub(crate) const GROUND_LOOKAHEAD: f32 = 2.0;
/// Falling at this speed (u/s) or more, the course is turned fully up; slower, in proportion (at least GROUND_UP_MIN).
pub(crate) const GROUND_FALL_SPEED: f32 = 120.0;
pub(crate) const GROUND_UP_MIN: f32 = 0.3;

/// A safe open-space point (v0.45) stays at least this far above (or below) the enemy group, like the ship.
pub(crate) const OPEN_SAFE_DY: f32 = 300.0;
/// Middle height the slide heads for when it has no better clue (the ground's height changes from map to map).
pub(crate) const MID_Y: f32 = -1000.0;
/// ...unless the enemy group is inward within these distances.
pub(crate) const CENTER_BLOCK_DX: f32 = 800.0;
pub(crate) const CENTER_BLOCK_DY: f32 = 500.0;


pub(super) unsafe fn rule_ceiling_and_walls(ctx: &mut Steer) {
    let creature = ctx.creature;
    let sx = ctx.sx;
    let sy = ctx.sy;
    let mut close_guns = std::mem::take(&mut ctx.close_guns);
    let idle_far = ctx.idle_far;
    let foes_center = ctx.foes_center;
    // 9. Away from the ceiling and the side edges of the arena, actively (a ship pinned there cannot dodge).
    let mut wall_x = 0.0f32;
    let mut wall_y = 0.0f32;
    if sx > EDGE_X {
        wall_x = -((sx - EDGE_X) / EDGE_DEPTH).min(1.0);
    } else if sx < -EDGE_X {
        wall_x = ((-EDGE_X - sx) / EDGE_DEPTH).min(1.0);
    }
    // v0.61: where a climbing ship will be in CLIMB_LOOKAHEAD s (its own y when level or going down)
    let (vel_x, vel_y) = ship_velocity(creature, read::<f64>(CLOCK), sx, sy);
    let climb_vy = if vel_y.is_finite() { vel_y } else { 0.0 };
    let ly = sy + climb_vy.min(0.0) * CLIMB_LOOKAHEAD;
    let climb_braked = ly < sy - 1.0 && ly < HIGH_GUARD_Y;
    // v1.14.2: the nearest gun about to fire from close by (see CLOSE_GUN_DISTANCE); while there is one, nothing
    // sends the ship up toward the enemies (under_foes, side_up, WALL-UP)
    let close_gun: Option<(f32, f32)> =
        close_guns.iter().filter(|g| g.2.is_finite()).min_by(|a, b| a.2.total_cmp(&b.2)).map(|g| (g.0, g.1));
    // v1.11.0: a course (unit) that takes the ship under the enemy group, and the way out on its own side and up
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
    let mut wall_up = false;
    if ly < CEILING_Y {
        wall_y = ((CEILING_Y - ly) / EDGE_DEPTH).min(1.0) * CEILING_STRENGTH; // y grows downward: positive = down
    }
    let crowd_weight = if idle_far { 0.0 } else { fload(&CROWD_WEIGHT) };
    ctx.close_guns = close_guns;
    ctx.wall_x = wall_x;
    ctx.wall_y = wall_y;
    ctx.vel_x = vel_x;
    ctx.vel_y = vel_y;
    ctx.climb_vy = climb_vy;
    ctx.ly = ly;
    ctx.climb_braked = climb_braked;
    ctx.close_gun = close_gun;
    ctx.wall_up = wall_up;
    ctx.crowd_weight = crowd_weight;
}

pub(super) unsafe fn rule_min_altitude(ctx: &mut Steer) -> bool {
    let creature = ctx.creature;
    let leaving = ctx.leaving;
    let sy = ctx.sy;
    let hp = ctx.hp;
    let care = ctx.care;
    let retreat = ctx.retreat;
    let mut ky = ctx.ky;
    let mut kx = ctx.kx;
    let mut ay = ctx.ay;
    let mut ax = ctx.ax;
    let mut reloading = ctx.reloading;
    let mut fx = ctx.fx;
    let mut fy = ctx.fy;
    let mut cx_ = ctx.cx_;
    let mut cy_ = ctx.cy_;
    let mut missiles_on_us = ctx.missiles_on_us;
    let mut soonest_missile = ctx.soonest_missile;
    let mut missiles_tracking = ctx.missiles_tracking;
    let mut shells_in = ctx.shells_in;
    let mut shell_threat = ctx.shell_threat;
    let mut gx = ctx.gx;
    let mut gy = ctx.gy;
    let mut open_at = ctx.open_at;
    let missile_close = ctx.missile_close;
    let mut spx = ctx.spx;
    let mut spy = ctx.spy;
    let mut ry = ctx.ry;
    let mut rx = ctx.rx;
    let foes_center = ctx.foes_center;
    let keeps_away = ctx.keeps_away;
    let dodges = ctx.dodges;
    let flank_weight = ctx.flank_weight;
    let mut wall_x = ctx.wall_x;
    let mut wall_y = ctx.wall_y;
    let vel_y = ctx.vel_y;
    let vel_x = ctx.vel_x;
    let crowd_weight = ctx.crowd_weight;
    // 10. Minimum altitude: low down the ship cannot dodge downward and takes fire from above.
    let low_weight = fload(&LOW_WEIGHT);
    let low = if low_weight > 0.0 && sy > LOW_FLOOR_Y { ((sy - LOW_FLOOR_Y) / LOW_DEPTH).min(1.0) } else { 0.0 };
    if !dodges
        && low == 0.0
        && (fx == 0.0 && fy == 0.0 || flank_weight == 0.0)
        && (cx_ == 0.0 && cy_ == 0.0 || crowd_weight == 0.0)
        && wall_x == 0.0
        && wall_y == 0.0
        && open_at.is_none()
        && spx == 0.0
        && spy == 0.0
        && rx == 0.0
        && ry == 0.0
    {
        record_stock(creature, hp, retreat, leaving, missiles_on_us, soonest_missile, shells_in, reloading);
        return false;
    }
    // An emergency (a locked missile in its last second or so, a shell headed for the middle of the ship): a short
    // engine boost along the sidestep.
    let now_clock = read::<f64>(CLOCK);
    if dodges
        // v0.80: for missiles only in their last MISSILE_BOOST_SECONDS (the player boosts 1.2 to 0.5 s before impact;
        // an earlier boost left it cooling down when it mattered)
        && (soonest_missile < MISSILE_BOOST_SECONDS
            || shell_threat > BOOST_SHELL_THREAT)
    {
        // v1.38.58: short and at the player's strength when something is about to hit
        boost::last_moment(creature, now_clock);
    }
    let boosting = boost::active(creature, now_clock);
    // Flying out: nothing may hold it in the arena or send it back to the fight.
    let (mut kx, mut ky, ax, ay, fx, fy, cx_, cy_, gx, gy, wall_x, wall_y) = if leaving {
        (0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0)
    } else {
        (kx, ky, ax, ay, fx, fy, cx_, cy_, gx, gy, wall_x, wall_y)
    };
    let sideways_low = sy > SIDEWAYS_LOW_Y && foes_center.1 < sy - SIDEWAYS_ABOVE;
    let sideways_high = sy < SIDEWAYS_HIGH_Y && foes_center.1 > sy + SIDEWAYS_ABOVE;
    let sideways = retreat && !leaving && foes_center.1.is_finite() && (sideways_low || sideways_high);
    let mut keep_weight = if keeps_away { fload(&KEEP_AWAY_WEIGHT) * care } else { 0.0 };
    // Heading for open space (not while fleeing sideways): fleeing straight away from the group counts half, or it
    // pins the ship to a wall again.
    // A missile is following it (v0.33): the maneuvering box comes before fleeing straight away (which drove a ship
    // into the ceiling with two missiles on it).
    let full_keep_weight = keep_weight;
    if retreat && ((open_at.is_some() && !sideways) || missiles_tracking > 0) {
        keep_weight *= 0.5;
    }
    // A missile about to hit comes before the flight (v0.55).
    let missile_first = soonest_missile < MISSILE_FLIGHT_SECONDS;
    if missile_first {
        keep_weight = keep_weight.min(full_keep_weight * MISSILE_FLIGHT_SHARE);
    }
    ctx.reloading = reloading;
    ctx.missiles_on_us = missiles_on_us;
    ctx.soonest_missile = soonest_missile;
    ctx.missiles_tracking = missiles_tracking;
    ctx.shells_in = shells_in;
    ctx.shell_threat = shell_threat;
    ctx.open_at = open_at;
    ctx.spx = spx;
    ctx.spy = spy;
    ctx.ry = ry;
    ctx.rx = rx;
    ctx.low_weight = low_weight;
    ctx.low = low;
    ctx.now_clock = now_clock;
    ctx.boosting = boosting;
    ctx.kx_2 = kx;
    ctx.ky_2 = ky;
    ctx.ax_2 = ax;
    ctx.ay_2 = ay;
    ctx.fx_2 = fx;
    ctx.fy_2 = fy;
    ctx.cx_2 = cx_;
    ctx.cy_2 = cy_;
    ctx.gx_2 = gx;
    ctx.gy_2 = gy;
    ctx.wall_x_2 = wall_x;
    ctx.wall_y_2 = wall_y;
    ctx.sideways_low = sideways_low;
    ctx.sideways_high = sideways_high;
    ctx.sideways = sideways;
    ctx.keep_weight = keep_weight;
    ctx.missile_first = missile_first;
    true
}

pub(super) unsafe fn rule_retreat_room(ctx: &mut Steer) {
    let sx = ctx.sx;
    let sy = ctx.sy;
    let retreat = ctx.retreat;
    let mut missiles_on_us = ctx.missiles_on_us;
    let foes_center = ctx.foes_center;
    let close_gun = ctx.close_gun;
    let mut wall_up = ctx.wall_up;
    let mut ky = ctx.ky_2;
    let mut kx = ctx.kx_2;
    let sideways_high = ctx.sideways_high;
    let sideways = ctx.sideways;
    // 11. A retreat must not pin the ship against the ceiling, the floor or a side edge: the part of the flight that
    // pushes into a nearby boundary is turned along it, toward the side with the most room.
    let mut slid = false;
    let mut cornered = false;
    let mut wall_slide = false;
    if sideways {
        let total = kx.hypot(ky).max(1.0);
        let mut dir = if (sx - foes_center.0).abs() > 50.0 { (sx - foes_center.0).signum() } else { -sx.signum() };
        // room up to the arena's real side edge (v0.45; it was EDGE_X, 350 short: a ship at x 1100 saw no room)
        let room = if dir > 0.0 { ARENA_X - sx } else { sx + ARENA_X };
        if room < SIDEWAYS_MIN_ROOM {
            dir = -dir;
        }
        kx = dir * total;
        // high up (v0.44): comes down while fleeing sideways, a little from SIDEWAYS_HIGH_Y, more near the ceiling
        // (it used to stay high, above the enemies, and only came down past SIDEWAYS_CEILING_Y)
        ky = if sideways_high {
            let t = ((SIDEWAYS_HIGH_Y - sy) / (SIDEWAYS_HIGH_Y - CEILING_Y)).clamp(0.0, 1.0);
            (SIDEWAYS_DESCENT_MIN + (SIDEWAYS_DESCENT - SIDEWAYS_DESCENT_MIN) * t) * total
        } else {
            0.0
        };
    } else if retreat {
        let near_top = sy < CEILING_Y + SLIDE_ROOM;
        let near_bottom = sy > GROUND_FLOOR_Y - SLIDE_ROOM;
        // A side wall only from EDGE_X (v0.45): from EDGE_X - SLIDE_ROOM (x 850, 650 short of the real edge) a ship
        // was held sliding up and down a wall that was not there, with the whole top of the arena empty.
        let near_right = sx > EDGE_X;
        let near_left = sx < -EDGE_X;
        // In a corner, sliding cancels itself out (one wall sends it back toward the other, and toward the
        // enemies): the whole flight goes vertical instead, up out of a low corner, down toward the middle
        // from a high one (v0.25).
        if (near_bottom || near_top) && (near_right || near_left) {
            let total = kx.hypot(ky);
            kx = 0.0;
            ky = if near_bottom { -total } else { total };
            cornered = true;
        } else if (near_top && ky < 0.0) || (near_bottom && ky > 0.0) {
            let lost = ky.abs();
            ky = 0.0;
            let mut dir = if kx.abs() > 0.05 { kx.signum() } else { -sx.signum() };
            if (dir > 0.0 && near_right) || (dir < 0.0 && near_left) {
                dir = -dir; // cornered: the other way along the wall
            }
            kx += dir * lost;
            slid = true;
        }
        if (near_right && kx > 0.0) || (near_left && kx < 0.0) {
            // Along a side wall (v0.37): the whole flight goes along it, away from the group vertically (up if the
            // enemies are lower, down if higher); before, the leftover pushes held a ship at mid-height there.
            let total = kx.hypot(ky);
            kx = 0.0;
            // v1.11.0: the enemies above, up toward their height on this side (was down, away from them: under them)
            let mut dir = if foes_center.1.is_finite() && (sy - foes_center.1).abs() > WALL_SLIDE_MIN_DY {
                if sy > foes_center.1 && close_gun.is_none() && missiles_on_us > 0 {
                    wall_up = true;
                    -1.0
                } else {
                    1.0
                }
            } else if ky.abs() > 0.05 {
                ky.signum()
            } else {
                (MID_Y - sy).signum()
            };
            if (dir < 0.0 && near_top) || (dir > 0.0 && near_bottom) {
                dir = -dir;
            }
            ky = dir * total;
            slid = true;
            wall_slide = true;
        }
    }
    ctx.missiles_on_us = missiles_on_us;
    ctx.wall_up = wall_up;
    ctx.ky_2 = ky;
    ctx.kx_2 = kx;
    ctx.slid = slid;
    ctx.cornered = cornered;
    ctx.wall_slide = wall_slide;
}

pub(super) unsafe fn rule_high_guard(ctx: &mut Steer) {
    let leaving = ctx.leaving;
    let sx = ctx.sx;
    let foes_center = ctx.foes_center;
    let ly = ctx.ly;
    let mut kx = ctx.kx_2;
    let mut ky = ctx.ky_2;
    // 20. High guard (v0.53): high up, the flight from the enemies turns sideways instead of climbing further.
    let high_share = ((HIGH_GUARD_Y - ly) / HIGH_GUARD_FADE).clamp(0.0, 1.0);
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
    let mut high_guarded = false;
    if !leaving && high_share > 0.0 && ky < 0.0 {
        let lost = -ky * high_share;
        ky += lost;
        kx += side_dir(kx) * lost;
        high_guarded = true;
    }
    ctx.kx_2 = kx;
    ctx.ky_2 = ky;
    ctx.high_share = high_share;
    ctx.high_guarded = high_guarded;
}

pub(super) unsafe fn rule_wall_guard(ctx: &mut Steer) {
    let leaving = ctx.leaving;
    let sx = ctx.sx;
    let sy = ctx.sy;
    let mut missiles_on_us = ctx.missiles_on_us;
    let foes_center = ctx.foes_center;
    let ly = ctx.ly;
    let close_gun = ctx.close_gun;
    let mut wall_up = ctx.wall_up;
    let mut kx = ctx.kx_2;
    let mut ky = ctx.ky_2;
    // 21. Wall guard (v0.54): the flight does not run into a side edge, it turns up or down before it gets there.
    let mut wall_guarded = false;
    if !leaving && kx != 0.0 {
        let room = if kx > 0.0 { ARENA_X - sx } else { sx + ARENA_X };
        let keep = ((room - WALL_GUARD_MIN) / (WALL_GUARD_ROOM - WALL_GUARD_MIN)).clamp(0.0, 1.0);
        if keep < 1.0 {
            let lost = kx.abs() * (1.0 - keep);
            kx *= keep;
            // v1.11.0: the enemies above, up toward their height on this side (was down, away from them: under them)
            let mut dir = if foes_center.1.is_finite() && (sy - foes_center.1).abs() > WALL_SLIDE_MIN_DY {
                if sy > foes_center.1 && close_gun.is_none() && missiles_on_us > 0 {
                    wall_up = true;
                    -1.0
                } else {
                    1.0
                }
            } else if ky.abs() > 0.05 {
                ky.signum()
            } else {
                (MID_Y - sy).signum()
            };
            // never up into the high guard, never down onto the ground
            if (dir < 0.0 && ly < HIGH_GUARD_Y) || (dir > 0.0 && sy > GROUND_FLOOR_Y - SLIDE_ROOM) {
                dir = -dir;
            }
            ky += dir * lost;
            wall_guarded = true;
        }
    }
    ctx.missiles_on_us = missiles_on_us;
    ctx.wall_up = wall_up;
    ctx.kx_2 = kx;
    ctx.ky_2 = ky;
    ctx.wall_guarded = wall_guarded;
}

pub(super) unsafe fn rule_back_to_middle(ctx: &mut Steer) {
    let leaving = ctx.leaving;
    let sx = ctx.sx;
    let sy = ctx.sy;
    let retreat = ctx.retreat;
    let mut foes = std::mem::take(&mut ctx.foes);
    let mut foe_hot = std::mem::take(&mut ctx.foe_hot);
    let mut missiles_tracking = ctx.missiles_tracking;
    let mut ox = ctx.ox;
    let mut oy = ctx.oy;
    let mut open_at = ctx.open_at;
    let mut crossing = ctx.crossing;
    let foes_center = ctx.foes_center;
    let mut ky = ctx.ky_2;
    let mut kx = ctx.kx_2;
    let sideways = ctx.sideways;
    let mut keep_weight = ctx.keep_weight;
    let mut wall_slide = ctx.wall_slide;
    // 26. Back to the middle (v0.65): falling back within CENTER_ROOM of a side edge, the flight also pulls inward,
    // unless the enemies are right there inward (then the wall guard's vertical way out stays alone).
    let mut centered = false;
    if retreat && !leaving {
        let room = ARENA_X - sx.abs();
        if room < CENTER_ROOM {
            let inward = -sx.signum();
            let blocked = foes_center.0.is_finite()
                && (foes_center.0 - sx) * inward > 0.0
                && (foes_center.0 - sx).abs() < CENTER_BLOCK_DX
                && (foes_center.1 - sy).abs() < CENTER_BLOCK_DY;
            if !blocked {
                let k = (1.0 - room / CENTER_ROOM).clamp(0.0, 1.0) * kx.hypot(ky).max(1.0);
                kx += inward * k;
                centered = true;
            }
        }
    }
    // Sliding along a side wall: no open-space point behind the group, across the arena (it held the ship there).
    // A point whose straight path keeps clear of every enemy and does not cross the group's height stays (v0.45):
    // the way over the group to the empty side of the arena was cancelled and the ship stayed on its wall.
    let open_safe = crossing || match open_at {
        Some((tx, ty)) if foes_center.1.is_finite() => {
            let clear = path_clear(&foes, &foe_hot, sx, sy, tx, ty, OPEN_PATH_CLEAR);
            let same_side = if sy < foes_center.1 {
                ty < foes_center.1 - OPEN_SAFE_DY
            } else {
                ty > foes_center.1 + OPEN_SAFE_DY
            };
            clear && same_side
        }
        _ => false,
    };
    let open_behind = wall_slide
        && !open_safe
        && match open_at {
            Some((tx, _)) if foes_center.0.is_finite() => {
                (tx - sx).signum() == (foes_center.0 - sx).signum() && (tx - sx).abs() > (foes_center.0 - sx).abs()
            }
            _ => false,
        };
    if open_behind {
        (ox, oy) = (0.0, 0.0);
        open_at = None;
        if !sideways && missiles_tracking == 0 {
            keep_weight *= 2.0; // the flight is no longer halved for that point
        }
    }
    // Fleeing sideways: nothing else may pull it down or up through the group (open space, flank exit downward).
    let (ox, oy) = if sideways && !open_safe { (0.0, 0.0) } else { (ox, oy) };
    ctx.foes = foes;
    ctx.foe_hot = foe_hot;
    ctx.missiles_tracking = missiles_tracking;
    ctx.open_at = open_at;
    ctx.crossing = crossing;
    ctx.ky_2 = ky;
    ctx.kx_2 = kx;
    ctx.keep_weight = keep_weight;
    ctx.wall_slide = wall_slide;
    ctx.centered = centered;
    ctx.open_safe = open_safe;
    ctx.ox_2 = ox;
    ctx.oy_2 = oy;
}

pub(super) unsafe fn rule_ground_guard(ctx: &mut Steer) {
    let sy = ctx.sy;
    let vel_y = ctx.vel_y;
    let mut ctrace = std::mem::take(&mut ctx.ctrace);
    let mut ny = ctx.ny;
    let mut nx = ctx.nx;
    // 41. Ground guard (v1.12.1): falling fast enough to pass GROUND_FLOOR_Y within GROUND_LOOKAHEAD s, the course
    // loses its downward part and turns up, in proportion to the fall. Always, retreat included. Log of 10/12 20:20:
    // an ally at 71 %, nothing threatening it, went down at 100-140 u/s from y -640 into the ground (the LOW push
    // came at y -74 with 1.0-1.8 against the game's own course).
    let mut ground = false;
    if vel_y.is_finite() && vel_y > 0.0 && sy + vel_y * GROUND_LOOKAHEAD > GROUND_FLOOR_Y {
        let n = nx.hypot(ny);
        if n.is_finite() && n > 1.0e-3 {
            let up = (vel_y / GROUND_FALL_SPEED).clamp(GROUND_UP_MIN, 1.0);
            let (dx, dy) = (nx / n, (ny / n).min(0.0) - up);
            let d = dx.hypot(dy);
            nx = dx / d * n;
            ny = dy / d * n;
            ground = true;
        }
    }
    ctrace.push(("ground", nx, ny));
    ctx.ctrace = ctrace;
    ctx.ny = ny;
    ctx.nx = nx;
    ctx.ground = ground;
}

/// v1.38.62: a ship that wants up (course `ny` < 0) while it goes down faster than this is falling.
const EASY_FALL_SPEED: f32 = 60.0;

/// v1.38.62: the game's full demand stays near the ground and while falling (position y `sy`, speed `vy`, + = down).
fn needs_lift(sy: f32, vy: f32, ny: f32) -> bool {
    sy > GROUND_FLOOR_Y || (vy > EASY_FALL_SPEED && ny < 0.0)
}

/// 57. EASY (v1.38.62, boost.rs EASY_MAX_STRENGTH): at most full thrust when nothing is being dodged. Not capped: a
/// boost, an overdrive or a dodge's full power (boost.rs), a shell sidestep, a missile about to arrive, the ground, a
/// fall, a ship leaving.
pub(super) unsafe fn rule_easy_thrust(ctx: &mut Steer) {
    let now = read::<f64>(CLOCK);
    let sidestep = ctx.rules.iter().any(|r| r.0 == "DODGE" && r.1.hypot(r.2) > 0.05);
    let missile = ctx.soonest_missile < MISSILE_FLIGHT_SECONDS;
    if !now.is_finite() || ctx.leaving || ctx.ground || sidestep || missile || needs_lift(ctx.sy, ctx.vel_y, ctx.ny) {
        return;
    }
    boost::easy_thrust(ctx.creature, now, 0.2);
    ctx.easy = !boost::dodging(ctx.creature, now);
}

/// 58. AVOID (v1.38.64, avoidance.rs): while a rule flies a missile dodge, the game's push away from the ships around no
/// longer turns the course, except before a collision.
pub(super) unsafe fn rule_dodge_free(ctx: &mut Steer) {
    let now = read::<f64>(CLOCK);
    if let Some(line) = avoidance::note(ctx.creature, now) {
        if DEBUG_LOG.load(Ordering::Relaxed) {
            log::info!("hf_elite_pilots: {line}");
        }
    }
    if ctx.mbeam || ctx.salvo || ctx.mjink || ctx.upturn || ctx.cross || ctx.tight {
        avoidance::ask(ctx.creature, now, ctx.nx, ctx.ny);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lift_is_kept_near_the_ground_and_in_a_fall() {
        assert!(needs_lift(-200.0, 0.0, 0.0));
        assert!(needs_lift(-900.0, 90.0, -0.5));
        // going down on purpose, or level
        assert!(!needs_lift(-900.0, 90.0, 0.5) && !needs_lift(-900.0, 10.0, -0.5));
    }
}
