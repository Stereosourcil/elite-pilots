//! v1.38.27 (Stereosourcil, 26/12: "tu peux faire de même pour le second, sans toucher à hf_ally?", then "oui" to this
//! change, made in memory only): the time between two allies coming into the battle. hf_ally's battle.rs brings at most one
//! ship per 3 game seconds (`last != 0.0 && now - last < 3.0`) and has no setting for it (ally_delay_seconds is only the
//! wait before the first one).
//!
//! The one exception to "hf_ally is not touched": the comparison loads its 3.0 with `movsd xmm0, [rip + disp32]`. The
//! disp32 is pointed at a value of ours here, in the loaded copy only; hf_ally's file, its 3.0 (used elsewhere) and its hooks stay as
//! they are. The place is found by its instructions, must be the only match and must load exactly 3.0, otherwise nothing
//! is written and hf_ally keeps its 3 s. Done from a thread a few seconds after start-up, when every mod is loaded and
//! long before a battle.
//!
//! v1.38.46: a disp32 reaches 2 GB. The value used to be a static of this DLL, and in about a third of the starts Windows
//! had loaded the two DLLs further apart ("hf_ally is loaded too far away", every series of the 27/12 test loop). It now
//! has its own small page, reserved next to hf_ally.

use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Module32FirstW, Module32NextW, MODULEENTRY32W, TH32CS_SNAPMODULE,
};
use windows_sys::Win32::System::Memory::{
    VirtualAlloc, VirtualFree, VirtualProtect, MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READWRITE, PAGE_READWRITE,
};

/// hf_ally's own time between two allies (s).
const STOCK: f64 = 3.0;
/// ucomisd xmm1, xmm0; jne +2; jnp +1b; movsd xmm1, [rbp+0]; subsd xmm1, xmm0; movsd xmm0, [rip + ....]
const BEFORE: [u8; 21] = [
    0x66, 0x0f, 0x2e, 0xc1, 0x75, 0x02, 0x7b, 0x1b, 0xf2, 0x0f, 0x10, 0x4d, 0x00, 0xf2, 0x0f, 0x5c, 0xc8, 0xf2, 0x0f, 0x10, 0x05,
];
/// ucomisd xmm0, xmm1; ja
const AFTER: [u8; 6] = [0x66, 0x0f, 0x2e, 0xc1, 0x0f, 0x87];

/// Windows reserves memory on 64 KB boundaries.
const GRAIN: usize = 0x1_0000;
/// How far from hf_ally a page is looked for: well inside the 2 GB a disp32 can reach.
const REACH: usize = 0x7000_0000;

/// Addresses to try for a page, nearest first, on both sides of the module [base, base + size).
fn places(base: usize, size: usize) -> impl Iterator<Item = usize> {
    let (below, above) = (base & !(GRAIN - 1), (base + size + GRAIN - 1) & !(GRAIN - 1));
    (1..REACH / GRAIN).flat_map(move |i| [below.checked_sub(i * GRAIN), above.checked_add((i - 1) * GRAIN)]).flatten().filter(|&a| a >= GRAIN)
}

/// A free page near the module. It holds the value hf_ally reads instead of its 3.0 and is never freed once in use.
unsafe fn page_near(base: usize, size: usize) -> Option<*mut f64> {
    places(base, size)
        .map(|at| VirtualAlloc(at as *const _, 4096, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) as *mut f64)
        .find(|page| !page.is_null())
}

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
    let slot = page_near(base, size).ok_or("no free memory near hf_ally")?;
    slot.write_volatile(gap); // written before the code points at it
    let mut old = 0;
    let disp = i32::try_from(slot as i64 - (place as i64 + 4));
    let writable = disp.is_ok() && VirtualProtect(place as *const _, 4, PAGE_EXECUTE_READWRITE, &mut old) != 0;
    let (Ok(disp), true) = (disp, writable) else {
        VirtualFree(slot as *mut _, 0, MEM_RELEASE);
        return Err("its code could not be made writable".into());
    };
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Every place tried is on a 64 KB boundary, outside the module and within reach of a disp32 from anywhere in it.
    #[test]
    fn places_are_in_reach() {
        for (base, size) in [(0x7ff8_1234_0000_usize, 0x23_4000_usize), (0x1_8000_0000, 0x10_0000), (0x40_0000, 0x5_0000)] {
            let mut n = 0;
            for at in places(base, size) {
                assert!(at % GRAIN == 0 && (at + GRAIN <= base || at >= base + size));
                assert!(i32::try_from(at as i64 - base as i64).is_ok() && i32::try_from(at as i64 - (base + size) as i64).is_ok());
                n += 1;
            }
            assert!(n > 1000);
        }
    }

    /// The page really is found next to a loaded module (this test program) and holds its value.
    #[test]
    fn page_is_found_near_a_module() {
        unsafe {
            let base = windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(std::ptr::null()) as usize;
            let page = page_near(base, 0x100_0000).expect("a free page");
            page.write_volatile(0.5);
            assert_eq!(page.read_volatile(), 0.5);
            assert!(i32::try_from(page as i64 - base as i64).is_ok());
            VirtualFree(page as *mut _, 0, MEM_RELEASE);
        }
    }
}
