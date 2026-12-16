//! v1.5 (RELOAD): how full an enemy's magazines are while it refills them.
//!
//! In the logs (7 logs), an enemy that paused 6 s or more came back with a full salvo (16 shells in the median, 6 after
//! a short pause), and the allies had closed in during the pause (902 to 619 units in the median; by more than 150
//! units 59 % of the time: an enemy with empty magazines counted as no threat). The first shell of that salvo hit
//! 33 % of the time within 500 units, 21 % at 500-800, 13 % beyond.
//!
//! A gun (part) holds its rounds at +0x860 and loads them one at a time (+0x864: time left before the next one). The
//! magazine size is the most rounds seen in that gun (magazines start full). The share filled is what the keep-away
//! of lib.rs (RELOAD) looks at: nearly full or full means a salvo can come.
use std::collections::HashMap;
use std::sync::Mutex;

use super::*;

/// Per gun: the most rounds seen loaded (its magazine size, as far as seen).
static CAPACITY: Mutex<Option<HashMap<usize, f32>>> = Mutex::new(None);

/// (share of its magazines filled, a gun loading now) for an enemy ship with magazine guns; None without any.
pub unsafe fn magazine(ship: usize) -> Option<(f32, bool)> {
    let Ok(mut g) = CAPACITY.try_lock() else { return None };
    let caps = g.get_or_insert_with(HashMap::new);
    if caps.len() > 2048 {
        caps.clear();
    }
    let (mut loaded_sum, mut cap_sum, mut refilling) = (0.0f32, 0.0f32, false);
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
            if !loaded.is_finite() || loaded < 0.0 || loaded > 1000.0 {
                continue;
            }
            let cap = caps.entry(gun).or_insert(0.0);
            *cap = cap.max(loaded);
            if *cap < 1.0 {
                continue; // no magazine seen yet
            }
            loaded_sum += loaded;
            cap_sum += *cap;
            if loaded < *cap && read::<f32>(gun + OFF_GUN_LOAD_TIMER) > 0.0 {
                refilling = true;
            }
        }
    }
    (cap_sum >= 1.0).then(|| ((loaded_sum / cap_sum).clamp(0.0, 1.0), refilling))
}
