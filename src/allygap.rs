//! v1.38.27 (Stereosourcil, 26/12: "tu peux faire de même pour le second, sans toucher à hf_ally?", then "oui" to this
//! change, made in memory only): the time between two allies coming into the battle. hf_ally's battle.rs brings at most one
//! ship per 3 game seconds (`last != 0.0 && now - last < 3.0`) and has no setting for it (ally_delay_seconds is only the
//! wait before the first one).
//!
//! The one exception to "hf_ally is not touched": the comparison loads its 3.0 with `movsd xmm0, [rip + disp32]`. The
//! disp32 is pointed at GAP here, in the loaded copy only; hf_ally's file, its 3.0 (used elsewhere) and its hooks stay as
//! they are. The place is found by its instructions, must be the only match and must load exactly 3.0, otherwise nothing
//! is written and hf_ally keeps its 3 s. Done from a thread a few seconds after start-up, when every mod is loaded and
//! long before a battle.

use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Module32FirstW, Module32NextW, MODULEENTRY32W, TH32CS_SNAPMODULE,
};
use windows_sys::Win32::System::Memory::{VirtualProtect, PAGE_EXECUTE_READWRITE};

/// hf_ally's own time between two allies (s).
const STOCK: f64 = 3.0;
/// ucomisd xmm1, xmm0; jne +2; jnp +1b; movsd xmm1, [rbp+0]; subsd xmm1, xmm0; movsd xmm0, [rip + ....]
const BEFORE: [u8; 21] = [
    0x66, 0x0f, 0x2e, 0xc1, 0x75, 0x02, 0x7b, 0x1b, 0xf2, 0x0f, 0x10, 0x4d, 0x00, 0xf2, 0x0f, 0x5c, 0xc8, 0xf2, 0x0f, 0x10, 0x05,
];
/// ucomisd xmm0, xmm1; ja
const AFTER: [u8; 6] = [0x66, 0x0f, 0x2e, 0xc1, 0x0f, 0x87];

/// The value hf_ally reads instead of its 3.0. Written once, before the code points at it.
static mut GAP: f64 = STOCK;

unsafe fn read<T: Copy>(address: usize) -> T {
    (address as *const T).read_unaligned()
}

/// Base and size of the loaded hf_ally DLL (its name carries a version).
unsafe fn hf_ally() -> Option<(usize, usize)> {
    let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPMODULE, 0);
    if snapshot == INVALID_HANDLE_VALUE {
        return None;
    }
    let mut entry: MODULEENTRY32W = std::mem::zeroed();
    entry.dwSize = std::mem::size_of::<MODULEENTRY32W>() as u32;
    let mut found = None;
    let mut more = Module32FirstW(snapshot, &mut entry) != 0;
    while more && found.is_none() {
        let len = entry.szModule.iter().position(|&c| c == 0).unwrap_or(entry.szModule.len());
        if String::from_utf16_lossy(&entry.szModule[..len]).to_ascii_lowercase().starts_with("hf_ally") {
            found = Some((entry.modBaseAddr as usize, entry.modBaseSize as usize));
        }
        more = Module32NextW(snapshot, &mut entry) != 0;
    }
    CloseHandle(snapshot);
    found
}

/// Address range of the module's .text section.
unsafe fn text(base: usize, size: usize) -> Option<(usize, usize)> {
    let pe = base + read::<u32>(base + 0x3c) as usize;
    if pe + 0x108 > base + size || read::<u32>(pe) != 0x4550 {
        return None;
    }
    let sections = pe + 24 + read::<u16>(pe + 20) as usize;
    (0..read::<u16>(pe + 6) as usize).map(|i| sections + i * 40).find(|&s| read::<[u8; 8]>(s) == *b".text\0\0\0").and_then(|s| {
        let (len, start) = (read::<u32>(s + 8) as usize, base + read::<u32>(s + 12) as usize);
        (start + len <= base + size).then_some((start, len))
    })
}

/// Address of the disp32 in `code` (loaded at `start`), if the place is there exactly once.
fn find(code: &[u8]) -> Result<usize, String> {
    let whole = BEFORE.len() + 4 + AFTER.len();
    let hits: Vec<usize> = code
        .windows(whole)
        .enumerate()
        .filter(|(_, w)| w[..BEFORE.len()] == BEFORE && w[BEFORE.len() + 4..] == AFTER)
        .map(|(i, _)| i + BEFORE.len())
        .collect();
    match hits[..] {
        [one] => Ok(one),
        _ => Err(format!("{} matches of the expected code (another hf_ally version?)", hits.len())),
    }
}

unsafe fn apply(gap: f64) -> Result<(), String> {
    let (base, size) = hf_ally().ok_or("hf_ally is not loaded")?;
    let (start, len) = text(base, size).ok_or("hf_ally's code section was not found")?;
    let place = start + find(std::slice::from_raw_parts(start as *const u8, len))?;
    let constant = (place + 4).wrapping_add_signed(read::<i32>(place) as isize);
    if constant < base || constant + 8 > base + size || read::<f64>(constant) != STOCK {
        return Err("the expected 3.0 is not there (another hf_ally version?)".into());
    }
    let slot = std::ptr::addr_of_mut!(GAP);
    slot.write_volatile(gap);
    let disp = i32::try_from(slot as i64 - (place as i64 + 4)).map_err(|_| "hf_ally is loaded too far away".to_string())?;
    let mut old = 0;
    if VirtualProtect(place as *const _, 4, PAGE_EXECUTE_READWRITE, &mut old) == 0 {
        return Err("its code could not be made writable".into());
    }
    (place as *mut i32).write_unaligned(disp);
    VirtualProtect(place as *const _, 4, old, &mut old);
    Ok(())
}

/// `gap` seconds between two allies; 3 or more (or not a number) leaves hf_ally alone.
pub fn install(gap: f32) {
    let gap = f64::from(gap);
    if !(gap < STOCK) {
        log::info!("hf_elite_pilots: ALLYGAP off, hf_ally's 3 s between two allies kept (ally_gap_seconds)");
        return;
    }
    let gap = gap.max(0.0);
    let _ = std::thread::Builder::new().name("hf_elite_pilots_ally_gap".into()).spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(3));
        match unsafe { apply(gap) } {
            Ok(()) => log::info!("hf_elite_pilots: ALLYGAP {gap:.2} s between two allies instead of hf_ally's 3 s (in memory only, ally_gap_seconds)"),
            Err(error) => log::warn!("hf_elite_pilots: ALLYGAP not applied, hf_ally keeps its 3 s between two allies: {error}"),
        }
    });
}
