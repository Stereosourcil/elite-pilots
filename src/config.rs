//! Settings: the Config struct read from elite_pilots.json, its defaults, and the atomics the hooks read.
//! Split out of lib.rs in v1.38.0.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use serde::{Deserialize, Serialize};

/// v1.29.0: the mod is called Elite Pilots (Elite Pilot from v1.23.0, hf_behavior before); settings file elite_pilots.json.
pub(crate) const CONFIG_PATH: &str = "Modloader/config/elite_pilots.json";
/// The old settings files, newest first: the first one found is copied to CONFIG_PATH once when that one does not exist
/// yet (the player's values kept).
pub(crate) const OLD_CONFIG_PATHS: [&str; 2] = ["Modloader/config/elite_pilot.json", "Modloader/config/behavior.json"];
/// The artillery button picture was elite_pilot_artillery.png up to v1.28.4: a copied setting pointing there is moved
/// to the new name.
pub(crate) const OLD_ARTILLERY_FILE: &str = "elite_pilot_artillery.png";
/// v1.38.87 (Stereosourcil: "ranger les icônes dans un dossier", "ça devrait être dans le dossier media du jeu"): the button pictures are in
/// Media/Elite_Pilots; (old place, new place). A setting still naming the old place is read as the new one, unless only the old file exists.
const MOVED_PICTURES: [(&str, &str); 2] = [
    ("Modloader\\config\\elite_pilots_artillery.png", "Media\\Elite_Pilots\\artillery.png"),
    ("Modloader\\config\\elite_pilots_standard.png", "Media\\Elite_Pilots\\standard.png"),
];

/// Where a picture setting points now; `exists` looks a file up.
fn picture_place(file: &str, exists: impl Fn(&str) -> bool) -> String {
    let name = file.trim().replace('/', "\\");
    match MOVED_PICTURES.iter().find(|m| m.0.eq_ignore_ascii_case(&name)) {
        Some(m) if exists(m.1) || !exists(m.0) => m.1.to_string(),
        _ => file.to_string(),
    }
}

/// Outside a retreat, caution never pushes the ship further than this share of its own weapon reach.
pub(crate) const FIRING_SHARE: f32 = 0.85;
/// Spacing (v0.30): allied AI ships keep at least this far from every other friendly ship (one salvo, two hits).
pub(crate) const SPACING_RANGE: f32 = 700.0;
/// Below this (y > -150) the ship is pushed back up, at full strength LOW_DEPTH further down (-300 before v0.32;
/// lower now, missile room below makes up for it).
pub(crate) const LOW_FLOOR_Y: f32 = -150.0;
pub(crate) const LOW_DEPTH: f32 = 300.0;
pub(crate) static KEEP_AWAY: AtomicU32 = AtomicU32::new(0);
pub(crate) static KEEP_AWAY_WEIGHT: AtomicU32 = AtomicU32::new(0);
pub(crate) static REACH_MARGIN: AtomicU32 = AtomicU32::new(0);
pub(crate) static DODGE_WEIGHT: AtomicU32 = AtomicU32::new(0);
pub(crate) static DODGE_RANGE: AtomicU32 = AtomicU32::new(0);
pub(crate) static DODGE_TOLERANCE: AtomicU32 = AtomicU32::new(0);
pub(crate) static MISSILE_WEIGHT: AtomicU32 = AtomicU32::new(0);
pub(crate) static MISSILE_RANGE: AtomicU32 = AtomicU32::new(0);
pub(crate) static CAUTION_GAIN: AtomicU32 = AtomicU32::new(0);
pub(crate) static RETREAT_HEALTH: AtomicU32 = AtomicU32::new(0);
pub(crate) static PRESSURE_GAIN: AtomicU32 = AtomicU32::new(0);
pub(crate) static PRESSURE_MEMORY: AtomicU32 = AtomicU32::new(0);
pub(crate) static RETREAT_PRESSURE: AtomicU32 = AtomicU32::new(0);
pub(crate) static DAMAGE_PRESSURE: AtomicU32 = AtomicU32::new(0);
pub(crate) static RETREAT_MIN_SECONDS: AtomicU32 = AtomicU32::new(0);
pub(crate) static DEBUG_LOG: AtomicBool = AtomicBool::new(false);
/// v1.5: MWIDE / MKEEP / MBEND on (config missile_wide_turns).
pub(crate) static MISSILE_FLIGHT_RULES: AtomicBool = AtomicBool::new(true);
/// v1.5: RELOAD on (config reload_keep_away).
pub(crate) static RELOAD_RULE: AtomicBool = AtomicBool::new(true);
pub(crate) static SHELL_WEIGHT: AtomicU32 = AtomicU32::new(0);
pub(crate) static SHELL_HORIZON: AtomicU32 = AtomicU32::new(0);
pub(crate) static SHELL_MARGIN: AtomicU32 = AtomicU32::new(0);
pub(crate) static SHELL_PRESSURE: AtomicU32 = AtomicU32::new(0);
pub(crate) static REGROUP_WEIGHT: AtomicU32 = AtomicU32::new(0);
pub(crate) static FLANK_WEIGHT: AtomicU32 = AtomicU32::new(0);
pub(crate) static FLANK_RANGE: AtomicU32 = AtomicU32::new(0);
pub(crate) static CROWD_WEIGHT: AtomicU32 = AtomicU32::new(0);
pub(crate) static LOW_WEIGHT: AtomicU32 = AtomicU32::new(0);
pub(crate) static OPEN_WEIGHT: AtomicU32 = AtomicU32::new(0);
pub(crate) static SPACING_WEIGHT: AtomicU32 = AtomicU32::new(0);
pub(crate) static ROOM_WEIGHT: AtomicU32 = AtomicU32::new(0);
pub(crate) static CROWD_RANGE: AtomicU32 = AtomicU32::new(0);
pub(crate) static REGROUP_DISTANCE: AtomicU32 = AtomicU32::new(0);
pub(crate) fn fload(a: &AtomicU32) -> f32 {
    f32::from_bits(a.load(Ordering::Relaxed))
}

// ---- Config ----
#[derive(Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Config {
    pub(crate) enabled: bool,
    /// "standard" or "artillerie" (also "artillery"): profile of a ship until its button is clicked.
    pub(crate) default_profile: String,
    /// Stand-off distance = this x max weapon reach (stock is 0.35).
    pub(crate) artillery_reach_factor: f32,
    /// Upper bound of the artillery stand-off distance (stock cap is 1000).
    pub(crate) artillery_max_distance: f32,
    /// Artillerie: enemies closer than this (game units) push the ship away; 0 turns the keep-away off.
    pub(crate) artillery_keep_away: f32,
    /// Artillerie: strength of that push against the stock steering (1 = as strong as all stock steering together).
    pub(crate) artillery_keep_away_weight: f32,
    /// Artillerie: also stay outside each enemy's own weapon reach x this (0 = ignore enemy reach).
    pub(crate) artillery_enemy_reach_margin: f32,
    /// Artillerie: strength of the sidestep off an enemy's aim line (0 = off), how far down the line it counts,
    /// and how wide the line is (game units, plus half the ship's size).
    pub(crate) artillery_dodge_weight: f32,
    pub(crate) artillery_dodge_range: f32,
    pub(crate) artillery_dodge_tolerance: f32,
    /// Artillerie: strength of the sidestep from guided missiles locked on the ship (0 = off) and from how far.
    pub(crate) artillery_missile_weight: f32,
    pub(crate) artillery_missile_range: f32,
    /// Artillerie: extra caution as the ship loses parts (keep-away, its strength and the stand-off grow by
    /// 1 + this x the lost fraction).
    pub(crate) artillery_caution: f32,
    /// Artillerie: below this fraction of its parts the ship falls back (stand-off at its maximum, every enemy
    /// within 3000 units pushes it away). 0 = never.
    pub(crate) artillery_retreat_health: f32,
    /// Artillerie: caution from recent danger (enemies aiming at it + 2 x missiles locked on it): keep-away, its
    /// strength and the stand-off grow by up to 1 + this. 0 = off.
    pub(crate) artillery_pressure_gain: f32,
    /// Artillerie: seconds over which that danger is remembered (smoothing).
    pub(crate) artillery_pressure_memory: f32,
    /// Artillerie: falls back while the remembered danger is at least this (comes back below half). 0 = never.
    pub(crate) artillery_retreat_pressure: f32,
    /// Damage taken counts in the danger: this x 1 for every 2 % of the ship's parts lost per second. 0 = ignore.
    pub(crate) artillery_damage_pressure: f32,
    /// A fall-back lasts at least this many seconds.
    pub(crate) artillery_retreat_min_seconds: f32,
    /// Standard ships dodge too (aim lines, missiles, shells), always; their stand-off and keep-away stay stock.
    pub(crate) standard_dodge: bool,
    /// v1.14.0 (Stereosourcil, 11/12): true = every AI-flown ship (allies and enemies) reloads at the stock game rate (1.0;
    /// the player's ship 1.75), hf_ai.json's reload_rate_ally / reload_rate_ai are undone; false = hf_ai's change
    /// stays (stock_reload.rs).
    pub(crate) ai_reload_stock: bool,
    /// v1.21.0 (Stereosourcil, 12/12): allied AI ships take this times the damage (damage.rs), as the game gives the
    /// player's own ship x 0.6. 1 = off.
    pub(crate) ally_damage_taken: f32,
    /// v1.38.52 (Stereosourcil, 27/12): in a battle every ship, the player's included, takes this times the damage
    /// (damage.rs), on top of the other factors. 1 = off.
    pub(crate) all_damage_taken: f32,
    /// v1.38.52: in a battle every ship burns this times the fuel (combatfuel.rs). 1 = the game's.
    pub(crate) combat_fuel_use: f32,
    /// v1.38.24 (Stereosourcil, 25/12): every AI ship, allied or enemy, gets the player's damage x 0.6 and blast heat
    /// x 0.5, under the game's own difficulty conditions (durability.rs). ally_damage_taken multiplies on top.
    pub(crate) ai_player_durability: bool,
    /// v1.38.54 (Stereosourcil, 27/12): a missile's explosion skips that x 0.6 on every ship, the player's included.
    /// Needs ai_player_durability (durability.rs).
    pub(crate) missile_full_damage: bool,
    /// v1.38.27: seconds between two allies coming into the battle, instead of hf_ally's 3 (allygap.rs). 3 = hf_ally's.
    pub(crate) ally_gap_seconds: f32,
    /// v1.38.28: with more than 4 ships, turbine and engine sounds are no longer cut and restarted in turn (enginesound.rs).
    pub(crate) engine_sound_fix: bool,
    /// v1.38.24: most enemy missiles following one allied AI ship at a time (missiles.rs). 0 = no limit.
    pub(crate) enemy_missiles_per_ally: u32,
    /// v1.21.0: the price of it: allied AI ships' gun reload rate times this (stock_reload.rs), so their damage per
    /// second is scaled alike. 1 = off.
    pub(crate) ally_damage_dealt: f32,
    /// v1.24.0 (Stereosourcil, 15/12): true = a locked engine of an allied AI ship no longer stops its mirror engine, as
    /// on the player's ship (mirror.rs). Enemies keep the game's rule. Default false.
    pub(crate) ally_mirror_engines: bool,
    /// v1.25.0 (Stereosourcil, 15/12): Standard allies keep at least this stand-off distance from their target (never past
    /// FIRING_SHARE x their weapon reach). Basis: allies lose 14-15 parts/min at 450-750 u from the nearest enemy,
    /// 6 at 750-1200 (4 autotest runs, 14-15/12). 0 = stock (0.35 x reach, up to 1000). Default 0.
    pub(crate) standard_min_standoff: f32,
    /// v1.18.0, tests only (autopilot.rs): true = the game's AI flies the player's ship as an ally (hf_ai and this
    /// mod's allied rules), for battles without a player. Default false.
    pub(crate) autopilot_player: bool,
    /// v1.19.0, tests only (speed.rs): true = no frame limiter wait (CORE_USE_SLEEP 0): the game runs as fast as the
    /// PC allows, each frame still a 1/50 s step (same physics). Default false.
    pub(crate) test_unlimited_speed: bool,
    /// v1.20.0, tests only (speed.rs): draw one frame in N (game's render skip flag); the other frames only simulate.
    /// 1 = every frame (default).
    pub(crate) test_draw_every: u32,
    /// v1.14.3: true = allies dodge a missile as Stereosourcil does (MBEAM: square across the missile's line from 3 s out);
    /// false = the older missile rules (MDASH, beam, breaks).
    pub(crate) missile_beam: bool,
    /// v1.38.35: a light dive before the missile, then a turn up (missile_dodge.rs DIP).
    pub(crate) missile_dip: bool,
    /// v1.38.39: away from the missiles, with flares, when there is no good way across (missile_dodge.rs FLEE).
    pub(crate) missile_flee: bool,
    /// v1.38.41: full power across when the ship's path meets the missile's (missile_dodge.rs CROSS).
    pub(crate) missile_cross: bool,
    /// v1.38.43 (Stereosourcil, 26/12): Standard allies too slow to dodge a shell (slow.rs) keep this distance (u) from
    /// the enemies, never past FIRING_SHARE x their weapon reach. 0 = off. Default 600.
    pub(crate) slow_ally_distance: f32,
    /// v1.38.50 (steer/heavy.rs): Standard allies without 180 mm guns keep this distance (u) from an enemy whose 180 mm guns
    /// are loaded or nearly. 0 = as before 1.38.50. Default 1000.
    pub(crate) heavy_loaded_distance: f32,
    /// v1.22.0 (target.rs): true = each allied AI ship targets the nearest enemy (not a prize ship).
    pub(crate) target_nearest: bool,
    /// v1.38.8 (Stereosourcil, 19/12): true = the nearest-target rule skips enemies armed only with the smallest guns
    /// while any other enemy is left (target.rs). Default true.
    pub(crate) ally_ignore_light: bool,
    /// v1.38.63: an enemy with a tank fire is no target while another one is left.
    pub(crate) ally_ignore_burning: bool,
    /// v1.38.64: during a missile dodge, the game's push away from the ships around is ignored, except before a
    /// collision (avoidance.rs).
    pub(crate) dodge_ignore_neighbours: bool,
    /// v1.38.67: shells dodged by calibre, from each gun's own shot time (anticipate.rs BY_CALIBRE).
    pub(crate) shot_by_calibre: bool,
    /// v1.38.69: allies close in with full magazines and reload further out (steer/press.rs).
    pub(crate) ally_salvo_approach: bool,
    /// v1.38.73: armoured allies draw the enemies' fire (steer/decoy.rs).
    pub(crate) ally_decoy: bool,
    /// v1.38.80: allies go in while an enemy's rocket launchers reload (steer/rearm.rs).
    pub(crate) ally_rocket_reload_attack: bool,
    /// v1.38.81: allies go in for their salvo on their target's least armoured side (steer/weakside.rs).
    pub(crate) ally_weak_side: bool,
    /// v1.38.97: an ally slides aside when its own hull blocks its biggest guns (steer/clearguns.rs).
    pub(crate) ally_clear_guns: bool,
    /// v1.38.18 (Stereosourcil, 20/12): true = a small chevron under friendly ships instead of the game's star
    /// (chevron.rs). Default true.
    pub(crate) ally_chevron: bool,
    /// v1.38.23 (Stereosourcil, 24/12): false = the game's pre-fire aim lines are hidden on friendly ships
    /// (aimlines.rs); the enemies keep theirs. Default false.
    pub(crate) ally_aim_lines: bool,
    pub(crate) over_top_armor_max: f32,
    pub(crate) heavy_calibre_key: i32,
    /// v1.38.22: an allied ship with 180 mm guns (heavy_calibre_key) targets the biggest enemy (biggun.rs).
    pub(crate) big_guns_big_targets: bool,
    /// v1.38.56: ... and before any other an enemy with at least this many working AK-100 (biggun.rs); 0 = off.
    pub(crate) big_guns_ak100_min: u32,
    /// v1.38.48: an ally fires its special shell only at the right target: armour piercing at this many armour plates or
    /// more, proximity below (specialammo.rs); 0 = off.
    pub(crate) special_ammo_armor: u32,
    /// v1.38.25: an allied ship with bombs and no gun above 37 mm targets the most armoured enemy and leaves once its
    /// bombs are gone (bombers.rs).
    pub(crate) light_bombers: bool,
    /// v1.38.30 (missilegun.rs): an ally's 37 mm hold while a missile follows it, then fire at it in short bursts from
    /// light_gun_missile_distance u (beyond the ship's radius), light_gun_missile_burst rounds each.
    pub(crate) light_guns_vs_missiles: bool,
    pub(crate) light_gun_missile_distance: f32,
    pub(crate) light_gun_missile_burst: u32,
    /// v1.38.34: with 37 mm only and no missile following the ship: the distance and the burst for the others' missiles
    /// farther than light_gun_missile_distance.
    pub(crate) light_gun_far_distance: f32,
    pub(crate) light_gun_far_burst: u32,
    /// v1.38.30: allies' guns never aim at a missile that does not follow them; v1.38.31: except ships with 37 mm only.
    pub(crate) guns_own_missiles: bool,
    /// v1.16.0: allies launch interceptors (Sprint) only at a missile chasing them (sprinthold.rs).
    pub(crate) sprint_own_missiles: bool,
    /// v0.62: hf_ai's missile evasion (ai_flares evade / panic / roll) no longer steers allied AI ships; this
    /// mod's course is put back after hf_ai's hook. Its flares, its tactics and the enemies are not affected.
    pub(crate) override_hf_ai_evade: bool,
    /// v0.64: hf_ai's tactics (aim dodge, deny-the-dive sidestep) no longer steer allied AI ships either.
    pub(crate) override_hf_ai_tactics: bool,
    /// Every allied AI ship: strength of the sidestep from enemy shells/rockets about to hit it (0 = off), how far
    /// ahead (seconds) a hit is predicted, and how wide the ship counts (game units on top of half its size).
    pub(crate) shell_dodge_weight: f32,
    pub(crate) shell_dodge_horizon: f32,
    pub(crate) shell_dodge_margin: f32,
    /// Every allied AI ship: how strongly it climbs down under its target when there is room (0 = off), and how far
    /// under it (game units).
    pub(crate) below_target_weight: f32,
    pub(crate) below_target_offset: f32,
    /// While falling back: how strongly the ship heads for the player's ship (or the nearest ally) (0 = off), and
    /// how close (game units) is close enough.
    pub(crate) retreat_regroup_weight: f32,
    /// Every allied AI ship: how strongly it moves out from between two enemies (0 = off), and up to what distance
    /// enemies count.
    pub(crate) flank_weight: f32,
    pub(crate) flank_range: f32,
    /// Every allied AI ship: how strongly it moves away from extra enemies when more than one is within
    /// `crowd_range` (0 = off). The nearest enemy is left alone.
    pub(crate) crowd_weight: f32,
    pub(crate) crowd_range: f32,
    /// Every allied AI ship: how strongly it climbs back once lower than LOW_FLOOR_Y (full strength LOW_DEPTH
    /// further down; 0 = off). The ground's height changes from map to map, so low is dangerous everywhere.
    pub(crate) low_altitude_weight: f32,
    /// Every allied AI ship: with enemies grouped near it, during a retreat or near a boundary, how strongly it heads
    /// for the open part of the arena, around the group rather than through it (0 = off).
    pub(crate) open_space_weight: f32,
    /// Every allied AI ship: how strongly it moves away from another friendly ship closer than SPACING_RANGE
    /// (0 = off).
    pub(crate) ally_spacing_weight: f32,
    /// Every allied AI ship: with a guided missile locked on it (any distance), how strongly it heads for the
    /// maneuvering box in the middle of the arena (0 = off).
    pub(crate) missile_room_weight: f32,
    /// Every allied AI ship leaves the battle (flies out, back to the fleet) below this fraction of its parts;
    /// 0 = never.
    pub(crate) leave_battle_health: f32,
    /// Every allied AI ship leaves the battle when it burns and has no fire suppression left.
    pub(crate) leave_on_fire_without_fss: bool,
    /// v1.27.0 (Stereosourcil, 15/12): an allied AI ship that had ammo boxes (MDL_AMMO*) and has none left leaves the
    /// battle (leave.rs). Default true.
    pub(crate) leave_without_ammo_boxes: bool,
    /// v0.99: every allied AI ship spends a fire suppression charge on a fire that cuts its engines, with a missile
    /// coming, or that lasts (the game's AI waits for 20 % of the parts burning).
    pub(crate) fire_suppression: bool,
    /// v1.1: from 1.4 s before an enemy shot, full thrust across its line of fire until the volley is past.
    pub(crate) anticipate_shots: bool,
    /// v1.28.0 (Stereosourcil's shell dodge, anticipate.rs): seconds before the shot the side is chosen (the reversal against
    /// the slide); before it the slide is kept. Default 1.25 (= 1.27 behaviour).
    pub(crate) shot_reverse_lead: f32,
    /// v1.4: for a shot due or a locked missile, the ship keeps gaining speed along its course (up to 260 u/s, the
    /// AI's cruise governor raised, engines held at full power), as the player does.
    pub(crate) sprint: bool,
    /// v1.5: with two locked missiles or more, a wide committed turn at speed (MWIDE); with one, its last 1.5 s keep
    /// the motion when it already crosses the missile's path (MKEEP) or turn at most 45 degrees (MBEND).
    pub(crate) missile_wide_turns: bool,
    /// v1.5: in that wide turn, the ship drops its own flares (the game's release routine, as hf_ai does).
    /// v1.30.0: as volleys, only for the missiles it cannot dodge (see FLARE_VOLLEY_SECONDS).
    pub(crate) ally_flares: bool,
    /// v1.30.0: flares per missile in a volley (0 = never, every launcher held while a missile is locked).
    pub(crate) flare_volley: u32,
    /// v1.30.0: a missile is dodged without flares when the ship crosses its line at this speed or more (u/s).
    pub(crate) flare_dodge_speed: f32,
    /// v1.31.0 (Stereosourcil, 17/12): allied AI ships correct their aim from where their last shells passed the target
    /// (aimfix.rs). Default true.
    pub(crate) aim_learning: bool,
    /// v1.38.7 (Stereosourcil, 19/12): true = allied AI ships' guns above 57 mm fire at any distance, past the game's
    /// weapon reach (longrange.rs). Default true.
    pub(crate) ally_long_range: bool,
    /// v1.31.0: the largest share of the mean miss corrected (0..1). Default 0.8.
    /// v1.32.0: short boosts across a shell about to pass through the ship (SHELLTAP). Default true.
    pub(crate) shell_tap: bool,
    pub(crate) aim_learning_max: f32,
    /// v1.31.0: once a shell hit the target within this distance (u), the AK-100 / D-80 guns empty their magazines at
    /// the stock rate (firecontrol.rs). 0 = off. Default 1000.
    pub(crate) dump_on_hit_range: f32,
    /// v1.5: never closer than 850 units to an enemy with magazines, pushed harder once they are 70 % full.
    pub(crate) reload_keep_away: bool,
    /// v1.5: an ally holds its guns while the player or another ally is in its line of fire.
    pub(crate) hold_fire_friends: bool,
    /// v1.9.0: an allied AI ship launches its ship missiles only at a target with this many armour plates or more
    /// (missiles.rs); 0 = stock launches.
    pub(crate) missile_armor_min: u32,
    /// v1.9.0: never a missile launch while the ship flies faster than this horizontally (u/s); 0 = no limit.
    pub(crate) missile_max_speed_x: f32,
    /// v1.38.40: nor while its target is more than this many degrees below it (missiles.rs MAX_BELOW); 0 = no limit.
    pub(crate) missile_max_below: f32,
    /// v1.7: during a dodge (shot anticipation, weave, brake, shell swerve, missile break), the engines follow the new
    /// push at once instead of through the game's 6-tick smoothing filter, as the player's do.
    /// v1.7.2: off by default. 1.7.1 log: on 99 % of the time under fire, it let the ship reach the velocity asked and
    /// hold it; the velocity across the line of fire settled (|dv| under 20 u/s between the gun's reference and
    /// mid-flight on 32 % of the shells, v1.6 21 %, the player 13 %) and the allies were hit 30 % (v1.6 21 %).
    pub(crate) fast_thrust: bool,
    /// Emergency dodges (a missile or shell about to hit): engine boost factor (1 = off), how long, minimum time
    /// between two boosts, and the lowest strategic TWR allowed to boost (hf_ai's own rule for its manoeuvres).
    pub(crate) dodge_boost: f32,
    pub(crate) dodge_boost_seconds: f32,
    pub(crate) dodge_boost_cooldown: f32,
    pub(crate) dodge_boost_min_twr: f32,
    pub(crate) retreat_regroup_distance: f32,
    /// Each shell about to hit adds this to the danger that drives caution and the fall-back.
    pub(crate) shell_pressure: f32,
    /// Standard ships fall back too under the same pressure / damage thresholds (stock behaviour otherwise).
    pub(crate) standard_retreat: bool,
    /// Writes one line per second per Artillerie ship in the log (what it reacts to).
    pub(crate) debug_log: bool,
    /// In-battle overlay: each allied AI ship's decisions and where it is steering (v0.34).
    pub(crate) debug_overlay: bool,
    /// v0.75: four lines a second about the player's own ship (threats met and its moves), to learn its maneuvers.
    pub(crate) player_log: bool,
    /// v0.84: allied AI ships' AK-100 (100 mm) guns space their shots by target distance: stock rate up to
    /// ak100_near, the interval x ak100_max_factor from ak100_far on, in between linearly.
    pub(crate) ak100_fire_control: bool,
    /// v1.16.1: the same spacing and bursts for the D-80 (130 mm), without the magazine reserve.
    pub(crate) molot_fire_control: bool,
    /// v1.26.1 (Stereosourcil, 15/12): true = an ally's AK-100 guns fire together, like a left click (firecontrol.rs).
    /// Default true.
    pub(crate) ak100_volley: bool,
    /// v1.27.1 (Stereosourcil, 15/12): the same volleys for the D-80 (130 mm). Default true.
    pub(crate) molot_volley: bool,
    pub(crate) ak100_near: f32,
    pub(crate) ak100_far: f32,
    pub(crate) ak100_max_factor: f32,
    /// v0.87: beyond ak100_reserve_distance, keep this share of the magazine for close range (0 = off).
    pub(crate) ak100_reserve: f32,
    pub(crate) ak100_reserve_distance: f32,
    /// Button pictures (game sprite names) for each profile.
    pub(crate) sprite_standard: String,
    pub(crate) sprite_artillery: String,
    /// v1.28.4: picture file (PNG, relative to the game folder) shown on the Artillerie button instead of
    /// sprite_artillery; empty or missing = sprite_artillery.
    pub(crate) sprite_artillery_file: String,
    /// v1.36.0: the same for the Standard button (instead of sprite_standard).
    pub(crate) sprite_standard_file: String,
    /// v1.38.88: the same two for the Bagarreur button.
    pub(crate) sprite_brawler: String,
    pub(crate) sprite_brawler_file: String,
    /// Moves the buttons on the planning screen (screen units, y grows downward).
    pub(crate) button_offset_x: f32,
    pub(crate) button_offset_y: f32,
    /// Close the game with a message when hf_ai is not loaded. v1.28.4: false by default (hf_ai is recommended, not
    /// needed: no hf_ai code is called); without it the log says so.
    pub(crate) require_hf_ai: bool,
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
            all_damage_taken: 0.8,
            combat_fuel_use: 0.8,
            ai_player_durability: true,
            missile_full_damage: true,
            ally_gap_seconds: 0.5,
            engine_sound_fix: true,
            enemy_missiles_per_ally: 2,
            ally_damage_dealt: 1.0,
            ally_mirror_engines: false,
            standard_min_standoff: 0.0,
            autopilot_player: false,
            test_unlimited_speed: false,
            test_draw_every: 1,
            missile_beam: true,
            missile_dip: true,
            missile_flee: true,
            missile_cross: true,
            slow_ally_distance: 600.0,
            heavy_loaded_distance: 1000.0,
            target_nearest: true,
            ally_ignore_light: true,
            ally_ignore_burning: true,
            dodge_ignore_neighbours: true,
            shot_by_calibre: true,
            ally_salvo_approach: true,
            ally_decoy: true,
            ally_rocket_reload_attack: true,
            ally_weak_side: true,
            ally_clear_guns: true,
            ally_chevron: true,
            ally_aim_lines: false,
            over_top_armor_max: 0.25,
            heavy_calibre_key: 25,
            big_guns_big_targets: true,
            big_guns_ak100_min: 4,
            special_ammo_armor: 10,
            light_bombers: true,
            light_guns_vs_missiles: true,
            light_gun_missile_distance: 500.0,
            light_gun_missile_burst: 8,
            light_gun_far_distance: 1200.0,
            light_gun_far_burst: 20,
            guns_own_missiles: true,
            sprint_own_missiles: true,
            override_hf_ai_evade: true,
            override_hf_ai_tactics: true,
            shell_dodge_weight: 4.0,
            shell_dodge_horizon: 2.5,
            shell_dodge_margin: 150.0,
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
            sprint: true,
            missile_wide_turns: true,
            ally_flares: true,
            flare_volley: 8,
            flare_dodge_speed: 100.0,
            aim_learning: true,
            ally_long_range: true,
            aim_learning_max: 0.8,
            shell_tap: true,
            dump_on_hit_range: 1000.0,
            reload_keep_away: true,
            hold_fire_friends: true,
            missile_armor_min: 10,
            missile_max_speed_x: 100.0,
            missile_max_below: 45.0,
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
            player_log: false,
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
            sprite_artillery_file: MOVED_PICTURES[0].1.into(),
            sprite_standard_file: MOVED_PICTURES[1].1.into(),
            sprite_brawler: "order_support_on".into(),
            sprite_brawler_file: "Media\\Elite_Pilots\\brawler.png".into(),
            button_offset_x: 0.0,
            button_offset_y: 0.0,
            require_hf_ai: false,
        }
    }
}

pub(crate) fn load_config() -> Config {
    let mut config = read_config();
    let exists = |p: &str| std::fs::metadata(p).is_ok_and(|m| m.is_file());
    for file in [&mut config.sprite_artillery_file, &mut config.sprite_standard_file] {
        *file = picture_place(file, exists);
    }
    config
}

fn read_config() -> Config {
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

/// v1.30.0, flare volleys (Stereosourcil, 22:04 log combat 2: "il ne faudrait pas les activer instantanément. Si il est
/// possible d'esquiver le 1er missile (et les quelques suivants), il faudrait garder les flares pour les suivants",
/// and "smartfire les flares"; A1 burnt 28 of its 100 flares in 1 s on a missile it was already dodging at 145 u/s,
/// the release fired at the launchers' own rate from 5 s out). Each locked missile coming within FLARE_VOLLEY_SECONDS
/// is dodgeable when the ship crosses its line at flare_dodge_speed or more and it arrives FLARE_DODGE_GAP or more
/// after the one before (time to dodge again). The first one that is not starts one volley: flare_volley flares per
/// missile arriving within FLARE_DODGE_GAP of it, fired from then down to FLARE_LATE_SECONDS, then nothing more
/// for those missiles. Outside a volley, while a missile is locked on the ship, every launcher is held (this mod's
/// and hf_ai's ai_flares, data only as in 1.17.1), so the flares are kept for the missiles that need them.
pub(crate) const FLARE_VOLLEY_SECONDS: f32 = 4.0;
pub(crate) const FLARE_DODGE_GAP: f32 = 1.0;



#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_follow_to_their_folder() {
        let (old, new) = MOVED_PICTURES[0];
        assert_eq!(picture_place(old, |_| true), new);
        assert_eq!(picture_place("Modloader/config/elite_pilots_artillery.png", |p| p == new), new);
        // only the old file there: still shown
        assert_eq!(picture_place(old, |p| p == old), old);
        // the player's own picture, or none
        assert_eq!(picture_place("my.png", |_| true), "my.png");
        assert_eq!(picture_place("", |_| true), "");
    }
}
