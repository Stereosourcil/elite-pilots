//! Where the ship goes: distance to the enemies, aim lines, crossfire, spacing, fall back, engage, ALIGN / AWAY / UNDER / CLOSE, STRIKE, ISOLATED, target.
//! Split out of lib.rs (v1.38.0): each function is one numbered rule of the steering tick, run in order by
//! steer::artillery_steer; what a rule leaves for the later ones is kept in `Steer`.

#![allow(unused_mut, unused_variables, unused_assignments)]

use super::*;

/// While falling back, every enemy closer than this pushes the ship away.
pub(crate) const RETREAT_RANGE: f32 = 3000.0;
/// Engage (v0.56): unthreatened (pressure below ENGAGE_PRESSURE, no missile, no shell) and with no enemy within
/// ENGAGE_SHARE of its own reach, an ally leaves the stock AI to close in: no open-space point, no crossing, no
/// crowd push. One sat idle at the far end of the arena while the player was surrounded in a corner.
pub(crate) const ENGAGE_PRESSURE: f32 = 1.0;
pub(crate) const ENGAGE_SHARE: f32 = 0.9;
/// Two enemies count as "on both sides" when the angle between them, seen from the ship, is over ~110 degrees.
pub(crate) const FLANK_COS: f32 = -0.35;
/// Once really between two enemies (a quarter of the way from the threshold angle to dead in line), the flank push
/// is at least this share of its weight, however far they are.
pub(crate) const FLANK_MIN: f32 = 0.5;
/// The flank push may point down at full strength above this y, and not at all below FLANK_DOWN_NONE_Y (near the
/// ground): a ship already low left two enemies downward, into the ground and under incoming missiles.
pub(crate) const FLANK_DOWN_FULL_Y: f32 = -900.0;
pub(crate) const FLANK_DOWN_NONE_Y: f32 = -400.0;
/// v1.10.0, crossfire by position (Stereosourcil: "évite les tirs croisés"): aimed at by two guns whose lines are at least 60
/// degrees apart (sine XFIRE_SIN) but under the ~110 degrees of the flank rule (7.), a push of XFIRE_WEIGHT (half of
/// it at 60 degrees, all of it at 90) away from the middle of the two shooters: further from both, they end up on the
/// same side and one dodge crosses both lines (logs: under crossfire the allies crossed each line at 40 u/s, the
/// player at 95-105). Log: XFIRE.
pub(crate) const XFIRE_SIN: f32 = 0.866;
/// v1.13.2, ALIGN (Stereosourcil's correction, 22:33 log, combat 2 at +48 s: "les ennemis ayant tiré, il a le temps de se
/// replacer vers le point où il peut s'aligner avec le plus d'ennemis possible", so that they all fire from the same
/// side: one dodge, no crossfire). With no shot coming (no anticipation push), no missile on it and two enemies or
/// more, the ally looks for a target point on a grid (ALIGN_GRID units) within ALIGN_RANGE: the narrowest arc that
/// holds every enemy seen from it, plus one degree per ALIGN_COST units of travel. Only inside the wall guards,
/// between the ceiling guard and ALIGN_LOW, never closer than CLOSE_DISTANCE to an enemy, never under one. It pushes
/// toward that point when its arc is ALIGN_MIN_GAIN degrees narrower than here (full weight at ALIGN_FULL_GAIN),
/// until within ALIGN_GRID. Checked on that correction: enemies at (-1056,-148) (-635,-764) (-144,-1086), ally at
/// (-1208,-1060), arc 82 deg; target (300,-1300), arc 15 deg, 11 deg from Stereosourcil's arrow (a first try with 8
/// directions 150 u out found 7 deg of gain, straight up). Stereosourcil's own point (174,-1551) was above the ceiling guard.
pub(crate) const ALIGN_WEIGHT: f32 = 6.0;
pub(crate) const ALIGN_GRID: f32 = 100.0;
pub(crate) const ALIGN_RANGE: f32 = 1500.0;
pub(crate) const ALIGN_COST: f32 = 50.0;
pub(crate) const ALIGN_LOW: f32 = -400.0;
/// v1.38.81: a side of its target all in armour costs as many degrees.
pub(crate) const ALIGN_ARMOUR: f32 = 15.0;
pub(crate) const ALIGN_MIN_GAIN: f32 = 8.0;
pub(crate) const ALIGN_FULL_GAIN: f32 = 45.0;
/// Under an enemy (ALIGN): lower than it within this many units across.
pub(crate) const ALIGN_UNDER_X: f32 = 400.0;
/// v1.13.3 (11/12 19:14 log: both allies sat in the left third from +45 s to the end; ALIGN gave both the same
/// point): no ALIGN point within this of another friendly ship (the player included) or of the point another ally
/// is heading for (ALIGN_TARGETS, kept ALIGN_TARGET_SECONDS).
pub(crate) const ALIGN_FRIEND_GAP: f32 = 500.0;
pub(crate) const ALIGN_TARGET_SECONDS: f64 = 1.0;
pub(crate) static ALIGN_TARGETS: Mutex<Option<HashMap<usize, (f32, f32, f64)>>> = Mutex::new(None);
/// v1.17.0, STRIKE (Stereosourcil, 10:14 log +95.0 s and +63.2 s: "l'ennemi vient de tirer et il est exposé, c'est le moment
/// de frapper"; both times he flew straight onto the nearest enemy, 640-700 u off, right after it fired): the nearest
/// enemy within STRIKE_RANGE with half of its guns or more STRIKE_START_SECONDS or more from a round (v1.17.2; was:
/// all of them, next_shot), no other shot at the
/// ship within STRIKE_SHOT_SECONDS and no missile locked: the course goes straight at it, with a sprint, until it can
/// fire again within STRIKE_END_SECONDS, something else comes, or the ship is within STRIKE_STOP of it.
pub(crate) const STRIKE_RANGE: f32 = 900.0;
// v1.26.0: the reload criterion (STRIKE_START_SECONDS 2, STRIKE_END_SECONDS 1.25) is replaced by STRIKE_START_DEG.
pub(crate) const STRIKE_SHOT_SECONDS: f32 = 1.5;
pub(crate) const STRIKE_STOP: f32 = 200.0;
/// v1.25.1, log only (Stereosourcil, 15/12: why does STRIKE never start? 0 in the 11:59 log's 30 battles): per allied tick,
/// the first STRIKE condition that failed, summed over all allies and logged every STRIKE_WHY_SECONDS of game time
/// (STRIKEWHY line). v1.26.0 slots: STRIKE_WHY_NAMES.
pub(crate) static STRIKE_WHY: Mutex<(f64, [u32; 14])> = Mutex::new((0.0, [0; 14]));
pub(crate) const STRIKE_WHY_SECONDS: f64 = 20.0;
/// Per ally: the enemy it strikes (logged once per strike).
/// v1.26.0: (enemy, start time, start distance, start health) for the STRIKE end line.
/// v1.26.1: + last tick seen (an entry not refreshed for STRIKE_STALE_SECONDS is dropped without an end line).
pub(crate) static STRIKES: Mutex<Option<HashMap<usize, (usize, f64, f32, f32, f64)>>> = Mutex::new(None);
pub(crate) const STRIKE_STALE_SECONDS: f64 = 1.0;
/// v1.26.1 (Stereosourcil, 15/12, after 1.26.0: strikes lasted 1.5 s, ended by "aimed at" 101 / 186 times): once a strike
/// runs, an enemy aiming at the ship ends it only within this distance (the struck enemy itself: STRIKE_END_DEG).
pub(crate) const STRIKE_AIMER_NEAR: f32 = 600.0;
/// v1.26.0 (Stereosourcil, 15/12: "j'observe des ennemis qui n'ont pas tiré pendant au moins 8 secondes"; 1.25.2: the
/// test's 57 / 30 mm guns are ready again within 0.25 s after 93 % of salvos, so the reload criterion never held):
/// STRIKE starts when the nearest enemy's target (+0xb00) is not this ship and its guns' aim (+0xbf8) is at least
/// STRIKE_START_DEG off the line to the ship, and nobody aims at the ship; it ends when the enemy targets the ship,
/// its aim comes within STRIKE_END_DEG, or anything else ends it (shot due, missile, other aimer, distance).
pub(crate) const STRIKE_START_DEG: f32 = 45.0;
pub(crate) const STRIKE_END_DEG: f32 = 25.0;
/// v1.38.2, RANGE (profiles with `holds_range`, Artillerie): closer to the nearest enemy than its own stand-off
/// distance (`artillery_reach_factor` x weapon reach x caution, up to `artillery_max_distance`), the ship is pushed
/// off it, at full strength RANGE_RAMP inside that distance. Further out ENGAGE (23.) and the stock AI bring it back in.
/// In 1.38.1 Artillerie allies kept a median 930 u from the nearest enemy against 815 u for Standard ones.
/// v1.38.6 (Stereosourcil, 22:13 log: A1 Artillerie closed from 1800 to 630 u at ~100 u/s, RANGE 2 at 1124 u, 4 only
/// at 900 u): RANGE weighs 6 (was 4) and uses the distance RANGE_LOOKAHEAD s ahead at the ship's closing speed; within
/// the stand-off + RANGE_APPROACH_MARGIN the game's own course loses its part toward the nearest enemy (motion.rs).
pub(crate) const RANGE_WEIGHT: f32 = 6.0;
pub(crate) const RANGE_LOOKAHEAD: f32 = 1.5;
pub(crate) const RANGE_APPROACH_MARGIN: f32 = 400.0;
pub(crate) const RANGE_RAMP: f32 = 300.0;
/// v1.38.5, SIDE (profiles with `holds_range`, Artillerie; Stereosourcil, 19/12 22:07 log A2 22:08:20: "il aurait du
/// rester sur le côté gauche. Il n'est pas censé se retrouver à cet emplacement"): every enemy in one half of the
/// arena (x), the ship in the other one, no shell coming and no missile locked on it: the ship keeps at least
/// SIDE_LINE from the centre on its side, pushed back from SIDE_RAMP before that line (full strength at the line,
/// up to SIDE_OVER past it), plus a brake on its speed toward the centre (SIDE_BRAKE_SPEED = one SIDE_WEIGHT).
pub(crate) const SIDE_LINE: f32 = 200.0;
pub(crate) const SIDE_RAMP: f32 = 300.0;
pub(crate) const SIDE_WEIGHT: f32 = 5.0;
pub(crate) const SIDE_OVER: f32 = 1.5;
pub(crate) const SIDE_BRAKE_SPEED: f32 = 120.0;
/// STRIKE_WHY slot names (v1.26.0 conditions).
pub(crate) const STRIKE_WHY_NAMES: [&str; 14] =
    ["leaving", "no dodges", "missile", "shot due", "no enemy", "too far", "too close", "aimed at", "targets us", "aim close", "ok", "profile", "heavy", "under fire"];
/// v1.38.45: STRIKE_WHY slot of shells or rockets about to hit the ship (volley.rs): the dodge has the course.
pub(crate) const STRIKE_WHY_UNDER_FIRE: usize = 13;
/// v1.38.2: STRIKE_WHY slot of a profile that does not go in close (Artillerie).
pub(crate) const STRIKE_WHY_PROFILE: usize = 11;
/// v1.38.20: STRIKE_WHY slot of an enemy with 180 mm guns, or one within HEAVY_DISTANCE of such an enemy.
pub(crate) const STRIKE_WHY_HEAVY: usize = 12;
/// v1.13.3: between shots, every enemy aiming at the ally (its aim line on it) within AWAY_AIM_DISTANCE pushes it
/// away, up to AWAY_AIM_WEIGHT at contact (CLOSE only acts within 450 u and ignores who aims). Log: AWAY.
pub(crate) const AWAY_AIM_DISTANCE: f32 = 800.0;
pub(crate) const AWAY_AIM_WEIGHT: f32 = 6.0;

/// Open space (v0.29): with at least OPEN_MIN_FOES enemies within OPEN_TRIGGER, during a retreat or near a boundary,
/// the ship heads for the point of a grid inside the arena that is farthest from the nearest enemy. Fleeing straight
/// away from a group always ended against a wall or in a corner.
pub(crate) const OPEN_TRIGGER: f32 = 1800.0;
pub(crate) const OPEN_MIN_FOES: usize = 2;
/// Full push this far or more from the point.
pub(crate) const OPEN_RAMP: f32 = 400.0;
/// Near a boundary: beyond this |x|, or lower than OPEN_NEAR_LOW_Y, or higher than OPEN_NEAR_HIGH_Y.
pub(crate) const OPEN_NEAR_X: f32 = 850.0;
pub(crate) const OPEN_NEAR_LOW_Y: f32 = -500.0;
pub(crate) const OPEN_NEAR_HIGH_Y: f32 = -1500.0;
/// v0.95 (19 logs, 27-28/11): within 300 units of another friendly ship the allies took 2 to 4 times the damage at the
/// same number of guns on them (aimed at by 2+: 19.2 %/min against 7.3 at 300-500 u; by none: 12.6 against 1.6-3.1),
/// and the spacing push (~2 at 250 u) lost to every other push. Closer than CLOSE_SPACING_RANGE an extra push grows
/// to CLOSE_SPACING_WEIGHT at CLOSE_SPACING_FULL (log: SPREAD); the shell swerve ranks the headings that bring the ship
/// within SWERVE_FRIEND_CLEAR of a friendly ship in SWERVE_FRIEND_SECONDS after the others with as few hits.
pub(crate) const CLOSE_SPACING_RANGE: f32 = 350.0;
pub(crate) const CLOSE_SPACING_FULL: f32 = 150.0;
/// v1.14.2, UNDER (Stereosourcil, 11/12: "se mettre sous un ennemi, quand la menace est absente, est une opportunité
/// excellente si l'allié en question tire bientôt"; "une manœuvre courte et agressive ... au ras du sol"): no enemy
/// shot due within anticipate::LEAD, no missile on the ally, one of its guns firing within UNDER_FIRE_SECONDS: it
/// heads for UNDER_DEPTH under the nearest enemy within UNDER_RANGE (never lower than UNDER_FLOOR_Y, at least
/// UNDER_MIN_GAP under it), push UNDER_WEIGHT; ALIGN, AWAY, CLOSE and the room-to-break push are off meanwhile. It
/// replaces the get-under push BELOW (removed). Tag UNDER.
pub(crate) const UNDER_FIRE_SECONDS: f32 = 2.0;
/// v1.14.3 (Stereosourcil, 11/12: "si l'allié est au-dessus, inutile de faire la manœuvre, risque de manquer de temps";
/// "se mettre en position de combat rapprochée pour lâcher une salve dévastatrice"): only an enemy higher than the
/// ally, a point reached within UNDER_REACH_SECONDS (at the ally's speed, at least UNDER_MIN_SPEED), and at least
/// half of its guns ready within UNDER_FIRE_SECONDS (was: one gun).
pub(crate) const UNDER_REACH_SECONDS: f32 = 2.0;
pub(crate) const UNDER_MIN_SPEED: f32 = 150.0;
pub(crate) const UNDER_RANGE: f32 = 800.0;
pub(crate) const UNDER_DEPTH: f32 = 300.0;
pub(crate) const UNDER_MIN_GAP: f32 = 150.0;
/// v1.15.0, OVER (Stereosourcil, 12/12: "appliquer la même règle de under, mais cette fois au-dessus, à condition qu'il n'y
/// ait pas d'armure [au-dessus]"): UNDER's mirror, OVER_HEIGHT above the nearest enemy lower than the ally whose top
/// cover (foes.rs: share of its columns whose highest part is armour) is under `over_top_armor_max`; never higher
/// than OVER_CEIL_Y; same conditions otherwise (nothing coming, half of the guns ready, point within reach). Tag OVER.
pub(crate) const OVER_HEIGHT: f32 = 300.0;
pub(crate) const OVER_CEIL_Y: f32 = CEILING_Y + 100.0;
pub(crate) static OVER_TOP_ARMOR_MAX: AtomicU32 = AtomicU32::new(0x3e80_0000); // 0.25
/// v1.15.0 (Stereosourcil, 12/12: an enemy with 180 mm guns, "garder les distances et ne faire aucune manoeuvre aggressive
/// approchée"): no UNDER / OVER point within this distance of a heavy enemy (foes.rs), and every ally is pushed off a
/// heavy enemy closer than this (the CLOSE push, 35., with this range instead of CLOSE_DISTANCE).
pub(crate) const HEAVY_DISTANCE: f32 = 800.0;
/// v1.38.20, HEAVYHOLD (profiles with `goes_close`, Standard; Stereosourcil, 24/12: a real safety distance against 180 mm
/// guns): closer to a heavy enemy than HEAVY_DISTANCE (at most FIRING_SHARE of the ally's own reach, else it could never
/// fire), RANGE_LOOKAHEAD s ahead at its closing speed, a push off it of up to RANGE_WEIGHT, full RANGE_RAMP inside. The
/// CLOSE push alone is about 1.5 at 600 u. The game's own course loses its part toward it (motion.rs), and STRIKE /
/// ISOLATED, which replace the final course, do not run against it.
pub(crate) fn heavy_wanted(own_reach: f32) -> f32 {
    if own_reach.is_finite() && own_reach > 0.0 {
        HEAVY_DISTANCE.min(own_reach * FIRING_SHARE)
    } else {
        HEAVY_DISTANCE
    }
}
pub(crate) const UNDER_WEIGHT: f32 = 6.0;
/// Within this distance of its point the push fades (no circling around it).
pub(crate) const UNDER_ARRIVE: f32 = 150.0;
/// Missile on, walls off (v0.67): with a missile locked on, closer than MISSILE_CENTER_ROOM to a side edge pulls inward this
/// hard (an ally in a corner had no room left to break and took 31 %).
pub(crate) const MISSILE_MIDDLE_WEIGHT: f32 = 7.0; // v0.72: was 4, weaker than the flight to the wall
/// v0.68: MCENTER starts this far from a side edge (was CENTER_ROOM, 600: it came too late, the ally was already
/// against the wall when the missiles arrived).
pub(crate) const MISSILE_CENTER_ROOM: f32 = 900.0;
/// v0.90: the least push a swerve is given (the stock steering then weighs a fifth at most).
pub(crate) const SWERVE_PUSH: f32 = 4.0;
/// v1.1 (anticipate.rs): a gun aiming at another ship counts when its aim line passes this close to this one.
pub(crate) const ANTICIPATE_ACROSS: f32 = 160.0;
/// v1.30.0, LINEFIRE (Stereosourcil, 22:04 log combat 2 +33.5 s: "d'accord il n'était pas la cible. Mais il aurait dû savoir
/// qu'il était sur la ligne de mire"; A2 sat 215 u off the line of a long volley at the player, 360 u behind him, and the
/// shells that missed came to it): a gun whose target is a friendly ship this far or more in front of us on its aim line
/// (and whose aim line passes within the dodge tolerance, as for any aim) is answered like a gun aimed at us: its shot
/// is planned and dodged the usual way (anticipate.rs), not only when the line passes within ANTICIPATE_ACROSS.
pub(crate) const LINE_FIRE_MARGIN: f32 = 100.0;
/// v1.5 (RELOAD): an enemy with magazines within RELOAD_RANGE (never beyond 85 % of the ship's own reach) pushes it
/// away, (1 - d/range) x RELOAD_WEIGHT, x RELOAD_WEIGHT_FULL once RELOAD_FULL_SHARE of its magazines are full.
pub(crate) const RELOAD_RANGE: f32 = 850.0;
pub(crate) const RELOAD_FULL_SHARE: f32 = 0.7;
pub(crate) const RELOAD_WEIGHT: f32 = 1.5;
pub(crate) const RELOAD_WEIGHT_FULL: f32 = 4.0;
pub(crate) static CROSSING: Mutex<Option<HashMap<usize, (f32, f32, f64, Option<(f32, f32)>)>>> = Mutex::new(None);
/// v1.38.3, FAR SIDE (profiles with `holds_range`, Artillerie; Stereosourcil, 19/12 21:43 log: "c'est un artilleur. Les
/// ennemis sont regroupés sur un côté de l'arène, il doit alors aller de l'autre côté"): every enemy at least this far
/// into one half of the arena (x), the ship in that half too, no shell coming and no missile locked on it: a crossing
/// (see CROSSING) to the best point of the other half, straight when the path is clear, else over the group.
pub(crate) const FAR_SIDE_ENEMY_X: f32 = 200.0;
/// A point at least this far across (x) starts a crossing.
pub(crate) const CROSS_MIN_DISTANCE: f32 = 800.0;
/// The crossing ends within this of the point...
pub(crate) const CROSS_ARRIVED: f32 = 300.0;
/// ...after this long...
pub(crate) const CROSS_MAX_SECONDS: f64 = 12.0;
/// ...or when an enemy comes within this of the way there.
pub(crate) const CROSS_BLOCKED: f32 = 400.0;
/// Push factor while crossing.
pub(crate) const CROSS_BOOST: f32 = 2.0;
/// Surrounded (v0.50): enemies within this count, from this many pairs around the ship...
pub(crate) const GAP_RANGE: f32 = 1800.0;
pub(crate) const GAP_MIN_PAIRS: u32 = 2;
/// ...directions tried (every 5 degrees)...
pub(crate) const GAP_DIRECTIONS: usize = 72;
/// ...and none that would take it, this far along, below GAP_FLOOR_Y or above GAP_CEILING_Y.
pub(crate) const GAP_LOOKAHEAD: f32 = 400.0;
pub(crate) const GAP_FLOOR_Y: f32 = -600.0;
pub(crate) const GAP_CEILING_Y: f32 = -1600.0;
/// Over the group (v0.47): the waypoint is this far above the highest enemy...
pub(crate) const CROSS_VIA_ABOVE: f32 = 450.0;
/// ...and never higher than this (the ceiling).
pub(crate) const CROSS_VIA_TOP_Y: f32 = -1300.0; // v0.61: was -1650 (a crossing via y -1647 carried an ally to y -1945)


pub(super) unsafe fn rule_keep_away(ctx: &mut Steer) {
    let leaving = ctx.leaving;
    // 1. Keep away from every enemy: outside `keep_away`, and outside the enemy's own weapon reach when asked.
    let (mut kx, mut ky) = (0.0f32, 0.0f32);
    // v1.5 (RELOAD): away from enemies with magazines (refill.rs)
    let (mut rlx, mut rly) = (0.0f32, 0.0f32);
    let (mut reload_near, mut reload_full) = (0u32, 0u32);
    let reload_rule = RELOAD_RULE.load(Ordering::Relaxed) && !leaving;
    ctx.kx = kx;
    ctx.ky = ky;
    ctx.rlx = rlx;
    ctx.rly = rly;
    ctx.reload_near = reload_near;
    ctx.reload_full = reload_full;
    ctx.reload_rule = reload_rule;
}

pub(super) unsafe fn rule_aim_lines(ctx: &mut Steer) {
    let creature = ctx.creature;
    let sy = ctx.sy;
    let sx = ctx.sx;
    let care = ctx.care;
    let retreat = ctx.retreat;
    let radius = ctx.radius;
    let mut kx = ctx.kx;
    let mut ky = ctx.ky;
    let mut rly = ctx.rly;
    let mut rlx = ctx.rlx;
    let mut reload_near = ctx.reload_near;
    let mut reload_full = ctx.reload_full;
    let reload_rule = ctx.reload_rule;
    // 2. Slip off the aim line of enemies pointing their guns at us.
    let (mut ax, mut ay) = (0.0f32, 0.0f32);
    let mut enemies_near = 0u32;
    let mut aimed_at = 0u32;
    // v1.10.0: the guns aiming at the ship (position, unit aim line)
    let mut aimers: Vec<(f32, f32, f32, f32)> = Vec::new();
    // v1.1: the enemy shots due within anticipate::LEAD s, aimed at this ship (anticipate.rs)
    let mut shots: Vec<anticipate::Shot> = Vec::new();
    // v1.38.67: the guns with proximity shells aiming at the ship and firing within anticipate::PRE_HORIZON, past LEAD
    let mut pre_shots: Vec<anticipate::Shot> = Vec::new();
    // v1.14.2: guns aiming at the ship, within CLOSE_GUN_DISTANCE, firing within CLOSE_GUN_SECONDS (x, y, distance)
    let mut close_guns: Vec<(f32, f32, f32)> = Vec::new();
    // v1.30.0, LINEFIRE (see LINE_FIRE_MARGIN): guns aiming at a friendly ship with this one behind it on the line
    let mut line_fire = 0u32;
    let mut fire_in = f32::INFINITY;
    let (pf_vx, pf_vy) = ship_velocity(creature, read::<f64>(CLOCK), sx, sy);
    let keep_away = fload(&KEEP_AWAY);
    let own_reach = read::<f32>(creature + OFF_REACH_0).max(read::<f32>(creature + OFF_REACH_1));
    let own_reach = if own_reach.is_finite() { own_reach } else { 0.0 };
    let reach_margin = fload(&REACH_MARGIN);
    let dodge_range = fload(&DODGE_RANGE);
    let dodge_tolerance = fload(&DODGE_TOLERANCE) + radius * 0.5;
    let flank_range = fload(&FLANK_RANGE);
    let crowd_range = fload(&CROWD_RANGE);
    let collect_range = flank_range.max(crowd_range);
    let mut foes: Vec<(f32, f32, f32)> = Vec::new();
    // Per foe (v0.48): is it shooting at this ship (its target, or its aim on it)? The others may be passed close.
    let mut foe_hot: Vec<bool> = Vec::new();
    // Friendly ships (the player's and the other allies) with their address: spacing and open space (v0.30).
    let mut friends: Vec<(usize, f32, f32, f32)> = Vec::new();
    let mut reloading = 0u32;
    let mut enemy_heights: Vec<f32> = Vec::new();
    let mut enemy_pos: Vec<(f32, f32)> = Vec::new();
    // v1.15.0: the enemy behind each enemy_pos entry (foes.rs)
    let mut enemy_ships: Vec<usize> = Vec::new();
    let mut nearest_enemy = f32::INFINITY;
    let mut nearest_enemy_x = f32::NAN;
    let mut nearest_enemy_y = f32::NAN;
    let (begin, end) = (read::<usize>(CREATURES_BEGIN), read::<usize>(CREATURES_END));
    if plausible(begin) && end > begin {
        for slot in (begin..end).step_by(0x18).take(MAX_CREATURES) {
            let other: usize = read(slot + 8);
            if other == creature || !live_ship(other) {
                continue;
            }
            if read::<f32>(other + OFF_SIDE) > 0.0 {
                let (ox, oy) = (read::<f32>(other + OFF_POS_X), read::<f32>(other + OFF_POS_Y));
                let d = (sx - ox).hypot(sy - oy);
                if d.is_finite() && friends.len() < 8 && !leave::leaving(other) {
                    friends.push((other, ox, oy, d));
                }
                continue;
            }
            if !(read::<f32>(other + OFF_SIDE) < 0.0) {
                continue;
            }
            // Every enemy's height, reloading or not: the get-under reference (v0.43).
            let oy_all = read::<f32>(other + OFF_POS_Y);
            if oy_all.is_finite() && enemy_heights.len() < 32 {
                enemy_heights.push(oy_all);
            }
            let ox_all = read::<f32>(other + OFF_POS_X);
            if ox_all.is_finite() && oy_all.is_finite() && enemy_pos.len() < 32 {
                enemy_pos.push((ox_all, oy_all));
                enemy_ships.push(other);
            }
            let d_all = (sx - read::<f32>(other + OFF_POS_X)).hypot(sy - oy_all);
            if d_all.is_finite() && d_all < nearest_enemy {
                nearest_enemy = d_all;
                nearest_enemy_x = read::<f32>(other + OFF_POS_X);
                nearest_enemy_y = oy_all;
            }
            // v1.5 (RELOAD): never closer than RELOAD_RANGE to an enemy with magazines, harder once they are nearly
            // full (its whole salvo comes next; empty, it counts as no threat below and the allies closed in on it)
            // v1.38.88: nor off a brawler's target
            let brawled = ctx.brawl.is_some_and(|b| b.0 == other);
            if reload_rule && !brawled && d_all.is_finite() && d_all > 1.0 {
                let range = if own_reach > 0.0 { RELOAD_RANGE.min(own_reach * FIRING_SHARE) } else { RELOAD_RANGE };
                if d_all < range {
                    if let Some((fill, _)) = refill::magazine(other) {
                        let full = fill >= RELOAD_FULL_SHARE;
                        let w = (1.0 - d_all / range) * if full { RELOAD_WEIGHT_FULL } else { RELOAD_WEIGHT };
                        let ox_all = read::<f32>(other + OFF_POS_X);
                        if ox_all.is_finite() {
                            rlx += (sx - ox_all) / d_all * w;
                            rly += (sy - oy_all) / d_all * w;
                            reload_near += 1;
                            reload_full += full as u32;
                        }
                    }
                }
            }
            // Magazines empty: no threat until it has a round loaded again.
            if disarmed(other) {
                reloading += 1;
                continue;
            }
            let (ox, oy) = (read::<f32>(other + OFF_POS_X), read::<f32>(other + OFF_POS_Y));
            let (dx, dy) = (sx - ox, sy - oy);
            let d = dx.hypot(dy);
            if !d.is_finite() || d < 1.0 {
                continue;
            }
            if d < collect_range && foes.len() < 16 {
                foes.push((ox, oy, d));
                foe_hot.push(read::<usize>(other + OFF_TARGET) == creature);
            }
            if keep_away > 0.0 && !brawled {
                let enemy_reach = read::<f32>(other + OFF_REACH_0).max(read::<f32>(other + OFF_REACH_1));
                let mut range = keep_away;
                if reach_margin > 0.0 && enemy_reach.is_finite() {
                    range = range.max(enemy_reach * reach_margin);
                }
                range *= care;
                if retreat {
                    range = range.max(RETREAT_RANGE);
                } else if own_reach > 0.0 {
                    // never so careful that it can no longer hit back
                    range = range.min(own_reach * FIRING_SHARE);
                }
                if d < range {
                    enemies_near += 1;
                    let strength = 1.0 - d / range;
                    kx += dx / d * strength;
                    ky += dy / d * strength;
                }
            }
            // v1.38.88: a brawler in contact does not dodge the 37 / 57 mm
            if dodge_range > 0.0 && read::<u8>(other + OFF_AI_FLAG) != 0 && !ctx.brawl_small.contains(&other) {
                let (aim_x, aim_y) = (read::<f32>(other + OFF_AI_AIM), read::<f32>(other + OFF_AI_AIM + 4));
                let len = aim_x.hypot(aim_y);
                if len.is_finite() && len > 0.1 {
                    let (ux, uy) = (aim_x / len, aim_y / len);
                    let along = dx * ux + dy * uy; // how far down the aim line we are
                    let across = dx * uy - dy * ux; // signed miss distance
                    if along > 0.0 && along < dodge_range && across.abs() < dodge_tolerance {
                        aimed_at += 1;
                        if aimers.len() < 16 {
                            aimers.push((ox, oy, ux, uy));
                        }
                        if d < collect_range && foe_hot.len() == foes.len() && foes.last().map_or(false, |f| f.0 == ox && f.1 == oy) {
                            if let Some(h) = foe_hot.last_mut() {
                                *h = true;
                            }
                        }
                        let strength = 1.0 - across.abs() / dodge_tolerance;
                        // slip further to the side we are already on (perpendicular to the aim line)
                        let side = if across >= 0.0 { 1.0 } else { -1.0 };
                        ax += uy * side * strength;
                        ay += -ux * side * strength;
                        // v0.67: when will its next round land here? Soon = slide off before it fires.
                        // v1.38.67: gun by gun (a full magazine, the trigger delay, reach and barrel); the big guns' shot
                        // first, the small ones' otherwise
                        let target = read::<usize>(other + OFF_TARGET);
                        let away = if target != creature && plausible(target) && live_ship(target) {
                            (read::<f32>(target + OFF_POS_X) - ox).hypot(read::<f32>(target + OFF_POS_Y) - oy)
                        } else {
                            d
                        };
                        let by_calibre = anticipate::by_calibre();
                        let (any, big_fire, small_fire) =
                            if by_calibre { next_fire(other, away, target == creature, true) } else { (next_shot(other), None, None) };
                        let (any, small_fire) = if by_calibre && ctx.brawl_contact { (big_fire.map_or(f32::INFINITY, |f| f.tau), None) } else { (any, small_fire) };
                        let shot_in = any;
                        fire_in = fire_in.min(shot_in);
                        if d < CLOSE_GUN_DISTANCE && shot_in.is_finite() && shot_in <= CLOSE_GUN_SECONDS && close_guns.len() < 16 {
                            close_guns.push((ox, oy, d));
                        }
                        let flight = along / fload(&SHELL_SPEED).max(300.0);
                        // v1.30.0, LINEFIRE: its target is a friendly ship between it and us
                        let behind_friend = {
                            let t = read::<usize>(other + OFF_TARGET);
                            t != creature && plausible(t) && live_ship(t) && read::<f32>(t + OFF_SIDE) > 0.0 && {
                                let at = (read::<f32>(t + OFF_POS_X) - ox) * ux + (read::<f32>(t + OFF_POS_Y) - oy) * uy;
                                at.is_finite() && at > 0.0 && at + LINE_FIRE_MARGIN < along
                            }
                        };
                        if behind_friend {
                            line_fire += 1;
                        }
                        let rockets = foes::info(other, read::<f64>(CLOCK)).rockets_only;
                        // v1.38.55, GLIDE: a rocket launcher about to fire at us (the soonest one)
                        if rockets
                            && shot_in.is_finite()
                            && shot_in <= anticipate::LEAD
                            && (read::<usize>(other + OFF_TARGET) == creature || across.abs() < ANTICIPATE_ACROSS)
                        {
                            let lands = shot_in + volley::rocket_seconds(50.0, along);
                            if ctx.rocket_aim.is_none_or(|(_, i)| lands < i.soonest) {
                                ctx.rocket_aim = Some((shot_in, volley::Incoming { line: (ux, uy), soonest: lands, count: 0, launch: false, shells: false }));
                            }
                        }
                        // v1.1: its own target, or its aim line close by
                        let prox = big_fire.is_some() && proximity(other);
                        let fire = big_fire.filter(|f| f.tau <= anticipate::LEAD).or(small_fire).or(big_fire);
                        let shot_in = if by_calibre { fire.map_or(f32::INFINITY, |f| f.tau) } else { shot_in };
                        let shot = anticipate::Shot {
                            gun: other,
                            ux,
                            uy,
                            tau: shot_in,
                            flight,
                            along,
                            big: fire.is_some_and(|f| BIG_KEYS.contains(&f.key)),
                            prox: prox && fire.is_some_and(|f| BIG_KEYS.contains(&f.key)),
                            going: fire.is_some_and(|f| f.going),
                            key: fire.map_or(0, |f| f.key),
                        };
                        // proximity shells: the slide starts before the trigger (a longer way to go)
                        let early = big_fire.filter(|f| prox && f.tau > anticipate::LEAD && f.tau <= anticipate::PRE_HORIZON);
                        if let Some(f) = early.filter(|_| {
                            anticipate::enabled()
                                && (read::<usize>(other + OFF_TARGET) == creature || across.abs() < ANTICIPATE_ACROSS)
                                && pre_shots.len() < 16
                        }) {
                            pre_shots.push(anticipate::Shot { tau: f.tau, big: true, prox: true, going: false, key: f.key, ..shot });
                        }
                        if anticipate::enabled()
                            && shot_in.is_finite()
                            && shot_in <= anticipate::LEAD
                            && (read::<usize>(other + OFF_TARGET) == creature || across.abs() < ANTICIPATE_ACROSS || behind_friend)
                            // v1.38.93: a burst under way that goes elsewhere (20:39 log, battle 4 +14.8 s: 57 mm shells
                            // for the player, 150 to 180 u off, pushed the ally from 360 to 760 u)
                            && !(shot.going && burst_elsewhere(along, across))
                            && shots.len() < 16
                            // v1.33.0: not the rocket launchers (v1.38.55: they have their own dodge, glide.rs)
                            && !rockets
                        {
                            shots.push(shot);
                        }
                    }
                }
            }
        }
    }
    ctx.kx = kx;
    ctx.ky = ky;
    ctx.rly = rly;
    ctx.rlx = rlx;
    ctx.reload_near = reload_near;
    ctx.reload_full = reload_full;
    ctx.ax = ax;
    ctx.ay = ay;
    ctx.enemies_near = enemies_near;
    ctx.aimed_at = aimed_at;
    ctx.aimers = aimers;
    ctx.shots = shots;
    ctx.pre_shots = pre_shots;
    ctx.close_guns = close_guns;
    ctx.fire_in = fire_in;
    ctx.line_fire = line_fire;
    ctx.pf_vx = pf_vx;
    ctx.pf_vy = pf_vy;
    ctx.own_reach_2 = own_reach;
    ctx.dodge_range = dodge_range;
    ctx.dodge_tolerance = dodge_tolerance;
    ctx.flank_range = flank_range;
    ctx.crowd_range = crowd_range;
    ctx.foes = foes;
    ctx.foe_hot = foe_hot;
    ctx.friends = friends;
    ctx.reloading = reloading;
    ctx.enemy_pos = enemy_pos;
    ctx.enemy_ships = enemy_ships;
    ctx.nearest_enemy = nearest_enemy;
    ctx.nearest_enemy_x = nearest_enemy_x;
    ctx.nearest_enemy_y = nearest_enemy_y;
}

pub(super) unsafe fn rule_between_two(ctx: &mut Steer) {
    let sy = ctx.sy;
    let sx = ctx.sx;
    let flank_range = ctx.flank_range;
    let mut foes = std::mem::take(&mut ctx.foes);
    // 7. Never sit between two enemies: for every pair of nearby enemies on opposite sides of the ship, move out of
    // the line joining them, so that all of them end up on the same side and it faces one at a time.
    let (mut fx, mut fy) = (0.0f32, 0.0f32);
    let mut sandwiched = 0u32;
    // Way out when surrounded (v0.50), also used by the missile sidestep.
    let mut gap_dir: Option<(f32, f32)> = None;
    if flank_range > 0.0 && foes.len() >= 2 {
        for i in 0..foes.len() {
            for j in (i + 1)..foes.len() {
                let (ax_, ay_, da) = foes[i];
                let (bx_, by_, db) = foes[j];
                if da > flank_range || db > flank_range {
                    continue;
                }
                // directions from the ship to each enemy
                let (ua, va) = ((ax_ - sx) / da, (ay_ - sy) / da);
                let (ub, vb) = ((bx_ - sx) / db, (by_ - sy) / db);
                let cos = ua * ub + va * vb;
                if cos > FLANK_COS {
                    continue; // both on roughly the same side
                }
                // how much "between" (0 at the threshold angle, 1 when exactly in line) and how close
                let between = ((FLANK_COS - cos) / (FLANK_COS + 1.0)).clamp(0.0, 1.0);
                let close = 1.0 - da.max(db) / flank_range;
                if close <= 0.0 {
                    continue;
                }
                // out of the segment joining them, on the side the ship is already on
                let (ex, ey) = (bx_ - ax_, by_ - ay_);
                let len2 = ex * ex + ey * ey;
                if !(len2 > 1.0) {
                    continue;
                }
                let t = (((sx - ax_) * ex + (sy - ay_) * ey) / len2).clamp(0.0, 1.0);
                let (cx, cy) = (sx - (ax_ + ex * t), sy - (ay_ + ey * t));
                let off = cx.hypot(cy);
                let (nx, ny) = if off > 1.0 {
                    (cx / off, cy / off)
                } else {
                    let len = len2.sqrt();
                    roomy_normal(ex / len, ey / len, sy)
                };
                // Always on the side the ship is already on: leaving on the other side meant crossing the line
                // between them, and flipping back and forth (v0.18-v0.19).
                let w = (between * close).max(FLANK_MIN * (between * 4.0).min(1.0));
                fx += nx * w;
                fy += ny * w;
                sandwiched += 1;
            }
        }
        // Surrounded (v0.50): the per-pair exits contradict each other and once added up led a ship into the middle
        // of three enemies. Out through the widest empty angle around it instead, never toward the ground or the
        // ceiling.
        let near: Vec<(f32, f32)> = foes
            .iter()
            .filter(|f| f.2 < GAP_RANGE && f.2 > 1.0)
            .map(|f| ((f.0 - sx) / f.2, (f.1 - sy) / f.2))
            .collect();
        if sandwiched >= GAP_MIN_PAIRS && near.len() >= 3 {
            let mut best: Option<(f32, f32, f32)> = None;
            for i in 0..GAP_DIRECTIONS {
                let a = i as f32 / GAP_DIRECTIONS as f32 * std::f32::consts::TAU;
                let (dx, dy) = (a.cos(), a.sin());
                let ey = sy + dy * GAP_LOOKAHEAD;
                if (dy > 0.0 && ey > GAP_FLOOR_Y) || (dy < 0.0 && ey < GAP_CEILING_Y) {
                    continue;
                }
                // the closest enemy direction to this one (cosine: higher = closer)
                let closest = near.iter().map(|&(ux, uy)| ux * dx + uy * dy).fold(f32::NEG_INFINITY, f32::max);
                if best.map_or(true, |b| closest < b.2) {
                    best = Some((dx, dy, closest));
                }
            }
            if let Some((dx, dy, _)) = best {
                let strength = fx.hypot(fy).max(1.0);
                fx = dx * strength;
                fy = dy * strength;
                gap_dir = Some((dx, dy));
            }
        }
        // Near the ground, never leave downward (v0.28): the downward part fades from full at FLANK_DOWN_FULL_Y to
        // none at FLANK_DOWN_NONE_Y; the sideways part stays, so the ship still gets out of the line.
        if fy > 0.0 && gap_dir.is_none() {
            fy *= ((FLANK_DOWN_NONE_Y - sy) / (FLANK_DOWN_NONE_Y - FLANK_DOWN_FULL_Y)).clamp(0.0, 1.0);
        }
    }
    ctx.foes = foes;
    ctx.fx = fx;
    ctx.fy = fy;
    ctx.sandwiched = sandwiched;
    ctx.gap_dir = gap_dir;
}

pub(super) unsafe fn rule_crossfire(ctx: &mut Steer) {
    let leaving = ctx.leaving;
    let sx = ctx.sx;
    let sy = ctx.sy;
    let mut aimers = std::mem::take(&mut ctx.aimers);
    // 38. Crossfire by position (v1.10.0): away from the middle of two guns aiming at the ship from directions 60 to
    // ~110 degrees apart (the flank rule 7. takes over beyond).
    let (mut xfx, mut xfy) = (0.0f32, 0.0f32);
    let mut xfire_deg = f32::NAN;
    if !leaving && aimers.len() >= 2 {
        let mut best: Option<(f32, f32, f32, f32)> = None; // (sine, middle x, middle y, angle)
        for i in 0..aimers.len() {
            for j in (i + 1)..aimers.len() {
                let (ax_, ay_, ua, va) = aimers[i];
                let (bx_, by_, ub, vb) = aimers[j];
                let sin = (ua * vb - va * ub).abs();
                let dot = ua * ub + va * vb;
                if sin < XFIRE_SIN || dot <= FLANK_COS {
                    continue;
                }
                if best.map_or(true, |b| sin > b.0) {
                    best = Some((sin, (ax_ + bx_) * 0.5, (ay_ + by_) * 0.5, dot.clamp(-1.0, 1.0).acos().to_degrees()));
                }
            }
        }
        if let Some((sin, mx, my, deg)) = best {
            let (dx, dy) = (sx - mx, sy - my);
            let n = dx.hypot(dy);
            if n > 1.0 {
                let w = 0.5 + 0.5 * ((sin - XFIRE_SIN) / (1.0 - XFIRE_SIN)).clamp(0.0, 1.0);
                xfx = dx / n * w;
                xfy = dy / n * w;
                // near the ground, never down (as the flank push)
                if xfy > 0.0 {
                    xfy *= ((FLANK_DOWN_NONE_Y - sy) / (FLANK_DOWN_NONE_Y - FLANK_DOWN_FULL_Y)).clamp(0.0, 1.0);
                }
                xfire_deg = deg;
            }
        }
    }
    ctx.aimers = aimers;
    ctx.xfx = xfx;
    ctx.xfy = xfy;
    ctx.xfire_deg = xfire_deg;
}

pub(super) unsafe fn rule_crowd(ctx: &mut Steer) {
    let sx = ctx.sx;
    let sy = ctx.sy;
    let crowd_range = ctx.crowd_range;
    let mut foes = std::mem::take(&mut ctx.foes);
    // 8. Never close to two enemies at once: when more than one enemy is within `crowd_range`, move away from all of
    // them except the nearest, so that only one enemy at a time is close.
    let (mut cx_, mut cy_) = (0.0f32, 0.0f32);
    let mut close_enemies = 0u32;
    if crowd_range > 0.0 {
        let mut near: Vec<&(f32, f32, f32)> = foes.iter().filter(|f| f.2 < crowd_range).collect();
        close_enemies = near.len() as u32;
        if near.len() >= 2 {
            near.sort_by(|a, b| a.2.partial_cmp(&b.2).unwrap_or(std::cmp::Ordering::Equal));
            for &&(ox, oy, d) in near.iter().skip(1) {
                let strength = 1.0 - d / crowd_range;
                cx_ += (sx - ox) / d * strength;
                cy_ += (sy - oy) / d * strength;
            }
        }
    }

    // Every threat dodged this tick: its flight direction, its sidestep (already scaled) and whether it is a missile.
    // Rebuilt below once the ship's own heading is known (v0.39).
    let mut threats: Vec<(f32, f32, f32, f32, bool)> = Vec::new();
    ctx.foes = foes;
    ctx.cx_ = cx_;
    ctx.cy_ = cy_;
    ctx.close_enemies = close_enemies;
    ctx.threats = threats;
}

pub(super) unsafe fn rule_fall_back(ctx: &mut Steer) {
    let creature = ctx.creature;
    let sx = ctx.sx;
    let sy = ctx.sy;
    let retreat = ctx.retreat;
    let mut fx = ctx.fx;
    let mut fy = ctx.fy;
    // 5. (removed in 1.14.2, Stereosourcil: "ça sert à rien de longtemps en dessous") The get-under push (BELOW, v0.16..):
    // replaced by UNDER (47.), a short move under an enemy when the ally is about to fire and nothing threatens it.

    // 6. Falling back: head for a friendly ship (the player's first, else the nearest ally) instead of only away
    // from the enemy, so the ship does not end up alone against an edge of the arena.
    let (mut gx, mut gy) = (0.0f32, 0.0f32);
    let regroup_weight = fload(&REGROUP_WEIGHT);
    if retreat && regroup_weight > 0.0 {
        if let Some((fx, fy)) = regroup_point(creature) {
            let (dx, dy) = (fx - sx, fy - sy);
            let d = dx.hypot(dy);
            let close = fload(&REGROUP_DISTANCE);
            if d.is_finite() && d > close {
                let strength = ((d - close) / 1000.0).min(1.0);
                gx = dx / d * strength;
                gy = dy / d * strength;
            }
        }
    }
    ctx.fx = fx;
    ctx.fy = fy;
    ctx.gx = gx;
    ctx.gy = gy;
    ctx.regroup_weight = regroup_weight;
}

pub(super) unsafe fn rule_open_space(ctx: &mut Steer) {
    // 14. Open space (v0.29): with a group of enemies close by, during a retreat or near a boundary, head for the
    // open part of the arena instead of only away from them (straight away ends against a wall).
    let (mut ox, mut oy) = (0.0f32, 0.0f32);
    let mut open_at: Option<(f32, f32)> = None;
    let open_weight = fload(&OPEN_WEIGHT);
    ctx.ox = ox;
    ctx.oy = oy;
    ctx.open_at = open_at;
    ctx.open_weight = open_weight;
}

pub(super) unsafe fn rule_engage(ctx: &mut Steer) {
    let creature = ctx.creature;
    let leaving = ctx.leaving;
    let sy = ctx.sy;
    let sx = ctx.sx;
    let retreat = ctx.retreat;
    let pressure = ctx.pressure;
    let mut ay = ctx.ay;
    let mut ax = ctx.ax;
    let own_reach = ctx.own_reach_2;
    let mut foes = std::mem::take(&mut ctx.foes);
    let mut foe_hot = std::mem::take(&mut ctx.foe_hot);
    let mut friends = std::mem::take(&mut ctx.friends);
    let mut nearest_enemy = ctx.nearest_enemy;
    let mut gap_dir = ctx.gap_dir;
    let mut missiles_on_us = ctx.missiles_on_us;
    let mut chase = ctx.chase;
    let mut shells_in = ctx.shells_in;
    let mut ox = ctx.ox;
    let mut oy = ctx.oy;
    let mut open_at = ctx.open_at;
    let open_weight = ctx.open_weight;
    // 23. Engage (v0.56): nothing on it and nothing in reach: go and fight, do not wait in the empty part.
    // v0.69: a locked missile soon: no attack positioning (ENGAGE, BELOW)
    let missile_close = chase.map_or(false, |c| c.0 < ELAN_MISSILE_SECONDS);
    let idle_far = !retreat
        && !leaving
        && !missile_close
        && pressure < ENGAGE_PRESSURE
        && missiles_on_us == 0
        && shells_in == 0
        && own_reach > 0.0
        && nearest_enemy.is_finite()
        && nearest_enemy > own_reach * ENGAGE_SHARE;
    let near_boundary = sx.abs() > OPEN_NEAR_X || sy > OPEN_NEAR_LOW_Y || sy < OPEN_NEAR_HIGH_Y;
    // Why no point was taken, for the log (v0.46).
    let mut open_diag = String::new();
    let open_foes = foes.iter().filter(|f| f.2 < OPEN_TRIGGER).count();
    if open_weight > 0.0 && !leaving && !idle_far && (retreat || near_boundary) && open_foes < OPEN_MIN_FOES {
        open_diag = format!(" OPEN none ({open_foes} foes within {OPEN_TRIGGER:.0})");
    }
    // Surrounded (v0.51): the way out comes first, no open-space point (one led a ship across, through the group).
    if open_weight > 0.0 && !leaving && !idle_far && (retreat || near_boundary) && open_foes >= OPEN_MIN_FOES && gap_dir.is_none() {
        let (pick, best) = open_point(creature, sx, sy, &foes, &foe_hot, &friends);
        if pick.is_none() {
            open_diag = match best {
                Some((bx_, by_, gain)) => format!(" OPEN none (best {bx_:.0} {by_:.0}, gain {gain:.0} < {OPEN_GAIN_MIN:.0})"),
                None => " OPEN none".to_string(),
            };
        }
        if let Some((tx, ty)) = pick {
            let (dx, dy) = (tx - sx, ty - sy);
            let d = dx.hypot(dy);
            if d > 1.0 {
                let k = (d / OPEN_RAMP).min(1.0);
                ox = dx / d * k;
                oy = dy / d * k;
                open_at = Some((tx, ty));
            }
        }
    }
    // v1.38.3, FAR SIDE (see FAR_SIDE_ENEMY_X)
    let enemy_all = ctx.enemy_pos.clone();
    let group_side = enemy_all.first().map_or(0.0, |e| if e.0.is_finite() { e.0.signum() } else { 0.0 });
    let far_side = sheet(ctx.profile).holds_range
        && !leaving
        && !retreat
        && !missile_close
        && shells_in == 0
        && missiles_on_us == 0
        && group_side != 0.0
        && enemy_all.iter().all(|e| e.0.is_finite() && e.1.is_finite() && e.0 * group_side >= FAR_SIDE_ENEMY_X)
        && sx * group_side > 0.0;
    // Crossing (v0.46): a point across the arena is followed to the end, even once the ship is no longer near a
    // boundary nor falling back (it used to stop halfway, at |x| 850, and come back to the enemies). Only a point
    // across the arena (v0.47: CROSS_MIN_DISTANCE in x; a climb up its own wall is no crossing).
    let mut crossing = false;
    let mut cross_via: Option<(f32, f32)> = None;
    {
        let now = read::<f64>(CLOCK);
        if let Ok(mut g) = CROSSING.lock() {
            let map = g.get_or_insert_with(HashMap::new);
            if gap_dir.is_some() || (idle_far && !far_side) {
                map.remove(&creature); // surrounded: no crossing, the way out comes first (v0.51); idle: fight (v0.56)
            }
            if map.len() > 64 {
                map.retain(|_, c| (now - c.2).abs() < 30.0);
            }
            if !map.contains_key(&creature) && !leaving && open_weight > 0.0 && gap_dir.is_none() {
                if let Some((tx, ty)) = open_at {
                    if (tx - sx).abs() > CROSS_MIN_DISTANCE {
                        map.insert(creature, (tx, ty, now, None));
                    }
                }
                if !map.contains_key(&creature) && ((sx.abs() > OPEN_NEAR_X && open_foes >= OPEN_MIN_FOES && !foes.is_empty()) || far_side) {
                    // v1.38.3: FAR SIDE uses every enemy when none is close (foes holds the nearby ones)
                    let foes: Vec<(f32, f32, f32)> = if foes.is_empty() {
                        enemy_all.iter().map(|&(ex, ey)| (ex, ey, (ex - sx).hypot(ey - sy))).collect()
                    } else {
                        foes.clone()
                    };
                    // Over the group (v0.47): the straight way to the other side goes past the enemies; a point
                    // CROSS_VIA_ABOVE above the highest one, over the group, makes it if it stays under
                    // CROSS_VIA_TOP_Y and both legs keep clear of every enemy.
                    let nearest = |x: f32, y: f32| foes.iter().map(|f| (f.0 - x).hypot(f.1 - y)).fold(f32::INFINITY, f32::min);
                    let group_y = foes.iter().map(|f| f.1).sum::<f32>() / foes.len().max(1) as f32;
                    let value = |x: f32, y: f32| nearest(x, y) - height_penalty(y, group_y);
                    // the best spot across the arena, not just its top corner (v0.49)
                    let mut far = (-sx.signum() * OPEN_X[OPEN_X.len() - 1], OPEN_Y[OPEN_Y.len() - 1]);
                    let mut far_value = f32::NEG_INFINITY;
                    for &x in OPEN_X.iter().filter(|&&x| x * sx < 0.0 && (x - sx).abs() > CROSS_MIN_DISTANCE) {
                        for &y in OPEN_Y.iter() {
                            let v = value(x, y);
                            if v > far_value {
                                far_value = v;
                                far = (x, y);
                            }
                        }
                    }
                    let (tx, ty) = far;
                    let top = foes.iter().map(|f| f.1).fold(f32::INFINITY, f32::min);
                    let mid_x = foes.iter().map(|f| f.0).sum::<f32>() / foes.len().max(1) as f32;
                    let (vx_, vy_) = (mid_x, (top - CROSS_VIA_ABOVE).max(CROSS_VIA_TOP_Y)); // v0.61: lowered to the cap, the legs are still checked clear
                    let clear = |ax: f32, ay: f32, bx_: f32, by_: f32| path_clear(&foes, &foe_hot, ax, ay, bx_, by_, CROSS_BLOCKED);
                    if top.is_finite() && value(tx, ty) > value(sx, sy) + OPEN_GAIN_MIN {
                        let direct = clear(sx, sy, tx, ty);
                        if !direct && vy_ >= CROSS_VIA_TOP_Y && clear(sx, sy, vx_, vy_) && clear(vx_, vy_, tx, ty) {
                            map.insert(creature, (tx, ty, now, Some((vx_, vy_))));
                        } else if far_side && direct {
                            map.insert(creature, (tx, ty, now, None));
                        }
                        if far_side && map.contains_key(&creature) {
                            log::info!(
                                "hf_elite_pilots: FARSIDE {creature:#x} at x {sx:.0} y {sy:.0}, enemies on x {}: crossing to {tx:.0} {ty:.0}{}",
                                if group_side > 0.0 { "+" } else { "-" },
                                if direct { String::new() } else { format!(" over the group ({vx_:.0} {vy_:.0})") }
                            );
                        }
                    }
                }
            }
            if let Some(&(tx, ty, since, via)) = map.get(&creature) {
                // the leg under way: to the point over the group first, then to the far side
                let mut via = via;
                if let Some((vx_, vy_)) = via {
                    if (vx_ - sx).hypot(vy_ - sy) < CROSS_ARRIVED || (vx_ - sx).signum() != (tx - sx).signum() {
                        via = None;
                    }
                }
                let (lx, ly) = via.unwrap_or((tx, ty));
                let blocked = !path_clear(&foes, &foe_hot, sx, sy, lx, ly, CROSS_BLOCKED);
                let d = (tx - sx).hypot(ty - sy);
                if leaving || now < since || now - since > CROSS_MAX_SECONDS || d < CROSS_ARRIVED || blocked || open_weight <= 0.0 {
                    map.remove(&creature);
                } else {
                    map.insert(creature, (tx, ty, since, via));
                    crossing = true;
                    cross_via = via;
                    open_at = Some((lx, ly));
                    let dl = (lx - sx).hypot(ly - sy).max(1.0);
                    let k = (dl / OPEN_RAMP).min(1.0) * CROSS_BOOST;
                    ox = (lx - sx) / dl * k;
                    oy = (ly - sy) / dl * k;
                }
            }
        }
    }
    if crossing {
        open_diag.clear();
    }
    // A ship not heading for open space has no point: it must not keep the others away from a stale one.
    if open_at.is_none() {
        if let Ok(mut g) = OPEN_PICK.lock() {
            if let Some(m) = g.as_mut() {
                m.remove(&creature);
            }
        }
    }
    ctx.ay = ay;
    ctx.ax = ax;
    ctx.foes = foes;
    ctx.foe_hot = foe_hot;
    ctx.friends = friends;
    ctx.nearest_enemy = nearest_enemy;
    ctx.gap_dir = gap_dir;
    ctx.missiles_on_us = missiles_on_us;
    ctx.chase = chase;
    ctx.shells_in = shells_in;
    ctx.ox = ox;
    ctx.oy = oy;
    ctx.open_at = open_at;
    ctx.missile_close = missile_close;
    ctx.idle_far = idle_far;
    ctx.open_diag = open_diag;
    ctx.crossing = crossing;
    ctx.cross_via = cross_via;
}

pub(super) unsafe fn rule_spacing(ctx: &mut Steer) {
    let leaving = ctx.leaving;
    let sx = ctx.sx;
    let sy = ctx.sy;
    let mut friends = std::mem::take(&mut ctx.friends);
    // 15. Spacing (v0.30): never close to another friendly ship, one salvo would hit both.
    let (mut spx, mut spy) = (0.0f32, 0.0f32);
    let (mut cpx, mut cpy) = (0.0f32, 0.0f32);
    let spacing_weight = fload(&SPACING_WEIGHT);
    let mut spacing_d = f32::INFINITY;
    if spacing_weight > 0.0 && !leaving {
        for &(_, fx_, fy_, d) in friends.iter() {
            if d < SPACING_RANGE {
                spacing_d = spacing_d.min(d);
                let k = 1.0 - d / SPACING_RANGE;
                // v0.95: the close push (SPREAD), 0 at CLOSE_SPACING_RANGE, full at CLOSE_SPACING_FULL
                let c = ((CLOSE_SPACING_RANGE - d) / (CLOSE_SPACING_RANGE - CLOSE_SPACING_FULL)).clamp(0.0, 1.0);
                if d > 1.0 {
                    spx += (sx - fx_) / d * k;
                    spy += (sy - fy_) / d * k;
                    cpx += (sx - fx_) / d * c;
                    cpy += (sy - fy_) / d * c;
                } else {
                    spx += k; // on top of each other: any way out
                    cpx += c;
                }
            }
        }
    }
    ctx.friends = friends;
    ctx.spx = spx;
    ctx.spy = spy;
    ctx.cpx = cpx;
    ctx.cpy = cpy;
    ctx.spacing_weight = spacing_weight;
    ctx.spacing_d = spacing_d;
}

pub(super) unsafe fn rule_crossing(ctx: &mut Steer) {
    let leaving = ctx.leaving;
    let sx = ctx.sx;
    let sy = ctx.sy;
    let mut my = ctx.my;
    let mut mx = ctx.mx;
    let mut missiles_tracking = ctx.missiles_tracking;
    let mut bx = ctx.bx;
    let mut by = ctx.by;
    let mut crossing = ctx.crossing;
    let foes_center = ctx.foes_center;
    let dodges = ctx.dodges;
    let ly = ctx.ly;
    let close_gun = ctx.close_gun;
    let mut ky = ctx.ky_2;
    let mut kx = ctx.kx_2;
    let fy = ctx.fy_2;
    let sideways_low = ctx.sideways_low;
    let sideways_high = ctx.sideways_high;
    let sideways = ctx.sideways;
    let ox = ctx.ox_2;
    let oy = ctx.oy_2;
    let under_foes = |cx: f32, cy: f32| -> bool {
        close_gun.is_none()
            && foes_center.0.is_finite()
            && sy > foes_center.1 + UNDER_FOES_DY
            && cx * (foes_center.0 - sx).signum() >= UNDER_FOES_X
            && cy > UNDER_FOES_CLIMB
    };
    // 22. A crossing comes before the flight (v0.54): the part of the flight against it is dropped (FALLBACK 7 to
    // the left and CROSS 6 to the right held a ship in place under fire).
    if crossing {
        let n = ox.hypot(oy);
        if n > 1.0e-3 {
            let (ux, uy) = (ox / n, oy / n);
            let dot = kx * ux + ky * uy;
            if dot < 0.0 {
                kx -= dot * ux;
                ky -= dot * uy;
            }
        }
    }
    let fy = if sideways && ((sideways_low && fy > 0.0) || (sideways_high && fy < 0.0)) { 0.0 } else { fy };
    let (dodge_weight, missile_weight, shell_weight) = if dodges {
        (fload(&DODGE_WEIGHT), fload(&MISSILE_WEIGHT), fload(&SHELL_WEIGHT))
    } else {
        (0.0, 0.0, 0.0)
    };
    // Emergency sidesteps (missiles, shells) are kept apart: the floor and ceiling guards must not cancel them
    // against the other pushes, only bend them away from the ground, the ceiling and the side edges.
    let (mut ex, mut ey) = (mx * missile_weight + bx * shell_weight, my * missile_weight + by * shell_weight);
    // v0.67: a missile locked on: out of the corners and away from the side edges, to keep room to break
    let mut missile_middle = false;
    if !leaving && missiles_tracking > 0 {
        let room = ARENA_X - sx.abs();
        // v1.11.0: not when the middle is under the enemies
        if room < MISSILE_CENTER_ROOM && !under_foes(-sx.signum(), 0.0) {
            ex += -sx.signum() * (1.0 - room / MISSILE_CENTER_ROOM).clamp(0.0, 1.0) * MISSILE_MIDDLE_WEIGHT;
            missile_middle = true;
        }
    }
    if sy > LOW_Y {
        ey = -ey.abs(); // low down: break upward
    } else if ly < CEILING_Y {
        // high up: break downward, but never across a missile passing underneath (v1.38.47)
        ey = if ctx.stray_under { ey.max(0.0) } else { ey.abs() };
    }
    if sx > EDGE_X {
        ex = -ex.abs();
    } else if sx < -EDGE_X {
        ex = ex.abs();
    }
    ctx.my = my;
    ctx.mx = mx;
    ctx.missiles_tracking = missiles_tracking;
    ctx.bx = bx;
    ctx.by = by;
    ctx.crossing = crossing;
    ctx.ky_2 = ky;
    ctx.kx_2 = kx;
    ctx.fy_3 = fy;
    ctx.dodge_weight = dodge_weight;
    ctx.missile_weight = missile_weight;
    ctx.shell_weight = shell_weight;
    ctx.ex = ex;
    ctx.ey = ey;
    ctx.missile_middle = missile_middle;
}

/// (x, y) is the enemy whose fire the ship draws (decoy.rs).
pub(super) fn drawn(decoy: Option<(usize, f32, f32, bool)>, (x, y): (f32, f32)) -> bool {
    decoy.is_some_and(|c| c.1 == x && c.2 == y)
}

pub(super) unsafe fn rule_under_target(ctx: &mut Steer) {
    let creature = ctx.creature;
    let leaving = ctx.leaving;
    let sy = ctx.sy;
    let sx = ctx.sx;
    let mut rly = ctx.rly;
    let mut rlx = ctx.rlx;
    let mut shots = std::mem::take(&mut ctx.shots);
    let mut enemy_pos = std::mem::take(&mut ctx.enemy_pos);
    let mut enemy_ships = std::mem::take(&mut ctx.enemy_ships);
    let mut xfy = ctx.xfy;
    let mut xfx = ctx.xfx;
    let mut missiles_on_us = ctx.missiles_on_us;
    let regroup_weight = ctx.regroup_weight;
    let open_weight = ctx.open_weight;
    let mut spx = ctx.spx;
    let mut spy = ctx.spy;
    let mut cpy = ctx.cpy;
    let mut cpx = ctx.cpx;
    let spacing_weight = ctx.spacing_weight;
    let mut ry = ctx.ry;
    let mut rx = ctx.rx;
    let room_weight = ctx.room_weight;
    let flank_weight = ctx.flank_weight;
    let vel_y = ctx.vel_y;
    let vel_x = ctx.vel_x;
    let crowd_weight = ctx.crowd_weight;
    let fx = ctx.fx_2;
    let cx_ = ctx.cx_2;
    let mut ky = ctx.ky_2;
    let mut kx = ctx.kx_2;
    let cy_ = ctx.cy_2;
    let ay = ctx.ay_2;
    let ax = ctx.ax_2;
    let gx = ctx.gx_2;
    let gy = ctx.gy_2;
    let mut keep_weight = ctx.keep_weight;
    let ox = ctx.ox_2;
    let oy = ctx.oy_2;
    let fy = ctx.fy_3;
    let dodge_weight = ctx.dodge_weight;
    let mut ex = ctx.ex;
    let mut ey = ctx.ey;
    // 47. v1.14.2, UNDER target (see UNDER_FIRE_SECONDS): the point under the nearest enemy, while the ally is about
    // to fire and nothing is coming at it. The push is added after the ground clamp below.
    let mut under_target: Option<(f32, f32)> = None;
    // v1.15.0: OVER (the same point, above), and what each enemy carries (foes.rs)
    let mut over_active = false;
    let now_f = read::<f64>(CLOCK);
    let foe_info: Vec<foes::Info> = enemy_ships.iter().map(|&e| foes::info(e, now_f)).collect();
    let heavy_pos: Vec<(f32, f32)> =
        enemy_pos.iter().zip(&foe_info).filter(|(_, i)| i.heavy).map(|(&p, _)| p).filter(|&p| !drawn(ctx.decoy, p)).collect();
    // v1.38.43 (slow.rs): too slow to dodge a shell, the ship keeps its distance from every enemy
    let mut slow_hold = 0.0f32;
    if slow::distance() > 0.0 && sheet(ctx.profile).goes_close {
        if let Some(v) = body_velocity(creature) {
            let (slow, line) = slow::note(creature, now_f, v, light::is_light(creature));
            if let Some(line) = line.filter(|_| DEBUG_LOG.load(Ordering::Relaxed)) {
                log::info!("hf_elite_pilots: {line} | thrust/weight {:.2}, light {}", light::ratio(creature), light::is_light(creature) as u8);
            }
            if slow {
                let reach = ctx.own_reach_2;
                slow_hold = if reach.is_finite() && reach > 0.0 { slow::distance().min(reach * FIRING_SHARE) } else { slow::distance() };
            }
        }
    }
    // v1.38.73: a decoy goes closer (decoy.rs)
    if ctx.decoy.is_some() {
        slow_hold = slow_hold.min(decoy::STOP);
    }
    ctx.slow_hold = slow_hold;
    let near_heavy = |x: f32, y: f32| heavy_pos.iter().any(|h| (h.0 - x).hypot(h.1 - y) < HEAVY_DISTANCE);
    // v1.38.2: not for a profile that does not go in close (Artillerie)
    if !leaving && sheet(ctx.profile).goes_close && ctx.brawl.is_none() && slow_hold <= 0.0 && shots.is_empty() && missiles_on_us == 0 && sx.is_finite() && sy.is_finite() {
        let (ready, total) = guns_ready(creature, UNDER_FIRE_SECONDS);
        if total > 0 && ready * 2 >= total {
            let speed_u = if vel_x.is_finite() && vel_y.is_finite() { vel_x.hypot(vel_y).max(UNDER_MIN_SPEED) } else { UNDER_MIN_SPEED };
            let over_max = f32::from_bits(OVER_TOP_ARMOR_MAX.load(Ordering::Relaxed));
            let mut best = f32::INFINITY;
            for (i, &(ex, ey)) in enemy_pos.iter().enumerate() {
                let info = foe_info.get(i).copied();
                if info.is_some_and(|f| f.heavy) {
                    continue;
                }
                let d = (ex - sx).hypot(ey - sy);
                if !(d.is_finite() && d < UNDER_RANGE && d < best) {
                    continue;
                }
                // y grows downward. UNDER: the enemy higher than the ally; OVER: lower, with an unarmoured top
                let (ty, over) = if ey < sy {
                    let ty = (ey + UNDER_DEPTH).min(UNDER_FLOOR_Y);
                    if ty < ey + UNDER_MIN_GAP {
                        continue;
                    }
                    (ty, false)
                } else if info.is_some_and(|f| f.top_cover.is_finite() && f.top_cover < over_max && !(f.bottom_cover + 0.1 < f.top_cover)) {
                    let ty = (ey - OVER_HEIGHT).max(OVER_CEIL_Y);
                    if ty > ey - UNDER_MIN_GAP {
                        continue;
                    }
                    (ty, true)
                } else {
                    continue;
                };
                let reach = (ex - sx).hypot(ty - sy) / speed_u;
                if reach <= UNDER_REACH_SECONDS && !near_heavy(ex, ty) {
                    best = d;
                    under_target = Some((ex, ty));
                    over_active = over;
                }
            }
        }
    }
    let room_weight = if under_target.is_some() { 0.0 } else { room_weight };
    let (mut px, mut py) = (
        kx * keep_weight + ax * dodge_weight + gx * regroup_weight + fx * flank_weight + xfx * XFIRE_WEIGHT + cx_ * crowd_weight + ox * open_weight + spx * spacing_weight + cpx * CLOSE_SPACING_WEIGHT + rx * room_weight + rlx,
        ky * keep_weight + ay * dodge_weight + gy * regroup_weight + fy * flank_weight + xfy * XFIRE_WEIGHT + cy_ * crowd_weight + oy * open_weight + spy * spacing_weight + cpy * CLOSE_SPACING_WEIGHT + ry * room_weight + rly,
    );
    // Near the ground, never push further down (y grows downward).
    if sy > GROUND_FLOOR_Y && py > 0.0 {
        py = 0.0;
    }
    ctx.rly = rly;
    ctx.rlx = rlx;
    ctx.shots = shots;
    ctx.enemy_pos = enemy_pos;
    ctx.enemy_ships = enemy_ships;
    ctx.xfy = xfy;
    ctx.xfx = xfx;
    ctx.missiles_on_us = missiles_on_us;
    ctx.spx = spx;
    ctx.spy = spy;
    ctx.cpy = cpy;
    ctx.cpx = cpx;
    ctx.ry = ry;
    ctx.rx = rx;
    ctx.ky_2 = ky;
    ctx.kx_2 = kx;
    ctx.keep_weight = keep_weight;
    ctx.ex = ex;
    ctx.ey = ey;
    ctx.under_target = under_target;
    ctx.over_active = over_active;
    ctx.now_f = now_f;
    ctx.heavy_pos = heavy_pos;
    ctx.room_weight_2 = room_weight;
    ctx.px = px;
    ctx.py = py;
}

pub(super) unsafe fn rule_under_push(ctx: &mut Steer) {
    let sx = ctx.sx;
    let sy = ctx.sy;
    let mut under_target = ctx.under_target;
    let mut px = ctx.px;
    let mut py = ctx.py;
    // 47. UNDER push (its own floor UNDER_FLOOR_Y, faded within UNDER_ARRIVE of the point)
    let (mut unx, mut uny) = (0.0f32, 0.0f32);
    if let Some((tx, ty)) = under_target {
        let (dx, dy) = (tx - sx, ty - sy);
        let d = dx.hypot(dy);
        if d.is_finite() && d > 1.0 {
            let w = UNDER_WEIGHT * (d / UNDER_ARRIVE).min(1.0);
            unx = dx / d * w;
            uny = dy / d * w;
            px += unx;
            py += uny;
        }
    }
    ctx.under_target = under_target;
    ctx.px = px;
    ctx.py = py;
    ctx.unx = unx;
    ctx.uny = uny;
}

pub(super) unsafe fn rule_close(ctx: &mut Steer) {
    let leaving = ctx.leaving;
    let profile = sheet(ctx.profile);
    let own_reach = ctx.own_reach_2;
    let care = ctx.care;
    let retreat = ctx.retreat;
    let sx = ctx.sx;
    let sy = ctx.sy;
    let mut nearest_enemy = ctx.nearest_enemy;
    let mut nearest_enemy_x = ctx.nearest_enemy_x;
    let mut nearest_enemy_y = ctx.nearest_enemy_y;
    let mut under_target = ctx.under_target;
    let heavy_pos = std::mem::take(&mut ctx.heavy_pos);
    let mut px = ctx.px;
    let mut py = ctx.py;
    // 35. Close (v0.90), from the player: within 400 units of the nearest enemy he takes 15.8 %/min of damage, at
    // 400-1100 about 6 %/min, in every situation. Closer than CLOSE_DISTANCE to the nearest enemy (the crowd push
    // leaves the nearest one alone), every ally is pushed off it, up to CLOSE_WEIGHT; never down near the ground.
    let (mut clx, mut cly) = (0.0f32, 0.0f32);
    // v1.15.0: a heavy enemy (180 mm) within HEAVY_DISTANCE counts first, with that range
    let heavy_near = heavy_pos
        .iter()
        .map(|&(hx, hy)| ((sx - hx).hypot(sy - hy), hx, hy))
        .filter(|h| h.0.is_finite() && h.0 < HEAVY_DISTANCE)
        .min_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    let (close_x, close_y, close_range, close_d) = match heavy_near {
        Some((d, hx, hy)) => (hx, hy, HEAVY_DISTANCE, d),
        None => (nearest_enemy_x, nearest_enemy_y, if ctx.decoy.is_some() { CLOSE_DISTANCE.min(ctx.decoy_stop) } else { CLOSE_DISTANCE }, nearest_enemy),
    };
    let heavy_close = heavy_near.is_some();
    if !leaving && under_target.is_none() && close_d.is_finite() && close_d < close_range && close_x.is_finite() {
        let (dx, dy) = (sx - close_x, sy - close_y);
        let d = dx.hypot(dy);
        if d > 1.0 {
            let k = (1.0 - d / close_range) * CLOSE_WEIGHT;
            clx = dx / d * k;
            cly = dy / d * k;
            if sy > GROUND_FLOOR_Y && cly > 0.0 {
                cly = 0.0;
            }
            px += clx;
            py += cly;
        }
    }
    // v1.38.2, RANGE (see RANGE_WEIGHT): outside a fall-back (the FALLBACK keep-away takes over then)
    let (mut rgx, mut rgy) = (0.0f32, 0.0f32);
    if !leaving && !retreat && profile.holds_range && own_reach > 0.0 && nearest_enemy.is_finite() && nearest_enemy_x.is_finite() {
        let wanted = (profile.standoff)(own_reach, f32::NAN, care, false).unwrap_or(0.0);
        let (dx, dy) = (sx - nearest_enemy_x, sy - nearest_enemy_y);
        let d = dx.hypot(dy);
        // closing speed (> 0 when getting nearer), v1.38.6
        let closing = if d > 1.0 { (-(ctx.vel_x * dx + ctx.vel_y * dy) / d).max(0.0) } else { 0.0 };
        let ahead = if closing.is_finite() { d - closing * RANGE_LOOKAHEAD } else { d };
        if wanted.is_finite() && d > 1.0 && ahead < wanted {
            let k = ((wanted - ahead) / RANGE_RAMP).min(1.0) * RANGE_WEIGHT;
            rgx = dx / d * k;
            rgy = dy / d * k;
            if sy > GROUND_FLOOR_Y && rgy > 0.0 {
                rgy = 0.0;
            }
            px += rgx;
            py += rgy;
        }
    }
    // v1.38.20, HEAVYHOLD (see heavy_wanted): off the heavy enemy the ship is, or soon will be, the furthest inside of
    let mut heavy_hold = false;
    if !leaving && !retreat && profile.goes_close {
        // v1.38.50: the distance to each one from heavy.rs
        let worst = ctx
            .heavies
            .iter()
            .filter_map(|&heavy::Heavy { x: hx, y: hy, wanted, .. }| {
                let (dx, dy) = (sx - hx, sy - hy);
                let d = dx.hypot(dy);
                if !(d.is_finite() && d > 1.0) {
                    return None;
                }
                let closing = (-(ctx.vel_x * dx + ctx.vel_y * dy) / d).max(0.0);
                let ahead = if closing.is_finite() { d - closing * RANGE_LOOKAHEAD } else { d };
                (ahead < wanted).then_some((ahead - wanted, dx / d, dy / d))
            })
            .min_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        if let Some((over, ux, uy)) = worst {
            let k = (-over / RANGE_RAMP).min(1.0) * RANGE_WEIGHT;
            rgx = ux * k;
            rgy = uy * k;
            if sy > GROUND_FLOOR_Y && rgy > 0.0 {
                rgy = 0.0;
            }
            px += rgx;
            py += rgy;
            heavy_hold = true;
        }
    }
    // v1.38.43 (slow.rs): a slow ally, off every enemy it is, or soon will be, too close to. The pushes add up (between
    // two enemies they cancel out instead of swinging from one to the other), RANGE_WEIGHT at most in all.
    if !leaving && !retreat && ctx.slow_hold > 0.0 {
        let hold = ctx.slow_hold;
        let (mut ox, mut oy) = (0.0f32, 0.0f32);
        // v1.38.90: but the rocket launcher that reloads (rearm.rs)
        let now = read::<f64>(CLOCK);
        for (&e, &(ex, ey)) in ctx.enemy_ships.iter().zip(&ctx.enemy_pos) {
            if rearm::open(ctx.creature, e, now) {
                continue;
            }
            // v1.38.75: the enemy whose fire it draws, with the distance of decoy.rs
            let wanted = if drawn(ctx.decoy, (ex, ey)) { ctx.decoy_stop } else { hold };
            let (dx, dy) = (sx - ex, sy - ey);
            let d = dx.hypot(dy);
            if !(d.is_finite() && d > 1.0) {
                continue;
            }
            let closing = (-(ctx.vel_x * dx + ctx.vel_y * dy) / d).max(0.0);
            let ahead = if closing.is_finite() { d - closing * RANGE_LOOKAHEAD } else { d };
            if ahead < wanted {
                let k = ((wanted - ahead) / RANGE_RAMP).min(1.0) * RANGE_WEIGHT;
                ox += dx / d * k;
                oy += dy / d * k;
                heavy_hold = true;
            }
        }
        let over = (ox.hypot(oy) / RANGE_WEIGHT).max(1.0);
        (ox, oy) = (ox / over, oy / over);
        if sy > GROUND_FLOOR_Y && oy > 0.0 {
            oy = 0.0;
        }
        rgx += ox;
        rgy += oy;
        px += ox;
        py += oy;
    }
    ctx.heavy_hold = heavy_hold;
    ctx.rgx = rgx;
    ctx.rgy = rgy;
    // v1.38.5, SIDE (see SIDE_LINE)
    let mut sdx = 0.0f32;
    let side = ctx.enemy_pos.first().map_or(0.0, |e| if e.0.is_finite() { e.0.signum() } else { 0.0 });
    if !leaving
        && !retreat
        && profile.holds_range
        && side != 0.0
        && ctx.shells_in == 0
        && ctx.missiles_on_us == 0
        && !ctx.missile_close
        && sx * side < 0.0
        && ctx.enemy_pos.iter().all(|e| e.0.is_finite() && e.0 * side > 0.0)
    {
        let into = -sx * side; // how far into its own half
        let ramp = ((SIDE_LINE + SIDE_RAMP - into) / SIDE_RAMP).clamp(0.0, SIDE_OVER);
        if ramp > 0.0 {
            let toward = (ctx.vel_x * side).max(0.0);
            let k = ramp * SIDE_WEIGHT * (1.0 + toward / SIDE_BRAKE_SPEED);
            sdx = -side * k;
            px += sdx;
        }
    }
    ctx.sdx = sdx;
    // v1.33.0, CTRACE: the course after each stage that can turn it, logged when it reverses (Stereosourcil, 18:05 log
    // combat 2 t 55.66: A1 turned left toward the missile against its own push, rule not identified).
    let mut ctrace: Vec<(&'static str, f32, f32)> = Vec::with_capacity(20);
    ctrace.push(("pushes", px, py));
    ctx.nearest_enemy = nearest_enemy;
    ctx.nearest_enemy_x = nearest_enemy_x;
    ctx.nearest_enemy_y = nearest_enemy_y;
    ctx.under_target = under_target;
    ctx.heavy_pos = heavy_pos;
    ctx.px = px;
    ctx.py = py;
    ctx.clx = clx;
    ctx.cly = cly;
    ctx.heavy_close = heavy_close;
    ctx.ctrace = ctrace;
}

pub(super) unsafe fn rule_align_target(ctx: &mut Steer) {
    let creature = ctx.creature;
    let leaving = ctx.leaving;
    let sy = ctx.sy;
    let sx = ctx.sx;
    let mut friends = std::mem::take(&mut ctx.friends);
    let mut enemy_pos = std::mem::take(&mut ctx.enemy_pos);
    // 43a. v1.13.2/v1.13.3, ALIGN target (see ALIGN_WEIGHT): the point where the enemies all fire from one side, away
    // from the other friendly ships and the other allies' points. The push itself is added at 43. (no shot coming);
    // the anticipation uses the point for its part along the line of fire (ANTI_ALONG).
    let mut align_target: Option<(f32, f32, f32)> = None; // (x, y, gain in degrees)
    if !leaving && enemy_pos.len() >= 2 && sx.is_finite() && sy.is_finite() {
        let now_al = read::<f64>(CLOCK);
        let others: Vec<(f32, f32)> = ALIGN_TARGETS
            .try_lock()
            .ok()
            .and_then(|g| {
                g.as_ref().map(|m| {
                    m.iter()
                        .filter(|(k, v)| **k != creature && (now_al - v.2).abs() < ALIGN_TARGET_SECONDS)
                        .map(|(_, v)| (v.0, v.1))
                        .collect()
                })
            })
            .unwrap_or_default();
        let here = enemy_arc(sx, sy, &enemy_pos);
        let under = |x: f32, y: f32| enemy_pos.iter().any(|e| y > e.1 && (x - e.0).abs() < ALIGN_UNDER_X);
        let near = |x: f32, y: f32| enemy_pos.iter().map(|e| (x - e.0).hypot(y - e.1)).fold(f32::INFINITY, f32::min);
        let crowded = |x: f32, y: f32| {
            friends.iter().any(|f| (x - f.1).hypot(y - f.2) < ALIGN_FRIEND_GAP)
                || others.iter().any(|o| (x - o.0).hypot(y - o.1) < ALIGN_FRIEND_GAP)
        };
        // v1.38.81: of two points as good, the one on the least armoured side of its target (weakside.rs)
        let target = read::<usize>(creature + OFF_TARGET);
        let aim = ctx.enemy_ships.iter().zip(&enemy_pos).find(|(&e, _)| e == target).map(|(&e, &p)| (p, foes::info(e, now_al).sides));
        let mut best: Option<(f32, f32, f32, f32)> = None; // (x, y, arc, score)
        let lim = ARENA_X - WALL_GUARD_MIN;
        let steps_x = (2.0 * lim / ALIGN_GRID) as i32;
        let steps_y = ((ALIGN_LOW - HIGH_GUARD_Y) / ALIGN_GRID) as i32;
        for i in 0..=steps_x {
            for j in 0..=steps_y {
                let (cx, cy) = (-lim + i as f32 * ALIGN_GRID, HIGH_GUARD_Y + j as f32 * ALIGN_GRID);
                let d = (cx - sx).hypot(cy - sy);
                if d > ALIGN_RANGE || near(cx, cy) < CLOSE_DISTANCE || under(cx, cy) || crowded(cx, cy) {
                    continue;
                }
                let arc = enemy_arc(cx, cy, &enemy_pos);
                let armour = aim.map_or(0.0, |(p, sides)| weakside::armour_toward(&sides, (cx, cy), p));
                let score = arc + d / ALIGN_COST + if armour.is_finite() { armour * ALIGN_ARMOUR } else { 0.0 };
                if best.map_or(true, |b| score < b.3) {
                    best = Some((cx, cy, arc, score));
                }
            }
        }
        if let Some((tx, ty, arc, _)) = best {
            let gain = here - arc;
            if gain.is_finite() && gain >= ALIGN_MIN_GAIN && (tx - sx).hypot(ty - sy) > ALIGN_GRID {
                align_target = Some((tx, ty, gain));
                if let Ok(mut g) = ALIGN_TARGETS.try_lock() {
                    let m = g.get_or_insert_with(HashMap::new);
                    if m.len() > 64 {
                        m.retain(|_, v| (now_al - v.2).abs() < 30.0);
                    }
                    m.insert(creature, (tx, ty, now_al));
                }
            }
        }
    }
    ctx.friends = friends;
    ctx.enemy_pos = enemy_pos;
    ctx.align_target = align_target;
}

pub(super) unsafe fn rule_away(ctx: &mut Steer) {
    let leaving = ctx.leaving;
    let sx = ctx.sx;
    let sy = ctx.sy;
    let mut aimers = std::mem::take(&mut ctx.aimers);
    let pf_vy = ctx.pf_vy;
    let ly = ctx.ly;
    let ox = ctx.ox_2;
    let oy = ctx.oy_2;
    let mut under_target = ctx.under_target;
    let mut px = ctx.px;
    let mut py = ctx.py;
    // 44. v1.13.3, AWAY (see AWAY_AIM_DISTANCE): off every enemy aiming at the ally within AWAY_AIM_DISTANCE.
    let (mut awx, mut awy) = (0.0f32, 0.0f32);
    if !leaving && under_target.is_none() {
        for &(ox, oy, _, _) in &aimers {
            let (dx, dy) = (sx - ox, sy - oy);
            let d = dx.hypot(dy);
            if d.is_finite() && d > 1.0 && d < AWAY_AIM_DISTANCE {
                let k = (1.0 - d / AWAY_AIM_DISTANCE) * AWAY_AIM_WEIGHT;
                awx += dx / d * k;
                awy += dy / d * k;
            }
        }
        if awy > 0.0 && down_blocked(sy, pf_vy) {
            awy = 0.0;
        }
        px += awx;
        py += awy;
    }
    let mut along_tag = "-";
    let anti_bad = |x: f32, y: f32| {
        (x > 0.3 && sx > ARENA_X - DODGE_WALL_MIN)
            || (x < -0.3 && sx < -ARENA_X + DODGE_WALL_MIN)
            || (y > 0.3 && down_blocked(sy, pf_vy))
            || (y < -0.3 && ly < DODGE_HIGH_Y)
    };
    ctx.aimers = aimers;
    ctx.under_target = under_target;
    ctx.px = px;
    ctx.py = py;
    ctx.awx = awx;
    ctx.awy = awy;
    ctx.along_tag = along_tag;
}

pub(super) unsafe fn rule_align(ctx: &mut Steer) {
    let sx = ctx.sx;
    let sy = ctx.sy;
    let mut missiles_on_us = ctx.missiles_on_us;
    let mut brake_vec = ctx.brake_vec;
    let mut swerving = ctx.swerving;
    let mut under_target = ctx.under_target;
    let mut px = ctx.px;
    let mut py = ctx.py;
    let mut align_target = ctx.align_target;
    let anti = std::mem::take(&mut ctx.anti);
    // 43. v1.13.2, ALIGN (see ALIGN_WEIGHT): no shot coming, move to where the enemies all fire from one side (point
    // from 43a.).
    let (mut alx, mut aly) = (0.0f32, 0.0f32);
    if anti.is_none() && missiles_on_us == 0 && under_target.is_none() {
        if let Some((tx, ty, gain)) = align_target {
            let d = (tx - sx).hypot(ty - sy).max(1.0);
            let w = ALIGN_WEIGHT * (gain / ALIGN_FULL_GAIN).min(1.0);
            alx = (tx - sx) / d * w;
            aly = (ty - sy) / d * w;
            px += alx;
            py += aly;
        }
    }
    // v0.90: a swerve takes the course, as the player's input does (the other pushes would bend the heading it was
    // checked for)
    if swerving {
        let b = brake_vec.0.hypot(brake_vec.1);
        if b > 1.0e-3 {
            let mag = px.hypot(py).max(SWERVE_PUSH);
            px = brake_vec.0 / b * mag;
            py = brake_vec.1 / b * mag;
        }
    }
    ctx.missiles_on_us = missiles_on_us;
    ctx.brake_vec = brake_vec;
    ctx.swerving = swerving;
    ctx.under_target = under_target;
    ctx.px = px;
    ctx.py = py;
    ctx.align_target = align_target;
    ctx.anti = anti;
    ctx.alx = alx;
    ctx.aly = aly;
}

pub(super) unsafe fn rule_strike(ctx: &mut Steer) {
    let creature = ctx.creature;
    let profile_id = ctx.profile;
    let leaving = ctx.leaving;
    let sy = ctx.sy;
    let sx = ctx.sx;
    let hp = ctx.hp;
    let mut aimed_at = ctx.aimed_at;
    let mut aimers = std::mem::take(&mut ctx.aimers);
    let mut shots = std::mem::take(&mut ctx.shots);
    let mut enemy_pos = std::mem::take(&mut ctx.enemy_pos);
    let mut enemy_ships = std::mem::take(&mut ctx.enemy_ships);
    let mut missiles_on_us = ctx.missiles_on_us;
    let dodges = ctx.dodges;
    let now_clock = ctx.now_clock;
    let ox = ctx.ox_2;
    let oy = ctx.oy_2;
    let mut ctrace = std::mem::take(&mut ctx.ctrace);
    let mut ex = ctx.ex_2;
    let mut ey = ctx.ey_2;
    let mut ny = ctx.ny;
    let mut nx = ctx.nx;
    let shot_due = ctx.shot_due;
    // 49. v1.17.0, STRIKE (see STRIKE_RANGE); v1.26.0: straight at the nearest enemy while its guns look elsewhere
    // (see STRIKE_START_DEG).
    let mut strike_on = false;
    {
        let mut target: Option<(usize, f32, f32, f32, f32)> = None;
        let shot_due = shots.iter().any(|sh| sh.tau.is_finite() && sh.tau < STRIKE_SHOT_SECONDS);
        let now_s = now_clock as f64;
        let current = STRIKES
            .try_lock()
            .ok()
            .and_then(|mut g| {
                let m = g.get_or_insert_with(HashMap::new);
                let c = m.get(&creature).copied();
                // v1.26.1: a strike left over from an earlier battle (ship address reused) or a pause: forget it
                if let Some(c) = c {
                    if !(now_s >= c.4 && now_s - c.4 <= STRIKE_STALE_SECONDS) {
                        m.remove(&creature);
                        return None;
                    }
                }
                c
            });
        // first failed condition (STRIKE_WHY slots)
        let mut why: usize = if leaving {
            0
        } else if !dodges {
            1
        } else if !sheet(profile_id).goes_close || ctx.brawl.is_some() {
            STRIKE_WHY_PROFILE
        } else if missiles_on_us > 0 {
            2
        } else if shot_due {
            3
        } else if ctx.volley_in.is_some() || ctx.volley.is_some() {
            STRIKE_WHY_UNDER_FIRE
        } else {
            4
        };
        let mut near_d = f32::NAN;
        if why == 4 && sx.is_finite() && sy.is_finite() {
            let near = enemy_pos
                .iter()
                .zip(&enemy_ships)
                .map(|(&(ex, ey), &e)| ((ex - sx).hypot(ey - sy), ex, ey, e))
                .filter(|n| n.0.is_finite())
                .min_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
            if let Some((d, ex, ey, e)) = near {
                near_d = d;
                why = if d >= STRIKE_RANGE {
                    5
                } else if d <= STRIKE_STOP {
                    6
                } else if ctx.heavy_hold || ctx.slow_hold > 0.0 || ctx.heavy_pos.iter().any(|h| (h.0 - ex).hypot(h.1 - ey) < HEAVY_DISTANCE) {
                    // v1.38.20: never at a 180 mm enemy, nor at one standing next to it; v1.38.43: never for a slow ally
                    STRIKE_WHY_HEAVY
                } else if if current.map(|c| c.0) == Some(e) {
                    // v1.26.1: during a strike only a close aimer (not the struck enemy) ends it
                    aimers.iter().any(|&(ox, oy, _, _)| {
                        !((ox - ex).abs() < 1.0 && (oy - ey).abs() < 1.0) && (ox - sx).hypot(oy - sy) < STRIKE_AIMER_NEAR
                    })
                } else {
                    aimed_at > 0
                } {
                    7
                } else {
                    let tgt: usize = read(e + OFF_TARGET);
                    let targets_us = tgt == creature || (plausible(tgt) && read::<usize>(tgt + OFF_NODE_OWNER) == creature);
                    let (ax_, ay_) = (read::<f32>(e + OFF_AI_AIM), read::<f32>(e + OFF_AI_AIM + 4));
                    let alen = ax_.hypot(ay_);
                    // angle between its aim and the line from it to this ship (unknown aim = close)
                    let off_deg = if read::<u8>(e + OFF_AI_FLAG) != 0 && alen.is_finite() && alen > 0.1 && d > 1.0 {
                        (((sx - ex) * ax_ + (sy - ey) * ay_) / (d * alen)).clamp(-1.0, 1.0).acos().to_degrees()
                    } else {
                        0.0
                    };
                    let striking = current.map(|c| c.0) == Some(e);
                    let need = if striking { STRIKE_END_DEG } else { STRIKE_START_DEG };
                    if targets_us {
                        8
                    } else if !(off_deg >= need) {
                        9
                    } else {
                        target = Some((e, ex, ey, d, off_deg));
                        10
                    }
                };
            }
        }
        if DEBUG_LOG.load(Ordering::Relaxed) {
            if let Ok(mut w) = STRIKE_WHY.try_lock() {
                w.1[why] += 1;
                let now = now_clock as f64;
                if !(now - w.0).is_finite() || now < w.0 {
                    w.0 = now;
                } else if now - w.0 >= STRIKE_WHY_SECONDS {
                    let c = w.1;
                    let parts: Vec<String> = STRIKE_WHY_NAMES.iter().zip(c.iter()).map(|(n, v)| format!("{n} {v}")).collect();
                    log::info!("hf_elite_pilots: STRIKEWHY {:.0} s | {}", now - w.0, parts.join(" | "));
                    *w = (now, [0; 14]);
                }
            }
        }
        if let Ok(mut g) = STRIKES.try_lock() {
            let m = g.get_or_insert_with(HashMap::new);
            let debug = DEBUG_LOG.load(Ordering::Relaxed);
            let hp = health(creature);
            let now = now_clock as f64;
            // end line for the strike that stops or changes enemy now
            if let Some((pe, t0, d0, h0, _)) = current {
                if target.map(|t| t.0) != Some(pe) {
                    m.remove(&creature);
                    if debug {
                        let reason = if target.is_some() { "other enemy" } else { STRIKE_WHY_NAMES[why] };
                        log::info!(
                            "hf_elite_pilots: STRIKE end {creature:#x} -> {pe:#x} | {reason} | after {:.1} s | distance {d0:.0} -> {near_d:.0} | health {:.0} -> {:.0} %",
                            now - t0, h0 * 100.0, hp * 100.0
                        );
                    }
                }
            }
            if let Some((e, ex, ey, d, off_deg)) = target {
                if m.len() > 64 && !m.contains_key(&creature) {
                    m.clear();
                }
                if let Some(c) = m.get_mut(&creature) {
                    c.4 = now;
                } else {
                    m.insert(creature, (e, now, d, hp, now));
                    if debug {
                        log::info!("hf_elite_pilots: STRIKE start {creature:#x} -> {e:#x} | at {d:.0} u | its aim {off_deg:.0} deg off us | health {:.0} %", hp * 100.0);
                    }
                }
                let n = nx.hypot(ny);
                let n = if n.is_finite() && n > 1.0e-3 { n } else { 1.0 };
                nx = (ex - sx) / d * n;
                ny = (ey - sy) / d * n;
                strike_on = true;
            }
        }
    }
    ctrace.push(("strike", nx, ny));
    ctx.aimed_at = aimed_at;
    ctx.aimers = aimers;
    ctx.shots = shots;
    ctx.enemy_pos = enemy_pos;
    ctx.enemy_ships = enemy_ships;
    ctx.missiles_on_us = missiles_on_us;
    ctx.ctrace = ctrace;
    ctx.ex_2 = ex;
    ctx.ey_2 = ey;
    ctx.ny = ny;
    ctx.nx = nx;
    ctx.strike_on = strike_on;
}

pub(super) unsafe fn rule_isolated(ctx: &mut Steer) {
    let creature = ctx.creature;
    let leaving = ctx.leaving;
    let sy = ctx.sy;
    let sx = ctx.sx;
    let mut aimed_at = ctx.aimed_at;
    let mut shots = std::mem::take(&mut ctx.shots);
    let dodge_range = ctx.dodge_range;
    let dodge_tolerance = ctx.dodge_tolerance;
    let mut enemy_pos = std::mem::take(&mut ctx.enemy_pos);
    let mut enemy_ships = std::mem::take(&mut ctx.enemy_ships);
    let mut missiles_on_us = ctx.missiles_on_us;
    let dodges = ctx.dodges;
    let gx = ctx.gx_2;
    let gy = ctx.gy_2;
    let mut under_target = ctx.under_target;
    let mut ctrace = std::mem::take(&mut ctx.ctrace);
    let mut ex = ctx.ex_2;
    let mut ey = ctx.ey_2;
    let mut ny = ctx.ny;
    let mut nx = ctx.nx;
    let mut strike_on = ctx.strike_on;
    // 50. v1.17.2, ISOLATED: idle, toward an enemy; v1.30.0: the one with the least exposed path (see ISOLATED_SAMPLES).
    let mut isolated_on = false;
    {
        let now_i = read::<f64>(CLOCK);
        // (enemy, x, y, distance, exposure)
        let mut cands: Vec<(usize, f32, f32, f32, f32)> = Vec::new();
        if !leaving && dodges && !strike_on && !ctx.press && !ctx.refilling && !ctx.rearm && ctx.decoy.is_none() && ctx.volley.is_none() && ctx.volley_in.is_none() && !ctx.heavy_hold && aimed_at == 0 && missiles_on_us == 0 && shots.is_empty()
            && under_target.is_none() && sx.is_finite() && sy.is_finite() && sheet(ctx.profile).goes_close
        {
            // the armed enemy guns and their aim lines (position, unit aim)
            let mut guns: Vec<(f32, f32, f32, f32)> = Vec::new();
            for &g in &enemy_ships {
                if !live_ship(g) || read::<u8>(g + OFF_AI_FLAG) == 0 || disarmed(g) {
                    continue;
                }
                let (gx, gy) = (read::<f32>(g + OFF_POS_X), read::<f32>(g + OFF_POS_Y));
                let (ax_, ay_) = (read::<f32>(g + OFF_AI_AIM), read::<f32>(g + OFF_AI_AIM + 4));
                let len = ax_.hypot(ay_);
                if gx.is_finite() && gy.is_finite() && len.is_finite() && len > 0.1 && guns.len() < 32 {
                    guns.push((gx, gy, ax_ / len, ay_ / len));
                }
            }
            for (&(ex, ey), &e) in enemy_pos.iter().zip(&enemy_ships) {
                let d = (ex - sx).hypot(ey - sy);
                if !(d.is_finite() && d > ISOLATED_STOP) || cands.len() >= 16 {
                    continue;
                }
                // v1.38.50: a light ally goes neither to a 180 mm enemy nor past one
                if ctx.heavy_light && heavy::way_too_close(&ctx.heavies, (sx, sy), (ex, ey), ISOLATED_STOP) {
                    continue;
                }
                let mut exposure = 0.0f32;
                for &(gx, gy, ux, uy) in &guns {
                    let hit = (0..=ISOLATED_SAMPLES).any(|k| {
                        let f = k as f32 / ISOLATED_SAMPLES as f32;
                        let (qx, qy) = (sx + (ex - sx) * f - gx, sy + (ey - sy) * f - gy);
                        let along = qx * ux + qy * uy;
                        along > 0.0 && along < dodge_range && (qx * uy - qy * ux).abs() < dodge_tolerance
                    });
                    if hit {
                        exposure += 1.0;
                    }
                }
                let (dx_, dy_) = ((ex - sx) / d, (ey - sy) / d);
                let along_side = (sx.abs() > EDGE_X || ex.abs() > EDGE_X) && dy_.abs() > 0.7;
                let along_ground = sy > GROUND_FLOOR_Y - EDGE_DEPTH && ey > GROUND_FLOOR_Y - EDGE_DEPTH && dx_.abs() > 0.7;
                if along_side || along_ground {
                    exposure += ISOLATED_EDGE_COST;
                }
                cands.push((e, ex, ey, d, exposure));
            }
        }
        let best = cands
            .iter()
            .copied()
            .min_by(|a, b| (a.4, a.3).partial_cmp(&(b.4, b.3)).unwrap_or(std::cmp::Ordering::Equal));
        if let Ok(mut g) = ISOLATED.try_lock() {
            let m = g.get_or_insert_with(HashMap::new);
            // the current target is kept a while, then while its path stays nearly as good
            let kept = m.get(&creature).copied().and_then(|(e0, since)| {
                cands.iter().copied().find(|c| c.0 == e0).filter(|c| {
                    now_i >= since && (now_i - since < ISOLATED_HOLD_SECONDS || best.map_or(true, |b| c.4 <= b.4 + ISOLATED_SWITCH_MARGIN))
                }).map(|c| (c, since))
            });
            let chosen = kept.or_else(|| best.map(|b| (b, now_i)));
            match chosen {
                Some(((e, ex, ey, d, exposure), since)) => {
                    if m.len() > 64 && !m.contains_key(&creature) {
                        m.clear();
                    }
                    let fresh = m.get(&creature).map(|v| v.0) != Some(e);
                    m.insert(creature, (e, since));
                    if fresh && DEBUG_LOG.load(Ordering::Relaxed) {
                        let others: String = cands
                            .iter()
                            .map(|c| format!(" {:#x} {:.1} at {:.0} u,", c.0, c.4, c.3))
                            .collect();
                        log::info!("hf_elite_pilots: ISOLATED {creature:#x} -> {e:#x} | path exposure {exposure:.1} | at {d:.0} u | candidates{others}");
                    }
                    let n = nx.hypot(ny);
                    let n = if n.is_finite() && n > 1.0e-3 { n } else { 1.0 };
                    nx = (ex - sx) / d * n;
                    ny = (ey - sy) / d * n;
                    isolated_on = true;
                }
                None => {
                    m.remove(&creature);
                }
            }
        }
    }
    ctrace.push(("isolated", nx, ny));
    ctx.aimed_at = aimed_at;
    ctx.shots = shots;
    ctx.enemy_pos = enemy_pos;
    ctx.enemy_ships = enemy_ships;
    ctx.missiles_on_us = missiles_on_us;
    ctx.under_target = under_target;
    ctx.ctrace = ctrace;
    ctx.ex_2 = ex;
    ctx.ey_2 = ey;
    ctx.ny = ny;
    ctx.nx = nx;
    ctx.strike_on = strike_on;
    ctx.isolated_on = isolated_on;
}

/// A burst whose aim passes this far from the ship (u, and share of the distance) is not for it.
const ELSEWHERE: f32 = 120.0;
const ELSEWHERE_SHARE: f32 = 0.45;

fn burst_elsewhere(along: f32, across: f32) -> bool {
    across.abs() > ELSEWHERE.max(ELSEWHERE_SHARE * along)
}

pub(super) unsafe fn rule_target(ctx: &mut Steer) {
    let creature = ctx.creature;
    let leaving = ctx.leaving;
    let sx = ctx.sx;
    let sy = ctx.sy;
    let mut enemy_ships = std::mem::take(&mut ctx.enemy_ships);
    let mut ctrace = std::mem::take(&mut ctx.ctrace);
    let mut ny = ctx.ny;
    let mut nx = ctx.nx;
    // 52. v1.22.0 (target.rs, Stereosourcil: "il faut que l'allié cible l'ennemi le plus proche"): target = nearest enemy
    // v1.38.22: a ship with 180 mm guns has its own choice (biggun.rs)
    if let Some((e, _, _)) = ctx.brawl {
        // v1.38.88: a brawler's own choice (brawl.rs)
        if target::aim_at(creature, e) && DEBUG_LOG.load(Ordering::Relaxed) {
            log::info!("hf_elite_pilots: TARGET {creature:#x} t {:.2}: brawler, enemy {e:#x}", read::<f64>(CLOCK));
        }
    } else if !leaving && allied_ai(creature) && !biggun::chooses(creature) && !bombers::chooses(creature) {
        if let Some(line) = target::choose(creature, sx, sy, &enemy_ships, read::<f64>(CLOCK), false) {
            if DEBUG_LOG.load(Ordering::Relaxed) {
                log::info!("hf_elite_pilots: {line}");
            }
        }
    }
    ctrace.push(("target", nx, ny));
    ctx.enemy_ships = enemy_ships;
    ctx.ctrace = ctrace;
    ctx.ny = ny;
    ctx.nx = nx;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_burst_for_someone_else() {
        // 01/01 20:39 log, t 389.6 to 390.9: 57 mm shells, 300 u away, 150 to 180 u beside the ally
        assert!(burst_elsewhere(324.0, -180.0) && burst_elsewhere(299.0, -147.0) && burst_elsewhere(318.0, 160.0));
        // close to the hull, or far away where the aim still moves
        assert!(!burst_elsewhere(300.0, 60.0) && !burst_elsewhere(900.0, 240.0));
    }
}
