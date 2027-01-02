//! Log lines only (missile side, MENG, COURSE / CTRACE): nothing here changes the flight.
//! Split out of lib.rs (v1.38.0): each function is one numbered rule of the steering tick, run in order by
//! steer::artillery_steer; what a rule leaves for the later ones is kept in `Steer`.

#![allow(unused_mut, unused_variables, unused_assignments)]

use super::*;

pub(crate) static LAST_LOG: Mutex<Option<HashMap<usize, f64>>> = Mutex::new(None);
/// v1.26.2: MENG line (rule 53.): per ship (clock, body velocity x, y) of its last line, and the spacing.
pub(crate) static MENG_LAST: Mutex<Option<HashMap<usize, (f64, f32, f32)>>> = Mutex::new(None);
pub(crate) const MENG_SECONDS: f64 = 0.1;
/// v1.3 (MSIDE lines, log only): the soonest locked missile measured once when it is this many seconds away.
pub(crate) const MSIDE_SECONDS_MIN: f32 = 0.8;
pub(crate) const MSIDE_SECONDS_MAX: f32 = 1.25;
/// Last logged position per ship (clock, x, y): its real velocity in the log (v0.57).
pub(crate) static LAST_POS: Mutex<Option<HashMap<usize, (f64, f32, f32)>>> = Mutex::new(None);
/// v1.13.0: per allied ship, the clock of its last COURSE line.
pub(crate) static COURSE_LAST: Mutex<Option<HashMap<usize, f64>>> = Mutex::new(None);
/// Seconds between two COURSE lines of one ship (the STRACK rate).
pub(crate) const COURSE_SECONDS: f64 = 0.25;


pub(super) unsafe fn rule_missile_side_log(ctx: &mut Steer) {
    let creature = ctx.creature;
    let sx = ctx.sx;
    let sy = ctx.sy;
    let pf_vy = ctx.pf_vy;
    let pf_vx = ctx.pf_vx;
    let mut msoon = ctx.msoon;
    let mut ny = ctx.ny;
    let mut nx = ctx.nx;
    // 38. v1.3, missile side (log only): about a second before the soonest locked missile arrives, once per missile,
    // where the ship is from its line, how it moves across it, where pushing away or crossing over would leave it at
    // the impact (signed, + = the side it is on), and how the course leads (+ = away from the line).
    if let Some((mbody, mx_, my_, mvx_, mvy_, mt)) = msoon {
        let now_m = read::<f64>(CLOCK);
        if (MSIDE_SECONDS_MIN..=MSIDE_SECONDS_MAX).contains(&mt) && DEBUG_LOG.load(Ordering::Relaxed) && mside_first(creature, mbody, now_m) {
            let ms = mvx_.hypot(mvy_);
            if ms > 50.0 && pf_vx.is_finite() && pf_vy.is_finite() {
                let (ux_, uy_) = (mvx_ / ms, mvy_ / ms);
                let off = ux_ * (sy - my_) - uy_ * (sx - mx_);
                let side = if off >= 0.0 { 1.0 } else { -1.0 };
                let (qx, qy) = (-uy_ * side, ux_ * side);
                let across = pf_vx * qx + pf_vy * qy;
                let half = 0.5 * MANEUVER_ACCEL * mt * mt;
                let (away, over) = (off.abs() + across * mt + half, off.abs() + across * mt - half);
                let fd = nx.hypot(ny).max(1.0e-6);
                let lead = (nx * qx + ny * qy) / fd;
                log::info!(
                    "hf_elite_pilots: MSIDE {creature:#x} t {now_m:.2} | missile in {mt:.2} s at {:.0} u | offset {:.0} u, across {across:+.0} u/s | at impact: away {away:+.0} u, cross over {over:+.0} u | course across {lead:+.2}",
                    (sx - mx_).hypot(sy - my_),
                    off.abs()
                );
            }
        }
    }
    ctx.msoon = msoon;
    ctx.ny = ny;
    ctx.nx = nx;
}

pub(super) unsafe fn rule_meng_log(ctx: &mut Steer) {
    let creature = ctx.creature;
    let ay = ctx.ay_2;
    let ax = ctx.ax_2;
    let mut ny = ctx.ny;
    let mut nx = ctx.nx;
    let mut mbeam = ctx.mbeam;
    // 53. v1.26.2 MENG (log only, debug_log; Stereosourcil's go 15/12): during MBEAM, every MENG_SECONDS, what the engines
    // do with the course. 16:37 log (1.26.1): before 56 % of the missile hits on allies the ship lost >= 60 u/s in
    // the last 2 s while the stock force (thr) was near full; not explained by a side flip nor a side against the
    // slide. acc = measured change of the root body's velocity since the last line (gravity included), split along /
    // across the final course; eng = the 6 command fields this mod left (evade.rs ENGINE_FIELDS: 0x66 / 0x67
    // strength, 0x66 / 0x67 angle, 0x64 / 0x65 swivel).
    if mbeam && DEBUG_LOG.load(Ordering::Relaxed) {
        let now_e = read::<f64>(CLOCK);
        if let (Some((bvx, bvy)), Ok(mut g)) = (body_velocity(creature), MENG_LAST.try_lock()) {
            let m = g.get_or_insert_with(HashMap::new);
            if m.len() > 64 {
                m.retain(|_, v| (now_e - v.0).abs() < 5.0);
            }
            let prev = m.get(&creature).copied();
            if prev.map_or(true, |p| !(now_e >= p.0 && now_e - p.0 < MENG_SECONDS)) {
                m.insert(creature, (now_e, bvx, bvy));
                let (ax, ay) = match prev {
                    Some(p) if now_e > p.0 && now_e - p.0 < 0.5 => {
                        let dt = (now_e - p.0) as f32;
                        ((bvx - p.1) / dt, (bvy - p.2) / dt)
                    }
                    _ => (f32::NAN, f32::NAN),
                };
                let fd = nx.hypot(ny).max(1.0e-6);
                let (cx, cy) = (nx / fd, ny / fd);
                let (thr_a, thr_b) = boost::thrust(creature).unwrap_or((f32::NAN, f32::NAN));
                let eng = evade::engine_commands(creature, now_e).map_or("-".to_string(), |e| {
                    format!("{:.2} {:.2} {:+.2} {:+.2} {:+.2} {:+.2}", e[0], e[1], e[2], e[3], e[4], e[5])
                });
                log::info!(
                    "hf_elite_pilots: MENG {creature:#x} t {now_e:.2} | course {cx:+.2} {cy:+.2} | v {bvx:+.0} {bvy:+.0} along {:+.0} across {:+.0} | acc {ax:+.0} {ay:+.0} along {:+.0} across {:+.0} | thr {thr_a:.2} {thr_b:.2} | eng {eng} | temp {:.0} lock {} calm {} sprint {}",
                    bvx * cx + bvy * cy,
                    bvy * cx - bvx * cy,
                    ax * cx + ay * cy,
                    ay * cx - ax * cy,
                    boost::temperature(creature).unwrap_or(f32::NAN),
                    boost::engine_locked(creature) as u8,
                    boost::calming(creature) as u8,
                    sprint::active(creature, now_e) as u8
                );
            }
        }
    }
    ctx.ny = ny;
    ctx.nx = nx;
    ctx.mbeam = mbeam;
}

pub(super) unsafe fn rule_course_log(ctx: &mut Steer) {
    let creature = ctx.creature;
    let leaving = ctx.leaving;
    let profile = ctx.profile;
    let sy = ctx.sy;
    let sx = ctx.sx;
    let hp = ctx.hp;
    let care = ctx.care;
    let retreat = ctx.retreat;
    let pressure = ctx.pressure;
    let mut reload_near = ctx.reload_near;
    let mut reload_full = ctx.reload_full;
    let mut enemies_near = ctx.enemies_near;
    let mut aimed_at = ctx.aimed_at;
    let mut line_fire = ctx.line_fire;
    let mut reloading = ctx.reloading;
    let mut nearest_enemy = ctx.nearest_enemy;
    let mut sandwiched = ctx.sandwiched;
    let mut gap_dir = ctx.gap_dir;
    let mut xfire_deg = ctx.xfire_deg;
    let mut close_enemies = ctx.close_enemies;
    let mut missiles_on_us = ctx.missiles_on_us;
    let mut soonest_missile = ctx.soonest_missile;
    let mut missiles_tracking = ctx.missiles_tracking;
    let mut strays = ctx.strays;
    let mut loose = ctx.loose;
    let mut first_axis = ctx.first_axis;
    let mut flipped = ctx.flipped;
    let mut braking = ctx.braking;
    let mut swerving = ctx.swerving;
    let mut swerve_deg = ctx.swerve_deg;
    let mut shells_in = ctx.shells_in;
    let mut with_flight = ctx.with_flight;
    let mut open_at = ctx.open_at;
    let idle_far = ctx.idle_far;
    let mut open_diag = std::mem::take(&mut ctx.open_diag);
    let mut crossing = ctx.crossing;
    let mut cross_via = ctx.cross_via;
    let mut spacing_d = ctx.spacing_d;
    let mut ry = ctx.ry;
    let mut rx = ctx.rx;
    let mut dodged_along = ctx.dodged_along;
    let mut toward_room = ctx.toward_room;
    let mut break_held = ctx.break_held;
    let mut hold_released = ctx.hold_released;
    let foes_center = ctx.foes_center;
    let flank_weight = ctx.flank_weight;
    let climb_vy = ctx.climb_vy;
    let ly = ctx.ly;
    let climb_braked = ctx.climb_braked;
    let mut wall_up = ctx.wall_up;
    let low_weight = ctx.low_weight;
    let low = ctx.low;
    let now_clock = ctx.now_clock;
    let boosting = ctx.boosting;
    let wall_y = ctx.wall_y_2;
    let wall_x = ctx.wall_x_2;
    let fx = ctx.fx_2;
    let gx = ctx.gx_2;
    let gy = ctx.gy_2;
    let sideways = ctx.sideways;
    let mut keep_weight = ctx.keep_weight;
    let missile_first = ctx.missile_first;
    let mut slid = ctx.slid;
    let mut cornered = ctx.cornered;
    let mut high_guarded = ctx.high_guarded;
    let mut wall_guarded = ctx.wall_guarded;
    let mut centered = ctx.centered;
    let open_safe = ctx.open_safe;
    let fy = ctx.fy_3;
    let mut missile_middle = ctx.missile_middle;
    let mut under_target = ctx.under_target;
    let mut over_active = ctx.over_active;
    let room_weight = ctx.room_weight_2;
    let mut px = ctx.px;
    let mut py = ctx.py;
    let heavy_close = ctx.heavy_close;
    let mut beam = ctx.beam;
    let mut beam_up = ctx.beam_up;
    let mut along_tag = ctx.along_tag;
    let anti = std::mem::take(&mut ctx.anti);
    let mut last_break = ctx.last_break;
    let mut wide = ctx.wide;
    let mut mkeep = ctx.mkeep;
    let mut mbend = ctx.mbend;
    let mut flare_note = ctx.flare_note;
    let mut flare_hold = ctx.flare_hold;
    let mut break_flat = ctx.break_flat;
    let mut break_up = ctx.break_up;
    let mut break_with_motion = ctx.break_with_motion;
    let mut break_other = ctx.break_other;
    let mut locked = ctx.locked;
    let mut lock_followed = ctx.lock_followed;
    let mut unstuck = ctx.unstuck;
    let mut moving = ctx.moving;
    let mut vy = ctx.vy;
    let mut vx = ctx.vx;
    let scale = ctx.scale;
    let mut ny = ctx.ny;
    let mut nx = ctx.nx;
    let mut elan = ctx.elan;
    let mut turned = ctx.turned;
    let mut turned_fire = ctx.turned_fire;
    let mut turn_freed = ctx.turn_freed;
    let mut approach = ctx.approach;
    let mut crowd_boost = ctx.crowd_boost;
    let mut strike_on = ctx.strike_on;
    let mut isolated_on = ctx.isolated_on;
    let mut shell_tap = ctx.shell_tap;
    let mut mbeam = ctx.mbeam;
    let mut salvo = ctx.salvo;
    let mut mguard = ctx.mguard;
    let mut gguard = ctx.gguard;
    let mut ownm = ctx.ownm;
    let mut ground = ctx.ground;
    let mut sprint_on = ctx.sprint_on;
    let mut sprint_level = ctx.sprint_level;
    let mut threat_turn = ctx.threat_turn;
    let mut fast_on = ctx.fast_on;
    let rules = ctx.rules;
    // 42. v1.13.0, COURSE line (log only, with player_log, at the STRACK rate): the course this mod sends and why, for
    // the simulator's replay (an arrow per ally) and Stereosourcil's corrections. rule: what decided the direction (an
    // override first, else the strongest push).
    if player::enabled() {
        let now_c = read::<f64>(CLOCK);
        if let Ok(mut g) = COURSE_LAST.try_lock() {
            let m = g.get_or_insert_with(HashMap::new);
            if m.len() > 64 {
                m.retain(|_, v| (now_c - *v).abs() < 30.0);
            }
            let last = m.get(&creature).copied().unwrap_or(f64::NEG_INFINITY);
            if now_c < last || now_c - last >= COURSE_SECONDS {
                m.insert(creature, now_c);
                let mut top: Vec<(&str, f32, f32)> = rules.iter().map(|r| (r.0, r.1, r.2)).filter(|r| r.1.hypot(r.2) > 0.05).collect();
                top.sort_by(|a, b| b.1.hypot(b.2).partial_cmp(&a.1.hypot(a.2)).unwrap_or(std::cmp::Ordering::Equal));
                let rule = if ground {
                    "GROUND"
                } else if leaving {
                    "LEAVING"
                } else if wide.is_some() {
                    "MDASH"
                } else if anti.as_ref().is_some_and(|a| a.soft) {
                    "SLIDE"
                } else if anti.is_some() {
                    "ANTI"
                } else {
                    top.first().map_or("STOCK", |r| r.0)
                };
                let sd = vx.hypot(vy).max(1.0e-6);
                let fd = nx.hypot(ny).max(1.0e-6);
                let mut line = format!(
                    "hf_elite_pilots: COURSE t {now_c:.2} | {creature:#x} dir {:+.2} {:+.2} stock {:+.2} {:+.2} rule {rule}",
                    nx / fd,
                    ny / fd,
                    vx / sd,
                    vy / sd
                );
                line.push_str(&match &anti {
                    Some(a) => format!(" | anti {}{}", a.why, if a.accel && !a.why.ends_with("accelerate") { " accelerate" } else { "" }),
                    None => " | anti -".to_string(),
                });
                line.push_str(" | top");
                for r in top.iter().take(3) {
                    let w = r.1.hypot(r.2);
                    line.push_str(&format!(" {} {:.1} {:+.2} {:+.2},", r.0, w, r.1 / w, r.2 / w));
                }
                let tags: String = [
                    (ground, "GROUND"),
                    (mguard, "MGUARD"),
                    (ownm, "OWNM"),
                    (ctx.stray_level, "STRAYLVL"),
                    (gguard, "GGUARD"),
                    (mbeam, "MBEAM"),
                    (ctx.upturn, "UPTURN"),
                    (ctx.flee, "FLEE"),
                    (ctx.cross, "CROSS"),
                    (ctx.tight, "TIGHT"),
                    (salvo, "SALVO"),
                    (shell_tap, "SHELLTAP"),
                    (ctx.volley_on, "VOLLEY"),
                    (ctx.stray_first, "STRAYFIRST"),
                    (ctx.easy, "EASY"),
                    (ctx.glide, "GLIDE"),
                    (strike_on, "STRIKE"),
                    (ctx.press, "PRESS"),
                    (ctx.refilling, "REFILL"),
                    (ctx.decoy_in, "DECOYIN"),
                    (ctx.brave, "BRAVE"),
                    (ctx.brawl.is_some(), "BRAWL"),
                    (ctx.brawl_in, "BRAWLIN"),
                    (ctx.brawl_lean, "BRAWLLEAN"),
                    (ctx.elimination, "ELIMINATION"),
                    (ctx.rearm, "REARM"),
                    (ctx.clear_guns > 0.0, "CLEARGUN"),
                    (ctx.weakside, "WEAKSIDE"),
                    (ctx.decoy.is_some() && !ctx.decoy_in && ctx.brawl.is_none(), "DECOY"),
                    (isolated_on, "ISOLATED"),
                    (line_fire > 0, "LINEFIRE"),
                    (under_target.is_some() && !over_active, "UNDER"),
                    (over_active, "OVER"),
                    (heavy_close, "HEAVY"),
                    (ctx.heavy_hold, "HEAVYHOLD"),
                    (ctx.heavy_loaded, "HEAVYLOADED"),
                    (ctx.heavy_slide, "HEAVYSLIDE"),
                    (ctx.slow_hold > 0.0, "SLOW"),
                    (sprint_level, "LEVEL"),
                    (sprint_on, "SPRINT"),
                    (wide.is_some(), "MDASH"),
                    (beam, "BEAM"),
                    (leaving, "LEAVING"),
                ]
                .iter()
                .filter(|t| t.0)
                .map(|t| format!(" {}", t.1))
                .collect();
                line.push_str(&format!(" | tags{tags} | missiles {missiles_on_us} aimed {aimed_at} | along {along_tag}"));
                // v1.21.2 (Stereosourcil's 17:42 log: allies 61-90 u/s, under 50 u/s 14-54 % of the time, the player 92-135):
                // what holds the ship back. speed = body velocity; thr = the force the stock AI asks (0x66 / 0x67,
                // before boosts); temp = hottest engine (+0x181c; fire 400, lockout 500); lock = engine lock
                // (+0x1828); calm = thrust capped to cool down; boost / sprint active; role = order role (+0xd70).
                let speed = body_velocity(creature).map_or(f32::NAN, |v| v.0.hypot(v.1));
                let (thr_a, thr_b) = boost::thrust(creature).unwrap_or((f32::NAN, f32::NAN));
                line.push_str(&format!(
                    " | speed {speed:.0} thr {thr_a:.2} {thr_b:.2} temp {:.0} lock {} calm {} boost {} sprint {} role {}",
                    boost::temperature(creature).unwrap_or(f32::NAN),
                    boost::engine_locked(creature) as u8,
                    boost::calming(creature) as u8,
                    // 2 = a short one, at the player's strength
                    boost::active(creature, now_c) as u8 + boost::sharp(creature, now_c) as u8,
                    sprint::active(creature, now_c) as u8,
                    read::<i32>(creature + OFF_ORDER_ROLE)
                ));
                log::info!("{line}");
            }
        }
    }
    if DEBUG_LOG.load(Ordering::Relaxed) {
        let now = read::<f64>(CLOCK);
        if let Ok(mut guard) = LAST_LOG.try_lock() {
            let map = guard.get_or_insert_with(HashMap::new);
            let last = map.get(&creature).copied().unwrap_or(f64::NEG_INFINITY);
            if now < last || now - last >= 1.0 {
                map.insert(creature, now);
                log::info!(
                    "hf_elite_pilots: {} {creature:#x} hp {:.0}% pressure {pressure:.1} caution {care:.2}{} | enemies near {enemies_near} (+{reloading} reloading), aimed at by {aimed_at}, missiles {missiles_on_us} (first in {soonest_missile:.1} s), shells {shells_in}, y {sy:.0}, regroup {:.2}, between {sandwiched} enemy pairs (flank push {:.2} toward x {:+.2} y {:+.2}), close to {close_enemies}{}{}{}{}{}{}{}{}{}{}{}{} (x {sx:.0}, enemies around x {:.0} y {:.0}) | push {:.2}{}",
                    profile_name(profile),
                    hp * 100.0,
                    if retreat { " FALLBACK" } else { "" },
                    gx.hypot(gy),
                    fx.hypot(fy) * flank_weight,
                    fx * flank_weight,
                    fy * flank_weight,
                    if boosting { " BOOST" } else { "" },
                    format!(
                        "{}{}{}",
                        if wall_x != 0.0 || wall_y != 0.0 { " EDGE" } else { "" },
                        if high_guarded { " HIGH" } else { "" },
                        if wall_guarded { " WALL" } else { "" }
                    ) + (if wall_up { " WALL-UP" } else { "" }) + (if missile_first && keep_weight > 0.0 { " MISSILE>FLIGHT" } else { "" })
                        + (if idle_far { " ENGAGE" } else { "" })
                        + &(if strays > 0 { format!(" STRAY {strays}") } else { String::new() })
                        + &(if loose > 0 { format!(" LOOSE {loose}") } else { String::new() })
                        + &(if with_flight > 0 { format!(" FLEESIDE {with_flight}") } else { String::new() })
                        + &(if climb_braked { format!(" CLIMB {climb_vy:.0}>{ly:.0}") } else { String::new() })
                        + &(match evade::recently(creature, now_clock) { Some(kind) => format!(" HFAI-{kind}"), None => String::new() })
                        + (if unstuck { " UNSTUCK" } else { "" })
                        + (if moving { " MOVE" } else { "" })
                        + (if last_break { if break_up { " BREAK-UP" } else if break_flat { " BREAK-H" } else { " BREAK" } } else { "" })
                        + (if break_with_motion { " BREAK>V" } else { "" })
                        + (if braking { " BRAKE" } else { "" })
                        + &(if swerving {
                            if swerve_deg.is_finite() { format!(" SWERVE {swerve_deg:+.0}") } else { " SWERVE".to_string() }
                        } else {
                            String::new()
                        })
                        + (if break_held { " MHOLD" } else if hold_released { " MREL" } else { "" })
                        + (if break_other { " BREAK<>" } else { "" })
                        + (if locked { if lock_followed { " LOCK~" } else { " LOCK" } } else { "" })
                        + (if crowd_boost { if aimed_at >= CROWD_BOOST_AIMED { " CBOOST" } else { " FBOOST" } } else { "" })
                        + (if approach { " APPROACH" } else { "" })
                        + (if beam { if beam_up { " BEAM-UP" } else { " BEAM" } } else { "" })
                        + (if sprint_level { " LEVEL" } else { "" })
                        + (if ground { " GROUND" } else { "" })
                        + (if elan { " ELAN" } else if turned_fire { " TURNF" } else if turned { " TURN" } else if turn_freed { " TURNFREE" } else { "" })
                        + (if threat_turn { " THREATTURN" } else { "" })
                        + (if strike_on { " STRIKE" } else { "" })
                        + (if isolated_on { " ISOLATED" } else { "" })
                        + &(if line_fire > 0 { format!(" LINEFIRE {line_fire}") } else { String::new() })
                        + (if flare_hold { " FLAREHOLD" } else { "" })
                        + (if missile_middle { " MCENTER" } else { "" })
                        + &(anti.as_ref().map_or(String::new(), |a| {
                            if a.cross.is_finite() {
                                format!(" ANTI {:.0}/{:.0} CROSS {:.0}", a.expected, a.need, a.cross)
                            } else {
                                format!(" ANTI {:.0}/{:.0}", a.expected, a.need)
                            }
                        }))
                        + &(if xfire_deg.is_finite() { format!(" XFIRE {xfire_deg:.0}") } else { String::new() })
                        + &(match wide {
                            Some(_) => " MDASH".to_string(),
                            None if mkeep => " MKEEP".to_string(),
                            None if mbend => " MBEND".to_string(),
                            None => String::new(),
                        })
                        + &(flare_note.map_or(String::new(), |(f, l)| format!(" FLARES {f}/{l:.0}")))
                        + &(if reload_near > 0 { format!(" RELOAD {reload_full}/{reload_near}") } else { String::new() })
                        + &(if firecontrol::holding_for_friend(creature, read::<f64>(CLOCK)) { " HOLDFIRE".to_string() } else { String::new() })
                        + &(if sprint_on {
                            format!(" SPRINT {:.0}/{:.0}", sprint::SPRINT_SPEED, sprint::stock(creature).unwrap_or(f32::NAN))
                        } else {
                            String::new()
                        })
                        + (if fast_on { " FAST" } else { "" })
                        + (if centered { " CENTER" } else { "" })
                        + (if mguard { " MGUARD" } else { "" })
                        + (if gguard { " GGUARD" } else { "" })
                        + (if mbeam { " MBEAM" } else { "" }),
                    if low > 0.0 { format!(" LOW {:.2}", low * low_weight) } else { String::new() },
                    if sideways { " SIDEWAYS" } else if slid { " SLIDE" } else if cornered { " CORNER" } else { "" },
                    if spacing_d.is_finite() { format!(" SPACE {spacing_d:.0}") } else { String::new() },
                    if dodged_along > 0 { format!(" ALONG {dodged_along}") } else { String::new() },
                    if flipped > 0 { format!(" AWAY {flipped}") } else { String::new() },
                    match gap_dir { Some((gx_, gy_)) => format!(" GAP {gx_:+.2} {gy_:+.2}"), None => String::new() },
                    if rx != 0.0 || ry != 0.0 {
                        format!(
                            " ROOM {:.2} ({missiles_tracking} missiles){}",
                            rx.hypot(ry) * room_weight,
                            if toward_room { " DODGE>ROOM" } else { "" }
                        )
                    } else {
                        String::new()
                    },
                    match open_at {
                        Some((tx, ty)) => format!(" OPEN {tx:.0} {ty:.0}{}{}", if open_safe { " SAFE" } else { "" }, match (crossing, cross_via) { (true, Some((vx_, vy_))) => format!(" CROSS VIA {vx_:.0} {vy_:.0}"), (true, None) => " CROSS".to_string(), _ => String::new() }),
                        None => open_diag.clone(),
                    },
                    if leaving { " LEAVING" } else { "" },
                    {
                        let (burning, fss) = leave::fire(creature);
                        if burning { format!(" FIRE (fss {fss:.0})") } else { String::new() }
                    },
                    foes_center.0,
                    foes_center.1,
                    (px / scale).hypot(py / scale),
                    {
                        // the three strongest pushes and the steering before / after this mod (v0.52)
                        let mut top: Vec<(&str, f32, f32)> =
                            rules.iter().map(|r| (r.0, r.1, r.2)).filter(|r| r.1.hypot(r.2) > 0.05).collect();
                        top.sort_by(|a, b| b.1.hypot(b.2).partial_cmp(&a.1.hypot(a.2)).unwrap_or(std::cmp::Ordering::Equal));
                        let mut t = String::from(" | top");
                        for r in top.iter().take(3) {
                            t.push_str(&format!(" {} {:.1} ({:+.2} {:+.2})", r.0, r.1.hypot(r.2), r.1 / r.1.hypot(r.2), r.2 / r.1.hypot(r.2)));
                        }
                        let sd = vx.hypot(vy).max(1.0e-6);
                        let fd = nx.hypot(ny).max(1.0e-6);
                        t.push_str(&format!(" | steer stock {:+.2} {:+.2} -> final {:+.2} {:+.2}", vx / sd, vy / sd, nx / fd, ny / fd));
                        // real velocity since the last line (v0.57): does the ship follow the steering?
                        if let Ok(mut g) = LAST_POS.try_lock() {
                            let m = g.get_or_insert_with(HashMap::new);
                            if m.len() > 64 {
                                m.retain(|_, v| (now - v.0).abs() < 30.0);
                            }
                            if let Some(&(t0, x0, y0)) = m.get(&creature) {
                                let dt = (now - t0) as f32;
                                if dt > 0.2 && dt < 3.0 {
                                    t.push_str(&format!(" | vel {:+.0} {:+.0}", (sx - x0) / dt, (sy - y0) / dt));
                                }
                            }
                            m.insert(creature, (now, sx, sy));
                        }
                        // v0.85: the engine force the stock AI asks for this tick (0x66 / 0x67), before any boost
                        if let Some((a, b)) = boost::thrust(creature) {
                            t.push_str(&format!(" | thr {a:.2} {b:.2}"));
                        }
                        // v0.95: the hottest engine (fire at 400, lockout at 500), CALM when the thrust is eased
                        if let Some(temp) = boost::temperature(creature) {
                            t.push_str(&format!(" | temp {temp:.0}{}", if boost::calming(creature) { " CALM" } else { "" }));
                        }
                        // v0.90: for the log analysis, the nearest enemy and the soonest locked missile's flight axis
                        if nearest_enemy.is_finite() {
                            t.push_str(&format!(" | nearest {nearest_enemy:.0}"));
                        }
                        if soonest_missile.is_finite() && (first_axis.0 != 0.0 || first_axis.1 != 0.0) {
                            t.push_str(&format!(" | maxis {:+.2} {:+.2}", first_axis.0, first_axis.1));
                        }
                        t
                    }
                );
            }
        }
    }
    ctx.reload_near = reload_near;
    ctx.reload_full = reload_full;
    ctx.enemies_near = enemies_near;
    ctx.aimed_at = aimed_at;
    ctx.line_fire = line_fire;
    ctx.reloading = reloading;
    ctx.nearest_enemy = nearest_enemy;
    ctx.sandwiched = sandwiched;
    ctx.gap_dir = gap_dir;
    ctx.xfire_deg = xfire_deg;
    ctx.close_enemies = close_enemies;
    ctx.missiles_on_us = missiles_on_us;
    ctx.soonest_missile = soonest_missile;
    ctx.missiles_tracking = missiles_tracking;
    ctx.strays = strays;
    ctx.loose = loose;
    ctx.first_axis = first_axis;
    ctx.flipped = flipped;
    ctx.braking = braking;
    ctx.swerving = swerving;
    ctx.swerve_deg = swerve_deg;
    ctx.shells_in = shells_in;
    ctx.with_flight = with_flight;
    ctx.open_at = open_at;
    ctx.open_diag = open_diag;
    ctx.crossing = crossing;
    ctx.cross_via = cross_via;
    ctx.spacing_d = spacing_d;
    ctx.ry = ry;
    ctx.rx = rx;
    ctx.dodged_along = dodged_along;
    ctx.toward_room = toward_room;
    ctx.break_held = break_held;
    ctx.hold_released = hold_released;
    ctx.wall_up = wall_up;
    ctx.keep_weight = keep_weight;
    ctx.slid = slid;
    ctx.cornered = cornered;
    ctx.high_guarded = high_guarded;
    ctx.wall_guarded = wall_guarded;
    ctx.centered = centered;
    ctx.missile_middle = missile_middle;
    ctx.under_target = under_target;
    ctx.over_active = over_active;
    ctx.px = px;
    ctx.py = py;
    ctx.beam = beam;
    ctx.beam_up = beam_up;
    ctx.along_tag = along_tag;
    ctx.anti = anti;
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
    ctx.unstuck = unstuck;
    ctx.moving = moving;
    ctx.vy = vy;
    ctx.vx = vx;
    ctx.ny = ny;
    ctx.nx = nx;
    ctx.elan = elan;
    ctx.turned = turned;
    ctx.turned_fire = turned_fire;
    ctx.turn_freed = turn_freed;
    ctx.approach = approach;
    ctx.crowd_boost = crowd_boost;
    ctx.strike_on = strike_on;
    ctx.isolated_on = isolated_on;
    ctx.shell_tap = shell_tap;
    ctx.mbeam = mbeam;
    ctx.salvo = salvo;
    ctx.mguard = mguard;
    ctx.gguard = gguard;
    ctx.ownm = ownm;
    ctx.ground = ground;
    ctx.sprint_on = sprint_on;
    ctx.sprint_level = sprint_level;
    ctx.threat_turn = threat_turn;
    ctx.fast_on = fast_on;
}
