//! WEAKSIDE (v1.38.81, Stereosourcil, 31/12: "coder une position précisément aux points faibles face aux ennemis en
//! général [...] les points faibles peuvent apparaitre au cours du combat"; "on peut se contenter seulement de la
//! position, la visée n'est pas si nécessaire"): an ally that goes in for its salvo (press.rs) ends on the side of its
//! target with the least armour (foes.rs `sides`, read again during the battle) instead of straight in front of it.
//! Only the sides it can reach without passing the enemy: the way never comes closer than the place itself. The other
//! rules (dodges, guards, distances) are unchanged.

use super::*;

static ENABLED: AtomicBool = AtomicBool::new(true);

/// A side all in armour is as bad as a way longer by this (u).
const ARMOUR_COST: f32 = 1000.0;
/// The side must have this much less armour than the one the ship is already on.
const GAIN: f32 = 0.2;
/// The side chosen before is kept unless another is better by this (u).
const KEEP: f32 = 200.0;
/// No place within this of a friendly ship, of a wall, or of the ceiling and the ground guards (u).
const FRIEND_GAP: f32 = 250.0;
const WALL_GAP: f32 = 200.0;
/// The way may pass this much inside the place's distance (u).
const SLACK: f32 = 10.0;
const FORGET: f64 = 1.0;

/// ship -> (enemy, side, last tick)
static SIDES: Mutex<Option<HashMap<usize, (usize, usize, f64)>>> = Mutex::new(None);

pub(crate) fn configure(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
    log::info!("hf_elite_pilots: WEAKSIDE allies go in on their target's least armoured side: {on}");
}

/// The side (index in foes::SIDES) of the enemy `e` that faces `p`.
pub(super) fn facing(p: (f32, f32), e: (f32, f32)) -> usize {
    let (dx, dy) = (p.0 - e.0, p.1 - e.1);
    (0..foes::SIDES.len()).max_by(|&a, &b| {
        let along = |i: usize| foes::SIDES[i].0 * dx + foes::SIDES[i].1 * dy;
        along(a).total_cmp(&along(b))
    }).unwrap_or(0)
}

/// The armour share of the side of `e` that faces `p`, NaN when unread.
pub(super) fn armour_toward(sides: &[f32; 8], p: (f32, f32), e: (f32, f32)) -> f32 {
    if ENABLED.load(Ordering::Relaxed) { sides[facing(p, e)] } else { f32::NAN }
}

/// The side to go to and its place, `stop` u from the enemy; None: straight at it. `free`: nothing in the way there.
fn pick(s: (f32, f32), e: (f32, f32), sides: &[f32; 8], stop: f32, before: Option<usize>, free: impl Fn((f32, f32)) -> bool) -> Option<(usize, (f32, f32))> {
    let here = sides[facing(s, e)];
    if !here.is_finite() {
        return None;
    }
    let mut best: Option<(usize, (f32, f32), f32)> = None;
    for (i, &(ux, uy)) in foes::SIDES.iter().enumerate() {
        let share = sides[i];
        let p = (e.0 + ux * stop, e.1 + uy * stop);
        let inside = p.0.abs() < ARENA_X - WALL_GAP && p.1 < GROUND_FLOOR_Y && p.1 > CEILING_Y;
        if !share.is_finite() || share > here - GAIN || !inside || !free(p) {
            continue;
        }
        // the nearest point of the way to the enemy
        let (dx, dy) = (p.0 - s.0, p.1 - s.1);
        let l2 = (dx * dx + dy * dy).max(1.0);
        let t = (((e.0 - s.0) * dx + (e.1 - s.1) * dy) / l2).clamp(0.0, 1.0);
        if (s.0 + dx * t - e.0).hypot(s.1 + dy * t - e.1) < stop - SLACK {
            continue;
        }
        let cost = share * ARMOUR_COST + l2.sqrt() - if before == Some(i) { KEEP } else { 0.0 };
        if best.is_none_or(|b| cost < b.2) {
            best = Some((i, p, cost));
        }
    }
    best.map(|b| (b.0, b.1))
}

/// Where the ship goes in on the enemy `e` at `at`, `stop` u from it.
pub(super) unsafe fn goal(ctx: &mut Steer, e: usize, at: (f32, f32), stop: f32, now: f64) -> Option<(f32, f32)> {
    if !ENABLED.load(Ordering::Relaxed) {
        return None;
    }
    let ship = ctx.creature;
    let s = (ctx.sx, ctx.sy);
    let sides = foes::info(e, now).sides;
    let mut g = SIDES.try_lock().ok()?;
    let m = g.get_or_insert_with(HashMap::new);
    if m.len() > 64 {
        m.retain(|_, v| (now - v.2).abs() < 10.0);
    }
    let before = m.get(&ship).filter(|v| v.0 == e && now >= v.2 && now - v.2 < FORGET).map(|v| v.1);
    let free = |p: (f32, f32)| {
        !ctx.friends.iter().any(|f| (f.1 - p.0).hypot(f.2 - p.1) < FRIEND_GAP)
            && !ctx.enemy_ships.iter().zip(&ctx.enemy_pos).any(|(&o, q)| o != e && (q.0 - p.0).hypot(q.1 - p.1) < stop)
            && !(ctx.heavy_light && heavy::way_too_close(&ctx.heavies, s, p, 0.0))
    };
    let Some((i, p)) = pick(s, at, &sides, stop, before, free) else {
        m.remove(&ship);
        return None;
    };
    if before != Some(i) && DEBUG_LOG.load(Ordering::Relaxed) {
        const NAMES: [&str; 8] = ["right", "lower right", "under", "lower left", "left", "upper left", "above", "upper right"];
        log::info!(
            "hf_elite_pilots: WEAKSIDE {ship:#x} t {now:.2} | {e:#x} from {} ({:.0} % armour) to {} ({:.0} %)",
            NAMES[facing(s, at)],
            sides[facing(s, at)] * 100.0,
            NAMES[i],
            sides[i] * 100.0
        );
    }
    m.insert(ship, (e, i, now));
    ctx.weakside = true;
    Some(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_least_armoured_side_within_reach() {
        let e = (0.0, -900.0);
        // to its right, armoured there; bare below
        let mut sides = [0.8, 0.8, 0.0, 0.8, 0.0, 0.8, 0.8, 0.8];
        let s = (1000.0, -900.0);
        assert_eq!(facing(s, e), 0);
        // straight below is past the enemy's circle from here: not reached; the lower right once it is bare
        sides[1] = 0.1;
        let (i, p) = pick(s, e, &sides, 450.0, None, |_| true).unwrap();
        assert!(i == 1 && p.0 > 300.0 && p.1 > -600.0);
        // from further down, straight below
        assert_eq!(pick((600.0, -450.0), e, &sides, 450.0, None, |_| true).map(|b| b.0), None);
        assert_eq!(pick((-1000.0, -300.0), e, &[0.8, 0.8, 0.0, 0.7, 0.8, 0.8, 0.8, 0.8], 450.0, None, |_| true).map(|b| b.0), Some(2));
        // nothing much better, a friend there, unread
        assert!(pick(s, e, &[0.5, 0.4, 0.4, 0.4, 0.4, 0.4, 0.4, 0.4], 450.0, None, |_| true).is_none());
        assert!(pick(s, e, &sides, 450.0, None, |_| false).is_none());
        assert!(pick(s, e, &[f32::NAN; 8], 450.0, None, |_| true).is_none());
    }
}
