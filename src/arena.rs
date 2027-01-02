//! The arena: room along a direction, open points, regroup points, arcs and path checks.
//! Split out of lib.rs in v1.38.0.

use crate::*;
use std::collections::HashMap;
use std::sync::Mutex;

/// Above this y (y grows downward) the keep-away never pushes the ship further down (hf_ai's tactical floor). UNDER (47.) alone may go lower, down to UNDER_FLOOR_Y.
pub(crate) const GROUND_FLOOR_Y: f32 = -250.0;
/// Above this (y < -1650) nothing pushes the ship further up; the arena ceiling is about -2000 (v0.53: was -1750).
pub(crate) const CEILING_Y: f32 = -1650.0;
/// Above this, sidesteps prefer going down rather than up.
pub(crate) const HIGH_Y: f32 = -1400.0;
/// Below this (y > -400), emergency sidesteps always break upward.
pub(crate) const LOW_Y: f32 = -400.0;
/// v1.13.2: the narrowest arc (degrees) that holds every enemy seen from (x, y).
pub(crate) fn enemy_arc(x: f32, y: f32, enemies: &[(f32, f32)]) -> f32 {
    let mut a: Vec<f32> = enemies.iter().map(|e| (e.1 - y).atan2(e.0 - x)).filter(|v| v.is_finite()).collect();
    if a.len() < 2 {
        return 0.0;
    }
    a.sort_by(|p, q| p.partial_cmp(q).unwrap_or(std::cmp::Ordering::Equal));
    let mut gap = a[0] + std::f32::consts::TAU - a[a.len() - 1];
    for w in a.windows(2) {
        gap = gap.max(w[1] - w[0]);
    }
    (std::f32::consts::TAU - gap).to_degrees()
}
/// The grid stays out of the corners (|x| > 1000 below y -450 or above -1550) and off the edges.
pub(crate) const OPEN_X: [f32; 9] = [-1000.0, -750.0, -500.0, -250.0, 0.0, 250.0, 500.0, 750.0, 1000.0];
/// v0.61: no point above HIGH_GUARD_Y (was up to -1450): with ~2 s of vertical lag the ship overshot to the ceiling.
pub(crate) const OPEN_Y: [f32; 4] = [-650.0, -850.0, -1050.0, -1250.0];
/// A point is worth less when the straight way there passes closer than this to an enemy (go around, not through).
pub(crate) const OPEN_PATH_CLEAR: f32 = 600.0;
pub(crate) const OPEN_PATH_PENALTY: f32 = 2.0;
/// The point kept from the last frame gets this bonus, so the choice does not flicker between two near-equal points.
pub(crate) const OPEN_STICKY: f32 = 150.0;
/// No push when the ship already has nearly as much room where it is.
pub(crate) const OPEN_GAIN_MIN: f32 = 200.0;
/// Open space: a point this close to another friendly ship, or to the point another ally already picked, is worth
/// less (two allies fleeing the same enemies picked the same point, v0.29).
pub(crate) const OPEN_FRIEND_CLEAR: f32 = 600.0;
pub(crate) const OPEN_FRIEND_PENALTY: f32 = 1.5;
/// Height (v0.49): a spot more than this above the enemies' mean height loses OPEN_HEIGHT_PENALTY per unit.
pub(crate) const OPEN_HEIGHT_FREE: f32 = 350.0;
pub(crate) const OPEN_HEIGHT_PENALTY: f32 = 1.0;
/// The arena's real side edges (x).
pub(crate) const ARENA_X: f32 = 1500.0;
/// v1.12.1: a dodge or sprint going down is allowed while this much room (the ~50 u the dodge wants plus 100 of margin)
/// and DOWN_BRAKE_SECONDS of the current fall stay above GROUND_FLOOR_Y. Before: never below y -550 (GROUND_FLOOR_Y -
/// SLIDE_ROOM); log of 10/12 20:51: an ally climbing at 200 u/s at y -477, mid-map, led upward by the guns, could not
/// reverse down and took the next volley (engines 235 -> 1073 deg).
pub(crate) const DOWN_ROOM: f32 = 150.0;
pub(crate) const DOWN_BRAKE_SECONDS: f32 = 1.0;
/// v1.12.1: no room to go down here (position y `sy`, vertical speed `vy`, + = down).
pub(crate) fn down_blocked(sy: f32, vy: f32) -> bool {
    sy + DOWN_ROOM + vy.max(0.0) * DOWN_BRAKE_SECONDS > GROUND_FLOOR_Y
}
pub(crate) const UNDER_FLOOR_Y: f32 = -150.0;
/// Unit vector perpendicular to (dx, dy), on the upward side (y grows downward) so a sidestep never dives.
/// The normal to (dx, dy) on the side with the most room: upward normally, downward once the ship is high up (the
/// arena ceiling is near y = -2000; y grows downward).
pub(crate) fn roomy_normal(dx: f32, dy: f32, sy: f32) -> (f32, f32) {
    let (nx, ny) = (-dy, dx);
    let want_down = sy < HIGH_Y;
    if (ny > 0.0) != want_down { (-nx, -ny) } else { (nx, ny) }
}

/// The open-space point each ship chose last (see OPEN_STICKY).
pub(crate) static OPEN_PICK: Mutex<Option<HashMap<usize, (f32, f32)>>> = Mutex::new(None);
/// Room (units) from (x, y) along the unit direction (dx, dy) before a side edge, the ceiling or the low floor.
pub(crate) fn room_along(x: f32, y: f32, dx: f32, dy: f32) -> f32 {
    let mut t = f32::INFINITY;
    if dx > 1.0e-3 {
        t = t.min((ARENA_X - x) / dx);
    } else if dx < -1.0e-3 {
        t = t.min((-ARENA_X - x) / dx);
    }
    if dy > 1.0e-3 {
        t = t.min((LOW_Y - y) / dy);
    } else if dy < -1.0e-3 {
        t = t.min((CEILING_Y - y) / dy);
    }
    t.max(0.0)
}

/// v1.21.8 (Stereosourcil's correction, 20:48 log combat 1 +80.8 s, "sidestep classique. Il fallait monter"): the dodges'
/// room (ANTI's "clear", MDASH's lines) counts up to the real ceiling, ~-2000 (highest ships seen -1987), not
/// CEILING_Y -1650: at y -1400 ANTI found 290 u up (< CLEAR_TIGHT) and went down.
pub(crate) const DODGE_CEILING_Y: f32 = -2000.0;

/// room_along with the dodges' ceiling DODGE_CEILING_Y.
pub(crate) fn dodge_room_along(x: f32, y: f32, dx: f32, dy: f32) -> f32 {
    let mut t = f32::INFINITY;
    if dx > 1.0e-3 {
        t = t.min((ARENA_X - x) / dx);
    } else if dx < -1.0e-3 {
        t = t.min((-ARENA_X - x) / dx);
    }
    if dy > 1.0e-3 {
        t = t.min((LOW_Y - y) / dy);
    } else if dy < -1.0e-3 {
        t = t.min((DODGE_CEILING_Y - y) / dy);
    }
    t.max(0.0)
}

/// v1.38.71 (31/12 17:32 log: 7 missiles of 37 hit the allies, all 7 near an edge, where their shell dodges had taken
/// them at 200-250 u/s; logs of 28-31/12: 19 % of 62 missiles hit near an edge, 6 % of 99 away from it): how deep (x, y)
/// is in the strip along the sides, the ceiling or the ground (u, negative outside).
fn edge_depth(x: f32, y: f32) -> f32 {
    (x.abs() - 1100.0).max(-1550.0 - y).max(y + 450.0)
}

/// A dodge to the side (dx, dy) from the velocity (vx, vy) ends in that strip, deeper than now.
pub(crate) fn dodge_ends_at_edge((x, y): (f32, f32), (vx, vy): (f32, f32), (dx, dy): (f32, f32)) -> bool {
    const SECONDS: f32 = 3.0;
    const PUSH: f32 = 0.5 * 80.0 * SECONDS * SECONDS;
    let (vx, vy) = if vx.is_finite() && vy.is_finite() { (vx, vy) } else { (0.0, 0.0) };
    let end = edge_depth(x + vx * SECONDS + dx * PUSH, y + vy * SECONDS + dy * PUSH);
    end > 0.0 && end > edge_depth(x, y) + 50.0
}

/// v1.38.71: at the present speed along its velocity or its course (dx, dy), the ship still has room to stop (80 u/s2)
/// before the sides, the ceiling or the ground once `t` seconds have gone.
pub(crate) fn room_to_stop_after(t: f32, at: (f32, f32), v: (f32, f32), way: (f32, f32)) -> bool {
    rooms((t, t), at, v, way)
}

/// v1.38.72 (31/12 17:59 log, t 514.5: crossing at 235 u/s, 2.3 s before the missile, an ally was turned round for a
/// ceiling 450 u away: 50 u/s, hit; logs of 28-31/12: a U-turn above 140 u/s in the last 2.5 s, 26 % of 27 missiles hit,
/// 9 % of 105 without): the way on to the side (dx, dy) near an edge, the missile due in `t` s: that side itself with room
/// to stop after the missile, else level along the edge, None when there is no room for either.
pub(crate) fn edge_way(t: f32, (x, y): (f32, f32), (vx, vy): (f32, f32), (dx, dy): (f32, f32)) -> Option<(f32, f32)> {
    /// Braking for the last half second moves the ship by 10 u only: that time is not counted.
    const LAST: f32 = 0.5;
    const KEEP: f32 = 0.3;
    let t = (t - LAST).max(0.0);
    let v = (vx, vy);
    let level = |a: f32| if a.abs() >= KEEP { a.signum() } else { 0.0 };
    if !(dy > 0.3 && down_blocked(y, vy)) && rooms((t, t), (x, y), v, (dx, dy)) {
        Some((dx, dy))
    } else if level(dx) != 0.0 && rooms((t, 0.0), (x, y), v, (level(dx) * 0.9, 0.0)) {
        Some((level(dx), 0.0))
    } else if level(dy) < 0.0 && rooms((0.0, t), (x, y), v, (0.0, level(dy) * 0.9)) {
        Some((0.0, level(dy)))
    } else {
        None
    }
}

fn rooms((tx, ty): (f32, f32), (x, y): (f32, f32), (vx, vy): (f32, f32), (dx, dy): (f32, f32)) -> bool {
    const SIDE: f32 = ARENA_X - 60.0;
    const TOP: f32 = DODGE_CEILING_Y + 60.0;
    const BOTTOM: f32 = -100.0;
    let speed = vx.hypot(vy);
    let need = |v: f32, t: f32| v.max(0.0) * t + v.max(0.0) * v.max(0.0) / 160.0;
    speed.is_finite()
        && (tx + ty).is_finite()
        && need(vx.max(dx * speed), tx) < SIDE - x
        && need((-vx).max(-dx * speed), tx) < SIDE + x
        && need(vy.max(dy * speed), ty) < BOTTOM - y
        && need((-vy).max(-dy * speed), ty) < y - TOP
}

/// Room kept on the way from an enemy that is not shooting at the ship (v0.48): no collision, nothing more.
pub(crate) const IDLE_PATH_CLEAR: f32 = 200.0;
/// Whether the way (ax, ay)-(bx, by) keeps `clear` from every enemy shooting at the ship and IDLE_PATH_CLEAR from
/// the others (v0.48: passing between enemies that are not firing at it is fine).
pub(crate) fn path_clear(foes: &[(f32, f32, f32)], hot: &[bool], ax: f32, ay: f32, bx: f32, by: f32, clear: f32) -> bool {
    foes.iter().enumerate().all(|(i, f)| {
        let need = if hot.get(i).copied().unwrap_or(true) { clear } else { IDLE_PATH_CLEAR };
        segment_distance(f.0, f.1, ax, ay, bx, by) >= need
    })
}

/// How much a spot loses for being high above the enemies (v0.49): free up to OPEN_HEIGHT_FREE above their mean
/// height, then 1 for 1 (the farthest point from low enemies was always the top row, y -1450).
pub(crate) fn height_penalty(y: f32, group_y: f32) -> f32 {
    if !group_y.is_finite() {
        return 0.0;
    }
    ((group_y - OPEN_HEIGHT_FREE) - y).max(0.0) * OPEN_HEIGHT_PENALTY
}

/// Distance from (px, py) to the segment (ax, ay)-(bx, by).
pub(crate) fn segment_distance(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let (ex, ey) = (bx - ax, by - ay);
    let len2 = ex * ex + ey * ey;
    let t = if len2 > 1.0 { (((px - ax) * ex + (py - ay) * ey) / len2).clamp(0.0, 1.0) } else { 0.0 };
    (px - (ax + ex * t)).hypot(py - (ay + ey * t))
}

/// The open-space point for a ship at (sx, sy) among `foes`, or None when it already has about as much room.
/// Also returns the best point found and its gain over the ship's own spot (for the log when none is taken).
pub(crate) fn open_point(creature: usize, sx: f32, sy: f32, foes: &[(f32, f32, f32)], hot: &[bool], friends: &[(usize, f32, f32, f32)]) -> (Option<(f32, f32)>, Option<(f32, f32, f32)>) {
    let nearest = |x: f32, y: f32| foes.iter().map(|f| (f.0 - x).hypot(f.1 - y)).fold(f32::INFINITY, f32::min);
    let (previous, taken): (Option<(f32, f32)>, Vec<(f32, f32)>) = match OPEN_PICK.lock() {
        Ok(g) => match g.as_ref() {
            Some(m) => (
                m.get(&creature).copied(),
                friends.iter().filter_map(|f| m.get(&f.0).copied()).collect(),
            ),
            None => (None, Vec::new()),
        },
        Err(_) => (None, Vec::new()),
    };
    let group_y = if foes.is_empty() { f32::NAN } else { foes.iter().map(|f| f.1).sum::<f32>() / foes.len() as f32 };
    let mut best: Option<(f32, f32, f32)> = None;
    for &x in OPEN_X.iter() {
        for &y in OPEN_Y.iter() {
            let mut score = nearest(x, y) - height_penalty(y, group_y);
            // Only the enemies shooting at it need a wide berth on the way (v0.48); the others, just no collision.
            let worst = foes
                .iter()
                .enumerate()
                .map(|(i, f)| {
                    let clear = if hot.get(i).copied().unwrap_or(true) { OPEN_PATH_CLEAR } else { IDLE_PATH_CLEAR };
                    (clear - segment_distance(f.0, f.1, sx, sy, x, y)).max(0.0)
                })
                .fold(0.0f32, f32::max);
            score -= worst * OPEN_PATH_PENALTY;
            // Away from the other friendly ships and from the points other allies already head for.
            let crowded = friends
                .iter()
                .map(|f| (f.1 - x).hypot(f.2 - y))
                .chain(taken.iter().map(|t| (t.0 - x).hypot(t.1 - y)))
                .fold(f32::INFINITY, f32::min);
            if crowded < OPEN_FRIEND_CLEAR {
                score -= (OPEN_FRIEND_CLEAR - crowded) * OPEN_FRIEND_PENALTY;
            }
            if previous == Some((x, y)) {
                score += OPEN_STICKY;
            }
            if best.map_or(true, |b| score > b.2) {
                best = Some((x, y, score));
            }
        }
    }
    let Some((x, y, score)) = best else {
        return (None, None);
    };
    if let Ok(mut g) = OPEN_PICK.lock() {
        g.get_or_insert_with(HashMap::new).insert(creature, (x, y));
    }
    let gain = score - (nearest(sx, sy) - height_penalty(sy, group_y));
    if gain < OPEN_GAIN_MIN {
        return (None, Some((x, y, gain)));
    }
    (Some((x, y)), Some((x, y, gain)))
}

/// Where a falling-back ship regroups: the player's own ship if it is alive, else the nearest other allied ship.
pub(crate) unsafe fn regroup_point(creature: usize) -> Option<(f32, f32)> {
    let (sx, sy) = (read::<f32>(creature + OFF_POS_X), read::<f32>(creature + OFF_POS_Y));
    let (begin, end) = (read::<usize>(CREATURES_BEGIN), read::<usize>(CREATURES_END));
    if !plausible(begin) || end <= begin {
        return None;
    }
    let mut player = None;
    let mut nearest: Option<(f32, f32, f32)> = None;
    for slot in (begin..end).step_by(0x18).take(MAX_CREATURES) {
        let other: usize = read(slot + 8);
        if other == creature || !live_ship(other) || !(read::<f32>(other + OFF_SIDE) > 0.0) {
            continue;
        }
        if read::<i32>(other + OFF_MODE) != 1 {
            continue; // landed or not flying
        }
        let (x, y) = (read::<f32>(other + OFF_POS_X), read::<f32>(other + OFF_POS_Y));
        if !x.is_finite() || !y.is_finite() {
            continue;
        }
        if read::<u8>(other + OFF_AI_FLAG) == 0 {
            player = Some((x, y));
        }
        let d = (x - sx).hypot(y - sy);
        if nearest.map_or(true, |(_, _, best)| d < best) {
            nearest = Some((x, y, d));
        }
    }
    player.or(nearest.map(|(x, y, _)| (x, y)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dodges_that_end_at_an_edge() {
        // 31/12 17:32 log, t 64: from x 700 to the right, 56 u/s: ends near the side; to the left does not
        assert!(dodge_ends_at_edge((800.0, -1000.0), (32.0, 0.0), (1.0, 0.0)));
        assert!(!dodge_ends_at_edge((800.0, -1000.0), (32.0, 0.0), (-1.0, 0.0)));
        // in the middle, neither
        assert!(!dodge_ends_at_edge((0.0, -1000.0), (0.0, 0.0), (0.0, -1.0)));
        assert!(!dodge_ends_at_edge((0.0, -1000.0), (0.0, 0.0), (0.0, 1.0)));
        // already too fast toward it: both ways, the side is left as it is
        assert!(dodge_ends_at_edge((800.0, -1000.0), (250.0, 0.0), (1.0, 0.0)) && dodge_ends_at_edge((800.0, -1000.0), (250.0, 0.0), (-1.0, 0.0)));
        // leaving the strip is free
        assert!(!dodge_ends_at_edge((1300.0, -1000.0), (0.0, 0.0), (-1.0, 0.0)));
    }

    #[test]
    fn the_way_on_near_an_edge() {
        // 31/12 17:59 log, t 514.5: up and left at 235 u/s, 2.31 s before the missile: goes on
        assert_eq!(edge_way(2.31, (-760.0, -1551.0), (-195.0, -133.0), (-0.80, -0.60)), Some((-0.80, -0.60)));
        // same log, t 250.86, 0.42 s before the other missile: goes on, not back down
        assert_eq!(edge_way(0.42, (-540.0, -1700.0), (-66.0, -170.0), (-0.58, -0.82)), Some((-0.58, -0.82)));
        // the same 1.5 s before it: no room to climb that long, level
        assert_eq!(edge_way(1.5, (-540.0, -1700.0), (-66.0, -170.0), (-0.58, -0.82)), Some((-1.0, 0.0)));
        // at the ceiling: back down
        assert_eq!(edge_way(0.42, (-540.0, -1850.0), (-66.0, -170.0), (-0.58, -0.82)), None);
        // falling at the ground: level
        assert_eq!(edge_way(1.0, (0.0, -420.0), (150.0, 120.0), (0.8, 0.6)), Some((1.0, 0.0)));
        // into the side: no way on, a turn is right
        assert_eq!(edge_way(3.0, (1300.0, -1000.0), (150.0, 0.0), (1.0, 0.0)), None);
        // the missile far away still: a turn is right
        assert_eq!(edge_way(6.0, (760.0, -1000.0), (195.0, 0.0), (1.0, 0.0)), None);
        assert_eq!(edge_way(f32::NAN, (0.0, f32::NAN), (0.0, 0.0), (1.0, 0.0)), None);
    }

    #[test]
    fn speed_kept_with_room_to_stop() {
        // same log, t 119.74: missile in 1.6 s, 211 u/s down to the left at 1330 -655
        assert!(room_to_stop_after(1.8, (1330.0, -655.0), (-115.0, 177.0), (-0.54, 0.84)));
        // t 879.34, side edge 300 u ahead: no
        assert!(!room_to_stop_after(2.1, (-1160.0, -1715.0), (-174.0, -61.0), (-0.95, -0.32)));
        // nor low over the ground
        assert!(!room_to_stop_after(1.0, (0.0, -350.0), (0.0, 180.0), (0.0, 1.0)));
    }
}
