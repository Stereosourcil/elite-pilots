//! Leave the battle on critical damage (v0.23).
//!
//! Below `leave_battle_health` of its parts, an allied AI ship is ordered out the way hf_ally's F8 key and fuel
//! retreat do it: the strike/retreat role (`+0xd70 = 2`) and the "flying out" driver state (`+0xbdc = 2`). The
//! game's AI then flies it to the arena edge and the battle manager extracts it; hf_ally counts a ship that was in
//! state 2 when it left the roster as retreated, not destroyed.
//!
//! v1.27.0 (Stereosourcil, 15/12: "ajoute une règle de retreat, si l'allié n'a plus de caisse de munition"): an allied
//! AI ship that had ammo boxes (parts whose OID starts with "MDL_AMMO": the game's MDL_AMMO and MDL_AMMO_02, the
//! modules behind the creature's m_tele_ammobox_total +0x165c, found in Creature_RegisterProperties 0x140075b00) and
//! has none left (a destroyed part leaves the part list Creature +0x1330, the same list the health fraction counts)
//! is ordered out too. Switch `leave_without_ammo_boxes`. A ship built without any box is never concerned.
//!
//! The game never resets the role, so the previous one is remembered here (in a list of its own: hf_ally's list
//! is hf_ally's) and put back on the planning screen, where the ship is known to be a live fleet ship again.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Mutex;

const OFF_ORDER_ROLE: usize = 0xd70; // i32: 2 = bombing / strike-retreat
const OFF_DRIVER_STATE: usize = 0xbdc; // i32: 1 = fighting, 2 = flying out, 6 / 7 = dead or gone
const OFF_ON_FIRE: usize = 0x1658; // u8: the ship is burning (DrawBattleShipPanel shows ON FIRE)
const OFF_FSS_LEFT: usize = 0x16ac; // f32: fire suppression left ("m_tele_fss_capacity"; the panel warns at 0)
const ROLE_OUT: i32 = 2;
const STATE_OUT: i32 = 2;

static THRESHOLD: AtomicU32 = AtomicU32::new(0); // f32 bits, fraction of parts; 0 = off
static ON_FIRE: AtomicBool = AtomicBool::new(true); // leave when burning with no fire suppression left
/// v1.27.0: leave when every ammo box is gone.
static NO_AMMO_BOX: AtomicBool = AtomicBool::new(true);
/// Per ship: (last counted, most boxes seen, boxes now). An entry not refreshed for BOX_FORGET seconds is a ship of an
/// earlier battle (the address may be reused) and starts over.
static BOXES: Mutex<Option<HashMap<usize, (f64, u32, u32)>>> = Mutex::new(None);
const BOX_RECOUNT: f64 = 1.0;
const BOX_FORGET: f64 = 5.0;
const OFF_PARTS: usize = 0x1330; // CVec<Link> of the ship's parts (link stride 0x18, part at +8)
const LINK_STRIDE: usize = 0x18;
const LINK_TARGET: usize = 0x8;
const MAX_PARTS: usize = 4096;
const OFF_OID: usize = 0x190; // part OID, an MSVC std::string (inline up to 15 bytes, else a pointer; length +0x10)
const OFF_CLOCK: usize = 0x1_43a1_19c0; // game clock (f64 s)
const BOX_PREFIX: &[u8] = b"MDL_AMMO";
/// Ships this module ordered out: (ship, role before). Kept until the role is put back.
static LEFT: Mutex<Vec<(usize, i32)>> = Mutex::new(Vec::new());

unsafe fn read<T: Copy>(address: usize) -> T {
    (address as *const T).read_unaligned()
}

pub fn configure_ammo_boxes(on: bool) {
    NO_AMMO_BOX.store(on, Ordering::Relaxed);
    log::info!("hf_elite_pilots: allied AI ships leave the battle when they have no ammo box left: {on}");
}

fn plausible(p: usize) -> bool {
    (0x10000..0x7fff_ffff_ffff).contains(&p)
}

/// True when the part's OID starts with "MDL_AMMO".
unsafe fn is_ammo_box(part: usize) -> bool {
    let s = part + OFF_OID;
    let len = read::<u64>(s + 0x10) as usize;
    let cap = read::<u64>(s + 0x18) as usize;
    if len < BOX_PREFIX.len() || len > 64 {
        return false;
    }
    let data = if cap > 15 { read::<usize>(s) } else { s };
    if !plausible(data) {
        return false;
    }
    BOX_PREFIX.iter().enumerate().all(|(i, &b)| read::<u8>(data + i) == b)
}

unsafe fn count_boxes(ship: usize) -> Option<u32> {
    let (begin, end) = (read::<usize>(ship + OFF_PARTS), read::<usize>(ship + OFF_PARTS + 8));
    if !plausible(begin) || end < begin || (end - begin) % LINK_STRIDE != 0 || (end - begin) / LINK_STRIDE > MAX_PARTS {
        return None;
    }
    let mut n = 0;
    for link in (begin..end).step_by(LINK_STRIDE) {
        let part = read::<usize>(link + LINK_TARGET);
        if plausible(part) && is_ammo_box(part) {
            n += 1;
        }
    }
    Some(n)
}

/// (most boxes seen, boxes now) for `ship`, counted again every BOX_RECOUNT seconds.
unsafe fn boxes(ship: usize) -> Option<(u32, u32)> {
    let now = read::<f64>(OFF_CLOCK);
    if !now.is_finite() {
        return None;
    }
    let Ok(mut g) = BOXES.try_lock() else { return None };
    let m = g.get_or_insert_with(HashMap::new);
    if m.len() > 64 {
        m.retain(|_, e| now >= e.0 && now - e.0 < BOX_FORGET);
    }
    let old = m.get(&ship).copied().filter(|e| now >= e.0 && now - e.0 < BOX_FORGET);
    if let Some(e) = old {
        if now - e.0 < BOX_RECOUNT {
            return Some((e.1, e.2));
        }
    }
    let n = count_boxes(ship)?;
    let max = old.map_or(n, |e| e.1.max(n));
    m.insert(ship, (now, max, n));
    Some((max, n))
}

pub fn configure(threshold: f32, on_fire: bool) {
    let t = if threshold.is_finite() { threshold.clamp(0.0, 0.95) } else { 0.7 };
    THRESHOLD.store(t.to_bits(), Ordering::Relaxed);
    ON_FIRE.store(on_fire, Ordering::Relaxed);
    log::info!("hf_elite_pilots: allied AI ships leave the battle when on fire with no fire suppression left: {on_fire}");
    if t > 0.0 {
        log::info!("hf_elite_pilots: allied AI ships leave the battle below {:.0}% of their parts", t * 100.0);
    } else {
        log::info!("hf_elite_pilots: leaving the battle on damage is off");
    }
}

/// Whether `ship` was ordered out by this module and is still flying out.
pub unsafe fn leaving(ship: usize) -> bool {
    let listed = LEFT.lock().map(|l| l.iter().any(|e| e.0 == ship)).unwrap_or(false);
    listed && read::<i32>(ship + OFF_ORDER_ROLE) == ROLE_OUT && read::<i32>(ship + OFF_DRIVER_STATE) == STATE_OUT
}

/// Whether the ship is burning, and how much fire suppression it has left.
pub unsafe fn fire(ship: usize) -> (bool, f32) {
    (read::<u8>(ship + OFF_ON_FIRE) != 0, read::<f32>(ship + OFF_FSS_LEFT))
}

/// Orders an allied AI ship (already checked by the caller) out when its part fraction `hp` is below the
/// threshold, or when it burns with no fire suppression left. Once per ship. Returns whether it was ordered
/// out now.
pub unsafe fn maybe_order(ship: usize, hp: f32) -> bool {
    let t = f32::from_bits(THRESHOLD.load(Ordering::Relaxed));
    let (burning, fss) = fire(ship);
    let damaged = t > 0.0 && hp < t;
    let doomed = ON_FIRE.load(Ordering::Relaxed) && burning && fss.is_finite() && fss <= 0.0;
    // v1.27.0: had ammo boxes, none left
    let dry = NO_AMMO_BOX.load(Ordering::Relaxed) && boxes(ship).is_some_and(|(max, n)| max > 0 && n == 0);
    if !damaged && !doomed && !dry {
        return false;
    }
    let why = if dry {
        format!("no ammo box left ({:.0}% of its parts)", hp * 100.0)
    } else if doomed {
        format!("on fire with no fire suppression left ({:.0}% of its parts)", hp * 100.0)
    } else {
        format!("{:.0}% of its parts left (< {:.0}%)", hp * 100.0, t * 100.0)
    };
    order_out(ship, &why)
}

/// Orders `ship` (an allied AI ship) out of the battle for the reason `why`, once. Split out of maybe_order in
/// v1.38.25 for bombers.rs, same order.
pub unsafe fn order_out(ship: usize, why: &str) -> bool {
    let state = read::<i32>(ship + OFF_DRIVER_STATE);
    if state != 1 {
        return false; // not plainly fighting (already flying out, dead, or something else)
    }
    let Ok(mut left) = LEFT.lock() else { return false };
    let role = read::<i32>(ship + OFF_ORDER_ROLE);
    if let Some(i) = left.iter().position(|e| e.0 == ship) {
        if role == ROLE_OUT {
            return false; // already ordered out
        }
        left.remove(i); // a stale entry (ship destroyed, address reused by a new one)
    }
    left.push((ship, role));
    (ship as *mut i32).byte_add(OFF_ORDER_ROLE).write_unaligned(ROLE_OUT);
    (ship as *mut i32).byte_add(OFF_DRIVER_STATE).write_unaligned(STATE_OUT);
    log::info!("hf_elite_pilots: LEAVING {ship:#x}: {why}, ordered out of the battle (role {role} -> {ROLE_OUT})");
    true
}

/// Planning screen: `ship` is a live fleet ship on a card. Puts back the role it had before this module ordered
/// it out, unless something else changed the role since.
pub unsafe fn restore(ship: usize) {
    let Ok(mut left) = LEFT.lock() else { return };
    let Some(i) = left.iter().position(|e| e.0 == ship) else { return };
    let (_, previous) = left.remove(i);
    let now = read::<i32>(ship + OFF_ORDER_ROLE);
    if now == ROLE_OUT {
        (ship as *mut i32).byte_add(OFF_ORDER_ROLE).write_unaligned(previous);
        log::info!("hf_elite_pilots: {ship:#x} back in the fleet, role {now} -> {previous}");
    } else {
        log::info!("hf_elite_pilots: {ship:#x} back in the fleet, role is {now} now, left alone");
    }
}
