//! Short engine boost during emergency dodges (a shell or a locked missile about to hit).
//!
//! AiShipTick builds the four engine commands of the tick on its stack (0x64/0x65 swivel servos,
//! 0x66/0x67 forces) right after the steering, then sends them to every engine part. The force
//! commands keep their strength at `rbp+0x2c` (0x66) and `rbp+0x4c` (0x67); hf_ai's own boost
//! multiplies the same two fields. This hook sits a little earlier than hf_ai's (0x140065744) and
//! hf_ally's (0x140065734), on two plain stack stores:
//!
//!     0x140065709  c7 45 e8 64 00 00 00   mov dword [rbp-0x18], 0x64
//!     0x140065710  89 5d f0               mov [rbp-0x10], ebx
//!
//! r14 = the ship. The strengths and angles are already written (0x1400656a4..0x1400656d4), the
//! flags are rewritten by `add rdx,rax` at 0x14006573b before they are read.

use std::collections::HashMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Mutex;

use patchy::{PatchSession, ReturnType, Trampoline};

const SITE: usize = 0x1_4006_5709;
const SITE_BYTES: [u8; 10] = [0xc7, 0x45, 0xe8, 0x64, 0x00, 0x00, 0x00, 0x89, 0x5d, 0xf0];

const CLOCK: usize = 0x1_43a1_19c0;
const OFF_SIDE: usize = 0xad4;
const OFF_AI_FLAG: usize = 0xbd4;
/// Strategic (Shipworks) thrust-to-weight ratio, the value hf_ai gates its own manoeuvres on.
const OFF_STRATEGIC_TWR: usize = 0x160c;
/// Offsets of the two force strengths from the 0x66 command (`rbp+0x28`).
const STRENGTHS: [usize; 2] = [0x4, 0x24];
/// A command with (almost) no strength has no meaningful direction: left alone (as hf_ai does).
const MIN_STRENGTH: f32 = 0.05;
/// Very light ships (TWR above this) get a softer boost, like hf_ai's own limiter.
const LIGHT_TWR: f32 = 5.0;
const LIGHT_FACTOR: f32 = 0.75;
/// v0.95, engine heat: the game heats each engine part by (command strength x alignment)^2 every tick
/// (Engine_ApplyThrustForce 0x140028360, so a x2 boost heats four times as fast) and locks its force for 3 s at the
/// lockout temperature; the hottest engine is kept at creature +0x181c and the lock at +0x1828 (read by hf_ally's
/// bomber: an engine catches fire at 400, locks at 500).
const OFF_MAX_ENGINE_TEMPERATURE: usize = 0x181c;
const OFF_ENGINE_LOCKED: usize = 0x1828;
/// No new boost from this temperature on; a boost under way stops at BOOST_CUT_TEMPERATURE.
/// v0.96: 200 / 300 (v0.95: 300 / 350). The temperature read lags the heat put in (it jumped 200 -> 700 between two
/// log lines), and in 19 logs the fires with no damage taken followed a boost 64 % of the time (any 3 s: 18 %).
const BOOST_START_TEMPERATURE: f32 = 200.0;
const BOOST_CUT_TEMPERATURE: f32 = 300.0;
/// v0.96: a boost no longer doubles what the stock AI asks (it often asks 1.5: 3.0 heated ~9 times as fast); the
/// force commands are raised to at most this (never lowered), heating at most 2.6 times the full-thrust rate.
const BOOST_MAX_STRENGTH: f32 = 1.6;
/// v1.38.58 (Stereosourcil, 30/12: "pourquoi plafonner a 1,6, moi a 2 je prends pas feu", "essaie de voir precisement ma
/// facon d'utiliser le boost", "les circonstances aussi"): a dodge boosts as he does, short and at his strength. 6404
/// of his boosts, 101 logs of 18-30/12: median 0.5 s (85 % under 1 s), 1-2 s apart. Missile on him: from 1.1 s before
/// it passes (quartiles 0.8-1.7), let go before it in 84 %. Shot coming: from 1.0 s before it, 0.8 s long. Shell in
/// flight: from the last half second. Heat is 70 x strength^2 a second: 0.5 s at 2.0 gives 140 degrees, the allies'
/// 1 s at 1.6 180, and up to about 1.7 s ahead the short one also moves the ship further. The cap above was set
/// against 3.0 (2 x the 1.5 the stock AI asked); it stays for the boosts that dodge nothing about to hit.
const SHARP_MAX_STRENGTH: f32 = 2.0;
const LAST_MOMENT_BOOST: f64 = 0.5;
/// Before a shot: a little longer, for the heat of the old 1 s at 1.6.
const SHOT_BOOST_SECONDS: f64 = 0.65;
/// ship -> (boost at SHARP_MAX_STRENGTH until, next last-moment boost allowed from)
static SHARP: Mutex<Option<HashMap<usize, (f64, f64)>>> = Mutex::new(None);
/// Calm: from CALM_TEMPERATURE the force commands are capped at CALM_MAX_STRENGTH until the hottest engine is back
/// under CALM_RELEASE_TEMPERATURE. v0.96: capped at full thrust (v0.95 eased everything x0.75: the allies slowed
/// down), and never while the ship burns (the heat then comes from the fire, not the engines).
const CALM_TEMPERATURE: f32 = 370.0;
const CALM_RELEASE_TEMPERATURE: f32 = 320.0;
const CALM_MAX_STRENGTH: f32 = 1.0;
/// v1.1, full power: while a shot is anticipated (anticipate.rs), the force commands are raised to at least this
/// (the stock AI asks a median 0.85 when aimed at, under 0.8 43 % of the time; the player flies at 1.0), never with
/// engines at BOOST_CUT_TEMPERATURE or locked, never while calming.
const FULL_POWER_STRENGTH: f32 = 1.0;
/// v1.4: the most a sprint's engines get without a boost.
const SPRINT_MAX_STRENGTH: f32 = 1.0;
/// v1.6: while an overdrive is allowed (`allow_overdrive`), a sprint's engines get up to what the game asks, at most
/// this much: in the v1.5 logs the game asked more than 1.36 a quarter of the sprint time, and the allies under
/// missiles flew 115 u/s against the player's 179.
const OVERDRIVE_MAX_STRENGTH: f32 = 1.6;
/// v1.6: per ship, overdrive allowed until (clock) and below which hottest-engine temperature.
static OVERDRIVE: Mutex<Option<HashMap<usize, (f64, f32)>>> = Mutex::new(None);

/// v1.6: lifts the sprint's full-power cap to OVERDRIVE_MAX_STRENGTH for `seconds`, while the hottest engine stays
/// under `max_temperature` (renewed every tick while the reason holds).
pub fn allow_overdrive(creature: usize, now: f64, seconds: f64, max_temperature: f32) {
    if let Ok(mut g) = OVERDRIVE.try_lock() {
        let m = g.get_or_insert_with(HashMap::new);
        if m.len() > 64 && !m.contains_key(&creature) {
            m.retain(|_, e| (now - e.0).abs() < 10.0);
        }
        m.insert(creature, (now + seconds, max_temperature));
    }
}

/// v1.6: whether `creature` may overdrive now.
fn overdrive(creature: usize, now: f64) -> bool {
    let Some((until, max_t)) = OVERDRIVE.try_lock().ok().and_then(|g| g.as_ref().and_then(|m| m.get(&creature).copied())) else {
        return false;
    };
    now <= until && !engine_locked(creature) && !temperature(creature).is_some_and(|t| t >= max_t)
}
/// v1.2, anticipation boost (a shot coming that full thrust alone cannot make miss): may start up to
/// SHOT_BOOST_START_TEMPERATURE and runs up to SHOT_BOOST_CUT_TEMPERATURE. In the 28/11 logs a boost at the shot cut
/// the hits from 54 to 33 % at close range (16/29 % mid range, 9/12 % far), but the 200 degree start refused it 65 %
/// of the time under fire (the engines run at about 200 even when nobody aims at the ship); a boost started at
/// 200-300 degrees raised them a median +11 (250-300: -15) a second and reached 400 within a second in about 3 % of
/// cases (1.5-3.4 % without a boost).
const SHOT_BOOST_START_TEMPERATURE: f32 = 260.0;
const SHOT_BOOST_CUT_TEMPERATURE: f32 = 320.0;
/// ship -> the boost under way is an anticipation boost (its own cut)
static SHOT_BOOST: Mutex<Option<HashMap<usize, bool>>> = Mutex::new(None);
/// ship -> clock until which full power is asked (asked again every tick)
static FULL: Mutex<Option<HashMap<usize, f64>>> = Mutex::new(None);

/// v1.38.62, EASY (Stereosourcil, 30/12: "le boost faut le garder seulement pour esquiver"): with no sprint, boost or calm the
/// autopilot's own demand went through, up to 2.0. 30/12 logs (1.38.60-61): above 1.0 with no threat 9 % of the time, 24 %
/// of the temperature rises (+69 deg/s at 1.4-1.8, +123 at 1.8-2.0, cooling at 1.0), and 66 % of the threats found the
/// engines at 200 deg or more, too hot for a missile boost. Asked every tick by `rule_easy_thrust` outside dodges.
const EASY_MAX_STRENGTH: f32 = 1.0;
/// ship -> clock until which its thrust is capped at EASY_MAX_STRENGTH
static EASY: Mutex<Option<HashMap<usize, f64>>> = Mutex::new(None);

/// v1.38.62: no more than full thrust on `creature` until `now + seconds`, unless a boost, an overdrive or a dodge's
/// full power is asked meanwhile.
pub fn easy_thrust(creature: usize, now: f64, seconds: f64) {
    if let Ok(mut g) = EASY.try_lock() {
        let m = g.get_or_insert_with(HashMap::new);
        if m.len() > 64 && !m.contains_key(&creature) {
            m.retain(|_, until| (now - *until).abs() < 30.0);
        }
        m.insert(creature, now + seconds);
    }
}

/// v1.38.62: whether a dodge asks for its thrust now (boost, overdrive or full power).
pub fn dodging(creature: usize, now: f64) -> bool {
    active(creature, now) || overdrive(creature, now) || full_power_asked(creature, now)
}

fn easy_strength(strength: f32) -> f32 {
    if strength.is_finite() { strength.min(EASY_MAX_STRENGTH) } else { strength }
}

unsafe fn easy_cap(creature: usize, command: usize, now: f64, boosted: bool) {
    let until = EASY.try_lock().ok().and_then(|g| g.as_ref().and_then(|m| m.get(&creature).copied()));
    if boosted || !until.is_some_and(|u| now < u && u - now < 5.0) || dodging(creature, now) {
        return;
    }
    for offset in STRENGTHS {
        let field = (command + offset) as *mut f32;
        let strength = field.read_unaligned();
        if strength > EASY_MAX_STRENGTH {
            field.write_unaligned(easy_strength(strength));
        }
    }
}

static INSTALLED: AtomicBool = AtomicBool::new(false);
static FACTOR: AtomicU32 = AtomicU32::new(0x4000_0000); // 2.0
static SECONDS: AtomicU32 = AtomicU32::new(0x3f19_999a); // 0.6
static COOLDOWN: AtomicU32 = AtomicU32::new(0x4000_0000); // 2.0
static MIN_TWR: AtomicU32 = AtomicU32::new(0x4000_0000); // 2.0
static LOGGED_PANIC: AtomicBool = AtomicBool::new(false);

/// v0.85: ship -> the stock strengths of its two force commands this tick (before any boost), for the log.
static THRUST: Mutex<Option<HashMap<usize, (f32, f32)>>> = Mutex::new(None);

/// v0.85: the stock engine force strengths of the last tick (0x66, 0x67), if seen.
pub fn thrust(creature: usize) -> Option<(f32, f32)> {
    THRUST.try_lock().ok().and_then(|g| g.as_ref().and_then(|m| m.get(&creature).copied()))
}

/// ship -> (boost until, next boost allowed from)
static ACTIVE: Mutex<Option<HashMap<usize, (f64, f64)>>> = Mutex::new(None);
/// v0.95: ship -> easing its thrust to cool down
static CALM: Mutex<Option<HashMap<usize, bool>>> = Mutex::new(None);

/// v0.95: the hottest engine of `creature`, when readable.
pub fn temperature(creature: usize) -> Option<f32> {
    if creature < 0x10000 {
        return None;
    }
    let t = unsafe { read::<f32>(creature + OFF_MAX_ENGINE_TEMPERATURE) };
    if t.is_finite() && t > -500.0 && t < 10000.0 { Some(t) } else { None }
}

/// v1.4: whether the engine command hook is in place (the sprint needs it to hold its engines at full power).
pub fn hooked() -> bool {
    INSTALLED.load(Ordering::Relaxed)
}

/// v0.99: also read by the fire suppression reflex (fss.rs).
pub(crate) fn engine_locked(creature: usize) -> bool {
    creature >= 0x10000 && unsafe { read::<u8>(creature + OFF_ENGINE_LOCKED) } != 0
}

/// v0.95: whether `creature` eases its thrust to cool its engines.
pub fn calming(creature: usize) -> bool {
    CALM.try_lock().ok().and_then(|g| g.as_ref().and_then(|m| m.get(&creature).copied())).unwrap_or(false)
}

/// v0.95: ends a boost under way (too hot).
fn stop(creature: usize, now: f64) {
    if let Ok(mut guard) = ACTIVE.try_lock() {
        if let Some(entry) = guard.as_mut().and_then(|m| m.get_mut(&creature)) {
            if now < entry.0 {
                entry.0 = now;
            }
        }
    }
}

fn f(a: &AtomicU32) -> f32 {
    f32::from_bits(a.load(Ordering::Relaxed))
}

fn sane(value: f32, lo: f32, hi: f32, default: f32) -> f32 {
    if value.is_finite() { value.clamp(lo, hi) } else { default }
}

pub fn configure(factor: f32, seconds: f32, cooldown: f32, min_twr: f32) {
    FACTOR.store(sane(factor, 1.0, 4.0, 2.0).to_bits(), Ordering::Relaxed);
    SECONDS.store(sane(seconds, 0.05, 5.0, 0.6).to_bits(), Ordering::Relaxed);
    COOLDOWN.store(sane(cooldown, 0.0, 30.0, 2.0).to_bits(), Ordering::Relaxed);
    MIN_TWR.store(sane(min_twr, 0.0, 20.0, 2.0).to_bits(), Ordering::Relaxed);
}

fn enabled() -> bool {
    INSTALLED.load(Ordering::Relaxed) && f(&FACTOR) > 1.0
}

unsafe fn read<T: Copy>(address: usize) -> T {
    std::ptr::read_unaligned(address as *const T)
}

/// Asks for a boost on `creature` (called by the steering when a projectile is about to hit). Returns whether a
/// new boost started now.
pub fn request(creature: usize, now: f64) -> bool {
    start(creature, now, BOOST_START_TEMPERATURE, false)
}

/// v1.2: a boost for an anticipated shot (anticipate.rs), allowed hotter (SHOT_BOOST_START_TEMPERATURE) and cut
/// later (SHOT_BOOST_CUT_TEMPERATURE).
pub fn request_for_shot(creature: usize, now: f64) -> bool {
    sharp_boost(creature, now, SHOT_BOOST_SECONDS, SHOT_BOOST_START_TEMPERATURE, true)
}

fn start(creature: usize, now: f64, max_temperature: f32, shot: bool) -> bool {
    if !enabled() {
        return false;
    }
    // v0.95: not with hot or locked engines, nor while cooling down
    if temperature(creature).is_some_and(|t| t >= max_temperature) || engine_locked(creature) || calming(creature) {
        return false;
    }
    let Ok(mut guard) = ACTIVE.try_lock() else { return false };
    let map = guard.get_or_insert_with(HashMap::new);
    if map.len() > 64 {
        map.retain(|_, (until, next)| (now - *until).abs() < 60.0 && (now - *next).abs() < 60.0);
    }
    let entry = map.entry(creature).or_insert((f64::NEG_INFINITY, f64::NEG_INFINITY));
    // the game clock restarted (a new battle): forget the old timings
    if entry.1 - now > 60.0 {
        *entry = (f64::NEG_INFINITY, f64::NEG_INFINITY);
    }
    if now < entry.0 {
        return false; // already boosting
    }
    if now < entry.1 {
        return false; // cooling down
    }
    let seconds = f(&SECONDS) as f64;
    *entry = (now + seconds, now + seconds + f(&COOLDOWN) as f64);
    drop(guard);
    if let Ok(mut g) = SHOT_BOOST.try_lock() {
        let m = g.get_or_insert_with(HashMap::new);
        if m.len() > 64 {
            m.clear();
        }
        m.insert(creature, shot);
    }
    true
}

/// v1.32.0 (Stereosourcil, 17/12: "pendant la glissade, quand je sens que les obus vont me toucher, j'ajuste toujours
/// en faisant des petits coups de boost"): a short boost of `seconds` for a shell about to pass through the ship. It
/// ignores the regular boost's cooldown (only a boost under way blocks it) and uses the shot boost's temperatures.
pub fn tap(creature: usize, now: f64, seconds: f64) -> bool {
    tap_from(creature, now, seconds, SHOT_BOOST_START_TEMPERATURE)
}

/// v1.35.0: `tap` allowed to start up to `max_start` degrees (SALVO: one boost across a missile salvo; the boost still
/// stops at SHOT_BOOST_CUT_TEMPERATURE).
pub fn tap_from(creature: usize, now: f64, seconds: f64, max_start: f32) -> bool {
    if !enabled() {
        return false;
    }
    if temperature(creature).is_some_and(|t| t >= max_start) || engine_locked(creature) || calming(creature) {
        return false;
    }
    let Ok(mut guard) = ACTIVE.try_lock() else { return false };
    let map = guard.get_or_insert_with(HashMap::new);
    let entry = map.entry(creature).or_insert((f64::NEG_INFINITY, f64::NEG_INFINITY));
    if entry.1 - now > 60.0 {
        *entry = (f64::NEG_INFINITY, f64::NEG_INFINITY);
    }
    if now < entry.0 {
        return false; // already boosting
    }
    *entry = (now + seconds, entry.1.max(now + seconds));
    drop(guard);
    if seconds <= LAST_MOMENT_BOOST {
        if let Ok(mut g) = SHARP.try_lock() {
            let e = g.get_or_insert_with(HashMap::new).entry(creature).or_insert((f64::NEG_INFINITY, f64::NEG_INFINITY));
            e.0 = now + seconds;
        }
    }
    if let Ok(mut g) = SHOT_BOOST.try_lock() {
        let m = g.get_or_insert_with(HashMap::new);
        if m.len() > 64 {
            m.clear();
        }
        m.insert(creature, true);
    }
    true
}

/// The (until, next) of a short boost starting now, None while the last one holds it back.
fn sharp_times((_, next): (f64, f64), now: f64, seconds: f64, cooldown: f64) -> Option<(f64, f64)> {
    // `next` far ahead: the game clock restarted (a new battle)
    let end = now + seconds;
    (now >= next || next - now > 60.0).then_some((end, end + cooldown))
}

/// v1.38.58: a missile or a shell is about to hit: LAST_MOMENT_BOOST s at SHARP_MAX_STRENGTH.
pub fn last_moment(creature: usize, now: f64) -> bool {
    sharp_boost(creature, now, LAST_MOMENT_BOOST, BOOST_START_TEMPERATURE, false)
}

/// v1.38.67: request_for_shot would start a boost now.
pub fn shot_ready(creature: usize, now: f64) -> bool {
    enabled()
        && !engine_locked(creature)
        && !calming(creature)
        && !temperature(creature).is_some_and(|t| t >= SHOT_BOOST_START_TEMPERATURE)
        && SHARP.try_lock().is_ok_and(|g| {
            let e = g.as_ref().and_then(|m| m.get(&creature).copied()).unwrap_or((f64::NEG_INFINITY, f64::NEG_INFINITY));
            sharp_times(e, now, SHOT_BOOST_SECONDS, 0.0).is_some()
        })
}

/// A boost under way becomes this one; otherwise the engines have to be cool enough to start one. The temperature
/// cuts stay. Returns whether it started now.
fn sharp_boost(creature: usize, now: f64, seconds: f64, max_temperature: f32, shot: bool) -> bool {
    // v1.38.89: not in a glide, which would not use it and lose the next one to the cooldown (213 of 780 lines)
    if crate::glide::speed(creature, now).is_some() {
        return false;
    }
    if !enabled() || engine_locked(creature) || calming(creature) {
        return false;
    }
    if !active(creature, now) && temperature(creature).is_some_and(|t| t >= max_temperature) {
        return false;
    }
    {
        let (Ok(mut sharp), Ok(mut boosts)) = (SHARP.try_lock(), ACTIVE.try_lock()) else { return false };
        let m = sharp.get_or_insert_with(HashMap::new);
        if m.len() > 64 {
            m.retain(|_, e| (now - e.0).abs() < 60.0);
        }
        let e = m.entry(creature).or_insert((f64::NEG_INFINITY, f64::NEG_INFINITY));
        let Some(times) = sharp_times(*e, now, seconds, f(&COOLDOWN) as f64) else { return false };
        *e = times;
        boosts.get_or_insert_with(HashMap::new).insert(creature, times);
    }
    if let Ok(mut g) = SHOT_BOOST.try_lock() {
        g.get_or_insert_with(HashMap::new).insert(creature, shot);
    }
    true
}

/// The boost under way is a short one, at the player's strength.
pub fn sharp(creature: usize, now: f64) -> bool {
    let until = SHARP.try_lock().ok().and_then(|g| g.as_ref().and_then(|m| m.get(&creature).map(|e| e.0)));
    until.is_some_and(|u| now < u && u - now < 5.0) && active(creature, now)
}

/// The strength of a short boost, `dodge_boost` at most.
fn sharp_strength() -> f32 {
    f(&FACTOR).min(SHARP_MAX_STRENGTH)
}

fn shot_boost(creature: usize) -> bool {
    SHOT_BOOST.try_lock().ok().and_then(|g| g.as_ref().and_then(|m| m.get(&creature).copied())).unwrap_or(false)
}

/// v1.1: asks for full power on `creature` until `now + seconds` (asked again every tick while needed).
pub fn full_power(creature: usize, now: f64, seconds: f64) {
    if let Ok(mut g) = FULL.try_lock() {
        let m = g.get_or_insert_with(HashMap::new);
        if m.len() > 64 && !m.contains_key(&creature) {
            m.retain(|_, until| (now - *until).abs() < 30.0);
        }
        m.insert(creature, now + seconds);
    }
}

fn full_power_asked(creature: usize, now: f64) -> bool {
    FULL.try_lock()
        .ok()
        .and_then(|g| g.as_ref().and_then(|m| m.get(&creature).copied()))
        .is_some_and(|until| now < until && until - now < 5.0)
}

/// Whether `creature` is boosting at `now`.
pub fn active(creature: usize, now: f64) -> bool {
    ACTIVE
        .try_lock()
        .ok()
        .and_then(|guard| guard.as_ref().and_then(|map| map.get(&creature).copied()))
        .is_some_and(|(until, _)| now < until && until - now < 30.0)
}

unsafe extern "C" fn on_engine_commands(creature: usize, command: usize) {
    let result = catch_unwind(AssertUnwindSafe(|| {
        if creature < 0x10000 || command < 0x10000 {
            return;
        }
        // allied AI ships only
        if !(read::<f32>(creature + OFF_SIDE) > 0.0) || read::<u8>(creature + OFF_AI_FLAG) == 0 {
            return;
        }
        let now = read::<f64>(CLOCK);
        if !now.is_finite() {
            return;
        }
        if let Ok(mut g) = THRUST.try_lock() {
            let m = g.get_or_insert_with(HashMap::new);
            if m.len() > 64 {
                m.clear();
            }
            m.insert(creature, (read::<f32>(command + STRENGTHS[0]), read::<f32>(command + STRENGTHS[1])));
        }
        let boosted = boost_commands(creature, command, now);
        sprint_cap(creature, command, now, boosted);
        easy_cap(creature, command, now, boosted);
        // v0.64: the commands as this mod leaves them, put back if hf_ai's manoeuvre is overridden this tick
        crate::evade::snapshot_engine(creature, command, now);
    }));
    if result.is_err() && !LOGGED_PANIC.swap(true, Ordering::Relaxed) {
        log::error!("hf_elite_pilots: a panic was caught in the boost hook and ignored");
    }
}

/// Returns whether a boost raised the strengths this tick.
/// v1.4: a sprinting ship (sprint.rs) never gets more than full power, or BOOST_MAX_STRENGTH when a boost raised its
/// strengths this tick: the raised governor asks up to twice the thrust, which heats the engines four times as fast.
unsafe fn sprint_cap(creature: usize, command: usize, now: f64, boosted: bool) {
    if !crate::sprint::active(creature, now) {
        return;
    }
    let mut cap = match (boosted, sharp(creature, now)) {
        (true, true) => BOOST_MAX_STRENGTH.max(sharp_strength()),
        (true, false) => BOOST_MAX_STRENGTH,
        _ => SPRINT_MAX_STRENGTH,
    };
    if overdrive(creature, now) {
        cap = cap.max(OVERDRIVE_MAX_STRENGTH);
    }
    for offset in STRENGTHS {
        let field = (command + offset) as *mut f32;
        let strength = field.read_unaligned();
        if strength.is_finite() && strength > cap {
            field.write_unaligned(cap);
        }
    }
}

/// Returns whether a boost raised the strengths this tick.
unsafe fn boost_commands(creature: usize, command: usize, now: f64) -> bool {
    // v0.95: calm (hysteresis between CALM_RELEASE_TEMPERATURE and CALM_TEMPERATURE)
    let temp = temperature(creature);
    let mut calm = calming(creature);
    if let Some(t) = temp {
        if t >= CALM_TEMPERATURE {
            calm = true;
        } else if t < CALM_RELEASE_TEMPERATURE {
            calm = false;
        }
    }
    // v0.96: not while burning
    if crate::leave::fire(creature).0 {
        calm = false;
    }
    if let Ok(mut g) = CALM.try_lock() {
        let m = g.get_or_insert_with(HashMap::new);
        if m.len() > 64 {
            m.clear();
        }
        if calm {
            m.insert(creature, true);
        } else {
            m.remove(&creature);
        }
    }
    if calm {
        stop(creature, now);
        for offset in STRENGTHS {
            let field = (command + offset) as *mut f32;
            let strength = field.read_unaligned();
            if strength.is_finite() && strength > CALM_MAX_STRENGTH {
                field.write_unaligned(CALM_MAX_STRENGTH);
            }
        }
        return false;
    }
    // v1.38.55: a slow slide against rockets keeps the thrust the governor asks (glide.rs)
    // v1.38.89: but during its own taps
    if crate::glide::speed(creature, now).is_some() && !crate::glide::tapping(creature, now) {
        return false;
    }
    {
        if !enabled() || !active(creature, now) {
            // v1.4: sprinting (sprint.rs): full power (capped in `sprint_cap`)
            let sprinting = crate::sprint::active(creature, now);
            // v1.1: full power while a shot is anticipated (no boost under way)
            if (full_power_asked(creature, now) || sprinting) && !temp.is_some_and(|t| t >= BOOST_CUT_TEMPERATURE) && !engine_locked(creature) {
                for offset in STRENGTHS {
                    let field = (command + offset) as *mut f32;
                    let strength = field.read_unaligned();
                    if strength.is_finite() && strength > MIN_STRENGTH && strength < FULL_POWER_STRENGTH {
                        field.write_unaligned(FULL_POWER_STRENGTH);
                    }
                }
            }
            return false;
        }
        // v0.95: a boost under way stops when the engines get too hot or lock (v1.2: an anticipation boost later)
        let cut = if shot_boost(creature) { SHOT_BOOST_CUT_TEMPERATURE } else { BOOST_CUT_TEMPERATURE };
        if temp.is_some_and(|t| t >= cut) || engine_locked(creature) {
            stop(creature, now);
            return false;
        }
        let twr = read::<f32>(creature + OFF_STRATEGIC_TWR);
        if !(twr.is_finite() && twr >= f(&MIN_TWR)) {
            return false; // too heavy to throw around (hf_ai's own rule)
        }
        let mut factor = f(&FACTOR);
        if twr > LIGHT_TWR {
            factor = 1.0 + (factor - 1.0) * LIGHT_FACTOR;
        }
        let last_moment = sharp(creature, now);
        for offset in STRENGTHS {
            let field = (command + offset) as *mut f32;
            let strength = field.read_unaligned();
            if strength.is_finite() && strength > MIN_STRENGTH {
                // v0.96: raised to at most BOOST_MAX_STRENGTH, never lowered; v1.38.58: the last moment as the player
                let boost = if last_moment { sharp_strength() } else { (strength.max(1.0) * factor).min(BOOST_MAX_STRENGTH) };
                field.write_unaligned(boost.max(strength));
            }
        }
    }
    true
}

/// Installs the hook in its own session: a clash with another mod only turns the boost off.
pub unsafe fn install() -> Result<(), String> {
    // v0.64: also needed (boost or not) to record the engine commands for the hf_ai override
    if f(&FACTOR) <= 1.0 && !crate::evade::wanted() && !crate::sprint::wanted() {
        return Ok(());
    }
    let found = std::slice::from_raw_parts(SITE as *const u8, SITE_BYTES.len());
    if found != &SITE_BYTES[..] {
        return Err(format!("engine command site {SITE:#x}: unexpected bytes {found:02x?} (another mod?)"));
    }
    // rcx = r14 (the ship), rdx = rbp+0x28 (the 0x66 force command)
    let setup = [0x4c, 0x89, 0xf1, 0x48, 0x8d, 0x55, 0x28];
    let mut t = Trampoline::new();
    t.bytes(&[0x9c]); // pushfq
    t.bytes(&[0x48, 0x83, 0xec, 0x08]); // sub rsp, 8: keep the stack 16-byte aligned
    t.preserved_call(on_engine_commands as *const (), &setup, &[], ReturnType::None);
    t.bytes(&[0x48, 0x83, 0xc4, 0x08]); // add rsp, 8
    t.bytes(&[0x9d]); // popfq
    t.bytes(&SITE_BYTES); // replay both stack stores
    t.absolute_jump(SITE + SITE_BYTES.len());

    let mut session = PatchSession::new();
    session.detour_trampoline(SITE, SITE_BYTES.len(), t).map_err(|e| e.to_string())?;
    session.install_permanently().map_err(|e| e.to_string())?;
    INSTALLED.store(true, Ordering::Relaxed);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_boosts_are_spaced() {
        let none = (f64::NEG_INFINITY, f64::NEG_INFINITY);
        let first = sharp_times(none, 10.0, 0.5, 1.0).unwrap();
        assert_eq!(first, (10.5, 11.5));
        assert!(sharp_times(first, 10.2, 0.5, 1.0).is_none() && sharp_times(first, 11.4, 0.5, 1.0).is_none());
        assert_eq!(sharp_times(first, 11.5, 0.5, 1.0), Some((12.0, 13.0)));
        // the clock restarts with a new battle
        assert!(sharp_times((300.5, 301.5), 5.0, 0.5, 1.0).is_some());
    }

    #[test]
    fn last_moment_boost_heats_less_than_a_long_one() {
        let heat = |strength: f32, seconds: f32| 70.0 * strength * strength * seconds;
        assert!(heat(SHARP_MAX_STRENGTH, LAST_MOMENT_BOOST as f32) < heat(BOOST_MAX_STRENGTH, 1.0));
        // ... and moves the ship further by the time a missile passes, 1.2 s later (full thrust = 1)
        let moved = |strength: f32, seconds: f32| (strength - 1.0) * seconds * (1.2 - seconds / 2.0);
        assert!(moved(SHARP_MAX_STRENGTH, LAST_MOMENT_BOOST as f32) > moved(BOOST_MAX_STRENGTH, 1.0));
    }

    #[test]
    fn no_more_than_full_thrust_outside_dodges() {
        assert_eq!(easy_strength(1.9), 1.0);
        assert_eq!(easy_strength(0.4), 0.4);
        // a dodge's full power lifts the cap, then expires
        let ship = 0x7_7777_0000;
        assert!(!dodging(ship, 10.0));
        full_power(ship, 10.0, 0.2);
        assert!(dodging(ship, 10.1) && !dodging(ship, 10.3));
    }
}
