//! BRAWL (v1.38.88, Stereosourcil, 01/01: "je propose un nouveau behavior, bagarreur. Ce dernier cherche à se coller aux
//! ennemis ayant un calibre inférieur ou égal pour les éliminer"), for the profile `brawls`:
//! - its target: the nearest enemy whose biggest working gun is no bigger than its own biggest working gun, unless a
//!   bigger enemy stands within DANGER of it or of the way there. Kept until it is eliminated once in contact;
//! - it closes in to STOP (more for big hulls) and stays there while it reloads, going round toward the least armoured side;
//! - in contact the 37 / 57 mm are not dodged. Missiles and shells of 100 mm and more always are, by the usual rules;
//! - without such a target, falling back (parts lost), burning or leaving: a Standard ship.
//! - v1.38.89, ELIMINATION ("quand sa cible est assez proche, qu'il a le temps de s'aligner avec un point faible [...] il
//!   s'y colle pour le frapper fort"): see `Strike`.
//! No boost, no sprint. It goes through ctx.decoy, so the rules that keep a ship away leave its target out.

use super::*;

/// Distance held to the target, centre to centre (u): at least STOP, HULL_GAP between the hulls, STOP_MAX at most.
const STOP: f32 = 250.0;
const HULL_GAP: f32 = 80.0;
const STOP_MAX: f32 = 400.0;
/// In contact from this distance, until that one (u).
const CONTACT: f32 = 600.0;
const CONTACT_END: f32 = 900.0;
/// No bigger enemy within this of the target or of the way to it (u): to choose it, and once chosen.
const DANGER: f32 = 450.0;
const DANGER_ON: f32 = 400.0;
/// Before the contact another target must be nearer by this (u).
const SWITCH: f32 = 200.0;
/// Enemies without a working gun come after the others (u).
const UNARMED_LAST: f32 = 10000.0;
/// The biggest key that is not dodged in contact: 57 mm.
const SMALL_KEY: i32 = 10;
/// It brakes for the place where it will be this long after (s), and circles once within RING of its distance (u).
const COAST: f32 = 1.0;
const RING: f32 = 150.0;
/// Full correction of the distance at this error (u); the part of the course going round.
const RAMP: f32 = 100.0;
const ROUND: f32 = 0.7;
/// The next place on the circle is looked at this far ahead (u); walls.
const LOOK: f32 = 200.0;
const WALL_GAP: f32 = 200.0;
/// Another ship this near in front: the other rules steer (u).
const BUMP: f32 = 200.0;
/// A side must have this much less armour to go round to it; a side all in armour is as bad as a way longer by this (u).
const GAIN: f32 = 0.2;
const ARMOUR_COST: f32 = 1000.0;
const FORGET: f64 = 5.0;

/// ELIMINATION. v1.38.90 (Stereosourcil, 01/01, 15:31 log: 25 starts, none got there, the longest 3.7 s: "j'attends une
/// aggressivité bien supérieure pour les bagarreurs"): from CONTACT, whatever its magazines, it goes round to the least
/// armoured side (foes.rs `sides`; those over WEAK last), sticks there at STRIKE_STOP, follows the target and fires at the
/// full rate (firecontrol.rs) until the target is dead. A dodge only interrupts it.
const WEAK: f32 = 0.5;
const ARMOURED: f32 = 2000.0;
const STRIKE_STOP: f32 = 150.0;
const STRIKE_GAP: f32 = 50.0;
const STRIKE_STOP_MAX: f32 = 300.0;
/// v1.38.91 (Stereosourcil: "des esquives agressives, qui ne permettront pas de l'éloigner trop loin de la cible"; 11
/// dodges of two logs: 447 to 524 u on average, up to 1205; the shell dodges, not the missile ones): against shells the
/// side round the target when both are equal (anticipate.rs `round`), the course turned toward the target, by LEAN at
/// most from LEAN_FROM to LEAN_FULL (u), never nearer than LEAN_STOP to it, and back as soon as the shells have passed.
pub(super) const LEAN_FROM: f32 = 300.0;
const LEAN_FULL: f32 = 400.0;
const LEAN: f32 = 30.0;
const LEAN_STOP: f32 = 60.0;
/// A missile dodge may pass this close to the target (u).
pub(super) const PASS_CLEAR: f32 = 200.0;
/// Nearer than this to its place, a side is as good as the other (u).
const AT_PLACE: f32 = 60.0;
/// Nearer than this to the axis of the side (cosine, 30 degrees) it closes in; full rate within this much more than its
/// place (u).
const ALIGNED: f32 = 0.866;
const HIT_RANGE: f32 = 120.0;
/// Guns loaded and no round fired for so long once there (its own hull in the way?): not that side for SHUN (s).
const NO_SHOT: f64 = 4.0;
const SHUN: f64 = 10.0;
/// Speed on the way in and round the target (u/s), braking before the place (u/s2). No boost: sprint.rs `cruise`.
const SPEED: f32 = 130.0;
const ROUND_SPEED: f32 = 110.0;
const BRAKE: f32 = 25.0;
/// A locked missile further than this (s) does not interrupt it: the way across it starts at 3 s (MBEAM).
const MISSILE_SOON: f32 = 3.5;
/// The place is held as by a spring: 1/s2 and 1/s, at most this acceleration (u/s2).
const SPRING: f32 = 1.4;
const DAMP: f32 = 2.2;
const HOLD_ACCEL: f32 = 60.0;
/// No other ship this near the place (u).
const PLACE_GAP: f32 = 200.0;

#[derive(Clone, Copy)]
struct Strike {
    since: f64,
    side: usize,
    /// Near enough to fire at the full rate; since when loaded guns fire nothing, and the rounds loaded then.
    there: bool,
    shot: f64,
    rounds: f32,
    /// A side it cannot fire from, until then.
    shun: Option<(usize, f64)>,
}

#[derive(Clone, Copy)]
struct Role {
    seen: f64,
    /// 0 = none
    enemy: usize,
    contact: bool,
    since: f64,
    strike: Option<Strike>,
}

static ROLES: Mutex<Option<HashMap<usize, Role>>> = Mutex::new(None);

#[derive(Clone, Copy)]
struct Foe {
    ship: usize,
    at: (f32, f32),
    /// biggest working gun (calibre key), 0 = none
    key: i32,
    burning: bool,
}

/// The ship has a target of its own here (biggun.rs leaves the choice to this rule).
pub(crate) unsafe fn picks(ship: usize) -> bool {
    let now = read::<f64>(CLOCK);
    let Ok(g) = ROLES.try_lock() else { return false };
    g.as_ref().and_then(|m| m.get(&ship)).is_some_and(|r| r.enemy != 0 && now >= r.seen && now - r.seen < 0.5)
}

/// The ship is right at its target and fires at the full rate.
pub(crate) unsafe fn hits(ship: usize) -> bool {
    let now = read::<f64>(CLOCK);
    let Ok(g) = ROLES.try_lock() else { return false };
    g.as_ref().and_then(|m| m.get(&ship)).is_some_and(|r| r.strike.is_some_and(|s| s.there) && now >= r.seen && now - r.seen < 0.2)
}

/// The biggest working gun of `ship` (calibre key), 0 = none.
unsafe fn biggest(ship: usize) -> i32 {
    let best = std::cell::Cell::new(0);
    any_gun(ship, &|_, k| {
        best.set(best.get().max(k));
        false
    });
    best.get()
}

fn apart(a: (f32, f32), b: (f32, f32)) -> f32 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

/// `big` stands within `gap` of the target `e`, or the way from `s` to it gets closer than that.
fn guarded(s: (f32, f32), e: (f32, f32), big: (f32, f32), gap: f32) -> bool {
    let (dx, dy) = (e.0 - s.0, e.1 - s.1);
    let t = (((big.0 - s.0) * dx + (big.1 - s.1) * dy) / (dx * dx + dy * dy).max(1.0)).clamp(0.0, 1.0);
    apart(e, big) < gap || (t > 0.0 && apart((s.0 + dx * t, s.1 + dy * t), big) < gap)
}

/// The target among `foes` for a ship at `s` whose biggest gun is `own`; `current` the one before (0 = none).
fn choose(s: (f32, f32), own: i32, foes: &[Foe], current: usize, contact: bool) -> Option<Foe> {
    // v1.38.94: a burning enemy goes before those with 37 mm guns only or none (see target.rs `candidates`)
    let harmless = |f: &Foe| f.key <= crate::foes::LIGHT_KEY;
    let all_burn = foes.iter().all(|f| f.burning || harmless(f));
    let ok = |f: &&Foe| {
        let gap = if f.ship == current { DANGER_ON } else { DANGER };
        f.key <= own && (!f.burning || all_burn || f.ship == current) && apart(s, f.at).is_finite() && !foes.iter().any(|o| o.key > own && guarded(s, f.at, o.at, gap))
    };
    let score = |f: &Foe| {
        if f.ship == current && contact {
            return f32::NEG_INFINITY;
        }
        apart(s, f.at) + if f.key == 0 { UNARMED_LAST } else { 0.0 } + if all_burn && harmless(f) { UNARMED_LAST } else { 0.0 } - if f.ship == current { SWITCH } else { 0.0 }
    };
    foes.iter().filter(ok).min_by(|a, b| score(a).total_cmp(&score(b))).copied()
}

fn in_contact(was: bool, d: f32) -> bool {
    d < if was { CONTACT_END } else { CONTACT }
}

/// Before rule_aim_lines: ctx.brawl (target, place), ctx.brawl_stop, ctx.brawl_contact, ctx.brawl_small (the enemies
/// whose fire is not dodged).
pub(super) unsafe fn rule_brawl_watch(ctx: &mut Steer) {
    ctx.brawl = None;
    ctx.brawl_contact = false;
    ctx.brawl_small.clear();
    if !sheet(ctx.profile).brawls {
        return;
    }
    let ship = ctx.creature;
    let now = read::<f64>(CLOCK);
    let s = (ctx.sx, ctx.sy);
    let own = biggest(ship);
    let why = if ctx.leaving {
        "leaving"
    } else if ctx.retreat {
        "falling back"
    } else if leave::fire(ship).0 {
        "burning"
    } else if own == 0 || bombers::chooses(ship) {
        "no gun"
    } else {
        ""
    };
    let mut foes: Vec<Foe> = Vec::new();
    if why.is_empty() {
        let (begin, end) = (read::<usize>(CREATURES_BEGIN), read::<usize>(CREATURES_END));
        if plausible(begin) && end > begin {
            for slot in (begin..end).step_by(0x18).take(MAX_CREATURES) {
                let e: usize = read(slot + 8);
                if live_ship(e) && read::<f32>(e + OFF_SIDE) < 0.0 && !target::prize(e) && foes.len() < 32 {
                    let at = (read::<f32>(e + OFF_POS_X), read::<f32>(e + OFF_POS_Y));
                    foes.push(Foe { ship: e, at, key: biggest(e), burning: target::burning(e) });
                }
            }
        }
    }
    let Ok(mut g) = ROLES.try_lock() else { return };
    let m = g.get_or_insert_with(HashMap::new);
    if m.len() > 64 {
        m.retain(|_, r| (now - r.seen).abs() < FORGET);
    }
    let new = Role { seen: now, enemy: 0, contact: false, since: now, strike: None };
    let r = m.entry(ship).or_insert(new);
    if !(now >= r.seen && now - r.seen < FORGET) {
        *r = new;
    }
    r.seen = now;
    let pick = choose(s, own, &foes, r.enemy, r.contact);
    let e = pick.map_or(0, |f| f.ship);
    if e != r.enemy {
        if let Some(t) = r.strike {
            strike_log(ship, now, "target left", &t, ctx.hp);
        }
        if DEBUG_LOG.load(Ordering::Relaxed) {
            if r.enemy != 0 {
                let gone = if !why.is_empty() {
                    why
                } else if !live_ship(r.enemy) {
                    "gone"
                } else if e != 0 {
                    "another one"
                } else {
                    "a bigger enemy too near"
                };
                log::info!("hf_elite_pilots: BRAWL end {ship:#x} t {now:.2} | {:#x}, {:.1} s | {gone} | {:.0} % parts", r.enemy, now - r.since, ctx.hp * 100.0);
            }
            if let Some(f) = pick {
                log::info!(
                    "hf_elite_pilots: BRAWL start {ship:#x} t {now:.2} | {e:#x} at {:.0} u, biggest gun {} against {own} | {:.0} % parts",
                    apart(s, f.at),
                    f.key,
                    ctx.hp * 100.0
                );
            }
        }
        *r = Role { enemy: e, ..new };
    }
    let Some(f) = pick else { return };
    let was = r.contact;
    r.contact = in_contact(was, apart(s, f.at));
    if r.contact != was && DEBUG_LOG.load(Ordering::Relaxed) {
        log::info!("hf_elite_pilots: BRAWL contact {} {ship:#x} t {now:.2} | {e:#x} at {:.0} u | {:.0} % parts", r.contact, apart(s, f.at), ctx.hp * 100.0);
    }
    let hull = read::<f32>(e + OFF_RADIUS).clamp(0.0, 600.0);
    ctx.brawl = Some((e, f.at.0, f.at.1));
    ctx.brawl_stop = if r.strike.is_some() { strike_stop(ctx.radius, hull) } else { stop_at(ctx.radius, hull) };
    ctx.brawl_contact = r.contact;
    if r.contact {
        ctx.brawl_small.extend(foes.iter().filter(|f| f.key <= SMALL_KEY).map(|f| f.ship));
    }
}

fn stop_at(own: f32, other: f32) -> f32 {
    let hulls = own + other + HULL_GAP;
    if hulls.is_finite() { hulls.clamp(STOP, STOP_MAX) } else { STOP }
}

/// The distance of an ELIMINATION.
fn strike_stop(own: f32, other: f32) -> f32 {
    let hulls = own + other + STRIKE_GAP;
    if hulls.is_finite() { hulls.clamp(STRIKE_STOP, STRIKE_STOP_MAX) } else { STRIKE_STOP_MAX }
}

/// The side to strike from, a weak one if there is any, and the way round to it (+1 as in `way_round`, 0 = already there). `pass`: a side it can
/// go by, `place`: one it can stay at.
fn strike_side(here: usize, sides: &[f32; 8], before: Option<usize>, pass: impl Fn(usize) -> bool, place: impl Fn(usize) -> bool) -> Option<(usize, f32)> {
    let mut best: Option<(f32, usize, f32)> = None;
    for sign in [1i32, -1] {
        for step in 0..=4 {
            let i = (here as i32 + sign * step).rem_euclid(8) as usize;
            if step > 0 && !pass(i) {
                break;
            }
            let kept = before == Some(i);
            let armoured = sides[i] > if kept { WEAK + 0.1 } else { WEAK };
            let cost = sides[i] * ARMOUR_COST + step as f32 * std::f32::consts::FRAC_PI_4 * STOP + if armoured { ARMOURED } else { 0.0 } - if kept { SWITCH } else { 0.0 };
            if place(i) && best.is_none_or(|b| cost < b.0) {
                best = Some((cost, i, if step == 0 { 0.0 } else { sign as f32 }));
            }
        }
    }
    best.map(|b| (b.1, b.2))
}

/// Speed on the way in, `left` u before the place.
fn speed_in(left: f32) -> f32 {
    (2.0 * BRAKE * left.max(0.0)).sqrt().min(SPEED)
}

/// The unit course and the speed that bring the ship to a place `to` away from it and keep it there, `rel` = the target's
/// velocity less its own, `v` its own (the governor accelerates it by (course x speed - v) x ratio / 10, see glide.rs).
fn hold(to: (f32, f32), rel: (f32, f32), v: (f32, f32), ratio: f32) -> Option<(f32, f32, f32)> {
    let (ax, ay) = (to.0 * SPRING + rel.0 * DAMP, to.1 * SPRING + rel.1 * DAMP);
    let k = (HOLD_ACCEL / ax.hypot(ay).max(1.0e-3)).min(1.0) * 10.0 / ratio;
    let (wx, wy) = (v.0 + ax * k, v.1 + ay * k);
    let w = wx.hypot(wy);
    (w.is_finite() && w > 1.0e-2).then(|| (wx / w, wy / w, w))
}

unsafe fn strike_log(ship: usize, now: f64, why: &str, t: &Strike, hp: f32) {
    if DEBUG_LOG.load(Ordering::Relaxed) {
        log::info!("hf_elite_pilots: ELIMINATION end {ship:#x} t {now:.2} | {why}, {:.1} s, {} | {:.0} % parts", now - t.since, if t.there { "at it" } else { "away" }, hp * 100.0);
    }
}

/// Dodging: the ELIMINATION goes on after it.
unsafe fn strike_wait(ship: usize, now: f64, near: bool) {
    let Ok(mut g) = ROLES.try_lock() else { return };
    if let Some(t) = g.as_mut().and_then(|m| m.get_mut(&ship)).and_then(|r| r.strike.as_mut()) {
        t.there = near;
        t.shot = now;
    }
}

/// The ELIMINATION of this tick, begun, going on or ended: (side, way round, distance).
unsafe fn strike_plan(ctx: &Steer, now: f64, e: usize, at: (f32, f32), p: (f32, f32), d: f32) -> Option<(usize, f32, f32)> {
    let ship = ctx.creature;
    let stop = strike_stop(ctx.radius, read::<f32>(e + OFF_RADIUS).clamp(0.0, 600.0));
    let mut sides = foes::info(e, now).sides;
    if sides.iter().any(|s| !s.is_finite()) {
        sides = [0.0; 8];
    }
    let free = |i: usize, r: f32| {
        let q = (at.0 + foes::SIDES[i].0 * r, at.1 + foes::SIDES[i].1 * r);
        let others = ctx.enemy_ships.iter().zip(&ctx.enemy_pos).filter(|o| *o.0 != e).map(|o| *o.1);
        q.0.abs() < ARENA_X - WALL_GAP && q.1 < GROUND_FLOOR_Y && q.1 > CEILING_Y && !ctx.friends.iter().map(|f| (f.1, f.2)).chain(others).any(|o| apart(q, o) < PLACE_GAP)
    };
    let here = weakside::facing((ctx.sx, ctx.sy), at);
    let mut g = ROLES.try_lock().ok()?;
    let r = g.as_mut()?.get_mut(&ship).filter(|r| r.enemy == e)?;
    let shun = r.strike.and_then(|t| t.shun).filter(|s| now < s.1 && s.1 - now <= SHUN);
    let side = strike_side(here, &sides, r.strike.map(|t| t.side), |i| free(i, STOP.max(stop)), |i| free(i, stop) && shun.is_none_or(|s| s.0 != i));
    let (Some((i, way)), true) = (side, ctx.brawl_contact) else {
        if let Some(t) = r.strike.take() {
            strike_log(ship, now, if ctx.brawl_contact { "no way to a side" } else { "too far" }, &t, ctx.hp);
        }
        return None;
    };
    let guns = salvo(ship, biggest(ship));
    let debug = DEBUG_LOG.load(Ordering::Relaxed);
    let t = r.strike.get_or_insert_with(|| {
        if debug {
            log::info!(
                "hf_elite_pilots: ELIMINATION start {ship:#x} t {now:.2} | {e:#x} at {d:.0} u, side {i} ({:.0} % armour), now on {here} ({:.0} %) | {} guns ready, {:.0} rounds",
                sides[i] * 100.0,
                sides[here] * 100.0,
                guns.ready,
                guns.rounds
            );
        }
        Strike { since: now, side: i, there: false, shot: now, rounds: guns.rounds, shun: None }
    });
    t.side = i;
    let there = d < stop + HIT_RANGE;
    if there && !t.there && debug {
        log::info!("hf_elite_pilots: ELIMINATION there {ship:#x} t {now:.2} | {d:.0} u from {e:#x}, on side {here} for {i}, {:.1} s after the start | {:.0} rounds", now - t.since, guns.rounds);
    }
    if guns.rounds < t.rounds - 0.5 || guns.ready == 0 || !there || !t.there || here != i {
        t.shot = now;
    }
    (t.there, t.rounds) = (there, guns.rounds);
    if now - t.shot > NO_SHOT {
        (t.shun, t.shot) = (Some((i, now + SHUN)), now);
        if debug {
            log::info!("hf_elite_pilots: ELIMINATION side {i} dropped {ship:#x} t {now:.2} | {} guns ready and no shot for {NO_SHOT} s", guns.ready);
        }
    }
    Some((i, way, stop))
}

/// Which way round the enemy (+1 = from its right to below it) leads to a side with less armour; 0 = stay.
fn way_round(here: usize, sides: &[f32; 8], stop: f32, free: impl Fn((f32, f32)) -> bool) -> f32 {
    let mut best: Option<(f32, f32)> = None;
    for sign in [1i32, -1] {
        for step in 1..=4 {
            let i = (here as i32 + sign * step).rem_euclid(8) as usize;
            if !free(foes::SIDES[i]) {
                break;
            }
            let cost = sides[i] * ARMOUR_COST + step as f32 * std::f32::consts::FRAC_PI_4 * stop;
            if sides[i] < sides[here] - GAIN && best.is_none_or(|b| cost < b.0) {
                best = Some((cost, sign as f32));
            }
        }
    }
    best.map_or(0.0, |b| b.1)
}

/// The unit course at the contact: `p` the unit vector from the enemy to the ship, `over` how far outside its distance it
/// will be (u), `way` the way round.
fn ring((px, py): (f32, f32), over: f32, way: f32) -> (f32, f32) {
    let r = (over / RAMP).clamp(-1.0, 1.0);
    let (x, y) = (-px * r - py * way * ROUND, -py * r + px * way * ROUND);
    let n = x.hypot(y).max(1.0e-3);
    (x / n, y / n)
}

/// A brawler's unit vector to its place at its target (the side it strikes, else the target).
pub(super) unsafe fn to_place(ctx: &Steer) -> Option<(f32, f32)> {
    let (e, ex, ey) = ctx.brawl?;
    let side = ROLES.try_lock().ok().and_then(|g| g.as_ref()?.get(&ctx.creature).filter(|r| r.enemy == e)?.strike.map(|t| t.side));
    let (ux, uy) = side.map_or((0.0, 0.0), |i| foes::SIDES[i]);
    let (x, y) = (ex + ux * ctx.brawl_stop - ctx.sx, ey + uy * ctx.brawl_stop - ctx.sy);
    let l = x.hypot(y);
    // (0, 0): no side better than the other, but still a brawler
    l.is_finite().then(|| if l > AT_PLACE { (x / l, y / l) } else { (0.0, 0.0) })
}

/// The unit course `c` turned toward the target (`t`, unit vector), `d` u away.
fn lean(c: (f32, f32), t: (f32, f32), d: f32) -> (f32, f32) {
    let angle = (c.0 * t.0 + c.1 * t.1).clamp(-1.0, 1.0).acos();
    let by = LEAN.to_radians() * ((d - LEAN_FROM) / (LEAN_FULL - LEAN_FROM)).clamp(0.0, 1.0);
    let by = by.min(angle - LEAN_STOP.to_radians());
    if !(by > 0.0) {
        return c;
    }
    let (s, k) = (if c.0 * t.1 - c.1 * t.0 >= 0.0 { by } else { -by }).sin_cos();
    (c.0 * k - c.1 * s, c.0 * s + c.1 * k)
}

/// After the missile rules, before the guards: the shell dodge of a brawler keeps near its target.
pub(super) unsafe fn rule_brawl_lean(ctx: &mut Steer) {
    ctx.brawl_lean = false;
    let Some((_, ex, ey)) = ctx.brawl else { return };
    let shells = ctx.anti.is_some() || ctx.volley.is_some() || ctx.volley_in.is_some();
    let rockets = ctx.rocket_aim.is_some() || ctx.rocket_wait || ctx.rocket_urgent || ctx.volley_in.is_some_and(|i| !i.shells);
    let missile = ctx.last_break || ctx.mbeam || ctx.salvo || ctx.mjink || ctx.flee || ctx.upturn || ctx.cross || ctx.tight || ctx.mguard || ctx.stray_first;
    let (d, n) = (apart((ctx.sx, ctx.sy), (ex, ey)), ctx.nx.hypot(ctx.ny));
    if ctx.brawl_in || !shells || rockets || missile || ctx.leaving || !ctx.dodges || !(d.is_finite() && d > LEAN_FROM && n.is_finite() && n > 1.0e-3) {
        return;
    }
    let c = (ctx.nx / n, ctx.ny / n);
    let (x, y) = lean(c, ((ex - ctx.sx) / d, (ey - ctx.sy) / d), d);
    if (x, y) == c || volley_blocked(ctx.sx, ctx.sy, ctx.vel_y, x, y) {
        return;
    }
    (ctx.nx, ctx.ny) = (x * n, y * n);
    ctx.brawl_lean = true;
    ctx.ctrace.push(("brawl lean", ctx.nx, ctx.ny));
}

/// After decoy::rule_decoy.
pub(super) unsafe fn rule_brawl(ctx: &mut Steer) {
    ctx.brawl_in = false;
    ctx.elimination = false;
    ctx.brawl_hold = None;
    ctx.brawl_speed = 0.0;
    let Some((e, ex, ey)) = ctx.brawl else { return };
    // v1.38.91: the shells have passed: it goes back at once, the side of the volley is not held any longer
    if ctx.volley.is_some() && ctx.volley_in.is_none() && ctx.shots.is_empty() && ctx.anti.is_none() && ctx.rocket_aim.is_none() && !ctx.rocket_wait {
        volley::drop_side(ctx.creature);
        ctx.volley = None;
    }
    let missile = ctx.missiles_on_us > 0 && !(ctx.soonest_missile > MISSILE_SOON);
    let dodging = missile || !ctx.shots.is_empty() || ctx.anti.is_some() || ctx.volley.is_some() || ctx.volley_in.is_some() || ctx.rocket_aim.is_some();
    let (sx, sy) = (ctx.sx, ctx.sy);
    let d = apart((sx, sy), (ex, ey));
    if dodging || !ctx.dodges || !(d.is_finite() && d > 1.0) || boost::engine_locked(ctx.creature) {
        strike_wait(ctx.creature, read::<f64>(CLOCK), d < ctx.brawl_stop + HIT_RANGE);
        return;
    }
    let now = read::<f64>(CLOCK);
    let stop = ctx.brawl_stop;
    let p = ((sx - ex) / d, (sy - ey) / d);
    let (vx, vy) = if ctx.vel_x.is_finite() && ctx.vel_y.is_finite() { (ctx.vel_x, ctx.vel_y) } else { (0.0, 0.0) };
    let (wx, wy) = body_velocity(e).unwrap_or((0.0, 0.0));
    let closing = ((wx - vx) * p.0 + (wy - vy) * p.1).max(0.0);
    let strike = strike_plan(ctx, now, e, (ex, ey), p, d);
    let stop = strike.map_or(stop, |t| t.2.max(STOP));
    let mut over = d - closing * COAST - stop;
    let (x, y) = if let Some((i, way, near)) = strike {
        let (ux, uy) = foes::SIDES[i];
        ctx.elimination = true;
        if p.0 * ux + p.1 * uy > ALIGNED || way == 0.0 {
            // in front of it: to the place and with the target
            let to = (ex + ux * near - sx, ey + uy * near - sy);
            over = to.0.hypot(to.1);
            let Some(h) = glide::ratio(ctx.creature).and_then(|r| hold(to, (wx - vx, wy - vy), (vx, vy), r)) else { return };
            ctx.brawl_hold = Some(h);
            (h.0, h.1)
        } else {
            ctx.brawl_speed = ROUND_SPEED;
            ring(p, over, way)
        }
    } else if over > RING {
        let (tx, ty) = weakside::goal(ctx, e, (ex, ey), stop, now).unwrap_or((ex, ey));
        let l = apart((tx, ty), (sx, sy)).max(1.0);
        ctx.brawl_speed = speed_in(over);
        ((tx - sx) / l, (ty - sy) / l)
    } else {
        let inside = |x: f32, y: f32| x.abs() < ARENA_X - WALL_GAP && y < GROUND_FLOOR_Y && y > CEILING_Y;
        let free = |(ux, uy): (f32, f32)| {
            let q = (ex + ux * stop, ey + uy * stop);
            inside(q.0, q.1) && !ctx.friends.iter().any(|f| apart(q, (f.1, f.2)) < stop)
        };
        let here = weakside::facing((sx, sy), (ex, ey));
        let mut sides = foes::info(e, now).sides;
        if sides.iter().any(|s| !s.is_finite()) || !weakside::armour_toward(&sides, (sx, sy), (ex, ey)).is_finite() {
            sides = [0.0; 8];
        }
        let mut way = way_round(here, &sides, stop, free);
        if way == 0.0 {
            // it goes on round the way it slides, the other one at an edge
            way = if (vy - wy) * p.0 - (vx - wx) * p.1 >= 0.0 { 1.0 } else { -1.0 };
            let next = |w: f32| inside(sx - p.1 * w * LOOK, sy + p.0 * w * LOOK);
            if !next(way) && next(-way) {
                way = -way;
            }
        }
        ring(p, over, way)
    };
    // never into another ship
    let bump = |ox: f32, oy: f32| {
        let o = apart((ox, oy), (sx, sy));
        o < BUMP && (ox - sx) * x + (oy - sy) * y > 0.5 * o
    };
    if ctx.friends.iter().any(|f| bump(f.1, f.2)) || ctx.enemy_pos.iter().any(|q| (q.0 != ex || q.1 != ey) && bump(q.0, q.1)) {
        (ctx.elimination, ctx.brawl_hold, ctx.brawl_speed) = (false, None, 0.0);
        return;
    }
    let n = ctx.nx.hypot(ctx.ny);
    let n = if n.is_finite() && n > 1.0e-3 { n } else { 1.0 };
    (ctx.nx, ctx.ny) = (x * n, y * n);
    ctx.brawl_in = true;
    ctx.decoy_left = over.max(0.0);
    ctx.ctrace.push(("brawl", ctx.nx, ctx.ny));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn foe(ship: usize, x: f32, key: i32) -> Foe {
        Foe { ship, at: (x, -900.0), key, burning: false }
    }
    const S: (f32, f32) = (0.0, -900.0);

    #[test]
    fn nearest_enemy_no_bigger_than_itself() {
        let pick = |own: i32, foes: &[Foe]| choose(S, own, foes, 0, false).map(|f| f.ship);
        let all = [foe(1, 500.0, 25), foe(2, -900.0, 15), foe(3, -1200.0, 10)];
        // an AK-100 ship: not the 180 mm one; the same calibre is fair game
        assert_eq!(pick(15, &all), Some(2));
        // a 57 mm ship: number 3 would do, but the 100 mm one is next to it
        assert_eq!(pick(10, &all), None);
        assert_eq!(pick(10, &[all[0], foe(3, -1200.0, 10)]), Some(3));
        assert_eq!(pick(25, &all), Some(1));
        assert_eq!(pick(5, &all), None);
        // the 180 mm gun is gone: only a 57 mm left
        assert_eq!(pick(15, &[foe(1, 500.0, 10), all[1]]), Some(1));
        // rocket launchers are bigger than any gun up to 180 mm
        assert_eq!(pick(25, &[foe(1, 500.0, 52)]), None);
        // without any gun left: after the armed ones, still a target
        assert_eq!(pick(15, &[foe(1, 300.0, 0), all[1]]), Some(2));
        assert_eq!(pick(15, &[foe(1, 300.0, 0)]), Some(1));
        // burning: left alone while another ship is there
        let fire = Foe { burning: true, ..foe(1, 300.0, 10) };
        assert_eq!(pick(15, &[fire, all[1]]), Some(2));
        assert_eq!(pick(15, &[fire]), Some(1));
        // v1.38.94: but not for a 37 mm ship, even nearer
        assert_eq!(pick(15, &[fire, foe(4, 200.0, 5)]), Some(1));
        assert_eq!(pick(15, &[foe(4, 200.0, 5)]), Some(4));
        // but it finishes the one it has
        assert_eq!(choose(S, 15, &[fire, all[1]], 1, true).map(|f| f.ship), Some(1));
    }

    #[test]
    fn not_next_to_a_bigger_enemy() {
        let big = |x: f32| [foe(1, 800.0, 10), foe(9, x, 25)];
        assert!(choose(S, 15, &big(1200.0), 0, false).is_none());
        assert!(choose(S, 15, &big(1300.0), 0, false).is_some());
        // on the way; but not one behind the ship
        assert!(choose(S, 15, &[foe(1, 1400.0, 10), foe(9, 600.0, 25)], 0, false).is_none());
        assert!(choose(S, 15, &big(-300.0), 0, false).is_some());
        // already chosen: a little nearer is accepted
        assert!(choose(S, 15, &big(1230.0), 1, true).is_some() && choose(S, 15, &big(1150.0), 1, true).is_none());
    }

    #[test]
    fn keeps_its_target() {
        let two = [foe(1, 600.0, 10), foe(2, -450.0, 10)];
        assert_eq!(choose(S, 15, &two, 1, false).map(|f| f.ship), Some(1));
        assert_eq!(choose(S, 15, &[two[0], foe(2, -350.0, 10)], 1, false).map(|f| f.ship), Some(2));
        // in contact: until it is eliminated, even without a gun left
        assert_eq!(choose(S, 15, &[foe(1, 600.0, 0), foe(2, -100.0, 10)], 1, true).map(|f| f.ship), Some(1));
        assert!(in_contact(false, 590.0) && !in_contact(false, 650.0) && in_contact(true, 850.0) && !in_contact(true, 910.0));
        assert!(stop_at(60.0, 60.0) == 250.0 && stop_at(120.0, 120.0) == 320.0 && stop_at(f32::NAN, 1.0) == 250.0);
    }

    #[test]
    fn holds_its_distance_going_round() {
        // on the enemy's right; +1 = downward
        let p = (1.0, 0.0);
        let (x, y) = ring(p, 0.0, 1.0);
        assert!(x.abs() < 1.0e-3 && y > 0.99);
        assert!(ring(p, 100.0, 1.0).0 < -0.7 && ring(p, -100.0, 1.0).0 > 0.7);
        assert!(ring(p, 0.0, -1.0).1 < -0.99);
        // bare below: by the shortest way, the other one when that is closed, nothing when it is no better
        let mut sides = [0.8f32; 8];
        sides[2] = 0.0;
        assert_eq!(way_round(0, &sides, 250.0, |_| true), 1.0);
        assert_eq!(way_round(4, &sides, 250.0, |_| true), -1.0);
        assert_eq!(way_round(0, &sides, 250.0, |u| u.1 < 0.5), 0.0);
        assert_eq!(way_round(2, &sides, 250.0, |_| true), 0.0);
    }

    #[test]
    fn strikes_from_the_weak_side() {
        // the two ships of his message, figures from their designs (right, lower right, under, ... upper right)
        let gladiator = [0.66, 0.34, 0.0, 0.3, 0.66, 0.82, 1.0, 0.88];
        let nimrod = [1.0, 0.96, 0.76, 0.96, 0.9, 0.92, 0.46, 0.92];
        let any = |_: usize| true;
        for here in 0..8 {
            assert_eq!(strike_side(here, &gladiator, None, any, any).map(|b| b.0), Some(2));
            assert_eq!(strike_side(here, &nimrod, None, any, any).map(|b| b.0), Some(6));
        }
        // from its right: down and round; above a Nimrod from there: up
        assert_eq!(strike_side(0, &gladiator, None, any, any), Some((2, 1.0)));
        assert_eq!(strike_side(0, &nimrod, None, any, any), Some((6, -1.0)));
        // the ground just below: the lower right; armour everywhere, or no way round: where it is
        assert_eq!(strike_side(0, &gladiator, None, any, |i| i != 2).map(|b| b.0), Some(1));
        assert_eq!(strike_side(0, &[0.9; 8], None, any, any), Some((0, 0.0)));
        assert_eq!(strike_side(0, &nimrod, None, |i| i != 7 && i != 1, any), Some((0, 0.0)));
        assert_eq!(strike_side(0, &nimrod, None, any, |_| false), None);
    }

    #[test]
    fn dodges_lean_to_the_target() {
        let t = (-1.0, 0.0);
        let close = |a: (f32, f32), b: (f32, f32)| (a.0 - b.0).hypot(a.1 - b.1) < 1.0e-3;
        // square to the line of the target: 30 degrees toward it, whichever the side; near it, no change
        assert!(close(lean((0.0, 1.0), t, 500.0), (-0.5, 0.866)) && close(lean((0.0, -1.0), t, 500.0), (-0.5, -0.866)));
        assert!(close(lean((0.0, 1.0), t, 300.0), (0.0, 1.0)) && close(lean((0.0, 1.0), t, 350.0), (-0.2588, 0.9659)));
        // going away: turned back by as much; already toward it: kept
        assert!(close(lean((0.5, 0.866), t, 900.0), (0.0, 1.0)) && close(lean((-0.8, 0.6), t, 900.0), (-0.8, 0.6)));
    }

    #[test]
    fn closes_in_fast() {
        assert!(strike_stop(37.0, 37.0) == 150.0 && strike_stop(120.0, 110.0) == 280.0 && strike_stop(f32::NAN, 1.0) == 300.0);
        assert!(speed_in(1000.0) == SPEED && speed_in(50.0) < 60.0 && speed_in(-5.0) == 0.0);
    }

    #[test]
    fn stays_at_its_place() {
        // the target drifts at 50 u/s; the governor's own law, 50 steps a second
        let (mut s, mut v, mut e) = ((0.0f32, 0.0f32), (0.0f32, 0.0f32), (200.0f32, -150.0f32));
        let mut nearest = f32::INFINITY;
        for _ in 0..400 {
            let w = (50.0, -10.0);
            let place = (e.0, e.1 + 150.0);
            let (x, y, speed) = hold((place.0 - s.0, place.1 - s.1), (w.0 - v.0, w.1 - v.1), v, 3.0).unwrap();
            v = (v.0 + (x * speed - v.0) * 0.3 * 0.02, v.1 + (y * speed - v.1) * 0.3 * 0.02);
            s = (s.0 + v.0 * 0.02, s.1 + v.1 * 0.02);
            e = (e.0 + w.0 * 0.02, e.1 + w.1 * 0.02);
            nearest = nearest.min(apart(s, e));
        }
        assert!(apart(s, (e.0, e.1 + 150.0)) < 10.0 && nearest > 120.0, "{s:?} {e:?} {nearest}");
    }
}
