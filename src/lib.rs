//! hf_elite_pilots: allied AI behaviour profiles for HighFleet (Steam 1.163). Requires hf_ai.
//!
//! Profiles, chosen per ship on the combat planning screen with a button under each allied ship card
//! (see `precombat.rs`):
//! * Standard   : stock behaviour, nothing changed.
//! * Artillerie : the ship keeps a longer stand-off distance from its target
//!                (`artillery_reach_factor` x weapon reach instead of the stock 0.35, up to `artillery_max_distance`).
//!
//! Battle side: `AiShipTick` (0x140062f90) computes a stand-off distance `min(max(reach0, reach1) * 0.35, 1000)`
//! and stores it at 0x140063230 (`movss [rbp-0x68], xmm3`, r14 = the ship). That value then feeds the stock steering
//! vectors. We hook that store, so the whole stock steering is built around our distance, and hf_ai still applies its
//! dodges/missile evasion afterwards at its own site (0x140064a8d).
//! Sites used by hf_ai (0x64a8d, 0x65744) and hf_ally (0x64a96, 0x64f58, 0x65734, 0x65750, ClickFunc and
//! SomethingInputTask entries, pre-combat seams) are not touched.

mod precombat;
mod boost;
mod leave;
mod fss;
mod anticipate;
mod sprint;
mod fastthrust;
mod flares;
mod refill;
mod overlay;
mod evade;
mod player;
mod firecontrol;
mod missiles;
mod stock_reload;
mod foes;
mod biggun;
mod sprinthold;
mod autopilot;
mod speed;
mod damage;
mod mirror;
mod target;
mod aimfix;

use std::collections::HashMap;
use std::ffi::{c_char, CStr};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Mutex;

use patchy::{PatchSession, ReturnType, Trampoline};
use serde::{Deserialize, Serialize};
use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Module32FirstW, Module32NextW, MODULEENTRY32W, TH32CS_SNAPMODULE,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleA;
use windows_sys::Win32::System::Threading::ExitProcess;
use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};

highfleet_mod_api::export_logger!();

const IMAGE_BASE: usize = 0x1_4000_0000;
/// v1.29.0: the mod is called Elite Pilots (Elite Pilot from v1.23.0, hf_behavior before); settings file elite_pilots.json.
const CONFIG_PATH: &str = "Modloader/config/elite_pilots.json";
/// The old settings files, newest first: the first one found is copied to CONFIG_PATH once when that one does not exist
/// yet (the player's values kept).
const OLD_CONFIG_PATHS: [&str; 2] = ["Modloader/config/elite_pilot.json", "Modloader/config/behavior.json"];
/// The artillery button picture was elite_pilot_artillery.png up to v1.28.4: a copied setting pointing there is moved
/// to the new name.
const OLD_ARTILLERY_FILE: &str = "elite_pilot_artillery.png";

// ---- Native addresses (Steam 1.163) ----
/// AiShipTick: first bytes, checked so we only patch the function that was analysed (same check as hf_ai).
const TICK: usize = 0x1_4006_2f90;
const TICK_PROLOGUE: [u8; 12] = [0x48, 0x8b, 0xc4, 0x55, 0x53, 0x41, 0x56, 0x48, 0x8d, 0xa8, 0xa8, 0xfe];
/// `movss dword ptr [rbp-0x68], xmm3`: stores the stand-off distance. The next instruction (`jz` at 0x140063235)
/// uses the flags of the `cmp` at 0x140063206, so the trampoline saves and restores the flags.
const STANDOFF_SITE: usize = 0x1_4006_3230;
const STANDOFF_BYTES: [u8; 5] = [0xf3, 0x0f, 0x11, 0x5d, 0x98];

/// `movaps xmm0, xmm9` + `mulss xmm0, xmm9`: xmm9/xmm10 hold the summed (not yet normalized) steering vector of the
/// stock AI; the next lines normalize it and place the waypoint 200 units along it. Strike runs (role 2) jump past this.
/// The flags are recomputed right after (xorps/ucomiss), so none need saving.
const STEER_SITE: usize = 0x1_4006_4a1c;
const STEER_BYTES: [u8; 9] = [0x41, 0x0f, 0x28, 0xc1, 0xf3, 0x41, 0x0f, 0x59, 0xc1];
/// Global creature list (Steam 1.163, same as hf_ai): stride 0x18, creature pointer at +8.
const CREATURES_BEGIN: usize = 0x1_43fa_a5d8;
const CREATURES_END: usize = 0x1_43fa_a5e0;
const MAX_CREATURES: usize = 128;
/// Body pointer array / count (`u32`), stats lookup `(id) -> record` (category at +0xb0), game clock (same as hf_ai).
const BODIES: usize = 0x1_43a3_3c90;
const BODY_COUNT: usize = 0x1_43a5_1150;
const MAX_BODIES: usize = 65_536;
const STATS_LOOKUP: usize = 0x1_4028_1e00;
const STATS_LOOKUP_PROLOGUE: [u8; 5] = [0x83, 0xf9, 0xff, 0x74, 0x22];
const CLOCK: usize = 0x1_43a1_19c0;
const CATEGORY_TACTICAL_MISSILE: u32 = 0x4000;
const CATEGORY_STRATEGIC_MISSILE: u32 = 0x800_0000;
type StatsFn = unsafe extern "C" fn(i32) -> *const u8;
const OFF_BODY_BULLET: usize = 0x1fc; // u8: 1 on every projectile FireShell creates
const OFF_BODY_ALIGNMENT: usize = 0x248; // f32: side of whoever fired it (< 0 = the enemy)
const OFF_BODY_B2: usize = 0x178; // b2Body*
const OFF_B2_VEL_X: usize = 0x40; // b2Body::m_linearVelocity (game velocity x 0.05)
const OFF_B2_VEL_Y: usize = 0x44;
const B2_TO_GAME: f32 = 20.0;
/// Slower bodies with the bullet flag (spent, falling) are not worth dodging.
const MIN_SHELL_SPEED: f32 = 150.0;
/// v1.33.0: a rocket (a bullet body fired by an enemy carrying rocket launchers, foes.rs) counts from this speed: the
/// RSZO 220's rockets leave at 150 u/s (the game's ammo table), under MIN_SHELL_SPEED.
const MIN_ROCKET_SPEED: f32 = 40.0;
/// v1.33.0: a rocket is sidestepped (rule 4.) from this many seconds before its closest approach (shells:
/// shell_dodge_horizon), with the ship's own velocity in the path (a slow rocket meets the ship where it will be).
const ROCKET_HORIZON: f32 = 4.0;
/// v1.33.0: rocket bodies already logged (ROCKET line, debug_log).
static ROCKETS_SEEN: Mutex<Option<HashMap<usize, f64>>> = Mutex::new(None);
/// Outside a retreat, caution never pushes the ship further than this share of its own weapon reach.
const FIRING_SHARE: f32 = 0.85;
/// While falling back, every enemy closer than this pushes the ship away.
const RETREAT_RANGE: f32 = 3000.0;
/// Above this y (y grows downward) the keep-away never pushes the ship further down (hf_ai's tactical floor). UNDER (47.) alone may go lower, down to UNDER_FLOOR_Y.
const GROUND_FLOOR_Y: f32 = -250.0;
/// Above this (y < -1650) nothing pushes the ship further up; the arena ceiling is about -2000 (v0.53: was -1750).
const CEILING_Y: f32 = -1650.0;
/// The push back from the ceiling, at full strength, is this many times the side edges' (v0.53: a ship stayed
/// pinned at y -1990 for 5 s despite it).
const CEILING_STRENGTH: f32 = 2.0;
/// High guard (v0.53): above this y, fleeing the enemies (keep-away, fallback flight, the stock stand-off from the
/// target) never pushes further up; that upward part turns sideways, over HIGH_GUARD_FADE units. Artillerie allies
/// climbed from y -1150 to the ceiling away from enemies below them, every target of this mod pointing down.
const HIGH_GUARD_Y: f32 = -1300.0;
const HIGH_GUARD_FADE: f32 = 200.0;
/// v1.21.4 (Stereosourcil's corrections, 19:00 log: "le plafond était encore loin"): the dodges (ANTI, MBEAM, every user of
/// `anti_bad`) see "up" as blocked only when the ship would be above this within CLIMB_LOOKAHEAD (was HIGH_GUARD_Y
/// -1300, made for fleeing pushes). The arena ceiling is about -2000 (highest ships seen: -1987). Combat 3 +83.5 s: A1
/// at y -1227 climbing lost its held side (up "blocked") and reversed into the gun's next shot; combat 4 +57.2 s: A1
/// at y -1509 beamed down instead of up.
const DODGE_HIGH_Y: f32 = -1750.0;
/// v1.21.7 (Stereosourcil's correction, 20:32 log combat 1 +26.9 s, "sidestep classique et s'éloigne des autres ennemis.
/// Erreur bidon"): the dodges (`anti_bad`) see a side edge as blocking only within this of it (was WALL_GUARD_MIN 600,
/// made for fleeing pushes): A1 at x ~ -880 found its left side "blocked" and accelerated right instead.
const DODGE_WALL_MIN: f32 = 300.0;
/// Wall guard (v0.54): with less than WALL_GUARD_ROOM to a side edge, the flight's push toward it fades, to nothing
/// at WALL_GUARD_MIN, and turns vertical, away from the group's height. A Standard ally fled into the left wall
/// (x -1000, enemies at x -200) and died there to three missiles with no room left.
const WALL_GUARD_ROOM: f32 = 1100.0; // v0.65: was 1000
/// Engage (v0.56): unthreatened (pressure below ENGAGE_PRESSURE, no missile, no shell) and with no enemy within
/// ENGAGE_SHARE of its own reach, an ally leaves the stock AI to close in: no open-space point, no crossing, no
/// crowd push. One sat idle at the far end of the arena while the player was surrounded in a corner.
const ENGAGE_PRESSURE: f32 = 1.0;
const ENGAGE_SHARE: f32 = 0.9;
const WALL_GUARD_MIN: f32 = 600.0; // v0.65: was 300 (35 % of the damage was taken within 600 of a side edge)
/// Above this, sidesteps prefer going down rather than up.
const HIGH_Y: f32 = -1400.0;
/// Below this (y > -400), emergency sidesteps always break upward.
const LOW_Y: f32 = -400.0;
/// The arena is about x = -1500..1500: past +-EDGE_X the ship is pushed back in, at full strength EDGE_DEPTH further.
const EDGE_X: f32 = 1150.0;
const EDGE_DEPTH: f32 = 300.0;
/// Strength of the push back from the ceiling and the side edges (times the stock steering).
const BOUNDARY_WEIGHT: f32 = 3.0;
/// Two enemies count as "on both sides" when the angle between them, seen from the ship, is over ~110 degrees.
const FLANK_COS: f32 = -0.35;
/// Once really between two enemies (a quarter of the way from the threshold angle to dead in line), the flank push
/// is at least this share of its weight, however far they are.
const FLANK_MIN: f32 = 0.5;
/// The flank push may point down at full strength above this y, and not at all below FLANK_DOWN_NONE_Y (near the
/// ground): a ship already low left two enemies downward, into the ground and under incoming missiles.
const FLANK_DOWN_FULL_Y: f32 = -900.0;
const FLANK_DOWN_NONE_Y: f32 = -400.0;
/// v1.10.0, crossfire by position (Stereosourcil: "évite les tirs croisés"): aimed at by two guns whose lines are at least 60
/// degrees apart (sine XFIRE_SIN) but under the ~110 degrees of the flank rule (7.), a push of XFIRE_WEIGHT (half of
/// it at 60 degrees, all of it at 90) away from the middle of the two shooters: further from both, they end up on the
/// same side and one dodge crosses both lines (logs: under crossfire the allies crossed each line at 40 u/s, the
/// player at 95-105). Log: XFIRE.
const XFIRE_SIN: f32 = 0.866;
const XFIRE_WEIGHT: f32 = 3.0;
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
const ALIGN_WEIGHT: f32 = 6.0;
const ALIGN_GRID: f32 = 100.0;
const ALIGN_RANGE: f32 = 1500.0;
const ALIGN_COST: f32 = 50.0;
const ALIGN_LOW: f32 = -400.0;
const ALIGN_MIN_GAIN: f32 = 8.0;
const ALIGN_FULL_GAIN: f32 = 45.0;
/// Under an enemy (ALIGN): lower than it within this many units across.
const ALIGN_UNDER_X: f32 = 400.0;
/// v1.13.3 (11/12 19:14 log: both allies sat in the left third from +45 s to the end; ALIGN gave both the same
/// point): no ALIGN point within this of another friendly ship (the player included) or of the point another ally
/// is heading for (ALIGN_TARGETS, kept ALIGN_TARGET_SECONDS).
const ALIGN_FRIEND_GAP: f32 = 500.0;
const ALIGN_TARGET_SECONDS: f64 = 1.0;
static ALIGN_TARGETS: Mutex<Option<HashMap<usize, (f32, f32, f64)>>> = Mutex::new(None);
/// v1.14.3, MBEAM (Stereosourcil's missile dodge, log 11/12 20:40: 1 hit out of 51 missiles, 43 of 66 approaches under two
/// or more): from MBEAM_SECONDS before the soonest locked missile arrives, the course is square across the line from
/// the missile to the ship (his median 86-102 degrees from 3 s to 0.5 s; the allies 39-64: they fled at a slant), on
/// the side the ship already slides to, the other side if that one is blocked (wall, ground, high guard, enemy
/// group); within MBEAM_LEAN_SECONDS it leans MBEAM_LEAN_DEG toward the missile (cuts its path). Another missile
/// becoming the soonest: square to that one (he turned back in 18 of 66). Replaces the missile rules (MDASH, beam,
/// breaks) for that time; flares, MGUARD, GGUARD and the ground guard still apply. Switch: missile_beam.
const MBEAM_SECONDS: f32 = 3.0;
const MBEAM_LEAN_SECONDS: f32 = 1.0;
const MBEAM_LEAN_DEG: f32 = 10.0;
/// Both sides blocked: the blocked axis is taken out of the side kept, if this much is left.
const MBEAM_KEEP: f32 = 0.3;
/// v1.14.4 (log 11/12 21:28: an ally destroyed at 100 % after MBEAM turned it 180 degrees 0.6 s before the missile,
/// 140 -> 58 u/s; another hit at 74 u/s after a turn 2.5 s before): within this many seconds of the missile the side
/// is never changed; a blocked axis is only taken out. Stereosourcil's own turnarounds all ended 2 s or more before impact.
const MBEAM_LOCK_SECONDS: f32 = 2.0;
/// v1.16.5 (Stereosourcil, 4 corrections on the 10:14 log, 2 allies lost: MBEAM followed the slide down into the missile's
/// way, or toward the enemies; "il fallait remonter", "partir à droite... ça éloigne des ennemis"): a new missile's
/// side is (after the blocked sides) the one away from the nearest enemy within MBEAM_FOE_DISTANCE when the two sides
/// differ by at least MBEAM_FOE_COS along it, else the upper one when the beam is at least MBEAM_UP_MIN vertical, else
/// the slide. Inside the lock a fresh choice keeps a slide of MBEAM_LOCK_SLIDE u/s or more (no turnaround then).
const MBEAM_FOE_DISTANCE: f32 = 1500.0;
const MBEAM_FOE_COS: f32 = 0.25;
const MBEAM_UP_MIN: f32 = 0.3;
/// v1.21.8 (Stereosourcil, 20:48 log combat 1 +18.6 s: "prends aussi en compte la direction et où était le missile"): a new
/// MBEAM side goes first behind the missile's aim: the side opposite the way its heading leads the line of sight, when
/// that lead is at least this sine (~10 degrees) and the missile flies at MBEAM_LEAD_MIN_SPEED or more. A homing
/// missile aiming ahead of the ship has to turn the whole way back (why "behind its aim").
const MBEAM_LEAD_SIN: f32 = 0.17;
const MBEAM_LEAD_MIN_SPEED: f32 = 50.0;
/// v1.17.2: no longer used (a fresh choice inside the lock keeps the slide again, as in 1.14.4).
#[allow(dead_code)]
const MBEAM_LOCK_SLIDE: f32 = 150.0;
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
const MBEAM_DOWN_MAX: f32 = 0.5;
// v1.23.3 (autotest 14/12 23:15 log): 31 of 44 GGUARD starts came while MBEAM's side pointed at a close gun about to
// fire (allies then hit by 28 % of near shells at 83 u/s). A side within CLOSE_GUN_DEG of `close_gun` counts as
// blocked for MBEAM, like the enemy group (why "enemy group").
/// v1.17.2 (11:11 log: A2 under 5 missiles took a new side for each one in its last 1.5 s, down-right, up, up-left,
/// down-right, its slide fell from 211 u/s to nothing and it was destroyed; its first side was 9 degrees off Stereosourcil's
/// course): a new missile within this long (s) of the last MBEAM tick belongs to the same salvo and keeps its beam
/// direction (the side of the new missile's beam nearer to it).
const MBEAM_SALVO_GAP: f64 = 0.5;
/// v1.30.0 (Stereosourcil, 22:04 log combat 2, 22:06:58: A1 slid +145 u/s across the missile, MBEAM chose "behind its aim" 2.97 s
/// out, the ship braked 185 -> 63 u/s and was hit at 32 u/s, 100 -> 69 %): a fresh side that reverses the slide is only
/// taken when the turnaround can end before the missile, 2 x |slide| / MBEAM_TURN_DECEL + MBEAM_TURN_MARGIN seconds
/// (stop, then the same speed the other way; that ship braked ~117 u/s per second); else the slide is kept, unless an
/// edge blocks it (why "too late to turn").
const MBEAM_TURN_DECEL: f32 = 110.0;
const MBEAM_TURN_MARGIN: f32 = 0.5;
/// v1.32.0, SHELLTAP (Stereosourcil, 17/12: "pendant la glissade, quand je sens que les obus vont me toucher, j'ajuste
/// toujours en faisant des petits coups de boost"). His real games 12-17/12: with an enemy shell passing within 100 u in
/// the next 0.5 s he boosts 25 % of the time (allies 14 %), 54 % of those across the shell line with his slide. An
/// enemy shell whose path relative to the ship (own velocity included) passes within radius + SHELL_TAP_MARGIN in the
/// next SHELL_TAP_SECONDS: a SHELL_TAP_BOOST_SECONDS boost (boost::tap), course across the shell line toward the side
/// the ship will pass on (its slide), at most every SHELL_TAP_GAP. Not with a locked missile within MBEAM_SECONDS.
static SHELL_TAP: AtomicBool = AtomicBool::new(true);
const SHELL_TAP_SECONDS: f32 = 0.5;
const SHELL_TAP_MARGIN: f32 = 100.0;
const SHELL_TAP_BOOST_SECONDS: f64 = 0.3;
/// v1.33.0: under MBEAM, a shell tap only when the beam course is at least this aligned (cosine) with the side the
/// ship should pass on (the boost then carries it across the shell's line; never a reversal of the beam).
const MBEAM_TAP_COS: f32 = 0.3;
/// v1.34.0, MBEAM hold (Stereosourcil, 18:37 log, A2 hit by a salvo's 2nd missile at 49.86 s: the beam turned 45 deg
/// in its last second following the missile's line of sight and A2 fell from 152 to 50 u/s): a ship already crossing
/// the missile's line at this speed (u/s) toward the beam side keeps flying straight along its velocity at full power.
const MBEAM_HOLD_ACROSS: f32 = 100.0;
/// v1.35.1 (Stereosourcil's correction, 19:00 log combat 1 +11.0 s, A1: "missile verouillé très proche, danger soudain,
/// partir en travers en larguant des flares"): MBEAM took the left ("slide" at -3 u/s) toward the wall, then the 1.31.1
/// curve bent it down toward the missile coming from below (61 deg from it); his course was the other side, right
/// and up. Under this slide (u/s) the side is the one with more room (dodge_room_along, MBEAM_ROOM_GAP u more), else
/// the one away from the missile's height.
const MBEAM_SLIDE_MIN: f32 = 40.0;
const MBEAM_ROOM_GAP: f32 = 150.0;
/// v1.35.1: the curve never closes on the missile by more than this (sine, about 12 deg).
const MBEAM_CURVE_CLOSING: f32 = 0.2;
/// v1.34.0: per ship, (missile body, last tick held, hold start, across speed at the start), for the MBEAM hold lines.
static MBEAM_HOLDS: Mutex<Option<HashMap<usize, (usize, f64, f64, f32)>>> = Mutex::new(None);
const SHELL_TAP_GAP: f64 = 0.3;
/// Per ship: (tap until, next tap allowed, course x, y, shell line x, y, across speed at the start).
static SHELL_TAPS: Mutex<Option<HashMap<usize, (f64, f64, f32, f32, f32, f32, f32)>>> = Mutex::new(None);
/// v1.31.1 (Stereosourcil's correction, 17/12 17:35 log combat 3 +8.7 s: "il se dirige proche d'un ennemi"): a side is
/// blocked when the ship's path that way (own velocity + MBEAM_TURN_DECEL across, every 0.25 s up to
/// MBEAM_FOE_PATH_SECONDS) comes within MBEAM_FOE_CLEAR of an enemy and closer than it is now (by MBEAM_FOE_CLOSER).
/// Replaces the enemy-group centre test, which sat in empty space between enemies on both sides.
const MBEAM_FOE_PATH_SECONDS: f32 = 2.5;
const MBEAM_FOE_CLEAR: f32 = 400.0;
const MBEAM_FOE_CLOSER: f32 = 50.0;
/// v1.31.1 (same correction: "continuer son sens de glissade en faisant un virage, pas un demi-tour serré"): at
/// MBEAM_CURVE_SPEED or more, the beam course stays within MBEAM_CURVE_DEG of the velocity, turned toward the chosen
/// side; recomputed each tick, it makes a curve that keeps the speed instead of a square brake.
const MBEAM_CURVE_SPEED: f32 = 100.0;
const MBEAM_CURVE_DEG: f32 = 60.0;
/// v1.17.0, STRIKE (Stereosourcil, 10:14 log +95.0 s and +63.2 s: "l'ennemi vient de tirer et il est exposé, c'est le moment
/// de frapper"; both times he flew straight onto the nearest enemy, 640-700 u off, right after it fired): the nearest
/// enemy within STRIKE_RANGE with half of its guns or more STRIKE_START_SECONDS or more from a round (v1.17.2; was:
/// all of them, next_shot), no other shot at the
/// ship within STRIKE_SHOT_SECONDS and no missile locked: the course goes straight at it, with a sprint, until it can
/// fire again within STRIKE_END_SECONDS, something else comes, or the ship is within STRIKE_STOP of it.
const STRIKE_RANGE: f32 = 900.0;
// v1.26.0: the reload criterion (STRIKE_START_SECONDS 2, STRIKE_END_SECONDS 1.25) is replaced by STRIKE_START_DEG.
const STRIKE_SHOT_SECONDS: f32 = 1.5;
const STRIKE_STOP: f32 = 200.0;
/// v1.25.1, log only (Stereosourcil, 15/12: why does STRIKE never start? 0 in the 11:59 log's 30 battles): per allied tick,
/// the first STRIKE condition that failed, summed over all allies and logged every STRIKE_WHY_SECONDS of game time
/// (STRIKEWHY line). v1.26.0 slots: STRIKE_WHY_NAMES.
static STRIKE_WHY: Mutex<(f64, [u32; 11])> = Mutex::new((0.0, [0; 11]));
const STRIKE_WHY_SECONDS: f64 = 20.0;
/// v1.17.2, ISOLATED (Stereosourcil, 11:11 log +99.5 s: "l'allié est tout seul à rien faire, il aurait dû s'approcher de
/// l'ennemi le plus isolé"): nothing aimed at the ship, no shot due, no missile, no strike, no UNDER point: the course goes
/// to the enemy farthest from the other enemies (at least ISOLATED_GAP from them) until within ISOLATED_STOP of it
/// (STRIKE_RANGE: from there the strike can start).
/// v1.30.0: no longer used (the least exposed path decides, see ISOLATED_SAMPLES).
#[allow(dead_code)]
const ISOLATED_GAP: f32 = 800.0;
const ISOLATED_STOP: f32 = STRIKE_RANGE;
/// v1.30.0 (Stereosourcil, 22:04 log combat 2 +53.5 s: "il y a une ouverture, je me serais mis là pour sortir du bord et
/// m'approcher de la cible isolée E5 en restant peu exposé"; the gap rule took the enemy at the bottom right, A2 flew
/// down the right edge toward it and 1 to 3 guns aimed at it at once): the target is the enemy whose straight path is
/// the least exposed. A path's exposure: every armed enemy gun (the target's included) whose aim line passes within
/// the dodge tolerance of one of ISOLATED_SAMPLES + 1 points along it, within the dodge range, counts 1; a path
/// along a side edge (ship or target past EDGE_X, path within 45 degrees of vertical) or along the ground (both
/// below GROUND_FLOOR_Y - EDGE_DEPTH, within 45 degrees of horizontal) adds ISOLATED_EDGE_COST. Ties: the nearer one.
/// The target is kept ISOLATED_HOLD_SECONDS at least, then while its path is no more than ISOLATED_SWITCH_MARGIN
/// more exposed than the best one.
const ISOLATED_SAMPLES: u32 = 8;
const ISOLATED_EDGE_COST: f32 = 0.5;
const ISOLATED_HOLD_SECONDS: f64 = 2.0;
const ISOLATED_SWITCH_MARGIN: f32 = 0.5;
/// Per ally: the enemy it goes to, since when (logged once per approach).
static ISOLATED: Mutex<Option<HashMap<usize, (usize, f64)>>> = Mutex::new(None);
/// Per ally: the enemy it strikes (logged once per strike).
/// v1.26.0: (enemy, start time, start distance, start health) for the STRIKE end line.
/// v1.26.1: + last tick seen (an entry not refreshed for STRIKE_STALE_SECONDS is dropped without an end line).
static STRIKES: Mutex<Option<HashMap<usize, (usize, f64, f32, f32, f64)>>> = Mutex::new(None);
const STRIKE_STALE_SECONDS: f64 = 1.0;
/// v1.26.1 (Stereosourcil, 15/12, after 1.26.0: strikes lasted 1.5 s, ended by "aimed at" 101 / 186 times): once a strike
/// runs, an enemy aiming at the ship ends it only within this distance (the struck enemy itself: STRIKE_END_DEG).
const STRIKE_AIMER_NEAR: f32 = 600.0;
/// v1.26.0 (Stereosourcil, 15/12: "j'observe des ennemis qui n'ont pas tiré pendant au moins 8 secondes"; 1.25.2: the
/// test's 57 / 30 mm guns are ready again within 0.25 s after 93 % of salvos, so the reload criterion never held):
/// STRIKE starts when the nearest enemy's target (+0xb00) is not this ship and its guns' aim (+0xbf8) is at least
/// STRIKE_START_DEG off the line to the ship, and nobody aims at the ship; it ends when the enemy targets the ship,
/// its aim comes within STRIKE_END_DEG, or anything else ends it (shot due, missile, other aimer, distance).
const STRIKE_START_DEG: f32 = 45.0;
const STRIKE_END_DEG: f32 = 25.0;
/// STRIKE_WHY slot names (v1.26.0 conditions).
const STRIKE_WHY_NAMES: [&str; 11] =
    ["leaving", "no dodges", "missile", "shot due", "no enemy", "too far", "too close", "aimed at", "targets us", "aim close", "ok"];
/// ship -> (missile body, side +1/-1, time, beam x, beam y): the side kept for one missile; v1.17.2: the beam's world
/// direction is kept for the whole salvo
static MBEAM_SIDES: Mutex<Option<HashMap<usize, (usize, f32, f64, f32, f32)>>> = Mutex::new(None);
static MISSILE_BEAM: AtomicBool = AtomicBool::new(true);
/// v1.13.3, Stereosourcil (11/12): "il faut vraiment qu'ils s'éloignent de l'ennemi qui bientôt leur tire dessus, ils ont
/// trop souvent du mal à esquiver les tirs proches"; his correction at +24.9 s (19:14 log): same side across the
/// line as the mod, but away from the gun along it (the mod's course went toward it). Moving along the line of fire
/// changes nothing to the miss, and every 100 u gained gives the shell ~0.1 s more. The anticipation push gets this
/// much of the line's direction away from the gun (across part ~0.86 after normalising): for a close shot (flight
/// under anticipate::NEAR_FLIGHT, fired within ANTI_ALONG_LEAD), always; otherwise when the ally's ALIGN point lies
/// that way. Never toward the gun, never into a wall, the ground or the ceiling.
const ANTI_ALONG: f32 = 0.6;
const ANTI_ALONG_LEAD: f32 = 1.25;
/// v1.13.3: between shots, every enemy aiming at the ally (its aim line on it) within AWAY_AIM_DISTANCE pushes it
/// away, up to AWAY_AIM_WEIGHT at contact (CLOSE only acts within 450 u and ignores who aims). Log: AWAY.
const AWAY_AIM_DISTANCE: f32 = 800.0;
const AWAY_AIM_WEIGHT: f32 = 6.0;

/// v1.13.2: the narrowest arc (degrees) that holds every enemy seen from (x, y).
fn enemy_arc(x: f32, y: f32, enemies: &[(f32, f32)]) -> f32 {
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
/// Open space (v0.29): with at least OPEN_MIN_FOES enemies within OPEN_TRIGGER, during a retreat or near a boundary,
/// the ship heads for the point of a grid inside the arena that is farthest from the nearest enemy. Fleeing straight
/// away from a group always ended against a wall or in a corner.
const OPEN_TRIGGER: f32 = 1800.0;
const OPEN_MIN_FOES: usize = 2;
/// The grid stays out of the corners (|x| > 1000 below y -450 or above -1550) and off the edges.
const OPEN_X: [f32; 9] = [-1000.0, -750.0, -500.0, -250.0, 0.0, 250.0, 500.0, 750.0, 1000.0];
/// v0.61: no point above HIGH_GUARD_Y (was up to -1450): with ~2 s of vertical lag the ship overshot to the ceiling.
const OPEN_Y: [f32; 4] = [-650.0, -850.0, -1050.0, -1250.0];
/// A point is worth less when the straight way there passes closer than this to an enemy (go around, not through).
const OPEN_PATH_CLEAR: f32 = 600.0;
const OPEN_PATH_PENALTY: f32 = 2.0;
/// The point kept from the last frame gets this bonus, so the choice does not flicker between two near-equal points.
const OPEN_STICKY: f32 = 150.0;
/// No push when the ship already has nearly as much room where it is.
const OPEN_GAIN_MIN: f32 = 200.0;
/// Full push this far or more from the point.
const OPEN_RAMP: f32 = 400.0;
/// Near a boundary: beyond this |x|, or lower than OPEN_NEAR_LOW_Y, or higher than OPEN_NEAR_HIGH_Y.
const OPEN_NEAR_X: f32 = 850.0;
const OPEN_NEAR_LOW_Y: f32 = -500.0;
const OPEN_NEAR_HIGH_Y: f32 = -1500.0;
/// Open space: a point this close to another friendly ship, or to the point another ally already picked, is worth
/// less (two allies fleeing the same enemies picked the same point, v0.29).
const OPEN_FRIEND_CLEAR: f32 = 600.0;
const OPEN_FRIEND_PENALTY: f32 = 1.5;
/// Height (v0.49): a spot more than this above the enemies' mean height loses OPEN_HEIGHT_PENALTY per unit.
const OPEN_HEIGHT_FREE: f32 = 350.0;
const OPEN_HEIGHT_PENALTY: f32 = 1.0;
/// Spacing (v0.30): allied AI ships keep at least this far from every other friendly ship (one salvo, two hits).
const SPACING_RANGE: f32 = 700.0;
/// v0.95 (19 logs, 27-28/11): within 300 units of another friendly ship the allies took 2 to 4 times the damage at the
/// same number of guns on them (aimed at by 2+: 19.2 %/min against 7.3 at 300-500 u; by none: 12.6 against 1.6-3.1),
/// and the spacing push (~2 at 250 u) lost to every other push. Closer than CLOSE_SPACING_RANGE an extra push grows
/// to CLOSE_SPACING_WEIGHT at CLOSE_SPACING_FULL (log: SPREAD); the shell swerve ranks the headings that bring the ship
/// within SWERVE_FRIEND_CLEAR of a friendly ship in SWERVE_FRIEND_SECONDS after the others with as few hits.
const CLOSE_SPACING_RANGE: f32 = 350.0;
const CLOSE_SPACING_FULL: f32 = 150.0;
const CLOSE_SPACING_WEIGHT: f32 = 12.0;
const SWERVE_FRIEND_CLEAR: f32 = 300.0;
const SWERVE_FRIEND_SECONDS: f32 = 1.0;
/// v0.95 (more boost; the enemy gun aim breaks above ~225 u/s: the player took 10.5-11.7 %/min under shells below
/// 225 u/s, 2.2 at 225-260, 0 above): under fire (aimed at or shells coming), going the way the course leads and below
/// FAST_BOOST_MAX_SPEED, boost along (was only aimed at by three or more), never toward the enemy group (log: FBOOST).
const FAST_BOOST_MAX_SPEED: f32 = 260.0;
/// Sideways escape (v0.31): falling back while low (lower than SIDEWAYS_LOW_Y) with the enemies' average position
/// more than SIDEWAYS_ABOVE higher, the whole flight goes left or right: fleeing away from a group above means
/// diving into the ground. Away from the group's side, unless that leaves less than SIDEWAYS_MIN_ROOM to the edge.
const SIDEWAYS_LOW_Y: f32 = -800.0;
const SIDEWAYS_ABOVE: f32 = 250.0;
const SIDEWAYS_MIN_ROOM: f32 = 400.0; // v0.56: back from 1000 (v0.54), which sent the flight under the group
/// The same high up (v0.33): higher than SIDEWAYS_HIGH_Y with the group more than SIDEWAYS_ABOVE lower, fleeing
/// away from it meant climbing into the ceiling.
const SIDEWAYS_HIGH_Y: f32 = -1300.0;
/// Fleeing sideways higher than this, part of the flight goes back down toward the middle (v0.35): with no
/// vertical part at all the stock AI kept the ship pinned under the ceiling (y -1950..-1987) for seconds.
#[allow(dead_code)]
const SIDEWAYS_CEILING_Y: f32 = -1650.0;
const SIDEWAYS_DESCENT: f32 = 0.6;
/// Descent share at SIDEWAYS_HIGH_Y, growing to SIDEWAYS_DESCENT at CEILING_Y (v0.44).
const SIDEWAYS_DESCENT_MIN: f32 = 0.15;
/// A fall-back from pressure alone ends after this many seconds if the ship lost no part meanwhile (v0.44)...
const UNHURT_RETREAT_SECONDS: f64 = 8.0;
/// ...and pressure alone cannot start another one for this long, unless it loses parts.
const UNHURT_COOLDOWN_SECONDS: f64 = 10.0;
/// v0.70: the unhurt return to the fight only below this many times the retreat pressure.
const UNHURT_MAX_PRESSURE: f32 = 2.0;
/// Parts lost (fraction) that count as being hurt.
const UNHURT_TOLERANCE: f32 = 0.005;
/// Sliding along a side wall goes away from the group vertically once it is at least this much higher or lower.
const WALL_SLIDE_MIN_DY: f32 = 100.0;
/// Missile room (v0.32): with a guided missile locked on the ship at any distance, it heads for the maneuvering box
/// (|x| < ROOM_X, ROOM_HIGH_Y < y < ROOM_LOW_Y), full push ROOM_RAMP or more outside it, to have room to break.
const ROOM_X: f32 = 1000.0;
const ROOM_LOW_Y: f32 = -800.0;
const ROOM_HIGH_Y: f32 = -1400.0;
const ROOM_RAMP: f32 = 300.0;
/// Sidestep turned toward the box: engine boost once the first missile is this close (seconds).
#[allow(dead_code)] // v0.80: the missile boost now waits for the last 1.2 s
const ROOM_BOOST_SECONDS: f32 = 3.0;
/// Dodging along the heading: the heading must cross the projectile's path by at least this much (sin 30 deg).
const ALONG_MIN_CROSS: f32 = 0.5;
/// Smoothing of the push (v0.40): about this long to turn to a new push; restarted after a gap this long.
const SMOOTH_SECONDS: f64 = 0.5;
const SMOOTH_RESET_S: f64 = 1.0;
/// While retreating, within this of the ceiling, the ground guard or a side edge the flight from the enemies slides
/// along that boundary instead of pushing into it.
#[allow(dead_code)]
const SLIDE_ROOM: f32 = 300.0;
/// The arena's real side edges (x).
const ARENA_X: f32 = 1500.0;
/// v1.12.1: a dodge or sprint going down is allowed while this much room (the ~50 u the dodge wants plus 100 of margin)
/// and DOWN_BRAKE_SECONDS of the current fall stay above GROUND_FLOOR_Y. Before: never below y -550 (GROUND_FLOOR_Y -
/// SLIDE_ROOM); log of 10/12 20:51: an ally climbing at 200 u/s at y -477, mid-map, led upward by the guns, could not
/// reverse down and took the next volley (engines 235 -> 1073 deg).
const DOWN_ROOM: f32 = 150.0;
const DOWN_BRAKE_SECONDS: f32 = 1.0;
/// v1.12.1 ground guard: at its current fall speed, the ship would pass GROUND_FLOOR_Y within this many seconds.
const GROUND_LOOKAHEAD: f32 = 2.0;
/// Falling at this speed (u/s) or more, the course is turned fully up; slower, in proportion (at least GROUND_UP_MIN).
const GROUND_FALL_SPEED: f32 = 120.0;
const GROUND_UP_MIN: f32 = 0.3;

/// v1.12.1: no room to go down here (position y `sy`, vertical speed `vy`, + = down).
fn down_blocked(sy: f32, vy: f32) -> bool {
    sy + DOWN_ROOM + vy.max(0.0) * DOWN_BRAKE_SECONDS > GROUND_FLOOR_Y
}
/// A safe open-space point (v0.45) stays at least this far above (or below) the enemy group, like the ship.
const OPEN_SAFE_DY: f32 = 300.0;
/// Middle height the slide heads for when it has no better clue (the ground's height changes from map to map).
const MID_Y: f32 = -1000.0;
// v0.21 also turned half the blocked push back toward the middle: it sent retreating ships back at the enemies
// (5 losses in 10 fights), so v0.22 slides along the boundary only, as v0.20 did.
/// Several missiles at once (v0.42): the soonest one decides the break, the others count for this share.
const MISSILE_OTHERS_SHARE: f32 = 0.3;
/// A missile break leading toward the enemy group takes the other side of the missile's path while the ship is
/// within this (sine of the angle) of the path; further off, crossing the path would be worse.
const MISSILE_FLIP_OFF_PATH: f32 = 0.35;
/// A locked missile's sidestep builds up over its last this-many seconds before impact.
const MISSILE_BREAK_SECONDS: f32 = 2.0;
/// Closing speeds below this count as this (a missile turning around is still a threat).
const MISSILE_MIN_CLOSING: f32 = 200.0;
/// v1.21.3: the missile sidestep takes the side the ship will be on at impact, looking at most this far ahead.
const MISSILE_SIDE_LOOKAHEAD_MAX: f32 = 3.0;
/// Boost when a locked missile's urgency (0 at 2 s from impact, 1 at impact) or a shell's threat (1 = dead centre,
/// right now) is above these.
const BOOST_MISSILE_URGENCY: f32 = 0.25; // v0.55: was 0.4 (1.2 s); a chasing missile held at 1.2 s
/// A locked missile closer than this (seconds to impact) cuts the flight to MISSILE_FLIGHT_SHARE of its strength: the
/// sidestep decides (v0.55: fleeing straight ahead, a ship kept a missile 1.2 s behind it for 4 s and died).
const MISSILE_FLIGHT_SECONDS: f32 = 2.0;
/// v1.14.1 (Stereosourcil's corrections, 11/12 20:11 log, +71 / +73 s: a slow missile from above, the shot anticipation took
/// the ally up toward it, then into the wall; hit at +74.7 s): a locked missile arriving within this many seconds makes
/// the shot anticipation pick the side away from it (anticipate.rs "missile").
const MISSILE_SIDE_SECONDS: f32 = 4.0;
/// v1.14.1: a locked missile arriving within MISSILE_GUARD_SECONDS, the final course is never within
/// MISSILE_GUARD_DEG of the direction to it (at +73.9 s the course went straight up at the missile, 0.9 s away); it is
/// turned to the edge of that cone, on the side it already leans. The ground guard still comes after. Log: MGUARD.
const MISSILE_GUARD_SECONDS: f32 = 2.0;
const MISSILE_GUARD_DEG: f32 = 60.0;
/// v1.21.5 (OWNM): after its own missile launch, this long (s) with the course kept this far (deg) from its target.
const OWN_MISSILE_SECONDS: f64 = 1.5;
const OWN_MISSILE_DEG: f32 = 60.0;
/// v1.14.2 (Stereosourcil's correction, log 11/12 20:40, A1 +71.5 s: "il fallait descendre ... éloignement de l'ennemi (il
/// était trop près!)"): a gun within CLOSE_GUN_DISTANCE aiming at the ship and firing within CLOSE_GUN_SECONDS turns
/// off the rules that send the ship up (WALL-UP, the "never under the enemies" side_up / under_foes), and the final
/// course never points within CLOSE_GUN_DEG of that gun (tag GGUARD). The mod's course went straight at a gun 290 u
/// away (wall slide up, toward the enemies' height).
const CLOSE_GUN_DISTANCE: f32 = 450.0;
/// v1.23.2 (autotest 14/12, 22:42 + 22:59 logs): under GGUARD allies were hit by 30 % of near shells at 83 u/s (18 % at
/// 112 u/s otherwise, same flight times). The cone edge followed the course's lean, which could turn the ship against
/// its own slide. Now the edge on the side the ship already slides across the gun line, from this speed (u/s).
const CLOSE_GUN_SLIDE: f32 = 40.0;
/// v1.14.2, UNDER (Stereosourcil, 11/12: "se mettre sous un ennemi, quand la menace est absente, est une opportunité
/// excellente si l'allié en question tire bientôt"; "une manœuvre courte et agressive ... au ras du sol"): no enemy
/// shot due within anticipate::LEAD, no missile on the ally, one of its guns firing within UNDER_FIRE_SECONDS: it
/// heads for UNDER_DEPTH under the nearest enemy within UNDER_RANGE (never lower than UNDER_FLOOR_Y, at least
/// UNDER_MIN_GAP under it), push UNDER_WEIGHT; ALIGN, AWAY, CLOSE and the room-to-break push are off meanwhile. It
/// replaces the get-under push BELOW (removed). Tag UNDER.
const UNDER_FIRE_SECONDS: f32 = 2.0;
/// v1.14.3 (Stereosourcil, 11/12: "si l'allié est au-dessus, inutile de faire la manœuvre, risque de manquer de temps";
/// "se mettre en position de combat rapprochée pour lâcher une salve dévastatrice"): only an enemy higher than the
/// ally, a point reached within UNDER_REACH_SECONDS (at the ally's speed, at least UNDER_MIN_SPEED), and at least
/// half of its guns ready within UNDER_FIRE_SECONDS (was: one gun).
const UNDER_REACH_SECONDS: f32 = 2.0;
const UNDER_MIN_SPEED: f32 = 150.0;
const UNDER_RANGE: f32 = 800.0;
const UNDER_DEPTH: f32 = 300.0;
const UNDER_FLOOR_Y: f32 = -150.0;
const UNDER_MIN_GAP: f32 = 150.0;
/// v1.15.0, OVER (Stereosourcil, 12/12: "appliquer la même règle de under, mais cette fois au-dessus, à condition qu'il n'y
/// ait pas d'armure [au-dessus]"): UNDER's mirror, OVER_HEIGHT above the nearest enemy lower than the ally whose top
/// cover (foes.rs: share of its columns whose highest part is armour) is under `over_top_armor_max`; never higher
/// than OVER_CEIL_Y; same conditions otherwise (nothing coming, half of the guns ready, point within reach). Tag OVER.
const OVER_HEIGHT: f32 = 300.0;
const OVER_CEIL_Y: f32 = CEILING_Y + 100.0;
static OVER_TOP_ARMOR_MAX: AtomicU32 = AtomicU32::new(0x3e80_0000); // 0.25
/// v1.15.0 (Stereosourcil, 12/12: an enemy with 180 mm guns, "garder les distances et ne faire aucune manoeuvre aggressive
/// approchée"): no UNDER / OVER point within this distance of a heavy enemy (foes.rs), and every ally is pushed off a
/// heavy enemy closer than this (the CLOSE push, 35., with this range instead of CLOSE_DISTANCE).
const HEAVY_DISTANCE: f32 = 800.0;
const UNDER_WEIGHT: f32 = 6.0;
/// Within this distance of its point the push fades (no circling around it).
const UNDER_ARRIVE: f32 = 150.0;
const CLOSE_GUN_SECONDS: f32 = 1.25;
const CLOSE_GUN_DEG: f32 = 60.0;
/// v1.23.4 (autotest 14/12, 23:15-23:48 logs): under GGUARD allies and the autopiloted player were both hit by 26 %
/// of near shells, even at 121 u/s: a course 60 deg off the gun still closes on it at half speed. GGUARD's final
/// course now stays this far (deg) from the gun: never closing on it (Stereosourcil 11/12: "éloignement de l'ennemi").
/// MBEAM's close-gun block keeps CLOSE_GUN_DEG.
/// v1.23.5: back to 60 (00:05 log, 90 deg: failures 16 / 30, missiles on allies 12 / 91 hit, GGUARD still 32 %).
const CLOSE_GUN_GUARD_DEG: f32 = 60.0;
/// v1.14.2 (Stereosourcil, same log, A1 +99.5 s: "plus de vitesse l'aurait sauvé"): a sprint for a shot is no longer cut for
/// a course toward the enemy group unless an enemy lies within SPRINT_FOE_AHEAD_DISTANCE ahead (within ~60 degrees of
/// the course). 51 of 91 sprints were cut there, 13 only by heat; allies' top speeds 162 u/s (p90), player 217.
const SPRINT_FOE_AHEAD_DISTANCE: f32 = 450.0;
const SPRINT_FOE_AHEAD_COS: f32 = 0.5;
const MISSILE_FLIGHT_SHARE: f32 = 0.25;
const BOOST_SHELL_THREAT: f32 = 0.5;
/// Falling back (v0.59), a shell passing within this share of the dodge lane is dodged on the side of the flight.
const SHELL_FLIGHT_FLIP: f32 = 0.5;
/// Waypoint the game stores after every steering stage, hf_ai's included (read only, for the log; v0.59).
/// Stray missiles (v0.58): an enemy missile locked on another ship counts when its straight path passes within
/// half the ship's size plus STRAY_MARGIN in the next STRAY_HORIZON seconds.
const STRAY_HORIZON: f32 = 2.0;
const STRAY_MARGIN: f32 = 150.0;
/// v1.0 (loose missiles): a missile that targeted a friendly ship (the player's or an ally) in the last this many
/// seconds is still a threat when it no longer targets anyone. The game's missiles let go of their target 0.3-1 s
/// before contact (100 u from the ship's centre in the median, MEND lines of the 28/11 16:25 log: 24 ends out of 29)
/// and fly on straight; the allies forgot them at once (one turned and boosted along the missile's line after it
/// let go 191 u away: -17 %). The stray rule above never saw them either: the side flag it tested is 0 on missiles.
const MISSILE_MEMORY_SECONDS: f64 = 2.0;
/// v1.35.2: a missile not locked on the ship: under this offset (u) from its path the side follows the slide.
const STRAY_SIDE_MIN: f32 = 10.0;
/// v1.35.3: a friendly missile is dodged like a stray, except the ship's own launch of the last this many seconds while
/// it is within ALLIED_MISSILE_OWN_DISTANCE u.
const ALLIED_MISSILE_OWN_SECONDS: f64 = 0.5;
const ALLIED_MISSILE_OWN_DISTANCE: f32 = 300.0;
/// v1.35.2: last side reason logged per (ship, missile body).
static STRAY_SIDES: Mutex<Option<HashMap<(usize, usize), &'static str>>> = Mutex::new(None);

/// v1.35.2: logs the side taken for a missile not locked on the ship, once per reason change (debug_log).
fn note_stray_side(creature: usize, body: usize, why: &'static str, now_off: f32, pred: f32, t: f32, allied: bool) {
    if !DEBUG_LOG.load(Ordering::Relaxed) {
        return;
    }
    let Ok(mut g) = STRAY_SIDES.try_lock() else {
        return;
    };
    let m = g.get_or_insert_with(HashMap::new);
    if m.len() > 256 {
        m.clear();
    }
    if m.get(&(creature, body)) == Some(&why) {
        return;
    }
    m.insert((creature, body), why);
    let now = unsafe { read::<f64>(CLOCK) };
    log::info!("hf_elite_pilots: STRAY {creature:#x} t {now:.2} | missile {body:#x} in {t:.2} s | offset {now_off:+.0} u, at impact {pred:+.0} u | {why}{}", if allied { " | allied missile" } else { "" });
}
/// Below this (y > -150) the ship is pushed back up, at full strength LOW_DEPTH further down (-300 before v0.32;
/// lower now, missile room below makes up for it).
const LOW_FLOOR_Y: f32 = -150.0;
const LOW_DEPTH: f32 = 300.0;
#[allow(dead_code)]
const OFF_TARGET: usize = 0xb00; // Creature*: the ship's current target

// ---- Creature offsets (same values as hf_ai's native_layout) ----
const OFF_SIDE: usize = 0xad4; // f32: > 0 = player's side
const OFF_AI_FLAG: usize = 0xbd4; // u8: 0 = flown by a player
const OFF_ORDER_ROLE: usize = 0xd70; // i32: 2 = bombing / strike-retreat
const OFF_REACH_0: usize = 0x1838; // f32: weapon reach, group 0
const OFF_REACH_1: usize = 0x183c; // f32: weapon reach, group 1
const OFF_CODE: usize = 0x28; // u8 class bits: & 0x2f == 0x2f for a ship
const OFF_STATE: usize = 0x48; // i32: 0 = not in the level
const OFF_DRIVER_STATE: usize = 0xbdc; // i32: 6 / 7 = dead or gone
const OFF_MODE: usize = 0xb48; // i32: 1 = airborne combat
const OFF_POS_X: usize = 0x1840; // f32 bounding-box centre
const OFF_POS_Y: usize = 0x1844;
const OFF_RADIUS: usize = 0x1850; // f32 bounding radius
const OFF_AI_AIM: usize = 0xbf8; // [f32; 2] aim direction of an AI ship's guns
const OFF_PARTS_NOW: usize = 0x16a0; // i32 parts left (AiShipTick divides it by +0x1984)
const OFF_PARTS_START: usize = 0x1984; // i32 parts at the start
const OFF_NODE_OWNER: usize = 0xb8; // owner node of a part
const OFF_BODY_STATS_ID: usize = 0x188; // i32 part definition index
const OFF_BODY_TARGET: usize = 0x498; // missile target node
const OFF_BODY_POS_X: usize = 0x128;
const OFF_BODY_POS_Y: usize = 0x12c;
const OFF_STATS_CATEGORY: usize = 0xb0;

// ---- Profiles ----
pub(crate) const PROFILE_STANDARD: u32 = 0;
pub(crate) const PROFILE_ARTILLERY: u32 = 1;

/// Profile of ships nobody chose a profile for.
static DEFAULT_PROFILE: AtomicU32 = AtomicU32::new(PROFILE_STANDARD);
/// Profiles chosen on the planning screen, by ship. The card's ship is the creature that flies in the battle
/// (hf_ally's plane armaments rely on the same identity), and ships persist across battles.
static PROFILES: Mutex<Option<HashMap<usize, u32>>> = Mutex::new(None);

static ARTILLERY_FACTOR: AtomicU32 = AtomicU32::new(0);
static ARTILLERY_MAX: AtomicU32 = AtomicU32::new(0);
/// standard_min_standoff (f32 bits), 0 = off.
static STANDARD_MIN_STANDOFF: AtomicU32 = AtomicU32::new(0);
static KEEP_AWAY: AtomicU32 = AtomicU32::new(0);
static KEEP_AWAY_WEIGHT: AtomicU32 = AtomicU32::new(0);
static REACH_MARGIN: AtomicU32 = AtomicU32::new(0);
static DODGE_WEIGHT: AtomicU32 = AtomicU32::new(0);
static DODGE_RANGE: AtomicU32 = AtomicU32::new(0);
static DODGE_TOLERANCE: AtomicU32 = AtomicU32::new(0);
static MISSILE_WEIGHT: AtomicU32 = AtomicU32::new(0);
static MISSILE_RANGE: AtomicU32 = AtomicU32::new(0);
static CAUTION_GAIN: AtomicU32 = AtomicU32::new(0);
static RETREAT_HEALTH: AtomicU32 = AtomicU32::new(0);
static PRESSURE_GAIN: AtomicU32 = AtomicU32::new(0);
static PRESSURE_MEMORY: AtomicU32 = AtomicU32::new(0);
static RETREAT_PRESSURE: AtomicU32 = AtomicU32::new(0);
static DAMAGE_PRESSURE: AtomicU32 = AtomicU32::new(0);
static RETREAT_MIN_SECONDS: AtomicU32 = AtomicU32::new(0);
static DEBUG_LOG: AtomicBool = AtomicBool::new(false);
/// v1.5: MWIDE / MKEEP / MBEND on (config missile_wide_turns).
static MISSILE_FLIGHT_RULES: AtomicBool = AtomicBool::new(true);
/// v1.5: RELOAD on (config reload_keep_away).
static RELOAD_RULE: AtomicBool = AtomicBool::new(true);
static STANDARD_RETREAT: AtomicBool = AtomicBool::new(true);
static STANDARD_DODGE: AtomicBool = AtomicBool::new(true);
static SHELL_WEIGHT: AtomicU32 = AtomicU32::new(0);
static SHELL_HORIZON: AtomicU32 = AtomicU32::new(0);
static SHELL_MARGIN: AtomicU32 = AtomicU32::new(0);
static SHELL_PRESSURE: AtomicU32 = AtomicU32::new(0);
static REGROUP_WEIGHT: AtomicU32 = AtomicU32::new(0);
static FLANK_WEIGHT: AtomicU32 = AtomicU32::new(0);
static FLANK_RANGE: AtomicU32 = AtomicU32::new(0);
static CROWD_WEIGHT: AtomicU32 = AtomicU32::new(0);
static LOW_WEIGHT: AtomicU32 = AtomicU32::new(0);
static OPEN_WEIGHT: AtomicU32 = AtomicU32::new(0);
static SPACING_WEIGHT: AtomicU32 = AtomicU32::new(0);
static ROOM_WEIGHT: AtomicU32 = AtomicU32::new(0);
static CROWD_RANGE: AtomicU32 = AtomicU32::new(0);
static REGROUP_DISTANCE: AtomicU32 = AtomicU32::new(0);
/// Scratch shared with the steering trampoline: the summed steering vector (x, y) in and out.
static STEER: [AtomicU32; 2] = [AtomicU32::new(0), AtomicU32::new(0)];
static SUPPORTED: AtomicBool = AtomicBool::new(false);
static LOGGED_PANIC: AtomicBool = AtomicBool::new(false);

/// Scratch slot shared with the trampoline: the stand-off distance in, the (possibly changed) distance out.
static STANDOFF: AtomicU32 = AtomicU32::new(0);

pub(crate) fn profile_name(profile: u32) -> &'static str {
    if profile == PROFILE_ARTILLERY {
        "artillerie"
    } else {
        "standard"
    }
}

/// The profile of `ship`. Game thread only (the planning screen and the AI tick both run there): `try_lock`
/// never waits, and falls back to the default.
pub(crate) fn profile_of(ship: usize) -> u32 {
    let default = DEFAULT_PROFILE.load(Ordering::Relaxed);
    match PROFILES.try_lock() {
        Ok(guard) => match &*guard {
            Some(map) => map.get(&ship).copied().unwrap_or(default),
            None => default,
        },
        Err(_) => default,
    }
}

pub(crate) fn set_profile(ship: usize, profile: u32) {
    if let Ok(mut guard) = PROFILES.lock() {
        guard.get_or_insert_with(HashMap::new).insert(ship, profile);
    }
}

fn fload(a: &AtomicU32) -> f32 {
    f32::from_bits(a.load(Ordering::Relaxed))
}

// ---- Config ----
#[derive(Serialize, Deserialize)]
#[serde(default)]
struct Config {
    enabled: bool,
    /// "standard" or "artillerie" (also "artillery"): profile of a ship until its button is clicked.
    default_profile: String,
    /// Stand-off distance = this x max weapon reach (stock is 0.35).
    artillery_reach_factor: f32,
    /// Upper bound of the artillery stand-off distance (stock cap is 1000).
    artillery_max_distance: f32,
    /// Artillerie: enemies closer than this (game units) push the ship away; 0 turns the keep-away off.
    artillery_keep_away: f32,
    /// Artillerie: strength of that push against the stock steering (1 = as strong as all stock steering together).
    artillery_keep_away_weight: f32,
    /// Artillerie: also stay outside each enemy's own weapon reach x this (0 = ignore enemy reach).
    artillery_enemy_reach_margin: f32,
    /// Artillerie: strength of the sidestep off an enemy's aim line (0 = off), how far down the line it counts,
    /// and how wide the line is (game units, plus half the ship's size).
    artillery_dodge_weight: f32,
    artillery_dodge_range: f32,
    artillery_dodge_tolerance: f32,
    /// Artillerie: strength of the sidestep from guided missiles locked on the ship (0 = off) and from how far.
    artillery_missile_weight: f32,
    artillery_missile_range: f32,
    /// Artillerie: extra caution as the ship loses parts (keep-away, its strength and the stand-off grow by
    /// 1 + this x the lost fraction).
    artillery_caution: f32,
    /// Artillerie: below this fraction of its parts the ship falls back (stand-off at its maximum, every enemy
    /// within 3000 units pushes it away). 0 = never.
    artillery_retreat_health: f32,
    /// Artillerie: caution from recent danger (enemies aiming at it + 2 x missiles locked on it): keep-away, its
    /// strength and the stand-off grow by up to 1 + this. 0 = off.
    artillery_pressure_gain: f32,
    /// Artillerie: seconds over which that danger is remembered (smoothing).
    artillery_pressure_memory: f32,
    /// Artillerie: falls back while the remembered danger is at least this (comes back below half). 0 = never.
    artillery_retreat_pressure: f32,
    /// Damage taken counts in the danger: this x 1 for every 2 % of the ship's parts lost per second. 0 = ignore.
    artillery_damage_pressure: f32,
    /// A fall-back lasts at least this many seconds.
    artillery_retreat_min_seconds: f32,
    /// Standard ships dodge too (aim lines, missiles, shells), always; their stand-off and keep-away stay stock.
    standard_dodge: bool,
    /// v1.14.0 (Stereosourcil, 11/12): true = every AI-flown ship (allies and enemies) reloads at the stock game rate (1.0;
    /// the player's ship 1.75), hf_ai.json's reload_rate_ally / reload_rate_ai are undone; false = hf_ai's change
    /// stays (stock_reload.rs).
    ai_reload_stock: bool,
    /// v1.21.0 (Stereosourcil, 12/12): allied AI ships take this times the damage (damage.rs), as the game gives the
    /// player's own ship x 0.6. 1 = off.
    ally_damage_taken: f32,
    /// v1.21.0: the price of it: allied AI ships' gun reload rate times this (stock_reload.rs), so their damage per
    /// second is scaled alike. 1 = off.
    ally_damage_dealt: f32,
    /// v1.24.0 (Stereosourcil, 15/12): true = a locked engine of an allied AI ship no longer stops its mirror engine, as
    /// on the player's ship (mirror.rs). Enemies keep the game's rule. Default false.
    ally_mirror_engines: bool,
    /// v1.25.0 (Stereosourcil, 15/12): Standard allies keep at least this stand-off distance from their target (never past
    /// FIRING_SHARE x their weapon reach). Basis: allies lose 14-15 parts/min at 450-750 u from the nearest enemy,
    /// 6 at 750-1200 (4 autotest runs, 14-15/12). 0 = stock (0.35 x reach, up to 1000). Default 0.
    standard_min_standoff: f32,
    /// v1.18.0, tests only (autopilot.rs): true = the game's AI flies the player's ship as an ally (hf_ai and this
    /// mod's allied rules), for battles without a player. Default false.
    autopilot_player: bool,
    /// v1.19.0, tests only (speed.rs): true = no frame limiter wait (CORE_USE_SLEEP 0): the game runs as fast as the
    /// PC allows, each frame still a 1/50 s step (same physics). Default false.
    test_unlimited_speed: bool,
    /// v1.20.0, tests only (speed.rs): draw one frame in N (game's render skip flag); the other frames only simulate.
    /// 1 = every frame (default).
    test_draw_every: u32,
    /// v1.14.3: true = allies dodge a missile as Stereosourcil does (MBEAM: square across the missile's line from 3 s out);
    /// false = the older missile rules (MDASH, beam, breaks).
    missile_beam: bool,
    /// v1.22.0 (target.rs): true = each allied AI ship targets the nearest enemy (not a prize ship).
    target_nearest: bool,
    over_top_armor_max: f32,
    heavy_calibre_key: i32,
    /// v1.16.0: allies' 180 mm guns (heavy_calibre_key) fire only at targets with >= big_gun_min_share of the
    /// biggest enemy's part count (biggun.rs).
    big_guns_big_targets: bool,
    big_gun_min_share: f32,
    /// v1.16.0: allies launch interceptors (Sprint) only at a missile chasing them (sprinthold.rs).
    sprint_own_missiles: bool,
    /// v0.62: hf_ai's missile evasion (ai_flares evade / panic / roll) no longer steers allied AI ships; this
    /// mod's course is put back after hf_ai's hook. Its flares, its tactics and the enemies are not affected.
    override_hf_ai_evade: bool,
    /// v0.64: hf_ai's tactics (aim dodge, deny-the-dive sidestep) no longer steer allied AI ships either.
    override_hf_ai_tactics: bool,
    /// Every allied AI ship: strength of the sidestep from enemy shells/rockets about to hit it (0 = off), how far
    /// ahead (seconds) a hit is predicted, and how wide the ship counts (game units on top of half its size).
    shell_dodge_weight: f32,
    shell_dodge_horizon: f32,
    shell_dodge_margin: f32,
    /// Every allied AI ship: how strongly it climbs down under its target when there is room (0 = off), and how far
    /// under it (game units).
    below_target_weight: f32,
    below_target_offset: f32,
    /// While falling back: how strongly the ship heads for the player's ship (or the nearest ally) (0 = off), and
    /// how close (game units) is close enough.
    retreat_regroup_weight: f32,
    /// Every allied AI ship: how strongly it moves out from between two enemies (0 = off), and up to what distance
    /// enemies count.
    flank_weight: f32,
    flank_range: f32,
    /// Every allied AI ship: how strongly it moves away from extra enemies when more than one is within
    /// `crowd_range` (0 = off). The nearest enemy is left alone.
    crowd_weight: f32,
    crowd_range: f32,
    /// Every allied AI ship: how strongly it climbs back once lower than LOW_FLOOR_Y (full strength LOW_DEPTH
    /// further down; 0 = off). The ground's height changes from map to map, so low is dangerous everywhere.
    low_altitude_weight: f32,
    /// Every allied AI ship: with enemies grouped near it, during a retreat or near a boundary, how strongly it heads
    /// for the open part of the arena, around the group rather than through it (0 = off).
    open_space_weight: f32,
    /// Every allied AI ship: how strongly it moves away from another friendly ship closer than SPACING_RANGE
    /// (0 = off).
    ally_spacing_weight: f32,
    /// Every allied AI ship: with a guided missile locked on it (any distance), how strongly it heads for the
    /// maneuvering box in the middle of the arena (0 = off).
    missile_room_weight: f32,
    /// Every allied AI ship leaves the battle (flies out, back to the fleet) below this fraction of its parts;
    /// 0 = never.
    leave_battle_health: f32,
    /// Every allied AI ship leaves the battle when it burns and has no fire suppression left.
    leave_on_fire_without_fss: bool,
    /// v1.27.0 (Stereosourcil, 15/12): an allied AI ship that had ammo boxes (MDL_AMMO*) and has none left leaves the
    /// battle (leave.rs). Default true.
    leave_without_ammo_boxes: bool,
    /// v0.99: every allied AI ship spends a fire suppression charge on a fire that cuts its engines, with a missile
    /// coming, or that lasts (the game's AI waits for 20 % of the parts burning).
    fire_suppression: bool,
    /// v1.1: from 1.4 s before an enemy shot, full thrust across its line of fire until the volley is past.
    anticipate_shots: bool,
    /// v1.28.0 (Stereosourcil's shell dodge, anticipate.rs): seconds before the shot the side is chosen (the reversal against
    /// the slide); before it the slide is kept. Default 1.25 (= 1.27 behaviour).
    shot_reverse_lead: f32,
    /// v1.28.0: another enemy ship firing within 30 degrees of the held line keeps the side. Default false.
    shot_same_line_keep: bool,
    /// v1.28.0: the gun's shells passing closer and closer and no way to speed up: reverse once through the line of
    /// fire. Default false.
    shot_recross: bool,
    /// v1.28.0: a gun firing within 2.5 s: slide across its line before the reversal. Default false.
    shot_pre_slide: bool,
    /// v1.28.3: an engine locked, a new side is always the reversal against the slide (anticipate.rs). Default false.
    shot_locked_reverse: bool,
    /// v1.4: for a shot due or a locked missile, the ship keeps gaining speed along its course (up to 260 u/s, the
    /// AI's cruise governor raised, engines held at full power), as the player does.
    sprint: bool,
    /// v1.5: with two locked missiles or more, a wide committed turn at speed (MWIDE); with one, its last 1.5 s keep
    /// the motion when it already crosses the missile's path (MKEEP) or turn at most 45 degrees (MBEND).
    missile_wide_turns: bool,
    /// v1.5: in that wide turn, the ship drops its own flares (the game's release routine, as hf_ai does).
    /// v1.30.0: as volleys, only for the missiles it cannot dodge (see FLARE_VOLLEY_SECONDS).
    ally_flares: bool,
    /// v1.30.0: flares per missile in a volley (0 = never, every launcher held while a missile is locked).
    flare_volley: u32,
    /// v1.30.0: a missile is dodged without flares when the ship crosses its line at this speed or more (u/s).
    flare_dodge_speed: f32,
    /// v1.31.0 (Stereosourcil, 17/12): allied AI ships correct their aim from where their last shells passed the target
    /// (aimfix.rs). Default true.
    aim_learning: bool,
    /// v1.31.0: the largest share of the mean miss corrected (0..1). Default 0.8.
    /// v1.32.0: short boosts across a shell about to pass through the ship (SHELLTAP). Default true.
    shell_tap: bool,
    aim_learning_max: f32,
    /// v1.31.0: once a shell hit the target within this distance (u), the AK-100 / D-80 guns empty their magazines at
    /// the stock rate (firecontrol.rs). 0 = off. Default 1000.
    dump_on_hit_range: f32,
    /// v1.5: never closer than 850 units to an enemy with magazines, pushed harder once they are 70 % full.
    reload_keep_away: bool,
    /// v1.5: an ally holds its guns while the player or another ally is in its line of fire.
    hold_fire_friends: bool,
    /// v1.9.0: an allied AI ship launches its ship missiles only at a target with this many armour plates or more
    /// (missiles.rs); 0 = stock launches.
    missile_armor_min: u32,
    /// v1.9.0: never a missile launch while the ship flies faster than this horizontally (u/s); 0 = no limit.
    missile_max_speed_x: f32,
    /// v1.7: during a dodge (shot anticipation, weave, brake, shell swerve, missile break), the engines follow the new
    /// push at once instead of through the game's 6-tick smoothing filter, as the player's do.
    /// v1.7.2: off by default. 1.7.1 log: on 99 % of the time under fire, it let the ship reach the velocity asked and
    /// hold it; the velocity across the line of fire settled (|dv| under 20 u/s between the gun's reference and
    /// mid-flight on 32 % of the shells, v1.6 21 %, the player 13 %) and the allies were hit 30 % (v1.6 21 %).
    fast_thrust: bool,
    /// Emergency dodges (a missile or shell about to hit): engine boost factor (1 = off), how long, minimum time
    /// between two boosts, and the lowest strategic TWR allowed to boost (hf_ai's own rule for its manoeuvres).
    dodge_boost: f32,
    dodge_boost_seconds: f32,
    dodge_boost_cooldown: f32,
    dodge_boost_min_twr: f32,
    retreat_regroup_distance: f32,
    /// Each shell about to hit adds this to the danger that drives caution and the fall-back.
    shell_pressure: f32,
    /// Standard ships fall back too under the same pressure / damage thresholds (stock behaviour otherwise).
    standard_retreat: bool,
    /// Writes one line per second per Artillerie ship in the log (what it reacts to).
    debug_log: bool,
    /// In-battle overlay: each allied AI ship's decisions and where it is steering (v0.34).
    debug_overlay: bool,
    /// v0.75: four lines a second about the player's own ship (threats met and its moves), to learn its maneuvers.
    player_log: bool,
    /// v0.84: allied AI ships' AK-100 (100 mm) guns space their shots by target distance: stock rate up to
    /// ak100_near, the interval x ak100_max_factor from ak100_far on, in between linearly.
    ak100_fire_control: bool,
    /// v1.16.1: the same spacing and bursts for the D-80 (130 mm), without the magazine reserve.
    molot_fire_control: bool,
    /// v1.26.1 (Stereosourcil, 15/12): true = an ally's AK-100 guns fire together, like a left click (firecontrol.rs).
    /// Default true.
    ak100_volley: bool,
    /// v1.27.1 (Stereosourcil, 15/12): the same volleys for the D-80 (130 mm). Default true.
    molot_volley: bool,
    ak100_near: f32,
    ak100_far: f32,
    ak100_max_factor: f32,
    /// v0.87: beyond ak100_reserve_distance, keep this share of the magazine for close range (0 = off).
    ak100_reserve: f32,
    ak100_reserve_distance: f32,
    /// Button pictures (game sprite names) for each profile.
    sprite_standard: String,
    sprite_artillery: String,
    /// v1.28.4: picture file (PNG, relative to the game folder) shown on the Artillerie button instead of
    /// sprite_artillery; empty or missing = sprite_artillery.
    sprite_artillery_file: String,
    /// v1.36.0: the same for the Standard button (instead of sprite_standard).
    sprite_standard_file: String,
    /// Moves the buttons on the planning screen (screen units, y grows downward).
    button_offset_x: f32,
    button_offset_y: f32,
    /// Close the game with a message when hf_ai is not loaded. v1.28.4: false by default (hf_ai is recommended, not
    /// needed: no hf_ai code is called); without it the log says so.
    require_hf_ai: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            enabled: true,
            default_profile: "standard".into(),
            artillery_reach_factor: 0.8,
            artillery_max_distance: 2500.0,
            artillery_keep_away: 900.0,
            artillery_keep_away_weight: 2.0,
            artillery_enemy_reach_margin: 0.6,
            artillery_dodge_weight: 2.0,
            artillery_dodge_range: 2500.0,
            artillery_dodge_tolerance: 250.0,
            artillery_missile_weight: 5.0,
            artillery_missile_range: 1500.0,
            artillery_caution: 0.75,
            artillery_retreat_health: 0.25,
            artillery_pressure_gain: 1.0,
            artillery_pressure_memory: 3.0,
            artillery_retreat_pressure: 2.5,
            artillery_damage_pressure: 1.0,
            artillery_retreat_min_seconds: 8.0,
            standard_dodge: true,
            ai_reload_stock: true,
            ally_damage_taken: 1.0,
            ally_damage_dealt: 1.0,
            ally_mirror_engines: false,
            standard_min_standoff: 0.0,
            autopilot_player: false,
            test_unlimited_speed: false,
            test_draw_every: 1,
            missile_beam: true,
            target_nearest: true,
            over_top_armor_max: 0.25,
            heavy_calibre_key: 25,
            big_guns_big_targets: true,
            big_gun_min_share: 0.7,
            sprint_own_missiles: true,
            override_hf_ai_evade: true,
            override_hf_ai_tactics: true,
            shell_dodge_weight: 4.0,
            shell_dodge_horizon: 2.5,
            shell_dodge_margin: 80.0,
            shell_pressure: 0.5,
            below_target_weight: 3.0,
            retreat_regroup_weight: 4.0,
            flank_weight: 4.0,
            flank_range: 2500.0,
            crowd_weight: 3.0,
            crowd_range: 1200.0,
            low_altitude_weight: 4.0,
            open_space_weight: 3.0,
            ally_spacing_weight: 3.0,
            missile_room_weight: 3.0,
            leave_battle_health: 0.7,
            leave_on_fire_without_fss: true,
            leave_without_ammo_boxes: true,
            fire_suppression: true,
            anticipate_shots: true,
            shot_reverse_lead: 1.25,
            shot_same_line_keep: false,
            shot_recross: false,
            shot_pre_slide: false,
            shot_locked_reverse: false,
            sprint: true,
            missile_wide_turns: true,
            ally_flares: true,
            flare_volley: 8,
            flare_dodge_speed: 100.0,
            aim_learning: true,
            aim_learning_max: 0.8,
            shell_tap: true,
            dump_on_hit_range: 1000.0,
            reload_keep_away: true,
            hold_fire_friends: true,
            missile_armor_min: 10,
            missile_max_speed_x: 100.0,
            fast_thrust: false,
            dodge_boost: 2.0,
            dodge_boost_seconds: 1.0,
            dodge_boost_cooldown: 1.0,
            dodge_boost_min_twr: 2.0,
            retreat_regroup_distance: 600.0,
            below_target_offset: 400.0,
            standard_retreat: true,
            debug_log: false,
            debug_overlay: false,
            player_log: true,
            ak100_fire_control: true,
            molot_fire_control: true,
            ak100_volley: true,
            molot_volley: true,
            ak100_near: 500.0,
            ak100_far: 1600.0,
            ak100_max_factor: 5.0,
            ak100_reserve: 0.4,
            ak100_reserve_distance: 1000.0,
            sprite_standard: "order_unset".into(),
            sprite_artillery: "order_bombing_on".into(),
            sprite_artillery_file: "Modloader\\config\\elite_pilots_artillery.png".into(),
            sprite_standard_file: "Modloader\\config\\elite_pilots_standard.png".into(),
            button_offset_x: 0.0,
            button_offset_y: 0.0,
            require_hf_ai: false,
        }
    }
}

fn load_config() -> Config {
    if std::fs::metadata(CONFIG_PATH).is_err() {
        for old_path in OLD_CONFIG_PATHS {
            if let Ok(old) = std::fs::read_to_string(old_path) {
                let text = old.replace(OLD_ARTILLERY_FILE, "elite_pilots_artillery.png");
                if std::fs::write(CONFIG_PATH, &text).is_ok() {
                    log::info!("hf_elite_pilots: settings copied from {old_path} to {CONFIG_PATH}");
                }
                break;
            }
        }
    }
    match std::fs::read_to_string(CONFIG_PATH) {
        Ok(text) => serde_json::from_str(&text).unwrap_or_else(|error| {
            log::error!("hf_elite_pilots: bad {CONFIG_PATH}: {error}; using defaults");
            Config::default()
        }),
        Err(_) => {
            let config = Config::default();
            if let Ok(text) = serde_json::to_string_pretty(&config) {
                let _ = std::fs::write(CONFIG_PATH, text);
            }
            config
        }
    }
}

// ---- The stand-off hook ----
unsafe fn read<T: Copy>(address: usize) -> T {
    (address as *const T).read_unaligned()
}

/// Called from AiShipTick with the ship; reads and may rewrite `STANDOFF`.
unsafe extern "C" fn on_standoff(creature: usize) {
    // A Rust panic must never unwind into the game.
    if catch_unwind(AssertUnwindSafe(|| apply_profile(creature))).is_err() && !LOGGED_PANIC.swap(true, Ordering::Relaxed) {
        log::error!("hf_elite_pilots: a panic was caught in the stand-off hook and ignored");
    }
}

unsafe fn apply_profile(creature: usize) {
    let Some(artillery) = managed(creature) else { return };
    let reach = read::<f32>(creature + OFF_REACH_0).max(read::<f32>(creature + OFF_REACH_1));
    if !reach.is_finite() || reach <= 0.0 {
        return;
    }
    let stock = fload(&STANDOFF);
    let (care, retreat, _) = caution(creature, health(creature));
    if !artillery && !retreat {
        // Standard: stock distance outside a fall-back, raised to standard_min_standoff when set (v1.25.0)
        let min = fload(&STANDARD_MIN_STANDOFF).min(reach * FIRING_SHARE);
        if min > 0.0 && stock.is_finite() && min > stock {
            STANDOFF.store(min.to_bits(), Ordering::Relaxed);
        }
        return;
    }
    let max = fload(&ARTILLERY_MAX);
    let wanted = if retreat {
        max
    } else {
        // careful, but still inside its own firing distance
        (reach * fload(&ARTILLERY_FACTOR) * care).min(reach * FIRING_SHARE).min(max)
    };
    // Never closer than stock (keeps the native special cases that double the distance).
    if wanted.is_finite() && stock.is_finite() && wanted > stock {
        STANDOFF.store(wanted.to_bits(), Ordering::Relaxed);
    }
}

/// `mov rax, imm64` with the address of `STANDOFF`.
fn load_slot_address(code: &mut Vec<u8>) {
    code.extend_from_slice(&[0x48, 0xb8]);
    code.extend_from_slice(&(std::ptr::addr_of!(STANDOFF) as u64).to_le_bytes());
}

unsafe fn install_standoff_hook(session: &mut PatchSession) -> Result<(), String> {
    if std::slice::from_raw_parts(TICK as *const u8, TICK_PROLOGUE.len()) != &TICK_PROLOGUE[..] {
        return Err(format!("AiShipTick at {TICK:#x}: unexpected bytes"));
    }
    let found = std::slice::from_raw_parts(STANDOFF_SITE as *const u8, STANDOFF_BYTES.len());
    if found != &STANDOFF_BYTES[..] {
        return Err(format!("stand-off site {STANDOFF_SITE:#x}: unexpected bytes {found:02x?} (another mod?)"));
    }
    // Arguments: xmm3 -> STANDOFF, rcx = r14 (the ship).
    let mut setup = Vec::new();
    load_slot_address(&mut setup);
    setup.extend_from_slice(&[0xf3, 0x0f, 0x11, 0x18]); // movss [rax], xmm3
    setup.extend_from_slice(&[0x4c, 0x89, 0xf1]); // mov rcx, r14
    // Result: STANDOFF -> xmm3 (rax saved around it).
    let mut reload = vec![0x50]; // push rax
    load_slot_address(&mut reload);
    reload.extend_from_slice(&[0xf3, 0x0f, 0x10, 0x18]); // movss xmm3, [rax]
    reload.push(0x58); // pop rax

    let mut t = Trampoline::new();
    t.bytes(&[0x9c]); // pushfq: the jz after the site needs the flags of an earlier cmp
    t.bytes(&[0x48, 0x83, 0xec, 0x08]); // sub rsp, 8: keep the stack 16-byte aligned
    t.preserved_call(on_standoff as *const (), &setup, &[], ReturnType::None);
    t.bytes(&[0x48, 0x83, 0xc4, 0x08]); // add rsp, 8
    t.bytes(&reload);
    t.bytes(&[0x9d]); // popfq
    t.bytes(&STANDOFF_BYTES); // replay: movss [rbp-0x68], xmm3
    t.absolute_jump(STANDOFF_SITE + STANDOFF_BYTES.len());
    session
        .detour_trampoline(STANDOFF_SITE, STANDOFF_BYTES.len(), t)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

// ---- The keep-away hook (Artillerie: stay away from every enemy, not only the target) ----
/// Whether `creature` is an AI-run allied ship, not a bomber on a strike run (hf_ally's bomber logic owns those).
unsafe fn allied_ai(creature: usize) -> bool {
    creature >= 0x10000
        && read::<f32>(creature + OFF_SIDE) > 0.0
        && read::<u8>(creature + OFF_AI_FLAG) != 0
        && read::<i32>(creature + OFF_ORDER_ROLE) != 2
}

/// Whether this module looks after `creature`: Artillerie ships always, Standard ships for the fall-back only.
/// Returns whether it is an Artillerie ship.
unsafe fn managed(creature: usize) -> Option<bool> {
    if !allied_ai(creature) {
        return None;
    }
    let artillery = profile_of(creature) == PROFILE_ARTILLERY;
    (artillery || STANDARD_RETREAT.load(Ordering::Relaxed) || STANDARD_DODGE.load(Ordering::Relaxed)).then_some(artillery)
}

fn plausible(p: usize) -> bool {
    p >= 0x10000 && p < 0x7fff_ffff_0000 && p % 8 == 0
}

unsafe fn live_ship(p: usize) -> bool {
    plausible(p)
        && read::<u8>(p + OFF_CODE) & 0x2f == 0x2f
        && read::<i32>(p + OFF_STATE) != 0
        && !matches!(read::<i32>(p + OFF_DRIVER_STATE), 6 | 7)
}

unsafe extern "C" fn on_steer(creature: usize) {
    // v0.75: the player's log (writes only), from any ship's tick
    if player::enabled() && catch_unwind(AssertUnwindSafe(|| player::tick())).is_err() && !LOGGED_PANIC.swap(true, Ordering::Relaxed) {
        log::error!("hf_elite_pilots: a panic was caught in the player log and ignored");
    }
    if catch_unwind(AssertUnwindSafe(|| artillery_steer(creature))).is_err() && !LOGGED_PANIC.swap(true, Ordering::Relaxed) {
        log::error!("hf_elite_pilots: a panic was caught in the steering hook and ignored");
    }
    // v0.84: AK-100 fire control (allied AI ships' 100 mm guns fire slower at far targets)
    if (firecontrol::enabled() || firecontrol::hold_wanted())
        && allied_ai(creature)
        && catch_unwind(AssertUnwindSafe(|| firecontrol::tick(creature))).is_err()
        && !LOGGED_PANIC.swap(true, Ordering::Relaxed)
    {
        log::error!("hf_elite_pilots: a panic was caught in the AK-100 fire control and ignored");
    }
    // v1.21.5: an allied ship's own launches, for the OWNM guard (48a.)
    if allied_ai(creature)
        && catch_unwind(AssertUnwindSafe(|| missiles::watch_launch(creature, read::<f64>(CLOCK)))).is_err()
        && !LOGGED_PANIC.swap(true, Ordering::Relaxed)
    {
        log::error!("hf_elite_pilots: a panic was caught in the launch watch and ignored");
    }
    // v1.9.0: missiles kept for armoured targets (the launch check comes later in the same AiShipTick)
    // v1.35.3: always (the friend-in-the-line hold), the armour / speed rules only when configured
    if allied_ai(creature)
        && catch_unwind(AssertUnwindSafe(|| missiles::tick(creature, read::<f64>(CLOCK)))).is_err()
        && !LOGGED_PANIC.swap(true, Ordering::Relaxed)
    {
        log::error!("hf_elite_pilots: a panic was caught in the missile rule and ignored");
    }
    // v1.16.0: big guns for big targets; interceptors only at our own chasers (both checked later in this AiShipTick)
    if biggun::enabled()
        && allied_ai(creature)
        && catch_unwind(AssertUnwindSafe(|| biggun::tick(creature, read::<f64>(CLOCK)))).is_err()
        && !LOGGED_PANIC.swap(true, Ordering::Relaxed)
    {
        log::error!("hf_elite_pilots: a panic was caught in the big gun rule and ignored");
    }
    if sprinthold::enabled()
        && allied_ai(creature)
        && catch_unwind(AssertUnwindSafe(|| sprinthold::tick(creature))).is_err()
        && !LOGGED_PANIC.swap(true, Ordering::Relaxed)
    {
        log::error!("hf_elite_pilots: a panic was caught in the interceptor rule and ignored");
    }
    // v0.62: the course this tick leaves with, put back if hf_ai's missile evasion replaces it.
    if evade::active() && allied_ai(creature) {
        evade::remember(creature, read::<f64>(CLOCK), fload(&STEER[0]), fload(&STEER[1]));
    }
}

/// Fraction of its parts the ship still has (`+0x16a0 / +0x1984`, the ratio AiShipTick itself computes), 0..1.
unsafe fn health(creature: usize) -> f32 {
    let (now, start) = (read::<i32>(creature + OFF_PARTS_NOW), read::<i32>(creature + OFF_PARTS_START));
    if start <= 0 {
        return 1.0;
    }
    (now as f32 / start as f32).clamp(0.0, 1.0)
}

/// Recent danger of one Artillerie ship: enemies aiming at it and missiles locked on it, smoothed over
/// `artillery_pressure_memory` seconds. A ship is rarely destroyed after losing many parts (a vital part is
/// enough), so this, not the part count, is what mostly drives its caution.
#[derive(Clone, Copy)]
struct Pressure {
    time: f64,
    value: f32,
    retreat: bool,
    /// When the current fall-back started.
    retreat_since: f64,
    /// Parts fraction at the previous tick, to measure damage taken.
    last_health: f32,
    /// Parts fraction when the current fall-back started, or when the last unhurt one ended (v0.44).
    mark_health: f32,
    /// No fall-back from pressure alone before this (game clock), unless parts are lost (v0.44).
    calm_until: f64,
    /// Wall-clock time of the last update. The game clock stops between battles, so a ship that fights again
    /// would otherwise carry its old pressure (and fall-back) into the next battle.
    seen: std::time::Instant,
}

/// Longer than this without a tick (real time) = a new battle.
const PRESSURE_STALE: std::time::Duration = std::time::Duration::from_secs(3);
static PRESSURE: Mutex<Option<HashMap<usize, Pressure>>> = Mutex::new(None);

fn pressure_of(creature: usize) -> Option<Pressure> {
    PRESSURE
        .try_lock()
        .ok()
        .and_then(|guard| guard.as_ref().and_then(|map| map.get(&creature).copied()))
        .filter(|p| p.seen.elapsed() < PRESSURE_STALE)
}

/// Feeds this tick's threats into the smoothed pressure: enemies aiming at the ship, 2 x missiles locked on it, and
/// damage taken (`artillery_damage_pressure` x 1 for every 2 % of its parts lost per second).
fn update_pressure(creature: usize, now: f64, aimed: u32, missiles: u32, tracking: u32, shells: u32, health: f32) -> Pressure {
    let memory = fload(&PRESSURE_MEMORY).max(0.1) as f64;
    let threshold = fload(&RETREAT_PRESSURE);
    let min_retreat = fload(&RETREAT_MIN_SECONDS) as f64;
    let Ok(mut guard) = PRESSURE.try_lock() else {
        return Pressure { time: now, value: 0.0, retreat: false, retreat_since: now, last_health: health, mark_health: health, calm_until: 0.0, seen: std::time::Instant::now() };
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
                seen: std::time::Instant::now(),
            }
        }
        // first sight, or a new battle restarted the clock: start fresh
        _ => Pressure { time: now, value: 0.0, retreat: false, retreat_since: now, last_health: health, mark_health: health, calm_until: 0.0, seen: std::time::Instant::now() },
    };
    if !pressure.value.is_finite() {
        pressure.value = 0.0;
    }
    // falls back at the threshold; comes back once the pressure has halved AND the minimum time has passed
    if threshold > 0.0 {
        let hurt = health < pressure.mark_health - UNHURT_TOLERANCE;
        // v0.70: not while a missile is still locked on it, nor under heavy fire (an ally came back to the fight at
        // pressure 9.6 with three missiles on it, because its dodges had kept it unhurt)
        if pressure.retreat
            && !hurt
            && tracking == 0
            && pressure.value < threshold * UNHURT_MAX_PRESSURE
            && now - pressure.retreat_since >= UNHURT_RETREAT_SECONDS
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

/// How careful an Artillerie ship is (1 = not at all) and whether it is falling back: from the recent pressure
/// and, to a lesser extent, from the parts it has lost.
fn caution(creature: usize, health: f32) -> (f32, bool, f32) {
    let pressure = pressure_of(creature).map(|p| (p.value, p.retreat)).unwrap_or((0.0, false));
    let from_damage = 1.0 + fload(&CAUTION_GAIN) * (1.0 - health);
    // saturating: a pressure of 2 gives half the gain, 6 gives three quarters
    let from_pressure = 1.0 + fload(&PRESSURE_GAIN) * pressure.0 / (pressure.0 + 2.0);
    let may_retreat = profile_of(creature) == PROFILE_ARTILLERY || STANDARD_RETREAT.load(Ordering::Relaxed);
    let retreat = may_retreat && (pressure.1 || health < fload(&RETREAT_HEALTH));
    let c = from_damage * from_pressure;
    (if retreat { c * 1.5 } else { c }, retreat, pressure.0)
}

// ---- Guided missiles (refreshed ten times a second, shared by every Artillerie ship) ----
struct Missiles {
    next_scan: f64,
    last_scan: f64,
    /// (missile target node, x, y, vx, vy, fired by the enemy)
    list: Vec<(usize, f32, f32, f32, f32, bool)>,
    /// v0.99: the missile body of each entry of `list` (same index), to follow one missile from scan to scan.
    bodies: Vec<usize>,
    /// v1.0: (missile body, friendly ship it targeted, clock of the last scan it did) for MISSILE_MEMORY_SECONDS.
    recent: Vec<(usize, usize, f64)>,
}
static MISSILES: Mutex<Missiles> = Mutex::new(Missiles {
    next_scan: 0.0,
    last_scan: 0.0,
    list: Vec::new(),
    bodies: Vec::new(),
    recent: Vec::new(),
});

/// Categories of fast enemy projectiles already reported (v0.58): to find the rockets' category in the log.
static SEEN_CATEGORIES: Mutex<Vec<(u32, u8)>> = Mutex::new(Vec::new());

/// Logs once per category a fast enemy projectile that is not a missile (debug log only).
unsafe fn note_unknown_projectile(body: usize, category: u32) {
    if !DEBUG_LOG.load(Ordering::Relaxed) || !(read::<f32>(body + OFF_BODY_ALIGNMENT) < 0.0) {
        return;
    }
    let b2: usize = read(body + OFF_BODY_B2);
    if !plausible(b2) {
        return;
    }
    let speed = (read::<f32>(b2 + OFF_B2_VEL_X) * B2_TO_GAME).hypot(read::<f32>(b2 + OFF_B2_VEL_Y) * B2_TO_GAME);
    if !(speed > 100.0) {
        return;
    }
    let bullet = read::<u8>(body + OFF_BODY_BULLET);
    if let Ok(mut seen) = SEEN_CATEGORIES.try_lock() {
        if seen.len() < 32 && !seen.contains(&(category, bullet)) {
            seen.push((category, bullet));
            log::info!(
                "hf_elite_pilots: enemy projectile category {category:#x} (bullet flag {bullet}, speed {speed:.0}) seen for the first time"
            );
        }
    }
}

unsafe fn refresh_missiles(missiles: &mut Missiles, now: f64) {
    if now < missiles.last_scan {
        missiles.next_scan = 0.0; // the game clock restarted: a new battle
        missiles.recent.clear();
    }
    if now < missiles.next_scan {
        return;
    }
    missiles.next_scan = now + 0.1;
    missiles.last_scan = now;
    missiles.list.clear();
    missiles.bodies.clear();
    missiles.recent.retain(|e| now - e.2 <= MISSILE_MEMORY_SECONDS && e.2 <= now);
    let count = read::<u32>(BODY_COUNT) as usize;
    let stats: StatsFn = std::mem::transmute(STATS_LOOKUP);
    for index in 0..count.min(MAX_BODIES) {
        let body: usize = read(BODIES + index * 8);
        if !plausible(body) || read::<i32>(body + OFF_STATE) == 0 {
            continue;
        }
        let record = stats(read::<i32>(body + OFF_BODY_STATS_ID));
        if record.is_null() {
            continue;
        }
        let category = read::<u32>(record as usize + OFF_STATS_CATEGORY);
        if category != CATEGORY_TACTICAL_MISSILE && category != CATEGORY_STRATEGIC_MISSILE {
            note_unknown_projectile(body, category);
            continue;
        }
        let (x, y) = (read::<f32>(body + OFF_BODY_POS_X), read::<f32>(body + OFF_BODY_POS_Y));
        if x.is_finite() && y.is_finite() {
            let b2: usize = read(body + OFF_BODY_B2);
            let (mut vx, mut vy) = (0.0f32, 0.0f32);
            if plausible(b2) {
                vx = read::<f32>(b2 + OFF_B2_VEL_X) * B2_TO_GAME;
                vy = read::<f32>(b2 + OFF_B2_VEL_Y) * B2_TO_GAME;
                if !vx.is_finite() || !vy.is_finite() {
                    (vx, vy) = (0.0, 0.0);
                }
            }
            let enemy = read::<f32>(body + OFF_BODY_ALIGNMENT) < 0.0;
            let target = read::<usize>(body + OFF_BODY_TARGET);
            missiles.list.push((target, x, y, vx, vy, enemy));
            missiles.bodies.push(body);
            // v1.0: remember the missiles targeting a friendly ship
            if plausible(target) {
                let owner = if live_ship(target) { target } else { read::<usize>(target + OFF_NODE_OWNER) };
                if live_ship(owner) && read::<f32>(owner + OFF_SIDE) > 0.0 {
                    if let Some(e) = missiles.recent.iter_mut().find(|e| e.0 == body) {
                        *e = (body, owner, now);
                    } else if missiles.recent.len() < 256 {
                        missiles.recent.push((body, owner, now));
                    }
                }
            }
            if missiles.list.len() >= 256 {
                break;
            }
        }
    }
}

/// Unit vector perpendicular to (dx, dy), on the upward side (y grows downward) so a sidestep never dives.
/// The normal to (dx, dy) on the side with the most room: upward normally, downward once the ship is high up (the
/// arena ceiling is near y = -2000; y grows downward).
fn roomy_normal(dx: f32, dy: f32, sy: f32) -> (f32, f32) {
    let (nx, ny) = (-dy, dx);
    let want_down = sy < HIGH_Y;
    if (ny > 0.0) != want_down { (-nx, -ny) } else { (nx, ny) }
}

// ---- Enemy projectiles in flight (refreshed twenty times a second, shared by every allied ship) ----
struct Shells {
    next_scan: f64,
    last_scan: f64,
    /// (x, y, vx, vy) of every live projectile fired by the enemy side
    list: Vec<(f32, f32, f32, f32)>,
    /// v1.27.2: the ship that fired each shell of `list` (same index; 0 = unknown). Body_InitializeCannonShell
    /// 0x140052a80 links the firing creature as the shell's owner (Node +0xb8).
    owners: Vec<usize>,
    /// v1.33.0: whether each shell of `list` is a rocket (same index).
    rockets: Vec<bool>,
}
static SHELLS: Mutex<Shells> =
    Mutex::new(Shells { next_scan: 0.0, last_scan: 0.0, list: Vec::new(), owners: Vec::new(), rockets: Vec::new() });

/// v1.33.0: logs each rocket once (ROCKET, debug_log): its launcher, speed and the nearest allied AI ship.
unsafe fn note_rocket(body: usize, owner: usize, x: f32, y: f32, vx: f32, vy: f32, now: f64) {
    if !DEBUG_LOG.load(Ordering::Relaxed) {
        return;
    }
    let Ok(mut g) = ROCKETS_SEEN.try_lock() else { return };
    let m = g.get_or_insert_with(HashMap::new);
    if m.len() > 256 {
        m.retain(|_, t| (now - *t).abs() < 30.0);
    }
    if m.contains_key(&body) {
        m.insert(body, now);
        return;
    }
    m.insert(body, now);
    log::info!(
        "hf_elite_pilots: ROCKET t {now:.2} | from {owner:#x} | at {x:.0} {y:.0} v {vx:+.0} {vy:+.0} ({:.0} u/s)",
        vx.hypot(vy)
    );
}

/// Every body FireShell created (`bullet` flag) whose firing side is hostile to the player's (alignment < 0), with
/// its Box2D velocity (stored x 0.05, as Body_SetLinearVelocity writes it).
unsafe fn refresh_shells(shells: &mut Shells, now: f64) {
    if now < shells.last_scan {
        shells.next_scan = 0.0; // a new battle
    }
    if now < shells.next_scan {
        return;
    }
    shells.next_scan = now + 0.05;
    shells.last_scan = now;
    shells.list.clear();
    shells.owners.clear();
    shells.rockets.clear();
    let (mut speed_sum, mut speed_n) = (0.0f32, 0u32);
    let count = read::<u32>(BODY_COUNT) as usize;
    for index in 0..count.min(MAX_BODIES) {
        let body: usize = read(BODIES + index * 8);
        if !plausible(body) || read::<i32>(body + OFF_STATE) == 0 || read::<u8>(body + OFF_BODY_BULLET) != 1 {
            continue;
        }
        if !(read::<f32>(body + OFF_BODY_ALIGNMENT) < 0.0) {
            continue; // fired by the player's side (or unknown)
        }
        let b2: usize = read(body + OFF_BODY_B2);
        if !plausible(b2) {
            continue;
        }
        let (vx, vy) = (read::<f32>(b2 + OFF_B2_VEL_X) * B2_TO_GAME, read::<f32>(b2 + OFF_B2_VEL_Y) * B2_TO_GAME);
        let (x, y) = (read::<f32>(body + OFF_BODY_POS_X), read::<f32>(body + OFF_BODY_POS_Y));
        if !(x.is_finite() && y.is_finite() && vx.is_finite() && vy.is_finite()) {
            continue;
        }
        let speed = vx.hypot(vy);
        let owner = read::<usize>(body + OFF_NODE_OWNER);
        let owner = if live_ship(owner) { owner } else { 0 };
        // v1.33.0: a slow bullet from a ship carrying rocket launchers is one of its rockets
        let rocket = owner != 0 && speed > MIN_ROCKET_SPEED && foes::info(owner, now).rockets && {
            let ov = body_velocity(owner).unwrap_or((0.0, 0.0));
            (vx - ov.0).hypot(vy - ov.1) > MIN_ROCKET_SPEED
        };
        if speed > MIN_SHELL_SPEED || rocket {
            shells.list.push((x, y, vx, vy));
            shells.owners.push(owner);
            shells.rockets.push(rocket);
            if rocket {
                note_rocket(body, owner, x, y, vx, vy, now);
            } else {
                speed_sum += speed;
                speed_n += 1;
            }
            if shells.list.len() >= 1024 {
                break;
            }
        }
    }
    if speed_n > 0 {
        let mean = speed_sum / speed_n as f32;
        let old = fload(&SHELL_SPEED);
        if mean.is_finite() {
            SHELL_SPEED.store((0.8 * old + 0.2 * mean).clamp(300.0, 5000.0).to_bits(), Ordering::Relaxed);
        }
    }
}

static LAST_LOG: Mutex<Option<HashMap<usize, f64>>> = Mutex::new(None);
/// v1.3: (ship, missile body, clock) of the MSIDE lines written, to write one per missile
static MSIDE_DONE: Mutex<Vec<(usize, usize, f64)>> = Mutex::new(Vec::new());

fn mside_first(ship: usize, body: usize, now: f64) -> bool {
    let Ok(mut v) = MSIDE_DONE.try_lock() else { return false };
    v.retain(|e| now - e.2 < 5.0 && e.2 <= now);
    if v.iter().any(|e| e.0 == ship && e.1 == body) || v.len() >= 128 {
        return false;
    }
    v.push((ship, body, now));
    true
}
/// The open-space point each ship chose last (see OPEN_STICKY).
static OPEN_PICK: Mutex<Option<HashMap<usize, (f32, f32)>>> = Mutex::new(None);
/// Crossings under way (v0.46): target point and when it started (game clock).
/// Climb anticipation (v0.61): the high guard and the ceiling look this far ahead along the ship's vertical speed
/// when it climbs. A heavy ship answers a vertical change about 2 s late: told to come down at y -1500 while climbing
/// at 160 u/s, an ally still reached y -1945.
const CLIMB_LOOKAHEAD: f32 = 1.5;
/// Velocity per ship (reference clock, reference x, y, smoothed vx, vy), sampled every CLIMB_SAMPLE seconds.
static CLIMB: Mutex<Option<HashMap<usize, (f64, f32, f32, f32, f32)>>> = Mutex::new(None);
const CLIMB_SAMPLE: f64 = 0.25;

/// The ship's smoothed velocity (units/s, y negative = up), NaN until known (v0.63: x too).
fn ship_velocity(creature: usize, now: f64, sx: f32, sy: f32) -> (f32, f32) {
    let Ok(mut g) = CLIMB.try_lock() else {
        return (f32::NAN, f32::NAN);
    };
    let m = g.get_or_insert_with(HashMap::new);
    if m.len() > 64 {
        m.retain(|_, v| (now - v.0).abs() < 30.0);
    }
    let e = m.entry(creature).or_insert((now, sx, sy, f32::NAN, f32::NAN));
    let dt = now - e.0;
    if !(0.0..=2.0).contains(&dt) {
        *e = (now, sx, sy, f32::NAN, f32::NAN);
    } else if dt >= CLIMB_SAMPLE {
        let (vx, vy) = ((sx - e.1) / dt as f32, (sy - e.2) / dt as f32);
        if vx.is_finite() && vy.is_finite() {
            e.3 = if e.3.is_finite() { 0.5 * e.3 + 0.5 * vx } else { vx };
            e.4 = if e.4.is_finite() { 0.5 * e.4 + 0.5 * vy } else { vy };
        }
        e.0 = now;
        e.1 = sx;
        e.2 = sy;
    }
    let sampled = (e.3, e.4);
    drop(g);
    // v0.76: the physics body's own velocity (read the way hf_ally does), right now instead of averaged over the
    // last half second; the sampled value stays the check and the fallback.
    // SAFETY: only plausible pointers of the game's live creature list are followed, read-only.
    if let Some((bvx, bvy)) = unsafe { body_velocity(creature) } {
        let fine = if sampled.0.is_finite() && sampled.1.is_finite() {
            // a reading wildly off the measured motion means the offsets do not fit: keep the measure
            (bvx - sampled.0).hypot(bvy - sampled.1) <= 100.0 + 2.0 * sampled.0.hypot(sampled.1)
        } else {
            true
        };
        if fine {
            if !BODY_VELOCITY_SEEN.swap(true, Ordering::Relaxed) {
                log::info!("hf_elite_pilots: ship velocity read from the physics body ({bvx:+.0} {bvy:+.0}, measured {:+.0} {:+.0})", sampled.0, sampled.1);
            }
            return (bvx, bvy);
        }
        if !BODY_VELOCITY_OFF.swap(true, Ordering::Relaxed) {
            log::warn!("hf_elite_pilots: physics body velocity {bvx:+.0} {bvy:+.0} far from the measured {:+.0} {:+.0}; using the measure", sampled.0, sampled.1);
        }
    }
    sampled
}

static BODY_VELOCITY_SEEN: AtomicBool = AtomicBool::new(false);
static BODY_VELOCITY_OFF: AtomicBool = AtomicBool::new(false);
/// Node master link target (the part a part hangs from), and a body's velocity (hf_ally's native layout, 1.163).
const OFF_MASTER: usize = 0x88;
const OFF_BODY_VEL: usize = 0x130;

/// The ship's root physics body: up the master links while the parent is still a part of a ship (as hf_ally).
unsafe fn root_body(mut node: usize) -> Option<usize> {
    for _ in 0..64 {
        if !plausible(node) {
            return None;
        }
        let parent = read::<usize>(node + OFF_MASTER);
        if parent == 0 {
            return Some(node);
        }
        if !plausible(parent) {
            return None;
        }
        if read::<u8>(parent + OFF_CODE) & 0xf != 0xf {
            return Some(node);
        }
        node = parent;
    }
    None
}

/// The velocity of the ship's root body (units/s, y negative = up), if it reads as a sane value.
unsafe fn body_velocity(ship: usize) -> Option<(f32, f32)> {
    if !live_ship(ship) {
        return None;
    }
    let root = root_body(ship)?;
    let (vx, vy) = (read::<f32>(root + OFF_BODY_VEL), read::<f32>(root + OFF_BODY_VEL + 4));
    (vx.is_finite() && vy.is_finite() && vx.hypot(vy) < 3000.0).then_some((vx, vy))
}

/// Last-second break (v0.67): a locked missile closer than this (seconds) takes the whole push, along its sidestep
/// (OPEN and the flight diluted it: a break of 9 against 6 + 3 sent an ally straight on into the missile).
const LAST_BREAK_SECONDS: f32 = 1.0;
/// Missile on, walls off (v0.67): with a missile locked on, closer than MISSILE_CENTER_ROOM to a side edge pulls inward this
/// hard (an ally in a corner had no room left to break and took 31 %).
const MISSILE_MIDDLE_WEIGHT: f32 = 7.0; // v0.72: was 4, weaker than the flight to the wall
/// v0.68: MCENTER starts this far from a side edge (was CENTER_ROOM, 600: it came too late, the ally was already
/// against the wall when the missiles arrived).
const MISSILE_CENTER_ROOM: f32 = 900.0;
/// Beam (v0.68): a locked missile still more than this (seconds) away turns the whole course across its flight path
/// (an ally fled straight ahead of three chasing missiles for 10 s, x 400 to x 1100, and took 27 %).
const BEAM_SECONDS: f32 = 2.0;
/// Beam: an enemy group on one side costs that side this much room (units).
const BEAM_FOES_PENALTY: f32 = 400.0;
/// Commitment (v0.68): the missile sidestep keeps its side this long; a flip only for a missile reaching the ship
/// BREAK_SWITCH_LEAD s sooner than the one that chose it (it swung up/down every second under three missiles).
const BREAK_COMMIT_SECONDS: f64 = 1.5;
const BREAK_SWITCH_LEAD: f64 = 0.7;
/// Horizontal break (v0.68): in the last second, a break crossing the missile's path at least this much (sine of the
/// angle) is turned flat; otherwise it leans halfway toward flat while crossing at least BREAK_FLAT_MIN_CROSS (a heavy
/// ship answers sideways much faster than up or down).
const BREAK_FLAT_CROSS: f32 = 0.75;
const BREAK_FLAT_MIN_CROSS: f32 = 0.5;
/// Momentum (v0.69): a locked missile closer than ELAN_MISSILE_SECONDS while the ship already flies faster than
/// ELAN_SPEED across its path (sine at least ELAN_CROSS): a course turning away from that motion is replaced by the
/// motion itself, while there is room for ELAN_ROOM_SECONDS more of it (an ally climbing across a missile at 130 u/s
/// was sent down, then up again, and was hit at a standstill).
const ELAN_MISSILE_SECONDS: f32 = 4.0;
const ELAN_SPEED: f32 = 80.0;
const ELAN_CROSS: f32 = 0.5;
const ELAN_ROOM_SECONDS: f32 = 1.5;
/// v0.71: momentum never leads toward the enemy group (cosine above this) nor within this distance of an enemy, and
/// in the last second it only stands when it already crosses the missile's path at this sine (60 degrees) or more.
const ELAN_FOES_COS: f32 = 0.3;
const ELAN_ENEMY_DISTANCE: f32 = 800.0;
const ELAN_BREAK_CROSS: f32 = 0.87;
/// Turn, don't brake (v0.69): under fire and faster than ELAN_SPEED, a course more than ~120 degrees from the motion
/// (cosine below TURN_COS) is turned to 90 degrees from it, on the side asked for: a heavy ship reversing stands
/// still for about 2 s (39 % of the hits came in the 3 s after such a reversal, against 23 % of the time otherwise).
const TURN_COS: f32 = -0.5;
/// Beam side (v0.69): the side taken is kept for the whole chase, unless it has less room than this (units).
const BEAM_MIN_ROOM: f32 = 400.0;
/// Keep moving (v0.69): a ship already sliding faster than this across the line to the enemy keeps that side.
const MOVE_KEEP_SIDE_SPEED: f32 = 20.0;
/// Missile breaks (v0.69): never upward once the climb lookahead is above this (was the ceiling, from the position:
/// an ally broke up from y -880 and still climbed at 150 u/s into the ceiling when the missiles came).
const MISSILE_UP_LIMIT_Y: f32 = -1300.0;
/// v0.72: a missile sidestep with less room than this toward its side takes the other side while the missile is
/// still at least MISSILE_CROSS_SECONDS away; the flat last-second break needs BREAK_FLAT_MIN_ROOM (was 350).
const MISSILE_SIDE_MIN_ROOM: f32 = 600.0;
const MISSILE_CROSS_SECONDS: f32 = 1.2;
const BREAK_FLAT_MIN_ROOM: f32 = 600.0;
/// v0.73: below this speed the last-second break starts EARLY_BREAK_SECONDS before impact; the beam never takes the
/// side whose direction points to the enemy group (cosine above BEAM_FOES_COS).
const EARLY_BREAK_SPEED: f32 = 60.0;
const EARLY_BREAK_SECONDS: f32 = 2.0;
/// Brake (v0.74): shells that hit a ship going on at its speed but none braking to a stop over BRAKE_STOP_SECONDS
/// (the shooter led it): brake hard, at least BRAKE_MIN_SPEED, sampled BRAKE_SAMPLES times over the shell horizon;
/// nothing relaunches the ship (MOVE, UNSTUCK, TURN) for BRAKE_HOLD_SECONDS. Never with a locked missile under
/// ELAN_MISSILE_SECONDS (a missile steers onto a ship that stops).
#[allow(dead_code)]
const BRAKE_MIN_SPEED: f32 = 60.0;
const BRAKE_STOP_SECONDS: f32 = 1.2;
const BRAKE_SAMPLES: u32 = 25;
const BRAKE_STRENGTH: f32 = 1.5;
const BRAKE_HOLD_SECONDS: f64 = 1.5;
/// v0.86: the acceleration assumed for speeding up (boosted) or sliding sideways when the shells are checked (u/s^2).
const MANEUVER_ACCEL: f32 = 80.0;
const BEAM_FOES_COS: f32 = 0.3;
/// v0.77, from the player's log: the engine boost starts this long before a locked missile's impact (was ~1.5 s: the
/// player meets missiles at ~165 u/s, the allies at ~100-137); the last 2 s pick the side the ship already moves to
/// from this speed (BREAK>V was 80); under fire, keep moving below this speed (100 otherwise).
const MISSILE_BOOST_SECONDS: f32 = 1.2; // v0.80: was 2.5 (the boost was spent, cooling down, at impact)
const BREAK_MOTION_SPEED: f32 = 40.0;
/// v0.80: the missile dodge keeps its side, and goes the way the ship moves, from this long before impact (the player
/// holds one direction from 2.5 s to 1 s, then boosts).
const MISSILE_HOLD_SECONDS: f32 = 2.5;
const KEEP_MOVING_FIRE_SPEED: f32 = 220.0; // v0.78: was 140; v1.20.1 tuning: was 120; v1.20.3: was 170; v1.20.4 tried 270 (worse)
/// v0.82: keep-moving speed with three shooters or more.
const KEEP_MOVING_CROWD_SPEED: f32 = 240.0; // v1.20.1 tuning: was 140; v1.20.3: was 190; v1.20.4 tried 290 (worse)
/// v0.83: the speed under which an orbit boosts, and how far a missile must be for that boost.
/// v0.88: the missile hold (MHOLD) lets its side go once that side crosses the soonest missile's path at less than this
/// sine (30 degrees): the hold was on in 61 % of the missile hits against 23 % of the dodges.
const HOLD_MIN_CROSS: f32 = 0.5;
/// v0.88, from the player (boost 26 % of the time when aimed by three or more, the allies never): aimed by this many,
/// already moving at CROWD_BOOST_SPEED or more and with the course within CROWD_BOOST_COS of the motion, boost along.
const CROWD_BOOST_AIMED: u32 = 3;
/// v0.90: a swerve under shells needs this much room in its direction (v0.89's launch).
const LAUNCH_MIN_ROOM: f32 = 400.0;
/// v0.90 swerve (from the player's shell dodges): the headings tried, in degrees off the motion (both sides), from
/// SWERVE_MIN_SPEED (below it: eight compass directions); the one taken is held SWERVE_HOLD_SECONDS (the player
/// holds an input ~0.5-1 s) and boosted under SWERVE_BOOST_SPEED.
const SWERVE_ANGLES: [f32; 5] = [0.0, 25.0, 45.0, 70.0, 90.0];
const SWERVE_MIN_SPEED: f32 = 40.0;
const SWERVE_HOLD_SECONDS: f32 = 1.0;
const SWERVE_BOOST_SPEED: f32 = 180.0; // v0.95: was 120
/// v0.90b (frame rate): the swerve is checked again at most this often per ship (its heading is reused in between),
/// against at most SWERVE_MAX_SHELLS shells that can come within reach.
const SWERVE_EVAL_SECONDS: f32 = 0.1;
const SWERVE_MAX_SHELLS: usize = 48;
/// v0.90: the orbit (v0.66) is off: the swerve chooses among all the turns, the orbit always turned 90 degrees and
/// the allies slowed down under shells (in 90 % of their salvos).
const ORBIT_ENABLED: bool = false;
/// v0.90: momentum (ELAN, v0.69) is off: 12 times in 9 logs, and the missile lock (LOCK) now holds the course.
const ELAN_ENABLED: bool = false;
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
const MISSILE_LOCK_SECONDS: f32 = 3.5;
/// v1.28.0 (shot_recross, Stereosourcil 16/12: during the burst "si je sens que sa visée me rattrape et que je ne peux pas
/// me permettre d'accélérer, j'inverse à nouveau"): a shell's miss is noted when its closest approach is less than
/// RECROSS_PASS_SECONDS ahead and within RECROSS_TRACK_MISS; the aim "catches up" when the last RECROSS_COUNT misses of
/// one firing ship within RECROSS_WINDOW s shrink each time and the last is under RECROSS_MISS. Speeding up is
/// possible with the sprint on, engines free and under RECROSS_FAST u/s.
const RECROSS_PASS_SECONDS: f32 = 0.06;
const RECROSS_TRACK_MISS: f32 = 400.0;
const RECROSS_COUNT: usize = 3;
const RECROSS_WINDOW: f64 = 1.5;
const RECROSS_MISS: f32 = 80.0;
const RECROSS_FAST: f32 = 220.0;
/// v1.28.0: share of the course taken by a slide before the reversal (keep slide / pre-slide; ANTI takes ANTICIPATE_SHARE).
const PRE_SLIDE_SHARE: f32 = 0.5;
static RECROSS_MISSES: Mutex<Option<HashMap<(usize, usize), Vec<(f64, f32)>>>> = Mutex::new(None);
static RECROSS_LOGS: Mutex<Option<HashMap<usize, f64>>> = Mutex::new(None);

/// v1.28.0: one shell of `owner` passing `ship` at `miss` (one per 0.1 s per pair: the shells of a burst come about
/// 0.25 s apart, a shell stays inside RECROSS_PASS_SECONDS for one scan).
fn recross_pass(ship: usize, owner: usize, now: f64, miss: f32) {
    if let Ok(mut g) = RECROSS_MISSES.try_lock() {
        let m = g.get_or_insert_with(HashMap::new);
        if m.len() > 256 && !m.contains_key(&(ship, owner)) {
            m.retain(|_, v| v.last().is_some_and(|e| (now - e.0).abs() < 5.0));
        }
        let v = m.entry((ship, owner)).or_default();
        if v.last().is_some_and(|e| now < e.0) {
            v.clear(); // a new battle
        }
        if v.last().map_or(true, |e| now - e.0 >= 0.1) {
            v.push((now, miss));
        }
        while v.first().is_some_and(|e| now - e.0 > RECROSS_WINDOW) {
            v.remove(0);
        }
    }
}

/// v1.28.0: the last RECROSS_COUNT misses of `owner`'s shells at `ship` when they close in (oldest first).
fn recross_closing(ship: usize, owner: usize, now: f64) -> Option<(f32, f32, f32)> {
    let g = RECROSS_MISSES.try_lock().ok()?;
    let v = g.as_ref()?.get(&(ship, owner))?;
    let r: Vec<f32> = v.iter().filter(|e| now - e.0 <= RECROSS_WINDOW && now >= e.0).map(|e| e.1).collect();
    if r.len() < RECROSS_COUNT {
        return None;
    }
    let t = &r[r.len() - RECROSS_COUNT..];
    (t.windows(2).all(|w| w[1] < w[0]) && t[RECROSS_COUNT - 1] < RECROSS_MISS).then(|| (t[0], t[1], t[2]))
}

/// v1.28.0: RECROSS line (debug_log), at most once per 0.5 s per ship except "reversed".
fn recross_log(ship: usize, now: f64, gun: usize, misses: (f32, f32, f32), what: &str, speed: f32) {
    if !DEBUG_LOG.load(Ordering::Relaxed) {
        return;
    }
    if let Ok(mut g) = RECROSS_LOGS.try_lock() {
        let m = g.get_or_insert_with(HashMap::new);
        if m.len() > 64 && !m.contains_key(&ship) {
            m.clear();
        }
        let last = m.get(&ship).copied().unwrap_or(f64::NEG_INFINITY);
        if what != "reversed" && now >= last && now - last < 0.5 {
            return;
        }
        m.insert(ship, now);
    }
    log::info!(
        "hf_elite_pilots: RECROSS {ship:#x} t {now:.2} | gun {gun:#x} | misses {:.0} {:.0} {:.0} | {what} | speed {speed:.0}",
        misses.0, misses.1, misses.2
    );
}
/// v1.27.8 (log only): SPRINTNO while a locked missile is due within this long, at most one line per ship per
/// SPRINTNO_SECONDS of game time.
const SPRINTNO_HORIZON: f32 = 3.0;
const SPRINTNO_SECONDS: f64 = 0.25;
static SPRINTNO_LAST: Mutex<Option<HashMap<usize, f64>>> = Mutex::new(None);
const MISSILE_LOCK_FOLLOW: bool = true;
const MISSILE_MOTION_SIDE: bool = false;
const MISSILE_LEAN: f32 = 0.0; // v0.80-v0.93: -0.2 (toward the missile)
const LOCK_MIN_CROSS: f32 = 0.5;
const LOCK_SAME_MISSILE: f64 = 1.0;
const TURN_MISSILE_COS: f32 = 0.5; // v0.90b: 60 degrees (was 90: compounded every second, it turned an ally at 200 u/s round)
/// v0.97 (19 logs, under fire at 80 u/s or more, out of the shell swerve: a course more than 90 degrees off the motion lost
/// 36 u/s in 2 s and left the ship under 80 u/s 43 % of the time, against +1 u/s and 11 % within 30 degrees; slow under
/// shells the allies took 36.6 %/min, ~20 between 80 and 200 u/s, the player 15.5 overall and turning 15 deg/s against 22):
/// aimed at or with shells coming, the course stays within 60 degrees of the motion (TURN_MISSILE_COS), as with a missile
/// locked; the swerve's own heading, a decided brake, the last-second break and a wall without room are left alone.
const TURN_FIRE_ENABLED: bool = true;
/// v0.90 (from the player: 15.8 %/min of damage within 400 units of the nearest enemy, ~6 %/min at 400-1100):
/// closer than this to the nearest enemy, a push off it, up to CLOSE_WEIGHT at contact.
/// v1.27.7: back to 450 (1.27.3-1.27.6 tried 600: allies' shell hits 17.0 / 18.1 / 18.0 / 18 % over 40-60 battles,
/// 18.9 at 450: no gain beyond the noise, and failures 45-54 % vs 39 %).
const CLOSE_DISTANCE: f32 = 450.0;
/// v1.14.5 (correction +67.8 s, "il aurait dû partir plus tôt vers le bas": the 60-degree turn limit under fire,
/// TURNF, turned ANTI's way down into a climb for 1.3 s; hit, fire, retreat): a shot due within this many seconds
/// frees ANTI's side from the turn limit.
const ANTI_TURN_FREE_SECONDS: f32 = 1.25;
/// v0.90: the least push a swerve is given (the stock steering then weighs a fifth at most).
const SWERVE_PUSH: f32 = 4.0;
/// v1.27.5: back to 6 (1.27.4's 12 raised allies' shell hits 17.0 -> 18.1 % in 40 battles).
const CLOSE_WEIGHT: f32 = 6.0;
/// v0.89, from the player (he opens high and crosses flat at 200-250 u/s, more than 1300 units out): aimed at by
/// APPROACH_AIMED or more within APPROACH_DISTANCE of the enemy group, a course aimed at the group (cosine above
/// APPROACH_COS) is turned to APPROACH_TURN_COS from it (60 degrees), on the side it already slides to.
const APPROACH_AIMED: u32 = 2;
const APPROACH_DISTANCE: f32 = 1600.0;
const APPROACH_COS: f32 = 0.8;
const APPROACH_TURN_COS: f32 = 0.5;
const CROWD_BOOST_SPEED: f32 = 60.0;
const CROWD_BOOST_COS: f32 = 0.7;
const ORBIT_BOOST_SPEED: f32 = 100.0;
const ORBIT_BOOST_MISSILE_GAP: f32 = 3.0;
/// v1.1 (anticipate.rs): a gun aiming at another ship counts when its aim line passes this close to this one.
const ANTICIPATE_ACROSS: f32 = 160.0;
/// v1.30.0, LINEFIRE (Stereosourcil, 22:04 log combat 2 +33.5 s: "d'accord il n'était pas la cible. Mais il aurait dû savoir
/// qu'il était sur la ligne de mire"; A2 sat 215 u off the line of a long volley at the player, 360 u behind him, and the
/// shells that missed came to it): a gun whose target is a friendly ship this far or more in front of us on its aim line
/// (and whose aim line passes within the dodge tolerance, as for any aim) is answered like a gun aimed at us: its shot
/// is planned and dodged the usual way (anticipate.rs), not only when the line passes within ANTICIPATE_ACROSS.
const LINE_FIRE_MARGIN: f32 = 100.0;
/// v1.1: share of the course given to the push across the line of fire (the rest: the ship's other pushes), and the
/// least strength of that course.
const ANTICIPATE_SHARE: f32 = 0.8;
const ANTICIPATE_PUSH: f32 = 6.0;
/// v1.3: the shell swerve takes, among the headings that meet as few shells in flight, one within about 72 degrees of
/// the side the anticipation holds (cosine). Close-range shots of the 29/11 01:21 log, anticipation on: with the swerve
/// 44 % of hits and 14 u of aim error, without it 30 % and 20 u (the swerve took the course 78 % of the time, picking
/// the smallest turn and ignoring that side).
const ANTICIPATE_SWERVE_COS: f32 = 0.3;
/// v1.4, sprint: room wanted along the course, at least this many seconds at the ship's speed (or at least
/// SPRINT_ROOM_MIN_SPEED) plus 150, and never under BEAM_MIN_ROOM.
const SPRINT_ROOM_SECONDS: f32 = 1.2;
const SPRINT_ROOM_MIN_SPEED: f32 = 100.0;
/// v1.4.1, sprint: a course this close to the enemy group's direction never starts one (cos, ~41 degrees) and cuts one
/// under way (~32 degrees); v1.4 used BEAM_FOES_COS (72 degrees).
const SPRINT_FOES_START_COS: f32 = 0.75;
const SPRINT_FOES_CUT_COS: f32 = 0.85;
/// v1.5 (MWIDE), from the player: with 3 locked missiles or more he flies at 149 u/s (103 without) on turns of 417
/// units of radius (17 degrees/s), the allies at 115 u/s on 285 units (21 degrees/s); per missile he was hit 3-4 %
/// whatever their number, the allies 5.7 % with one, 9.2 % with two, 13 % with four or more. Two locked missiles or
/// more due within MWIDE_SECONDS: the course leads the motion by MWIDE_LEAD_SIN/COS (30 degrees) on one side, chosen
/// once (room, away from the enemy group and the missiles) and kept while that side stays clear (a flip at most every
/// MWIDE_FLIP_SECONDS), with the sprint; the episode ends MWIDE_GAP_SECONDS after the last tick with two.
const MWIDE_SECONDS: f32 = 4.0;
/// v1.6: overdrive (boost.rs allow_overdrive) for a close shot this long before it, under this temperature; and while
/// breaking from missiles, under this temperature.
const OVERDRIVE_SHOT_SECONDS: f32 = 0.6;
/// v1.6.1 had 330 (engines at 500 degrees or more rose from 9 % to 14 % of the time under fire in the v1.6 log).
/// v1.7.2: back to the v1.6 value, 400: the heat past 400 comes from hits, not thrust (1.6 to 1.7.1 logs: 99 % of the
/// seconds at 400 or more within 8 s of a jump of 100 degrees or more in a second).
const OVERDRIVE_SHOT_TEMPERATURE: f32 = 400.0;
const OVERDRIVE_MISSILE_TEMPERATURE: f32 = 300.0;
/// v1.11.0 (Stereosourcil, log of 09/12 22:27): never under the enemies; on its own side and up. A course counts as "under
/// the enemies" when the ship is more than UNDER_FOES_DY below their centre and the course runs toward their x
/// (horizontal part at least UNDER_FOES_X) without climbing (vertical part above UNDER_FOES_CLIMB, y down). The way
/// out instead: away from their x and up, SIDE_UP_X / SIDE_UP_Y, when it has BEAM_MIN_ROOM and is under the high
/// guard. The ally of that log came in at the right edge under three enemies, the wall guard sent it down (away
/// from them in height), the beam and the flat break sent it left under them, it slowed from 175 to 57 u/s under
/// three missiles falling from above and lost 31 % of its parts.
const UNDER_FOES_DY: f32 = 300.0;
const UNDER_FOES_X: f32 = 0.3;
const UNDER_FOES_CLIMB: f32 = -0.5;
const SIDE_UP_X: f32 = 0.8;
const SIDE_UP_Y: f32 = -0.6;
/// v1.11.0 (MDASH, Stereosourcil: "j'aurais foncé tout droit en larguant les flares"): under two locked missiles or more, one
/// straight line at full power (sprint, boost, overdrive) with the flares, in place of v1.5's wide turn (MWIDE), which
/// flipped its side twice in 2 s in that log while the ship slowed from 175 to 57 u/s. The line is the current
/// heading when it is clear, else the own-side-up way out, else the clearest of the headings turned by up to 90
/// degrees; it is kept while clear and changed at most every MWIDE_FLIP_SECONDS.
const MDASH_TURNS: [f32; 6] = [30.0, -30.0, 60.0, -60.0, 90.0, -90.0];
/// v1.21.4: MDASH's line never heads within acos(MDASH_GUN_COS) (60 degrees) of a gun firing within MDASH_GUN_SECONDS.
const MDASH_GUN_SECONDS: f32 = 1.5;
const MDASH_GUN_COS: f32 = 0.5;
const MWIDE_FLIP_SECONDS: f64 = 1.0;
const MWIDE_GAP_SECONDS: f64 = 1.0;
/// v1.5: flares in the wide turn while the soonest missile is this close (seconds).
/// v1.30.0: no longer used (the flare volleys replace it, see FLARE_VOLLEY_SECONDS).
#[allow(dead_code)]
const MWIDE_FLARE_SECONDS: f32 = 2.0;
/// v1.16.2: flares from this far out (s) under two missiles, or one missile with FLARE_EARLY_AIMED guns aimed at us.
/// v1.16.4: 5 s (was 3; 01:33 log combat 6 +65.8 s, Stereosourcil: flares from 2.9 s on were "déjà trop près").
/// v1.30.0: no longer used (see FLARE_VOLLEY_SECONDS).
#[allow(dead_code)]
const FLARE_EARLY_SECONDS: f32 = 5.0;
/// v1.16.4: no flare once the soonest missile is closer than this (s): a decoy dropped beside the ship pulls the
/// missile into it (01:33 log: A2 dropped 18 flares down to 1.0 s, the missile swung to them and hit, 90 -> 68 %).
const FLARE_LATE_SECONDS: f32 = 1.5;
#[allow(dead_code)]
const FLARE_EARLY_AIMED: u32 = 2;
/// v1.30.0, flare volleys (Stereosourcil, 22:04 log combat 2: "il ne faudrait pas les activer instantanément. Si il est
/// possible d'esquiver le 1er missile (et les quelques suivants), il faudrait garder les flares pour les suivants",
/// and "smartfire les flares"; A1 burnt 28 of its 100 flares in 1 s on a missile it was already dodging at 145 u/s,
/// the release fired at the launchers' own rate from 5 s out). Each locked missile coming within FLARE_VOLLEY_SECONDS
/// is dodgeable when the ship crosses its line at flare_dodge_speed or more and it arrives FLARE_DODGE_GAP or more
/// after the one before (time to dodge again). The first one that is not starts one volley: flare_volley flares per
/// missile arriving within FLARE_DODGE_GAP of it, fired from then down to FLARE_LATE_SECONDS, then nothing more
/// for those missiles. Outside a volley, while a missile is locked on the ship, every launcher is held (this mod's
/// and hf_ai's ai_flares, data only as in 1.17.1), so the flares are kept for the missiles that need them.
const FLARE_VOLLEY_SECONDS: f32 = 4.0;
const FLARE_DODGE_GAP: f32 = 1.0;
const FLARE_VOLLEY_MAX: u32 = 40;
static FLARE_VOLLEY: AtomicU32 = AtomicU32::new(8);
static FLARE_DODGE_SPEED: AtomicU32 = AtomicU32::new(0x42c8_0000); // 100.0
/// v1.30.0: per ship, (end of the volley's missiles on the game clock, flares fired, flares wanted).
static FLARE_VOLLEYS: Mutex<Option<HashMap<usize, (f64, u32, u32)>>> = Mutex::new(None);
/// v1.35.0, SALVO (Stereosourcil's correction, 18:37 log combat 1 +76.8 s, A1 under 3 missiles 100-250 u apart: "booster
/// dans la direction que j'ai choisi. 3 missiles certes, mais ils sont proches, il aurait esquivé les 3 en même temps.
/// Pour être encore plus sûr, quelques flares"). A1 fled down-left along its slide into the missiles' height band and
/// was hit (100 -> 69 %); his course went up, square across their common heading, on the side of their mean line A1
/// was already on (about 140 u). Locked missiles due within SALVO_HORIZON s, at least SALVO_MIN of them, all within
/// SALVO_SPREAD u of the soonest one and SALVO_HEADING_DEG of its heading, the soonest due within SALVO_START s: course
/// square to their mean heading, side = where the ship is from their mean line (SALVO_OFFSET_MIN u; closer: its slide),
/// never into an edge / the ground or toward an enemy within SALVO_FOE_DISTANCE (other side then), one boost even if
/// it reverses, SALVO_FLARES flares. The direction is kept until the group has passed.
const SALVO_HORIZON: f32 = 3.0;
const SALVO_MIN: usize = 2;
const SALVO_SPREAD: f32 = 350.0;
const SALVO_HEADING_DEG: f32 = 30.0;
const SALVO_START: f32 = 2.0;
const SALVO_OFFSET_MIN: f32 = 30.0;
const SALVO_FOE_DISTANCE: f32 = 600.0;
const SALVO_FOE_COS: f32 = 0.7;
const SALVO_BOOST_SECONDS: f64 = 1.0;
/// Highest engine temperature the salvo boost starts from (the shot boost: 260; it stops at 320 either way).
const SALVO_BOOST_MAX_START: f32 = 300.0;
const SALVO_FLARES: u32 = 3;
/// Per ship: (until, course x, y, last tick).
static SALVOS: Mutex<Option<HashMap<usize, (f64, f32, f32, f64)>>> = Mutex::new(None);
/// v1.16.3 (Stereosourcil, 01:08 log combat 4: A2 fell from 164 to 87 u/s turning 5 times in 1.3 s just as 22 shells and 3
/// missiles came, then hit engines locked it at 30-80 u/s for 9 s under 3 guns: "il doit pas attendre d'être touché
/// avant de prendre de la vitesse"): a sprint as soon as a missile is locked within THREAT_SPRINT_MISSILE_SECONDS or
/// THREAT_SPRINT_AIMED guns aim at the ship, started below THREAT_SPRINT_SPEED (kept while the threat lasts).
const THREAT_SPRINT_MISSILE_SECONDS: f32 = 4.0;
const THREAT_SPRINT_AIMED: u32 = 2; // v1.20.8 tried 3 (hit worse, failures 16 / 30)
const THREAT_SPRINT_SPEED: f32 = 150.0; // v1.20.6 tried 200 (worse)
/// v1.16.3: during that sprint the course turns at most THREAT_TURN_DEG per THREAT_TURN_SECONDS from the last tick's
/// (MBEAM, the last-second break and the missile / gun / ground guards are not limited).
const THREAT_TURN_DEG: f32 = 60.0;
const THREAT_TURN_SECONDS: f32 = 0.5;
/// v1.26.2: MENG line (rule 53.): per ship (clock, body velocity x, y) of its last line, and the spacing.
static MENG_LAST: Mutex<Option<HashMap<usize, (f64, f32, f32)>>> = Mutex::new(None);
const MENG_SECONDS: f64 = 0.1;
/// Per ship: (clock, final course x, y) of the last tick, for the threat-sprint turn limit.
/// v1.33.0 (CTRACE): each allied ship's last final course (clock, x, y), to log the stages of a sharp reversal.
static CTRACE_LAST: Mutex<Option<HashMap<usize, (f64, f32, f32)>>> = Mutex::new(None);
/// v1.33.0: a final course turned more than this (cosine) from the previous tick's is traced (CTRACE, debug_log).
const CTRACE_COS: f32 = -0.3;
static THREAT_COURSE: Mutex<Option<HashMap<usize, (f64, f32, f32)>>> = Mutex::new(None);
/// v1.5 (MKEEP / MBEND), one missile, from 309 ally missiles: 1.5 s before it arrived, a ship already crossing its path
/// that kept its heading was hit 1.7 % of the time, 10.5 % when the dodge turned it; moving along the path or toward
/// it: 8.5 % keeping within 45 degrees, 14.5 % turning more. From MKEEP_SECONDS, at MKEEP_MIN_SPEED or more: crossing
/// the missile's path (sine MKEEP_CROSS) and not toward it, the motion is kept; else the break turns at most 45 degrees
/// off the motion.
const MKEEP_SECONDS: f32 = 1.5;
const MKEEP_MIN_SPEED: f32 = 60.0;
const MKEEP_CROSS: f32 = 0.5;
const MBEND_COS: f32 = 0.707;
const MBEND_SIN: f32 = 0.707;
/// v1.5: room wanted along these headings (seconds at the ship's speed, + 150, at least BEAM_MIN_ROOM), and never
/// within this cosine of the enemy group's direction.
const MKEEP_ROOM_SECONDS: f32 = 1.2;
const MKEEP_FOES_COS: f32 = 0.85;
/// v1.5 (RELOAD): an enemy with magazines within RELOAD_RANGE (never beyond 85 % of the ship's own reach) pushes it
/// away, (1 - d/range) x RELOAD_WEIGHT, x RELOAD_WEIGHT_FULL once RELOAD_FULL_SHARE of its magazines are full.
const RELOAD_RANGE: f32 = 850.0;
const RELOAD_FULL_SHARE: f32 = 0.7;
const RELOAD_WEIGHT: f32 = 1.5;
const RELOAD_WEIGHT_FULL: f32 = 4.0;
/// v1.5: per ship, the wide turn: (since, last tick with two missiles, side, last flip).
/// v1.11.0 (MDASH): (since, last tick with two missiles, line x, line y, last change).
static WIDE: Mutex<Option<HashMap<usize, (f64, f64, f32, f32, f64)>>> = Mutex::new(None);
/// v1.3 (MSIDE lines, log only): the soonest locked missile measured once when it is this many seconds away.
const MSIDE_SECONDS_MIN: f32 = 0.8;
const MSIDE_SECONDS_MAX: f32 = 1.25;
/// Enemy shell speed (u/s), measured on the shells in flight (smoothed), and its default.
static SHELL_SPEED: AtomicU32 = AtomicU32::new(0x447a_0000); // 1000.0
const OFF_GUN_RATE_TIMER: usize = 0x86c;
const OFF_GUN_BLOCK_TIMER: usize = 0x870;

/// Seconds before this ship's next round can leave a barrel: the soonest of its live guns (rate and block timers when
/// a round is loaded, the reload timer otherwise). Infinite with no gun.
unsafe fn next_shot(ship: usize) -> f32 {
    let mut best = f32::INFINITY;
    for group in OFF_GUN_GROUPS {
        let (begin, end) = (read::<usize>(ship + group), read::<usize>(ship + group + 8));
        if !plausible(begin) || end <= begin || (end - begin) % LINK_SIZE != 0 || (end - begin) / LINK_SIZE > MAX_GUNS {
            continue;
        }
        for link in (begin..end).step_by(LINK_SIZE) {
            let gun: usize = read(link + OFF_LINK_TARGET);
            if !plausible(gun) || read::<usize>(gun + OFF_NODE_OWNER_PART) != ship || read::<i32>(gun + OFF_STATE) == 0 {
                continue;
            }
            let loaded = read::<f32>(gun + OFF_GUN_LOADED);
            let t = if loaded.is_finite() && loaded >= 1.0 {
                read::<f32>(gun + OFF_GUN_RATE_TIMER).max(read::<f32>(gun + OFF_GUN_BLOCK_TIMER)).max(0.0)
            } else {
                read::<f32>(gun + OFF_GUN_LOAD_TIMER).max(0.0)
            };
            if t.is_finite() && t < best {
                best = t;
            }
        }
    }
    best
}

/// v1.25.2, log only (Stereosourcil, 15/12: measure the enemies' real firing rhythm before fixing STRIKE): every enemy gun
/// is watched once per game tick; a shot = rounds loaded (+0x860) dropping or the rate timer (+0x86c) jumping up.
/// Per gun: time between two shots, rate timer right after a shot, most rounds held. Per enemy ship: a salvo = half of
/// its guns or more fired within GUN_SALVO_WINDOW; then the time until one of its guns can fire again (next_shot <=
/// GUN_READY_EPS) and until half can (guns_ready). ENEMYGUNS line every GUN_WATCH_LOG_SECONDS of game time.
struct GunWatch {
    clock: f64,
    logged: f64,
    /// gun -> (rounds loaded, rate timer, last shot, last seen)
    guns: HashMap<usize, (f32, f32, f64, f64)>,
    /// ship -> (recent shot times, salvo time waiting for the first gun, salvo time waiting for half the guns)
    ships: HashMap<usize, (Vec<f64>, Option<f64>, Option<f64>)>,
    intervals: [u32; 7],
    first_ready: [u32; 7],
    half_ready: [u32; 7],
    rate_sum: f64,
    rate_max: f32,
    rate_n: u32,
    rounds_max: f32,
    shots: u32,
    salvos: u32,
}
static GUN_WATCH: Mutex<Option<GunWatch>> = Mutex::new(None);
const GUN_SALVO_WINDOW: f64 = 0.5;
const GUN_READY_EPS: f32 = 0.05;
const GUN_WATCH_LOG_SECONDS: f64 = 60.0;
/// Bin edges (s) for the ENEMYGUNS histograms: <0.25, 0.25-0.5, 0.5-1, 1-1.5, 1.5-2, 2-3, >= 3.
const GUN_BINS: [f64; 6] = [0.25, 0.5, 1.0, 1.5, 2.0, 3.0];

fn gun_bin(t: f64) -> usize {
    GUN_BINS.iter().position(|&e| t < e).unwrap_or(GUN_BINS.len())
}

unsafe fn watch_enemy_guns(enemies: &[usize], now: f64) {
    if !now.is_finite() {
        return;
    }
    let Ok(mut g) = GUN_WATCH.try_lock() else { return };
    let w = g.get_or_insert_with(|| GunWatch {
        clock: f64::NAN,
        logged: now,
        guns: HashMap::new(),
        ships: HashMap::new(),
        intervals: [0; 7],
        first_ready: [0; 7],
        half_ready: [0; 7],
        rate_sum: 0.0,
        rate_max: 0.0,
        rate_n: 0,
        rounds_max: 0.0,
        shots: 0,
        salvos: 0,
    });
    if w.clock == now {
        return; // already watched this game tick (another ally)
    }
    if now < w.clock || now < w.logged {
        // new battle (clock restarted)
        w.guns.clear();
        w.ships.clear();
        w.logged = now;
    }
    w.clock = now;
    for &ship in enemies {
        let mut fired = 0u32;
        for group in OFF_GUN_GROUPS {
            let (begin, end) = (read::<usize>(ship + group), read::<usize>(ship + group + 8));
            if !plausible(begin) || end <= begin || (end - begin) % LINK_SIZE != 0 || (end - begin) / LINK_SIZE > MAX_GUNS {
                continue;
            }
            for link in (begin..end).step_by(LINK_SIZE) {
                let gun: usize = read(link + OFF_LINK_TARGET);
                if !plausible(gun) || read::<usize>(gun + OFF_NODE_OWNER_PART) != ship || read::<i32>(gun + OFF_STATE) == 0 {
                    continue;
                }
                let loaded = read::<f32>(gun + OFF_GUN_LOADED);
                let rate = read::<f32>(gun + OFF_GUN_RATE_TIMER);
                if !loaded.is_finite() || !rate.is_finite() {
                    continue;
                }
                if loaded > w.rounds_max {
                    w.rounds_max = loaded;
                }
                match w.guns.get_mut(&gun) {
                    Some(e) => {
                        let shot = loaded < e.0 - 0.5 || rate > e.1 + 0.05;
                        if shot {
                            fired += 1;
                            w.shots += 1;
                            if e.2.is_finite() {
                                w.intervals[gun_bin(now - e.2)] += 1;
                            }
                            e.2 = now;
                            if rate > 0.0 {
                                w.rate_sum += rate as f64;
                                w.rate_n += 1;
                                if rate > w.rate_max {
                                    w.rate_max = rate;
                                }
                            }
                        }
                        e.0 = loaded;
                        e.1 = rate;
                        e.3 = now;
                    }
                    None => {
                        w.guns.insert(gun, (loaded, rate, f64::NAN, now));
                    }
                }
            }
        }
        let (ready, total) = guns_ready(ship, 0.0);
        let first_ok = next_shot(ship) <= GUN_READY_EPS;
        let half_ok = total > 0 && ready * 2 >= total;
        let e = w.ships.entry(ship).or_insert((Vec::new(), None, None));
        for _ in 0..fired {
            e.0.push(now);
        }
        e.0.retain(|&t| now - t < GUN_SALVO_WINDOW);
        if total > 0 && fired > 0 && (e.0.len() as u32) * 2 >= total && e.1.is_none() && e.2.is_none() {
            e.1 = Some(now);
            e.2 = Some(now);
            e.0.clear();
            w.salvos += 1;
        }
        // measured from the next tick on (the shot tick itself still shows the old timers)
        if let Some(t0) = e.1 {
            if now > t0 && first_ok {
                w.first_ready[gun_bin(now - t0)] += 1;
                e.1 = None;
            }
        }
        if let Some(t0) = e.2 {
            if now > t0 && half_ok {
                w.half_ready[gun_bin(now - t0)] += 1;
                e.2 = None;
            }
        }
    }
    w.guns.retain(|_, v| now - v.3 < 10.0);
    if now - w.logged >= GUN_WATCH_LOG_SECONDS {
        let rate_avg = if w.rate_n > 0 { w.rate_sum / w.rate_n as f64 } else { f64::NAN };
        log::info!(
            "hf_elite_pilots: ENEMYGUNS {:.0} s | shots {} | gun interval {:?} | rate timer after shot avg {:.2} max {:.2} | rounds max {:.0} | salvos {} | first gun ready after {:?} | half ready after {:?} | bins <0.25 <0.5 <1 <1.5 <2 <3 >=3",
            now - w.logged, w.shots, w.intervals, rate_avg, w.rate_max, w.rounds_max, w.salvos, w.first_ready, w.half_ready
        );
        w.logged = now;
        w.intervals = [0; 7];
        w.first_ready = [0; 7];
        w.half_ready = [0; 7];
        w.rate_sum = 0.0;
        w.rate_max = 0.0;
        w.rate_n = 0;
        w.shots = 0;
        w.salvos = 0;
    }
}

/// v1.14.3: (guns ready within `within` s, working guns) of `ship`, read as next_shot does.
unsafe fn guns_ready(ship: usize, within: f32) -> (u32, u32) {
    let (mut ready, mut total) = (0u32, 0u32);
    for group in OFF_GUN_GROUPS {
        let (begin, end) = (read::<usize>(ship + group), read::<usize>(ship + group + 8));
        if !plausible(begin) || end <= begin || (end - begin) % LINK_SIZE != 0 || (end - begin) / LINK_SIZE > MAX_GUNS {
            continue;
        }
        for link in (begin..end).step_by(LINK_SIZE) {
            let gun: usize = read(link + OFF_LINK_TARGET);
            if !plausible(gun) || read::<usize>(gun + OFF_NODE_OWNER_PART) != ship || read::<i32>(gun + OFF_STATE) == 0 {
                continue;
            }
            let loaded = read::<f32>(gun + OFF_GUN_LOADED);
            let t = if loaded.is_finite() && loaded >= 1.0 {
                read::<f32>(gun + OFF_GUN_RATE_TIMER).max(read::<f32>(gun + OFF_GUN_BLOCK_TIMER)).max(0.0)
            } else {
                read::<f32>(gun + OFF_GUN_LOAD_TIMER).max(0.0)
            };
            total += 1;
            if t.is_finite() && t <= within {
                ready += 1;
            }
        }
    }
    (ready, total)
}

/// Orbit (v0.66): the incoming shells count as one shooter's when their weighted directions agree this much
/// (cos 30 deg)...
const ORBIT_CONCENTRATION: f32 = 0.87;
/// ...and the ship turns the other way round only if it was going round at least this fast (u/s).
const ORBIT_MIN_SPEED: f32 = 30.0;
/// Back to the middle (v0.65): falling back closer than this to a side edge pulls inward...
const CENTER_ROOM: f32 = 600.0;
/// ...unless the enemy group is inward within these distances.
const CENTER_BLOCK_DX: f32 = 800.0;
const CENTER_BLOCK_DY: f32 = 500.0;
/// Keep moving (v0.65): within KEEP_MOVING_RANGE of an enemy, a ship slower than KEEP_MOVING_SPEED for
/// KEEP_MOVING_AFTER seconds slides sideways to the nearest enemy, switching sides every 2 to 3.5 s. Allies were
/// below 80 u/s a third of the time but in more than half of the seconds before a hit.
const KEEP_MOVING_SPEED: f32 = 200.0; // v1.20.4 tried 250 (worse); v1.20.3: was 150; v1.20.1 tuning (12:51 log: shells hit 27 % at 50-100 u/s, 21 % at 100-150, 16 % at 150-200): was 100
const KEEP_MOVING_AFTER: f64 = 1.0;
const KEEP_MOVING_RANGE: f32 = 2200.0;
const KEEP_MOVING_WEIGHT: f32 = 3.0; // v1.20.2 tried 5.0 (hit 21.9 %, worse than 20.5 %): back to 3.0 in 1.20.3; v1.20.7 tried 2.0 (worse)
const KEEP_MOVING_SHARE: f32 = 0.8;
static SLOW_SINCE: Mutex<Option<HashMap<usize, f64>>> = Mutex::new(None);

/// Unstuck (v0.63): falling back under fire, a ship slower than UNSTUCK_SPEED for UNSTUCK_AFTER seconds commits to
/// one escape direction for UNSTUCK_HOLD seconds. Shell dodges from every side cancelled each other and its flight:
/// an ally fell back at 20-40 u/s, 250 units from three enemies, and lost 28 % of its parts in 4 s.
const UNSTUCK_SPEED: f32 = 50.0;
const UNSTUCK_AFTER: f64 = 1.5;
const UNSTUCK_HOLD: f64 = 2.0;
/// While held, the push keeps at least this share of its strength along the escape direction...
const UNSTUCK_FORWARD: f32 = 0.8;
/// ...and at most this share sideways (dodges still shift it, they no longer reverse it).
const UNSTUCK_SIDE: f32 = 0.6;
/// Per ship: (slow since, hold until, escape x, escape y); NaN = not slow.
static UNSTUCK: Mutex<Option<HashMap<usize, (f64, f64, f32, f32)>>> = Mutex::new(None);
/// v0.68: per ship, the missile sidestep kept: (chosen at, expected impact clock of the missile that chose it, x, y).
static BREAK_DIR: Mutex<Option<HashMap<usize, (f64, f64, f32, f32)>>> = Mutex::new(None);
/// v0.69: per ship, the beam side kept during a missile chase: (last used at, x, y).
static BEAM_SIDE: Mutex<Option<HashMap<usize, (f64, f32, f32)>>> = Mutex::new(None);
/// v0.74: per ship, until when a brake against shells holds the other moves off.
static BRAKE_UNTIL: Mutex<Option<HashMap<usize, f64>>> = Mutex::new(None);
/// v0.90: the missile escape locked per ship: (chosen at, expected impact, direction x, y).
static ESCAPE: Mutex<Option<HashMap<usize, (f64, f64, f32, f32)>>> = Mutex::new(None);
/// v0.89: the start chosen under shells per ship: (held until, direction x, y).
/// v0.90b: (held until, direction x, y, next check, angle in degrees).
static LAUNCH: Mutex<Option<HashMap<usize, (f64, f32, f32, f64, f32)>>> = Mutex::new(None);

/// Room (units) from (x, y) along the unit direction (dx, dy) before a side edge, the ceiling or the low floor.
fn room_along(x: f32, y: f32, dx: f32, dy: f32) -> f32 {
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
const DODGE_CEILING_Y: f32 = -2000.0;

/// room_along with the dodges' ceiling DODGE_CEILING_Y.
fn dodge_room_along(x: f32, y: f32, dx: f32, dy: f32) -> f32 {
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

/// Last logged position per ship (clock, x, y): its real velocity in the log (v0.57).
static LAST_POS: Mutex<Option<HashMap<usize, (f64, f32, f32)>>> = Mutex::new(None);
/// v1.13.0: per allied ship, the clock of its last COURSE line.
static COURSE_LAST: Mutex<Option<HashMap<usize, f64>>> = Mutex::new(None);
/// Seconds between two COURSE lines of one ship (the STRACK rate).
const COURSE_SECONDS: f64 = 0.25;
static CROSSING: Mutex<Option<HashMap<usize, (f32, f32, f64, Option<(f32, f32)>)>>> = Mutex::new(None);
/// A point at least this far across (x) starts a crossing.
const CROSS_MIN_DISTANCE: f32 = 800.0;
/// The crossing ends within this of the point...
const CROSS_ARRIVED: f32 = 300.0;
/// ...after this long...
const CROSS_MAX_SECONDS: f64 = 12.0;
/// ...or when an enemy comes within this of the way there.
const CROSS_BLOCKED: f32 = 400.0;
/// Push factor while crossing.
const CROSS_BOOST: f32 = 2.0;
/// Surrounded (v0.50): enemies within this count, from this many pairs around the ship...
const GAP_RANGE: f32 = 1800.0;
const GAP_MIN_PAIRS: u32 = 2;
/// ...directions tried (every 5 degrees)...
const GAP_DIRECTIONS: usize = 72;
/// ...and none that would take it, this far along, below GAP_FLOOR_Y or above GAP_CEILING_Y.
const GAP_LOOKAHEAD: f32 = 400.0;
const GAP_FLOOR_Y: f32 = -600.0;
const GAP_CEILING_Y: f32 = -1600.0;
/// Room kept on the way from an enemy that is not shooting at the ship (v0.48): no collision, nothing more.
const IDLE_PATH_CLEAR: f32 = 200.0;
/// Over the group (v0.47): the waypoint is this far above the highest enemy...
const CROSS_VIA_ABOVE: f32 = 450.0;
/// ...and never higher than this (the ceiling).
const CROSS_VIA_TOP_Y: f32 = -1300.0; // v0.61: was -1650 (a crossing via y -1647 carried an ally to y -1945)

/// Whether the way (ax, ay)-(bx, by) keeps `clear` from every enemy shooting at the ship and IDLE_PATH_CLEAR from
/// the others (v0.48: passing between enemies that are not firing at it is fine).
fn path_clear(foes: &[(f32, f32, f32)], hot: &[bool], ax: f32, ay: f32, bx: f32, by: f32, clear: f32) -> bool {
    foes.iter().enumerate().all(|(i, f)| {
        let need = if hot.get(i).copied().unwrap_or(true) { clear } else { IDLE_PATH_CLEAR };
        segment_distance(f.0, f.1, ax, ay, bx, by) >= need
    })
}

/// How much a spot loses for being high above the enemies (v0.49): free up to OPEN_HEIGHT_FREE above their mean
/// height, then 1 for 1 (the farthest point from low enemies was always the top row, y -1450).
fn height_penalty(y: f32, group_y: f32) -> f32 {
    if !group_y.is_finite() {
        return 0.0;
    }
    ((group_y - OPEN_HEIGHT_FREE) - y).max(0.0) * OPEN_HEIGHT_PENALTY
}

/// Distance from (px, py) to the segment (ax, ay)-(bx, by).
fn segment_distance(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let (ex, ey) = (bx - ax, by - ay);
    let len2 = ex * ex + ey * ey;
    let t = if len2 > 1.0 { (((px - ax) * ex + (py - ay) * ey) / len2).clamp(0.0, 1.0) } else { 0.0 };
    (px - (ax + ex * t)).hypot(py - (ay + ey * t))
}

/// The open-space point for a ship at (sx, sy) among `foes`, or None when it already has about as much room.
/// Also returns the best point found and its gain over the ship's own spot (for the log when none is taken).
fn open_point(creature: usize, sx: f32, sy: f32, foes: &[(f32, f32, f32)], hot: &[bool], friends: &[(usize, f32, f32, f32)]) -> (Option<(f32, f32)>, Option<(f32, f32, f32)>) {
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
unsafe fn regroup_point(creature: usize) -> Option<(f32, f32)> {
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

const OFF_GUN_GROUPS: [usize; 2] = [0x13a8, 0x13c0];
const OFF_LINK_TARGET: usize = 8;
const LINK_SIZE: usize = 0x18;
const OFF_NODE_OWNER_PART: usize = 0xb8;
/// Rounds loaded in a gun's magazine (f32, whole rounds; Part_Tick adds one per load step).
const OFF_GUN_LOADED: usize = 0x860;
/// Time left before the next round is loaded (f32; Part_Tick).
const OFF_GUN_LOAD_TIMER: usize = 0x864;
const MAX_GUNS: usize = 64;

/// An enemy that has just emptied its magazines (v0.36): it has guns, and none holds a loaded round. Until one
/// is loaded again it cannot shoot, so it is no threat (shells already in the air are still dodged).
unsafe fn disarmed(ship: usize) -> bool {
    let mut guns = 0usize;
    for group in OFF_GUN_GROUPS {
        let (begin, end) = (read::<usize>(ship + group), read::<usize>(ship + group + 8));
        if !plausible(begin) || end <= begin || (end - begin) % LINK_SIZE != 0 || (end - begin) / LINK_SIZE > MAX_GUNS {
            continue;
        }
        for link in (begin..end).step_by(LINK_SIZE) {
            let gun: usize = read(link + OFF_LINK_TARGET);
            if !plausible(gun) || read::<usize>(gun + OFF_NODE_OWNER_PART) != ship || read::<i32>(gun + OFF_STATE) == 0 {
                continue;
            }
            guns += 1;
            let loaded = read::<f32>(gun + OFF_GUN_LOADED);
            if !loaded.is_finite() || loaded >= 1.0 {
                return false;
            }
            // Empty and actually reloading (its load timer runs); a gun with no load timer at all (load time 0 in
            // its stats) may fire without a magazine, so it counts as armed.
            let timer = read::<f32>(gun + OFF_GUN_LOAD_TIMER);
            if !(timer > 0.0) {
                return false;
            }
        }
    }
    guns > 0
}

/// Per ship: the last push given (after smoothing) and when.
static SMOOTHED: Mutex<Option<HashMap<usize, (f64, f32, f32)>>> = Mutex::new(None);

/// The push actually applied: moves from the last one toward `(px, py)` at a rate of 1/SMOOTH_SECONDS, at once in an
/// emergency or after a pause (a new battle, a ship that had no push for a while).
fn smooth_push(ship: usize, now: f64, px: f32, py: f32, emergency: bool) -> (f32, f32) {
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
unsafe fn record_stock(creature: usize, hp: f32, retreat: bool, leaving: bool, missiles: u32, soonest: f32, shells: u32, reloading: u32) {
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

fn overlay_state(retreat: bool, leaving: bool) -> (&'static str, u32) {
    if leaving {
        ("LEAVING", overlay::YELLOW)
    } else if retreat {
        ("FALLBACK", overlay::RED)
    } else {
        ("COMBAT", overlay::CYAN)
    }
}

unsafe fn artillery_steer(creature: usize) {
    // A ship this module ordered out keeps only its emergency dodges and the minimum altitude (below).
    let leaving = creature >= 0x10000
        && read::<f32>(creature + OFF_SIDE) > 0.0
        && read::<u8>(creature + OFF_AI_FLAG) != 0
        && leave::leaving(creature);
    let artillery = if leaving {
        false
    } else {
        if read::<i32>(creature + OFF_MODE) != 1 {
            return;
        }
        let Some(artillery) = managed(creature) else { return };
        artillery
    };
    let (sx, sy) = (read::<f32>(creature + OFF_POS_X), read::<f32>(creature + OFF_POS_Y));
    if !sx.is_finite() || !sy.is_finite() {
        return;
    }
    let hp = health(creature);
    // 12. Critical damage: out of the battle (the game flies it out from the next tick on).
    if !leaving && leave::maybe_order(creature, hp) {
        return;
    }
    let (care, retreat, pressure) = caution(creature, hp);
    let radius = read::<f32>(creature + OFF_RADIUS).clamp(0.0, 600.0);

    // 1. Keep away from every enemy: outside `keep_away`, and outside the enemy's own weapon reach when asked.
    let (mut kx, mut ky) = (0.0f32, 0.0f32);
    // v1.5 (RELOAD): away from enemies with magazines (refill.rs)
    let (mut rlx, mut rly) = (0.0f32, 0.0f32);
    let (mut reload_near, mut reload_full) = (0u32, 0u32);
    let reload_rule = RELOAD_RULE.load(Ordering::Relaxed) && !leaving;
    // 2. Slip off the aim line of enemies pointing their guns at us.
    let (mut ax, mut ay) = (0.0f32, 0.0f32);
    let mut enemies_near = 0u32;
    let mut aimed_at = 0u32;
    // v1.10.0: the guns aiming at the ship (position, unit aim line)
    let mut aimers: Vec<(f32, f32, f32, f32)> = Vec::new();
    // v1.1: the enemy shots due within anticipate::LEAD s, aimed at this ship (anticipate.rs)
    let mut shots: Vec<anticipate::Shot> = Vec::new();
    // v1.28.0 (shot_pre_slide): the guns aiming at the ship and firing within anticipate::PRE_HORIZON, past LEAD
    let mut pre_shots: Vec<anticipate::Shot> = Vec::new();
    // v1.14.2: guns aiming at the ship, within CLOSE_GUN_DISTANCE, firing within CLOSE_GUN_SECONDS (x, y, distance)
    let mut close_guns: Vec<(f32, f32, f32)> = Vec::new();
    // v1.30.0, LINEFIRE (see LINE_FIRE_MARGIN): guns aiming at a friendly ship with this one behind it on the line
    let mut line_fire = 0u32;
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
            if reload_rule && d_all.is_finite() && d_all > 1.0 {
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
            if keep_away > 0.0 {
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
            if dodge_range > 0.0 && read::<u8>(other + OFF_AI_FLAG) != 0 {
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
                        let shot_in = next_shot(other);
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
                        // v1.1: its own target, or its aim line close by
                        if anticipate::enabled()
                            && shot_in.is_finite()
                            && shot_in <= anticipate::LEAD
                            && (read::<usize>(other + OFF_TARGET) == creature || across.abs() < ANTICIPATE_ACROSS || behind_friend)
                            && shots.len() < 16
                            // v1.33.0: rocket launchers are dodged once their rockets fly (rule 4., ROCKET_HORIZON)
                            && !foes::info(other, read::<f64>(CLOCK)).rockets_only
                        {
                            shots.push(anticipate::Shot { gun: other, ux, uy, tau: shot_in, flight, along });
                        } else if anticipate::enabled()
                            && anticipate::pre_slide()
                            && shot_in.is_finite()
                            && shot_in > anticipate::LEAD
                            && shot_in <= anticipate::PRE_HORIZON
                            && (read::<usize>(other + OFF_TARGET) == creature || across.abs() < ANTICIPATE_ACROSS || behind_friend)
                            && pre_shots.len() < 16
                        {
                            pre_shots.push(anticipate::Shot { gun: other, ux, uy, tau: shot_in, flight, along });
                        }
                    }
                }
            }
        }
    }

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
    // v0.69: where a climbing ship will be in CLIMB_LOOKAHEAD s, for the missile breaks
    let (m_vx, m_vy) = ship_velocity(creature, read::<f64>(CLOCK), sx, sy);
    let early_ly = sy + (if m_vy.is_finite() { m_vy.min(0.0) } else { 0.0 }) * CLIMB_LOOKAHEAD;
    let m_speed = m_vx.hypot(m_vy);
    // v0.68: flight axis of the missile that decides the break
    let mut first_axis = (0.0f32, 0.0f32);
    // (seconds to impact, flight direction x/y, sidestep x/y) of each missile within range
    let mut breaks: Vec<(f32, f32, f32, f32, f32)> = Vec::new();
    let mut flipped = 0u32;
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
                    if !(t > 0.0 && t < STRAY_HORIZON) {
                        continue;
                    }
                    let miss = (dx - vx * t).hypot(dy - vy * t);
                    if !(miss < radius * 0.5 + STRAY_MARGIN) {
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
                let time_to_hit = d / closing.max(MISSILE_MIN_CLOSING);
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
                    let clear = radius * 0.5 + STRAY_MARGIN;
                    let (sign, why) = if pred.signum() != now_off.signum() && pred.abs() >= clear {
                        (pred.signum(), "crossed clear")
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
                breaks.push((time_to_hit, ux, uy, (nx + dx / d * MISSILE_LEAN) * strength, (ny + dy / d * MISSILE_LEAN) * strength));
            }
        }
    }
    // The soonest missile decides the break (v0.42): summing every missile's sidestep let a salvo from several
    // directions cancel out into a soft drift, toward the launchers. The others count for MISSILE_OTHERS_SHARE.
    if !breaks.is_empty() {
        let first = breaks.iter().enumerate().min_by(|a, b| a.1 .0.partial_cmp(&b.1 .0).unwrap_or(std::cmp::Ordering::Equal)).map(|(i, _)| i).unwrap_or(0);
        first_axis = (breaks[first].1, breaks[first].2);
        for (i, &(_, ux, uy, px_, py_)) in breaks.iter().enumerate() {
            let k = if i == first { 1.0 } else { MISSILE_OTHERS_SHARE };
            mx += px_ * k;
            my += py_ * k;
            if threats.len() < 64 {
                threats.push((ux, uy, px_ * k, py_ * k, true));
            }
        }
    }

    // 36. Fire suppression (v0.99; v1.12.0: only a burning fuel tank within reach of a module, fss.rs); the
    // game's AI waited for 20 % of the parts burning.
    let missile_in = chase.map_or(soonest_missile, |c| c.0.min(soonest_missile));
    let _ = fss::maybe_use(creature, read::<f64>(CLOCK), missile_in);

    // 4. Sidestep enemy shells and rockets whose straight-line path passes through the ship within the next moments.
    let (mut bx, mut by) = (0.0f32, 0.0f32);
    let mut braking = false;
    let mut brake_vec = (0.0f32, 0.0f32);
    let mut accelerating = false;
    let mut swerving = false;
    let mut swerve_deg = f32::NAN;
    let mut shells_in = 0u32;
    let mut with_flight = 0u32;
    let mut orbiting = false;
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
            let recross_on = anticipate::recross_on();
            // v1.33.0: rockets are slow: their path is taken relative to the ship's own motion
            let own_v = body_velocity(creature).unwrap_or((0.0, 0.0));
            for (si, &(x, y, vx, vy)) in shells.list.iter().enumerate() {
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
                // v1.28.0 (shot_recross): each shell's miss distance as it passes, per firing ship
                if recross_on && t < RECROSS_PASS_SECONDS && miss.is_finite() && miss < RECROSS_TRACK_MISS {
                    let owner = shells.owners.get(si).copied().unwrap_or(0);
                    if owner != 0 {
                        recross_pass(creature, owner, now, miss);
                    }
                }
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
            // Orbit (v0.66): the shells all come from one side (one shooter): turn around it the other way round
            // from the way the ship was going, at the same distance. The shooter leads the ship; the salvo lands
            // where it would have been (the player's own way of dodging).
            let mut orbit_dir: Option<(f32, f32)> = None;
            if ORBIT_ENABLED && !hits.is_empty() {
                let total: f32 = hits.iter().map(|h| h.2).sum();
                let (mut ux, mut uy) = (0.0f32, 0.0f32);
                for h in &hits {
                    ux += h.0 * h.2;
                    uy += h.1 * h.2;
                }
                let n = ux.hypot(uy);
                if total > 1.0e-3 && n / total >= ORBIT_CONCENTRATION {
                    let (ux, uy) = (ux / n, uy / n); // the shells' direction: from the shooter toward the ship
                    let (tx, ty) = (-uy, ux); // a tangent around the shooter
                    let (cvx, cvy) = ship_velocity(creature, now, sx, sy);
                    let vt = cvx * tx + cvy * ty;
                    // v0.81: always orbit under one shooter's shells (the player circles it at ~96 u/s, distance kept):
                    // against the way it was turning when it turns, else toward the side with more room
                    let sign = if vt.is_finite() && vt.abs() >= ORBIT_MIN_SPEED {
                        -vt.signum()
                    } else if room_along(sx, sy, tx, ty) >= room_along(sx, sy, -tx, -ty) {
                        1.0
                    } else {
                        -1.0
                    };
                    {
                        let (mut ox_, mut oy_) = (sign * tx, sign * ty);
                        let bad = |x: f32, y: f32| {
                            (x > 0.3 && sx > ARENA_X - WALL_GUARD_MIN)
                                || (x < -0.3 && sx < -ARENA_X + WALL_GUARD_MIN)
                                || (y > 0.3 && sy > GROUND_FLOOR_Y - SLIDE_ROOM)
                                || (y < -0.3 && sy < HIGH_GUARD_Y)
                        };
                        if bad(ox_, oy_) {
                            ox_ = -ox_;
                            oy_ = -oy_;
                        }
                        if !bad(ox_, oy_) {
                            orbit_dir = Some((ox_, oy_));
                        }
                    }
                }
            }
            orbiting = orbit_dir.is_some();
            for &(svx, svy, strength, dx, dy, near_middle) in &hits {
                let (dx, dy) = match orbit_dir {
                    Some(d) => d,
                    // Falling back (v0.59): a shell near the middle of the ship can be dodged either way; take the
                    // side the flight goes to, or the dodges undo the flight (one ship fell back at 50 u/s for 17 s).
                    None if retreat && near_middle > 0.5 && (kx != 0.0 || ky != 0.0) && dx * kx + dy * ky < 0.0 => {
                        with_flight += 1;
                        (-dx, -dy)
                    }
                    None => (dx, dy),
                };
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
                        if now < until && now < next && next - now <= SWERVE_EVAL_SECONDS as f64 {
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
                        boost::request(creature, now);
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
                    };
                    let toward = |dx: f32, dy: f32| group.map_or(false, |(gx_, gy_)| dx * gx_ + dy * gy_ > BEAM_FOES_COS) as u32;
                    // v0.95: where the heading takes the ship in SWERVE_FRIEND_SECONDS, within SWERVE_FRIEND_CLEAR of a
                    // friendly ship (one salvo, two hits)
                    let near_friend = |dx: f32, dy: f32| -> u32 {
                        let t = SWERVE_FRIEND_SECONDS;
                        let push = 0.5 * MANEUVER_ACCEL * t * t;
                        let (ox, oy) = (sx + lvx * t + dx * push, sy + lvy * t + dy * push);
                        friends.iter().any(|&(_, fx_, fy_, d)| d < SPACING_RANGE && (ox - fx_).hypot(oy - fy_) < SWERVE_FRIEND_CLEAR) as u32
                    };
                    // v1.3: against the side the shot anticipation holds (it makes the enemy guns lead wrong)
                    let anti_dir = anticipate::held(creature, now);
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
                            boost::request(creature, now);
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

    // 14. Open space (v0.29): with a group of enemies close by, during a retreat or near a boundary, head for the
    // open part of the arena instead of only away from them (straight away ends against a wall).
    let (mut ox, mut oy) = (0.0f32, 0.0f32);
    let mut open_at: Option<(f32, f32)> = None;
    let open_weight = fload(&OPEN_WEIGHT);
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
    // Crossing (v0.46): a point across the arena is followed to the end, even once the ship is no longer near a
    // boundary nor falling back (it used to stop halfway, at |x| 850, and come back to the enemies). Only a point
    // across the arena (v0.47: CROSS_MIN_DISTANCE in x; a climb up its own wall is no crossing).
    let mut crossing = false;
    let mut cross_via: Option<(f32, f32)> = None;
    {
        let now = read::<f64>(CLOCK);
        if let Ok(mut g) = CROSSING.lock() {
            let map = g.get_or_insert_with(HashMap::new);
            if gap_dir.is_some() || idle_far {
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
                if !map.contains_key(&creature) && sx.abs() > OPEN_NEAR_X && open_foes >= OPEN_MIN_FOES && !foes.is_empty() {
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
                    if top.is_finite()
                        && vy_ >= CROSS_VIA_TOP_Y
                        && value(tx, ty) > value(sx, sy) + OPEN_GAIN_MIN
                        && !clear(sx, sy, tx, ty)
                        && clear(sx, sy, vx_, vy_)
                        && clear(vx_, vy_, tx, ty)
                    {
                        map.insert(creature, (tx, ty, now, Some((vx_, vy_))));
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
                let must_switch = no_room || off_path || (impact < e.1 - BREAK_SWITCH_LEAD && into_new);
                if fresh && flips && off_path && !no_room {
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
    let keeps_away = artillery || retreat;
    let dodges = keeps_away || STANDARD_DODGE.load(Ordering::Relaxed);
    let flank_weight = fload(&FLANK_WEIGHT);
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
        return;
    }
    // An emergency (a locked missile in its last second or so, a shell headed for the middle of the ship): a short
    // engine boost along the sidestep.
    let now_clock = read::<f64>(CLOCK);
    if dodges
        // v0.80: for missiles only in their last MISSILE_BOOST_SECONDS (the player boosts 1.2 to 0.5 s before impact;
        // an earlier boost left it cooling down when it mattered)
        && (soonest_missile < MISSILE_BOOST_SECONDS
            || shell_threat > BOOST_SHELL_THREAT
            // v0.83: a slow orbit under shells boosts too (the player boosts 23 % of the time under shells), unless a
            // missile may need the boost soon
            || (orbiting && !missile_close && soonest_missile > ORBIT_BOOST_MISSILE_GAP && vel_x.hypot(vel_y) < ORBIT_BOOST_SPEED))
    {
        boost::request(creature, now_clock);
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
        ey = ey.abs(); // high up: break downward
    }
    if sx > EDGE_X {
        ex = -ex.abs();
    } else if sx < -EDGE_X {
        ex = ex.abs();
    }
    // 47. v1.14.2, UNDER target (see UNDER_FIRE_SECONDS): the point under the nearest enemy, while the ally is about
    // to fire and nothing is coming at it. The push is added after the ground clamp below.
    let mut under_target: Option<(f32, f32)> = None;
    // v1.15.0: OVER (the same point, above), and what each enemy carries (foes.rs)
    let mut over_active = false;
    let now_f = read::<f64>(CLOCK);
    let foe_info: Vec<foes::Info> = enemy_ships.iter().map(|&e| foes::info(e, now_f)).collect();
    let heavy_pos: Vec<(f32, f32)> =
        enemy_pos.iter().zip(&foe_info).filter(|(_, i)| i.heavy).map(|(&p, _)| p).collect();
    let near_heavy = |x: f32, y: f32| heavy_pos.iter().any(|h| (h.0 - x).hypot(h.1 - y) < HEAVY_DISTANCE);
    if !leaving && shots.is_empty() && missiles_on_us == 0 && sx.is_finite() && sy.is_finite() {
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
                } else if info.is_some_and(|f| f.top_cover.is_finite() && f.top_cover < over_max) {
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
        None => (nearest_enemy_x, nearest_enemy_y, CLOSE_DISTANCE, nearest_enemy),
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
    // v1.33.0, CTRACE: the course after each stage that can turn it, logged when it reverses (Stereosourcil, 18:05 log
    // combat 2 t 55.66: A1 turned left toward the missile against its own push, rule not identified).
    let mut ctrace: Vec<(&'static str, f32, f32)> = Vec::with_capacity(20);
    ctrace.push(("pushes", px, py));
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
                let score = arc + d / ALIGN_COST;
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
    // 37. Shot anticipation v2 (v1.1, anticipate.rs): from 1.4 s before an enemy shot, full thrust across its line of
    // fire until its volley is past; most of the course, the rest from the ship's other pushes (whose side it picks
    // when nothing else decides). Missiles first.
    let anti = if dodges && soonest_missile >= MISSILE_FLIGHT_SECONDS {
        let bad = &anti_bad;
        // v1.13.1: an enemy within CLOSE_DISTANCE, the side away from it first (anticipate.rs AWAY_MIN)
        let away = if nearest_enemy.is_finite() && nearest_enemy < CLOSE_DISTANCE && nearest_enemy > 1.0 && nearest_enemy_x.is_finite() {
            Some(((sx - nearest_enemy_x) / nearest_enemy, (sy - nearest_enemy_y) / nearest_enemy))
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
        // v1.28.0 (shot_recross): the held gun's shells closing in; with the sprint on and room to speed up, a boost
        // (the slide goes faster), else the side is reversed once (anticipate.rs)
        let now_r = read::<f64>(CLOCK);
        let mut recross_gun = None;
        if anticipate::recross_on() {
            if let Some(g) = anticipate::held_gun(creature, now_r) {
                if let Some(misses) = recross_closing(creature, g, now_r) {
                    let speed = pf_vx.hypot(pf_vy);
                    let can_speed_up = sprint::active(creature, now_r) && speed < RECROSS_FAST && !boost::engine_locked(creature);
                    if can_speed_up {
                        boost::request_for_shot(creature, now_r);
                    } else {
                        recross_gun = Some(g);
                    }
                    recross_log(creature, now_r, g, misses, if can_speed_up { "speed up" } else { "reverse asked" }, speed);
                }
            }
        }
        let plan = anticipate::plan(creature, now_r, pf_vx, pf_vy, radius, &shots, (px, py), &bad, &room, away, missile_from, &pre_shots, recross_gun, boost::engine_locked(creature));
        if let Some(a) = plan.as_ref().filter(|a| a.recrossed) {
            recross_log(creature, now_r, a.shot.gun, (f32::NAN, f32::NAN, f32::NAN), "reversed", pf_vx.hypot(pf_vy));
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
        let share = if a.soft { PRE_SLIDE_SHARE } else { ANTICIPATE_SHARE };
        // v1.13.3 (ANTI_ALONG): part of the push along the line of fire, away from the gun
        let (ux, uy) = (a.shot.ux, a.shot.uy);
        let (mut adx, mut ady) = (a.dx, a.dy);
        if !a.soft && ux.is_finite() && uy.is_finite() && adx * ux + ady * uy < ANTI_ALONG && !anti_bad(ux, uy) {
            let close = a.shot.flight < anticipate::NEAR_FLIGHT && a.shot.tau < ANTI_ALONG_LEAD;
            let toward_point = align_target.is_some_and(|(tx, ty, _)| {
                let d = (tx - sx).hypot(ty - sy).max(1.0);
                ((tx - sx) * ux + (ty - sy) * uy) / d > 0.2
            });
            if close || toward_point {
                along_tag = if close { "away" } else { "align" };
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
        if !a.soft {
        boost::full_power(creature, now_a, 0.2);
        // v1.6: the last OVERDRIVE_SHOT_SECONDS before a close shot (flight under 0.7 s), the sprint's engines may
        // go past full power (the player boosted in 70 % of these moments, the allies 20 %), engines under
        // OVERDRIVE_SHOT_TEMPERATURE
        if shots.iter().any(|sh| sh.flight < anticipate::NEAR_FLIGHT && sh.tau >= 0.0 && sh.tau < OVERDRIVE_SHOT_SECONDS) {
            boost::allow_overdrive(creature, now_a, 0.1, OVERDRIVE_SHOT_TEMPERATURE);
        }
        // not enough with full thrust alone (a near gun, a short flight): a short boost (v1.2: allowed up to 260
        // degrees, cut at 320, boost.rs)
        // v1.8.0: also when the side against the slide is blocked and it accelerates its slide instead
        if a.expected < a.need || a.accel {
            boost::request_for_shot(creature, now_a);
        }
        }
        if a.started && DEBUG_LOG.load(Ordering::Relaxed) {
            log::info!(
                "hf_elite_pilots: ANTI {creature:#x} t {now_a:.2} | gun {:#x} shot in {:.2} s, flight {:.2} s, line {:+.2} {:+.2} | push {:+.2} {:+.2} ({}) | expected error {:.0} u, wanted {:.0} u{}",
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
    // 19. Smoothing (v0.40): a heavy ship cannot follow a push that swings every frame; it only zig-zags. The push
    // turns toward its new value over about SMOOTH_SECONDS. Last-moment dodges (a missile about to hit, a shell
    // headed for the middle of the ship) are not delayed.
    let emergency = missile_urgency > BOOST_MISSILE_URGENCY
        || shell_threat > BOOST_SHELL_THREAT
        || braking
        || accelerating
        || anti.as_ref().is_some_and(|a| !a.soft);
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
    // 1.5's flares in the wide turn. 1.17.1's late hold stays (no volley fires inside FLARE_LATE_SECONDS).
    if flares::enabled() && missiles_tracking > 0 {
        let now_f = read::<f64>(CLOCK);
        let dodge_speed = fload(&FLARE_DODGE_SPEED);
        let mut order: Vec<(f32, f32, f32)> = chasing.iter().map(|c| (c.0, c.3, c.4)).collect();
        order.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        let mut prev_t = f32::NEG_INFINITY;
        // the first missile that cannot be dodged: (seconds, speed across its line), the missiles arriving with it,
        // the dodgeable ones before it
        let mut need: Option<(f32, f32)> = None;
        let (mut group, mut dodged) = (0u32, 0u32);
        for &(t, x, y) in &order {
            let (dx_, dy_) = (sx - x, sy - y);
            let d = dx_.hypot(dy_);
            let across = if d > 1.0 && m_vx.is_finite() && m_vy.is_finite() { ((m_vx * dy_ - m_vy * dx_) / d).abs() } else { 0.0 };
            let dodgeable = across >= dodge_speed && t - prev_t >= FLARE_DODGE_GAP;
            prev_t = t;
            match need {
                None if dodgeable => dodged += 1,
                None => {
                    need = Some((t, across));
                    group = 1;
                }
                Some((n, _)) if t - n < FLARE_DODGE_GAP => group += 1,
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
            if !going {
                if let Some((n, across)) = need {
                    let covered = volley.is_some_and(|v| now_f + (n as f64) <= v.0);
                    if n < FLARE_VOLLEY_SECONDS && n >= FLARE_LATE_SECONDS && !covered && per > 0 {
                        let want = (per * group).min(FLARE_VOLLEY_MAX);
                        volley = Some((now_f + (n + FLARE_DODGE_GAP) as f64, 0, want));
                        if DEBUG_LOG.load(Ordering::Relaxed) {
                            log::info!(
                                "hf_elite_pilots: FLAREVOLLEY {creature:#x} t {now_f:.2} | missile in {n:.2} s, crossed at {across:.0} u/s | {group} missile(s) with it, {dodged} dodgeable before | {want} flares"
                            );
                        }
                    }
                }
            }
            if let Some(mut v) = volley {
                if v.1 < v.2 && now_f < v.0 && soonest_missile >= FLARE_LATE_SECONDS {
                    let (tried, fired, left) = flares::release(creature);
                    v.1 += fired;
                    firing = true;
                    if tried > 0 || fired > 0 {
                        flare_note = Some((fired, left));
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
            // v1.6: breaking from missiles (wide turn included), the sprint's engines may go past full power while
            // under OVERDRIVE_MISSILE_TEMPERATURE (under missiles the player flew 179 u/s, the allies 115)
            boost::allow_overdrive(creature, now_clock, 0.1, OVERDRIVE_MISSILE_TEMPERATURE);
            // v0.90: the boost keeps to the last MISSILE_BOOST_SECONDS (the player boosts 1.2 to 1.5 s before)
            if soonest_missile < MISSILE_BOOST_SECONDS {
                boost::request(creature, now_clock);
            }
        }
    }
    // v0.90: the locked break is not smoothed either
    let emergency = emergency || last_break;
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
    // 24. Weave (v0.58, v0.67, v0.89): removed in v1.8.0 (the course swung up and down at random every 1-3.5 s;
    // a timed answer to each shot replaces it, anticipate.rs).
    (px, py) = smooth_push(creature, now_clock, px, py, emergency);
    if px.hypot(py) < 1.0e-3 {
        record_stock(creature, hp, retreat, leaving, missiles_on_us, soonest_missile, shells_in, reloading);
        return;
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
    let (mut nx, mut ny) = (vx + px, vy + py);
    ctrace.push(("stock", vx, vy));
    ctrace.push(("sum", nx, ny));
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
    // 33. Crowd boost (v0.88): aimed at by three or more and already going the way the course leads: boost along.
    // v0.95 (FAST_BOOST_MAX_SPEED): also aimed at by one or with shells coming, below FAST_BOOST_MAX_SPEED, never
    // toward the enemy group
    let mut crowd_boost = false;
    let fired_at = aimed_at >= 1 || shells_in > 0;
    // v1.4: with the sprint, only for a shot due or shells coming (78 % of the allies' boosts were outside the 0.3-1.2 s
    // before a shell arrived, 34 % of them these ones; their engines were at 300 degrees or more 21 % of the time under
    // fire, which refused the boost when a shot came)
    let shot_due = !sprint::enabled() || anti.as_ref().is_some_and(|a| !a.soft) || shells_in > 0;
    if dodges && !leaving && shot_due && (aimed_at >= CROWD_BOOST_AIMED || fired_at) && !missile_close && soonest_missile > ORBIT_BOOST_MISSILE_GAP {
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
        } else if missiles_on_us > 0 {
            2
        } else if shot_due {
            3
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
                    *w = (now, [0; 11]);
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
    // 50. v1.17.2, ISOLATED: idle, toward an enemy; v1.30.0: the one with the least exposed path (see ISOLATED_SAMPLES).
    let mut isolated_on = false;
    {
        let now_i = read::<f64>(CLOCK);
        // (enemy, x, y, distance, exposure)
        let mut cands: Vec<(usize, f32, f32, f32, f32)> = Vec::new();
        if !leaving && dodges && !strike_on && aimed_at == 0 && missiles_on_us == 0 && shots.is_empty()
            && under_target.is_none() && sx.is_finite() && sy.is_finite()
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
    // 52. v1.22.0 (target.rs, Stereosourcil: "il faut que l'allié cible l'ennemi le plus proche"): target = nearest enemy
    if !leaving && allied_ai(creature) {
        if let Some(line) = target::nearest(creature, sx, sy, &enemy_ships, read::<f64>(CLOCK)) {
            if DEBUG_LOG.load(Ordering::Relaxed) {
                log::info!("hf_elite_pilots: {line}");
            }
        }
    }
    ctrace.push(("target", nx, ny));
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
            for &(x, y, vx, vy) in shells.list.iter() {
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
    // 48. v1.14.3, MBEAM (see MBEAM_SECONDS): square across the soonest locked missile's line, Stereosourcil's way.
    let mut mbeam = false;
    if MISSILE_BEAM.load(Ordering::Relaxed) && dodges && !leaving {
        if let Some((body, mx_, my_, mvx_, mvy_, mt)) = msoon {
            let (dx, dy) = (sx - mx_, sy - my_);
            let d = dx.hypot(dy);
            if mt.is_finite() && mt < MBEAM_SECONDS && d.is_finite() && d > 1.0 {
                let (ux, uy) = (dx / d, dy / d); // from the missile to the ship
                let perp = |side: f32| (-uy * side, ux * side);
                // v1.31.1: the path that way comes close to an enemy (see MBEAM_FOE_CLEAR)
                let (pvx, pvy) = if vel_x.is_finite() && vel_y.is_finite() { (vel_x, vel_y) } else { (0.0, 0.0) };
                let toward_group = |x: f32, y: f32| {
                    enemy_pos.iter().any(|&(ex, ey)| {
                        let now_d = (ex - sx).hypot(ey - sy);
                        if !now_d.is_finite() {
                            return false;
                        }
                        let mut t = 0.25f32;
                        while t <= MBEAM_FOE_PATH_SECONDS + 1.0e-3 {
                            let a = 0.5 * MBEAM_TURN_DECEL * t * t;
                            let (qx, qy) = (sx + pvx * t + x * a, sy + pvy * t + y * a);
                            let dd = (ex - qx).hypot(ey - qy);
                            if dd < MBEAM_FOE_CLEAR && dd < now_d - MBEAM_FOE_CLOSER {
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
                    if !locked && blocked(side) && !blocked(-side) {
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
                    let slide_side = if slide >= 0.0 { 1.0 } else { -1.0 };
                    if !locked
                        && why.is_some()
                        && side != slide_side
                        && mt < 2.0 * slide.abs() / MBEAM_TURN_DECEL + MBEAM_TURN_MARGIN
                        && !anti_bad(perp(slide_side).0, perp(slide_side).1)
                    {
                        side = slide_side;
                        why = Some("too late to turn");
                    }
                    let (bx_, by_) = perp(side);
                    m.insert(creature, (body, side, now_b, bx_, by_));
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
                let held = pv.is_finite() && pv > 1.0 && across >= MBEAM_HOLD_ACROSS && {
                    let (vx1, vy1) = (pvx / pv, pvy / pv);
                    vx1 * ux + vy1 * uy > -0.87 && !anti_bad(vx1, vy1) && !toward_group(vx1, vy1) && !toward_gun(vx1, vy1)
                };
                if held {
                    (cx, cy) = (pvx / pv, pvy / pv);
                } else if mt < MBEAM_LEAN_SECONDS {
                    let a = MBEAM_LEAN_DEG.to_radians();
                    let (lx_, ly_) = (cx * a.cos() - ux * a.sin(), cy * a.cos() - uy * a.sin());
                    let l = lx_.hypot(ly_).max(1.0e-6);
                    (cx, cy) = (lx_ / l, ly_ / l);
                }
                if DEBUG_LOG.load(Ordering::Relaxed) {
                    if let Ok(mut g) = MBEAM_HOLDS.try_lock() {
                        let m = g.get_or_insert_with(HashMap::new);
                        if m.len() > 64 {
                            m.retain(|_, e| (now_b - e.1).abs() < 10.0);
                        }
                        let last = m.get(&creature).copied().filter(|e| e.0 == body && now_b >= e.1 && now_b - e.1 < 0.3);
                        if held && last.is_none() {
                            log::info!(
                                "hf_elite_pilots: MBEAM hold {creature:#x} t {now_b:.2} | missile in {mt:.2} s at {d:.0} u | across {across:+.0} u/s, speed {pv:.0} | course {cx:+.2} {cy:+.2}"
                            );
                        } else if !held {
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
                let mut side = if offset.abs() >= SALVO_OFFSET_MIN { offset.signum() } else if slide >= 0.0 { 1.0 } else { -1.0 };
                let foe_way = |x: f32, y: f32| {
                    enemy_pos.iter().any(|&(ex, ey)| {
                        let (tx, ty) = (ex - sx, ey - sy);
                        let d = tx.hypot(ty);
                        d.is_finite() && d > 1.0 && d < SALVO_FOE_DISTANCE && (x * tx + y * ty) / d > SALVO_FOE_COS
                    })
                };
                let bad = |sd: f32| anti_bad(px1 * sd, py1 * sd) || foe_way(px1 * sd, py1 * sd);
                let mut why = if offset.abs() >= SALVO_OFFSET_MIN { "own side" } else { "slide" };
                if bad(side) && !bad(-side) {
                    side = -side;
                    why = "blocked";
                }
                let until = now_v + group.iter().map(|c| c.0).fold(0.0f32, f32::max) as f64 + 0.3;
                chosen = Some((px1 * side, py1 * side));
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
                        let going = m.get(&creature).is_some_and(|v| v.1 < v.2 && now_v < v.0);
                        if !going {
                            m.insert(creature, (until, 0, SALVO_FLARES));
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
                let side = if slide.abs() >= CLOSE_GUN_SLIDE {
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
                    let side = if cx * uy - cy * ux > 0.0 { 1.0 } else { -1.0 };
                    let (c, sn) = (edge.cos(), edge.sin() * side);
                    nx = (ux * c + uy * sn) * n;
                    ny = (-ux * sn + uy * c) * n;
                    ownm = true;
                }
            }
        }
    }
    ctrace.push(("ownm", nx, ny));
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
    // 39. Sprint (v1.4, sprint.rs): for a shot due (the anticipation holds a side) or a locked missile in the break
    // window, the cruise governor's wanted speed goes up to SPRINT_SPEED, so the ship keeps gaining speed along its
    // course as the player does (straight across the line of fire, accelerating); never toward the enemy group, into
    // an edge or the ground, nor with hot or locked engines. The retreat is not touched (leaving ships never sprint).
    let mut sprint_on = false;
    let mut sprint_level = false;
    let threat_now = (missiles_on_us > 0 && soonest_missile < THREAT_SPRINT_MISSILE_SECONDS) || aimed_at >= THREAT_SPRINT_AIMED;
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
            let why = if missiles_on_us > 0 && soonest_missile < break_window {
                Some("missile")
            } else if anti.as_ref().is_some_and(|a| !a.soft) {
                Some("shot")
            } else if strike_on {
                // v1.17.0: the strike goes at full speed
                Some("strike")
            } else if threat_now && (sprint::active(creature, now_s) || speed_s < THREAT_SPRINT_SPEED) {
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
                let room = (if speed_s.is_finite() { speed_s.max(SPRINT_ROOM_MIN_SPEED) } else { SPRINT_ROOM_MIN_SPEED }) * SPRINT_ROOM_SECONDS + 150.0;
                // v1.27.6: 1.27.5 also let missile sprints run toward the group (cut only with an enemy ahead): no
                // gain in 40 battles (missiles hit allies 12 %, 11-15 % before; shells 18 %): reverted
                if toward_foes && why != Some("strike") && (why != Some("shot") || foe_ahead) {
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
            } else if let Some(w) = why {
                sprint::ask(creature, now_s, w, speed_s, temp_s);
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
            if sprint_on && threat_now && !mbeam && !last_break && !mguard && !gguard && !ground && n.is_finite() && n > 1.0e-3 {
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
        let why = if !dodges || leaving {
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
                    (gguard, "GGUARD"),
                    (mbeam, "MBEAM"),
                    (salvo, "SALVO"),
                    (shell_tap, "SHELLTAP"),
                    (strike_on, "STRIKE"),
                    (isolated_on, "ISOLATED"),
                    (line_fire > 0, "LINEFIRE"),
                    (under_target.is_some() && !over_active, "UNDER"),
                    (over_active, "OVER"),
                    (heavy_close, "HEAVY"),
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
                    boost::active(creature, now_c) as u8,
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
                    profile_name(if artillery { PROFILE_ARTILLERY } else { PROFILE_STANDARD }),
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
                        + (if orbiting { " ORBIT" } else { "" })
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
}

/// `mov rax, imm64` with the address of `STEER`.
fn load_steer_address(code: &mut Vec<u8>) {
    code.extend_from_slice(&[0x48, 0xb8]);
    code.extend_from_slice(&(STEER.as_ptr() as u64).to_le_bytes());
}

unsafe fn install_steer_hook(session: &mut PatchSession) -> Result<(), String> {
    let found = std::slice::from_raw_parts(STEER_SITE as *const u8, STEER_BYTES.len());
    if found != &STEER_BYTES[..] {
        return Err(format!("steering site {STEER_SITE:#x}: unexpected bytes {found:02x?} (another mod?)"));
    }
    // Same pattern as hf_ai's waypoint hook: xmm9/xmm10 -> STEER, rcx = r14; afterwards STEER -> xmm9/xmm10.
    let mut setup = Vec::new();
    load_steer_address(&mut setup);
    setup.extend_from_slice(&[
        0xf3, 0x44, 0x0f, 0x11, 0x08, // movss [rax], xmm9
        0xf3, 0x44, 0x0f, 0x11, 0x50, 0x04, // movss [rax+4], xmm10
        0x4c, 0x89, 0xf1, // mov rcx, r14
    ]);
    let mut result = Vec::new();
    load_steer_address(&mut result);
    result.extend_from_slice(&[
        0xf3, 0x44, 0x0f, 0x10, 0x08, // movss xmm9, [rax]
        0xf3, 0x44, 0x0f, 0x10, 0x50, 0x04, // movss xmm10, [rax+4]
    ]);
    let mut t = Trampoline::new();
    t.preserved_call(on_steer as *const (), &setup, &result, ReturnType::None);
    t.bytes(&STEER_BYTES); // replay: movaps xmm0, xmm9 ; mulss xmm0, xmm9
    t.absolute_jump(STEER_SITE + STEER_BYTES.len());
    session
        .detour_trampoline(STEER_SITE, STEER_BYTES.len(), t)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

// ---- hf_ai requirement ----
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// True when a loaded module's file name starts with "hf_ai" (not "hf_ally"); DLL names may carry a version.
unsafe fn hf_ai_loaded() -> bool {
    let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPMODULE, 0);
    if snapshot == INVALID_HANDLE_VALUE {
        return true; // cannot tell: do not block the game
    }
    let mut entry: MODULEENTRY32W = std::mem::zeroed();
    entry.dwSize = std::mem::size_of::<MODULEENTRY32W>() as u32;
    let mut found = false;
    let mut more = Module32FirstW(snapshot, &mut entry) != 0;
    while more {
        let len = entry.szModule.iter().position(|&c| c == 0).unwrap_or(entry.szModule.len());
        let name = String::from_utf16_lossy(&entry.szModule[..len]).to_ascii_lowercase();
        if name.starts_with("hf_ai") && !name.starts_with("hf_ally") {
            found = true;
            break;
        }
        more = Module32NextW(snapshot, &mut entry) != 0;
    }
    CloseHandle(snapshot);
    found
}

/// Runs a few seconds after init, when every mod is loaded (no work under the loader lock).
fn spawn_hf_ai_check(required: bool) {
    let _ = std::thread::Builder::new().name("hf_elite_pilots_dep_check".into()).spawn(move || unsafe {
        std::thread::sleep(std::time::Duration::from_secs(3));
        if hf_ai_loaded() {
            log::info!("hf_elite_pilots: hf_ai found");
            return;
        }
        if !required {
            log::warn!("hf_elite_pilots: hf_ai not loaded: allies are flown by this mod, enemies by the stock AI (tuned with hf_ai)");
            return;
        }
        log::error!("hf_elite_pilots: hf_ai not loaded, closing the game");
        let text = wide(
            "hf_elite_pilots needs the hf_ai mod.\n\n\
             Install it in Modloader\\mods, or remove hf_elite_pilots.dll from that folder.\n\n\
             The game will now close.",
        );
        let title = wide("Elite Pilots (hf_elite_pilots)");
        MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), MB_OK | MB_ICONERROR);
        ExitProcess(1);
    });
}

// ---- Mod entry points ----
#[no_mangle]
unsafe extern "C" fn version(version: *const c_char) -> bool {
    let ok = CStr::from_ptr(version).to_bytes() == b"Steam 1.163";
    SUPPORTED.store(ok, Ordering::Relaxed);
    ok
}

#[no_mangle]
unsafe extern "C" fn init() -> bool {
    log::info!("hf_elite_pilots v{} (Elite Pilots, was hf_elite_pilot and hf_behavior)", env!("CARGO_PKG_VERSION"));
    if !SUPPORTED.load(Ordering::Relaxed) || GetModuleHandleA(std::ptr::null()) as usize != IMAGE_BASE {
        log::error!("hf_elite_pilots: needs Steam 1.163, not started");
        return false;
    }
    let config = load_config();
    if !config.enabled {
        log::info!("hf_elite_pilots: disabled in {CONFIG_PATH}, nothing installed");
        return true;
    }
    spawn_hf_ai_check(config.require_hf_ai);
    let factor = if config.artillery_reach_factor.is_finite() { config.artillery_reach_factor.clamp(0.35, 3.0) } else { 0.8 };
    let max = if config.artillery_max_distance.is_finite() { config.artillery_max_distance.clamp(100.0, 10_000.0) } else { 2500.0 };
    ARTILLERY_FACTOR.store(factor.to_bits(), Ordering::Relaxed);
    ARTILLERY_MAX.store(max.to_bits(), Ordering::Relaxed);
    let keep_away = if config.artillery_keep_away.is_finite() { config.artillery_keep_away.clamp(0.0, 5000.0) } else { 900.0 };
    let weight = if config.artillery_keep_away_weight.is_finite() { config.artillery_keep_away_weight.clamp(0.0, 20.0) } else { 2.0 };
    KEEP_AWAY.store(keep_away.to_bits(), Ordering::Relaxed);
    KEEP_AWAY_WEIGHT.store(weight.to_bits(), Ordering::Relaxed);
    let clamp = |v: f32, lo: f32, hi: f32, fallback: f32| if v.is_finite() { v.clamp(lo, hi) } else { fallback };
    let store = |a: &AtomicU32, v: f32| a.store(v.to_bits(), Ordering::Relaxed);
    store(&REACH_MARGIN, clamp(config.artillery_enemy_reach_margin, 0.0, 2.0, 0.6));
    store(&DODGE_WEIGHT, clamp(config.artillery_dodge_weight, 0.0, 20.0, 2.0));
    store(&DODGE_RANGE, clamp(config.artillery_dodge_range, 0.0, 6000.0, 2500.0));
    store(&DODGE_TOLERANCE, clamp(config.artillery_dodge_tolerance, 10.0, 2000.0, 250.0));
    store(&MISSILE_WEIGHT, clamp(config.artillery_missile_weight, 0.0, 20.0, 5.0));
    store(&MISSILE_RANGE, clamp(config.artillery_missile_range, 0.0, 6000.0, 1500.0));
    store(&CAUTION_GAIN, clamp(config.artillery_caution, 0.0, 5.0, 0.75));
    store(&RETREAT_HEALTH, clamp(config.artillery_retreat_health, 0.0, 1.0, 0.25));
    store(&PRESSURE_GAIN, clamp(config.artillery_pressure_gain, 0.0, 5.0, 1.0));
    store(&PRESSURE_MEMORY, clamp(config.artillery_pressure_memory, 0.1, 30.0, 3.0));
    store(&RETREAT_PRESSURE, clamp(config.artillery_retreat_pressure, 0.0, 50.0, 2.5));
    store(&DAMAGE_PRESSURE, clamp(config.artillery_damage_pressure, 0.0, 20.0, 1.0));
    store(&RETREAT_MIN_SECONDS, clamp(config.artillery_retreat_min_seconds, 0.0, 120.0, 8.0));
    DEBUG_LOG.store(config.debug_log, Ordering::Relaxed);
    player::configure(config.player_log);
    firecontrol::configure_molot(config.molot_fire_control);
    firecontrol::configure_volley(config.ak100_volley, config.molot_volley);
    firecontrol::configure(
        config.ak100_fire_control,
        config.ak100_near,
        config.ak100_far,
        config.ak100_max_factor,
        config.ak100_reserve,
        config.ak100_reserve_distance,
    );
    if config.ak100_fire_control {
        log::info!(
            "hf_elite_pilots: AK-100 fire control on (stock rate up to {:.0} u, interval x{:.1} from {:.0} u, {:.0} % of the magazine kept beyond {:.0} u)",
            config.ak100_near,
            config.ak100_max_factor,
            config.ak100_far,
            config.ak100_reserve * 100.0,
            config.ak100_reserve_distance
        );
    }
    if config.player_log {
        log::info!("hf_elite_pilots: player log on (\"PLAYER\" lines, 4 a second; set \"player_log\": false to stop)");
    }
    overlay::configure(config.debug_overlay);
    STANDARD_RETREAT.store(config.standard_retreat, Ordering::Relaxed);
    STANDARD_DODGE.store(config.standard_dodge, Ordering::Relaxed);
    let min_standoff = if config.standard_min_standoff.is_finite() { config.standard_min_standoff.clamp(0.0, 3000.0) } else { 0.0 };
    STANDARD_MIN_STANDOFF.store(min_standoff.to_bits(), Ordering::Relaxed);
    log::info!("hf_elite_pilots: STANDOFF Standard allies' minimum stand-off {min_standoff:.0} (0 = stock)");
    MISSILE_BEAM.store(config.missile_beam, Ordering::Relaxed);
    target::configure(config.target_nearest);
    OVER_TOP_ARMOR_MAX.store(config.over_top_armor_max.to_bits(), Ordering::Relaxed);
    foes::configure(config.heavy_calibre_key);
    let big_share = clamp(config.big_gun_min_share, 0.0, 1.0, 0.7);
    biggun::configure(config.big_guns_big_targets, big_share);
    if config.big_guns_big_targets {
        log::info!(
            "hf_elite_pilots: allies' guns with calibre key {} (180 mm) fire only at targets with >= {:.0} % of the biggest enemy's parts (BIGGUN)",
            config.heavy_calibre_key,
            big_share * 100.0
        );
    }
    sprinthold::configure(config.sprint_own_missiles);
    log::info!(
        "hf_elite_pilots: OVER above enemies whose top is under {:.0} % armour; enemies with gun calibre key {} (180 mm) kept at {HEAVY_DISTANCE:.0} u, no UNDER / OVER near them",
        config.over_top_armor_max * 100.0,
        config.heavy_calibre_key
    );
    log::info!("hf_elite_pilots: missile dodge {}", if config.missile_beam { "MBEAM (square across the missile from 3 s out)" } else { "older rules (missile_beam false)" });
    store(&SHELL_WEIGHT, clamp(config.shell_dodge_weight, 0.0, 20.0, 4.0));
    store(&SHELL_HORIZON, clamp(config.shell_dodge_horizon, 0.0, 5.0, 2.5));
    store(&SHELL_MARGIN, clamp(config.shell_dodge_margin, 0.0, 1000.0, 80.0));
    store(&SHELL_PRESSURE, clamp(config.shell_pressure, 0.0, 10.0, 0.5));
    store(&FLANK_WEIGHT, clamp(config.flank_weight, 0.0, 10.0, 4.0));
    store(&FLANK_RANGE, clamp(config.flank_range, 0.0, 6000.0, 2500.0));
    store(&CROWD_WEIGHT, clamp(config.crowd_weight, 0.0, 10.0, 3.0));
    store(&LOW_WEIGHT, clamp(config.low_altitude_weight, 0.0, 10.0, 4.0));
    store(&OPEN_WEIGHT, clamp(config.open_space_weight, 0.0, 10.0, 3.0));
    store(&SPACING_WEIGHT, clamp(config.ally_spacing_weight, 0.0, 10.0, 3.0));
    store(&ROOM_WEIGHT, clamp(config.missile_room_weight, 0.0, 10.0, 3.0));
    store(&CROWD_RANGE, clamp(config.crowd_range, 0.0, 6000.0, 1200.0));
    store(&REGROUP_WEIGHT, clamp(config.retreat_regroup_weight, 0.0, 10.0, 4.0));
    store(&REGROUP_DISTANCE, clamp(config.retreat_regroup_distance, 0.0, 3000.0, 600.0));
    if std::slice::from_raw_parts(STATS_LOOKUP as *const u8, STATS_LOOKUP_PROLOGUE.len()) != &STATS_LOOKUP_PROLOGUE[..] {
        log::warn!("hf_elite_pilots: stats lookup {STATS_LOOKUP:#x} differs: missile sidestep off");
        store(&MISSILE_RANGE, 0.0);
    }
    let default = match config.default_profile.to_ascii_lowercase().as_str() {
        "artillerie" | "artillery" => PROFILE_ARTILLERY,
        _ => PROFILE_STANDARD,
    };
    DEFAULT_PROFILE.store(default, Ordering::Relaxed);
    evade::configure(config.override_hf_ai_evade, config.override_hf_ai_tactics);
    leave::configure(config.leave_battle_health, config.leave_on_fire_without_fss);
    leave::configure_ammo_boxes(config.leave_without_ammo_boxes);
    fss::configure(config.fire_suppression);
    anticipate::configure(config.anticipate_shots);
    anticipate::configure_dodge(config.shot_reverse_lead, config.shot_same_line_keep, config.shot_recross, config.shot_pre_slide, config.shot_locked_reverse);
    sprint::configure(config.sprint);
    fastthrust::configure(config.fast_thrust);
    MISSILE_FLIGHT_RULES.store(config.missile_wide_turns, Ordering::Relaxed);
    flares::configure(config.ally_flares);
    FLARE_VOLLEY.store(config.flare_volley.min(FLARE_VOLLEY_MAX), Ordering::Relaxed);
    FLARE_DODGE_SPEED.store(clamp(config.flare_dodge_speed, 0.0, 1000.0, 100.0).to_bits(), Ordering::Relaxed);
    RELOAD_RULE.store(config.reload_keep_away, Ordering::Relaxed);
    firecontrol::configure_hold(config.hold_fire_friends);
    missiles::configure(config.missile_armor_min.min(1000), clamp(config.missile_max_speed_x, 0.0, 2000.0, 100.0));
    boost::configure(config.dodge_boost, config.dodge_boost_seconds, config.dodge_boost_cooldown, config.dodge_boost_min_twr);
    precombat::configure(
        &config.sprite_standard,
        &config.sprite_artillery,
        &config.sprite_standard_file,
        &config.sprite_artillery_file,
        config.button_offset_x,
        config.button_offset_y,
    );

    // One session: either everything is installed, or nothing.
    let mut session = PatchSession::new();
    let prepared = install_standoff_hook(&mut session)
        .and_then(|_| install_steer_hook(&mut session))
        .and_then(|_| precombat::install(&mut session));
    if let Err(error) = prepared {
        log::error!("hf_elite_pilots: not installed: {error}");
        return false;
    }
    if let Err(error) = session.install_permanently() {
        log::error!("hf_elite_pilots: installing the hooks failed: {error}");
        return false;
    }
    log::info!(
        "hf_elite_pilots: installed (default profile {}, artillerie = {factor} x reach up to {max}, keep-away {keep_away} weight {weight}; buttons on the planning screen)",
        profile_name(default)
    );
    log::info!(
        "hf_elite_pilots: artillerie enemy reach x{}, dodge {} (range {}, width {}), missiles {} (range {}), caution: damage {} / pressure {} over {} s, retreat at {} parts or pressure {} for at least {} s, damage weight {} (standard too: {}); shells dodge {} ({} s ahead, margin {}, pressure {}), standard dodges: {}, get-under push removed in 1.14.2 (below_target_weight {} / below_target_offset {} ignored), retreat regroup {} (within {}), not between enemies {} (within {}), one close enemy at a time {} (within {}), minimum altitude {} (below y {}), open space {}, spacing {} (within {}), missile room {}, debug log {}",
        fload(&REACH_MARGIN), fload(&DODGE_WEIGHT), fload(&DODGE_RANGE), fload(&DODGE_TOLERANCE),
        fload(&MISSILE_WEIGHT), fload(&MISSILE_RANGE), fload(&CAUTION_GAIN), fload(&PRESSURE_GAIN),
        fload(&PRESSURE_MEMORY), fload(&RETREAT_HEALTH), fload(&RETREAT_PRESSURE), fload(&RETREAT_MIN_SECONDS), fload(&DAMAGE_PRESSURE), config.standard_retreat,
        fload(&SHELL_WEIGHT), fload(&SHELL_HORIZON), fload(&SHELL_MARGIN), fload(&SHELL_PRESSURE), config.standard_dodge,
        config.below_target_weight, config.below_target_offset, fload(&REGROUP_WEIGHT), fload(&REGROUP_DISTANCE),
        fload(&FLANK_WEIGHT), fload(&FLANK_RANGE), fload(&CROWD_WEIGHT), fload(&CROWD_RANGE), fload(&LOW_WEIGHT), LOW_FLOOR_Y, fload(&OPEN_WEIGHT), fload(&SPACING_WEIGHT), SPACING_RANGE, fload(&ROOM_WEIGHT), config.debug_log
    );
    // Separate and optional: a clash at this site only turns the dodge boost off.
    match boost::install() {
        Ok(()) if config.dodge_boost > 1.0 => log::info!(
            "hf_elite_pilots: dodge boost x{} for {} s (every {} s at most, strategic TWR >= {})",
            config.dodge_boost, config.dodge_boost_seconds, config.dodge_boost_cooldown, config.dodge_boost_min_twr
        ),
        Ok(()) => {}
        Err(error) => log::warn!("hf_elite_pilots: dodge boost not installed: {error}"),
    }
    // v1.4, separate and optional: a clash at this site only turns the sprint off. Needs the boost hook (which holds
    // the engines at full power during a sprint, not the governor's overdrive).
    if config.sprint && !boost::hooked() {
        log::warn!("hf_elite_pilots: sprint off (the engine command hook is not installed)");
    } else {
        match sprint::install() {
            Ok(()) if config.sprint => log::info!(
                "hf_elite_pilots: sprint on (shot due or locked missile: wanted speed up to {:.0} u/s, engines at full power, not from {:.0} degrees)",
                sprint::SPRINT_SPEED,
                sprint::START_TEMPERATURE
            ),
            Ok(()) => {}
            Err(error) => log::warn!("hf_elite_pilots: sprint not installed: {error}"),
        }
    }
    // v1.7, separate and optional: a clash at this site only turns the fast thrust off.
    match fastthrust::install() {
        Ok(()) if config.fast_thrust => {
            log::info!("hf_elite_pilots: fast thrust on (during a dodge the engines follow the new push at once, whatever their temperature)")
        }
        Ok(()) => log::info!("hf_elite_pilots: fast thrust off (the game's engine smoothing is kept; fast_thrust in elite_pilots.json)"),
        Err(error) => log::warn!("hf_elite_pilots: fast thrust not installed: {error}"),
    }
    // v1.22.0: allies target the nearest enemy (the game's SetLink, bytes checked)
    match target::check() {
        Ok(()) if config.target_nearest => log::info!("hf_elite_pilots: allies target the nearest enemy (TARGET lines)"),
        Ok(()) => log::info!("hf_elite_pilots: target choice left to the game (target_nearest false)"),
        Err(error) => log::warn!("hf_elite_pilots: nearest target off: {error}"),
    }
    // v1.5: missile flight rules, own flares, reload keep-away, friendly hold-fire (no hook of their own)
    match flares::check() {
        Ok(()) if config.ally_flares => log::info!("hf_elite_pilots: allied flares on (volleys of {} per missile it cannot dodge, dodged from {:.0} u/s across)", config.flare_volley.min(FLARE_VOLLEY_MAX), fload(&FLARE_DODGE_SPEED)),
        Ok(()) => {}
        Err(error) => log::warn!("hf_elite_pilots: allied flares off: {error}"),
    }
    log::info!(
        "hf_elite_pilots: missile wide turns {}, reload keep-away {} ({:.0} u), hold fire with a friend in the line of fire {}",
        config.missile_wide_turns,
        config.reload_keep_away,
        RELOAD_RANGE,
        config.hold_fire_friends
    );
    // v1.14.0: stock reload rate for every AI ship. Separate and optional: a clash at this site only turns it off.
    stock_reload::configure(config.ai_reload_stock, config.ally_damage_dealt);
    match stock_reload::install() {
        Ok(true) => log::info!("hf_elite_pilots: reload hook: {}", stock_reload::summary()),
        Ok(false) => log::info!("hf_elite_pilots: hf_ai's AI reload rates kept (ai_reload_stock false, ally_damage_dealt 1)"),
        Err(error) => log::warn!("hf_elite_pilots: stock AI reload not installed: {error}"),
    }
    // v1.21.0: allies take less damage, as the player's ship does. Separate and optional.
    damage::configure(config.ally_damage_taken);
    match damage::install() {
        Ok(true) => log::info!("hf_elite_pilots: ALLYDMG allies take x {:.2} damage (ally_damage_taken), deal x {:.2} (ally_damage_dealt, gun reload)", damage::factor(), stock_reload::ally_rate()),
        Ok(false) => log::info!("hf_elite_pilots: ALLYDMG off (ally_damage_taken 1)"),
        Err(error) => log::warn!("hf_elite_pilots: ally damage factor not installed: {error}"),
    }
    // v1.31.0: allies correct their aim between shots, and empty their magazines once on target. Separate and optional.
    aimfix::configure(config.aim_learning, config.aim_learning_max);
    SHELL_TAP.store(config.shell_tap, Ordering::Relaxed);
    log::info!("hf_elite_pilots: SHELLTAP short boosts across shells about to hit: {}", if config.shell_tap { "on" } else { "off" });
    firecontrol::configure_dump(config.dump_on_hit_range);
    match aimfix::install() {
        Ok(true) => log::info!(
            "hf_elite_pilots: AIMFIX allies correct their aim from their last shells (up to {:.0} % of the mean miss), click by click within {:.0} u, magazines emptied once sure (2 shells on target, target steady)",
            aimfix::max_gain() * 100.0,
            firecontrol::dump_range()
        ),
        Ok(false) => log::info!("hf_elite_pilots: AIMFIX off (aim_learning false)"),
        Err(error) => log::warn!("hf_elite_pilots: aim correction not installed: {error}"),
    }
    // v1.24.0: allies keep the mirror engine running when one engine locks. Separate and optional.
    mirror::configure(config.ally_mirror_engines);
    match mirror::install() {
        Ok(true) => log::info!("hf_elite_pilots: MIRROR allies keep their mirror engine when one locks (ally_mirror_engines)"),
        Ok(false) => log::info!("hf_elite_pilots: MIRROR off (ally_mirror_engines false)"),
        Err(error) => log::warn!("hf_elite_pilots: mirror engine rule not installed: {error}"),
    }
    // v1.18.0: test autopilot of the player's ship. Separate and optional (off by default).
    autopilot::configure(config.autopilot_player);
    // v1.20.0: test_draw_every uses the autopilot's per-frame hook, so it is set up first.
    match speed::configure_draw(config.test_draw_every) {
        Ok(true) => log::warn!("hf_elite_pilots: DRAW one frame in {} (test_draw_every, tests only)", config.test_draw_every),
        Ok(false) => {}
        Err(error) => log::warn!("hf_elite_pilots: test_draw_every not installed: {error}"),
    }
    match autopilot::install() {
        Ok(true) if !config.autopilot_player => log::info!("hf_elite_pilots: per-frame AI task hook installed for test_draw_every (autopilot off)"),
        Ok(true) => log::warn!("hf_elite_pilots: AUTOPILOT on: the game's AI flies the player's ship (autopilot_player true, tests only)"),
        Ok(false) => {}
        Err(error) => log::warn!("hf_elite_pilots: autopilot not installed: {error}"),
    }
    // v1.19.0: test speed (no frame limiter wait). Separate and optional (off by default).
    match speed::install(config.test_unlimited_speed) {
        Ok(true) => log::warn!("hf_elite_pilots: SPEED on: no frame limiter wait, the game runs as fast as it can (test_unlimited_speed true, tests only)"),
        Ok(false) => {}
        Err(error) => log::warn!("hf_elite_pilots: test speed not installed: {error}"),
    }
    // v1.13.4: the allies' player-rate reload (reload.rs, ally_player_reload / ally_reload_factor, site 0x1400554b3)
    // was removed at Stereosourcil's request (11/12); old keys left in behavior.json are ignored.
    // Separate and optional: a clash at this site only turns the hf_ai evasion override off.
    match evade::install() {
        Ok(()) if evade::wanted() => log::info!(
            "hf_elite_pilots: hf_ai manoeuvres overridden on allied AI ships: missile evasion {}, tactics (aim dodge, dive) {} (their flares stay)",
            config.override_hf_ai_evade, config.override_hf_ai_tactics
        ),
        Ok(()) => {}
        Err(error) => log::warn!("hf_elite_pilots: hf_ai manoeuvre override not installed: {error}"),
    }
    // Its engine half (after the boost hook, which records the commands): only the course is overridden without it.
    match evade::install_engine() {
        Ok(()) if evade::wanted() => log::info!("hf_elite_pilots: hf_ai's engine dash overridden too on those ticks"),
        Ok(()) => {}
        Err(error) => log::warn!("hf_elite_pilots: hf_ai engine override not installed (course only): {error}"),
    }
    // Separate and optional: a clash at this site only turns the overlay off.
    match overlay::install() {
        Ok(()) if config.debug_overlay => {
            log::info!("hf_elite_pilots: in-battle overlay on (decisions and steering of allied AI ships)")
        }
        Ok(()) => {}
        Err(error) => log::warn!("hf_elite_pilots: in-battle overlay not installed: {error}"),
    }
    true
}
