//! Combat planning screen: one behaviour button per allied ship card (Standard / Artillerie), clicked like
//! hf_ally's plane-armament buttons.
//!
//! The GUI recipe (element creation, sprite painting, guarded reuse, card scan, card -> ship link) is adapted from
//! hf_ally's `precombat.rs` (MIT License, Copyright (c) 2026 mxtrnhf). hf_ally owns the ClickFunc entry
//! (0x14012f120), the SomethingInputTask entry (0x14018dbf0), the pre-combat builder seams and the render seam, so
//! this module uses two *other* sites:
//! * the CALL to SomethingInputTask in FrameFunc (0x1401a8ec2): per-frame tick on the game thread;
//! * GUI::_HandleClick just before it calls ClickFunc (0x14012d15f): our buttons' clicks are handled and swallowed
//!   there, every other click goes on to ClickFunc (and to hf_ally's entry hook) unchanged. v1.38.49: the call itself
//!   (0x14012d168) is left alone, hf_shipworks_extended replaces it without looking at its bytes; hf_coop hooks
//!   0x14012d157 and resumes at our site.

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Mutex;

use patchy::{PatchSession, ReturnType, Trampoline};

use crate::{next_profile, profile_name, profile_of, set_profile, sheet, ALL};

// ---- Native addresses (Steam 1.163) ----
const GUI_ROOT: usize = 0x1_47fc_6f88;
/// `GUI_ELEMENTS`: std::list sentinel pointer; node +0 next, +0x10 the GUI object.
const GUI_LIST: usize = 0x1_43a1_3ac8;
const GUI_COUNT: usize = 0x1_43a1_3ad0;

const GUI_NEW: usize = 0x1_4033_4094; // operator new(size)
const GUI_NEW_PROLOGUE: [u8; 9] = [0x40, 0x53, 0x48, 0x83, 0xec, 0x20, 0x48, 0x8b, 0xd9];
const GUI_CTOR: usize = 0x1_4012_a910; // GUI_2(mem, 0)
const GUI_CTOR_PROLOGUE: [u8; 10] = [0x48, 0x89, 0x5c, 0x24, 0x10, 0x48, 0x89, 0x4c, 0x24, 0x08];
const GUI_SETPOS: usize = 0x1_4005_20b0; // setXposYpos(obj, Vec2*)
const GUI_SETPOS_PROLOGUE: [u8; 10] = [0x48, 0x89, 0x5c, 0x24, 0x10, 0x57, 0x48, 0x81, 0xec, 0xb0];
const GUI_SETBG: usize = 0x1_4001_be50; // SetBackground_(gui, idx, sprite, f32, u8, i32)
const GUI_SETBG_PROLOGUE: [u8; 10] = [0x48, 0x89, 0x5c, 0x24, 0x08, 0x48, 0x89, 0x6c, 0x24, 0x10];
const SET_SPRITE_NAME: usize = 0x1_402e_2030; // setBodyOwnerString(sprite, name, asFileName)
const SET_SPRITE_NAME_PROLOGUE: [u8; 20] = [
    0x48, 0x89, 0x5c, 0x24, 0x08, 0x48, 0x89, 0x6c, 0x24, 0x10, 0x48, 0x89, 0x74, 0x24, 0x18, 0x48, 0x89, 0x7c, 0x24,
    0x20,
];
const OBJECT_ARRAY_DELETE_ALL: usize = 0x1_4004_bb10;
const OBJECT_ARRAY_DELETE_ALL_PROLOGUE: [u8; 11] = [0x48, 0x89, 0x5c, 0x24, 0x10, 0x56, 0x48, 0x83, 0xec, 0x20, 0x48];
const GUI_RESET: usize = 0x1_4015_cc30;
const GUI_RESET_PROLOGUE: [u8; 9] = [0x40, 0x53, 0x48, 0x83, 0xec, 0x20, 0x48, 0x8b, 0xd9];
/// GetPropertyLinkedObject: card property link -> ship creature (the same object that flies in the battle).
const LINKED_OBJECT: usize = 0x1_4021_b070;
const LINKED_OBJECT_PROLOGUE: [u8; 5] = [0x48, 0x85, 0xc9, 0x74, 0x20];

/// Constants PRECOMBAT_OK's initializer (vtable +0x2c0) is called with.
const INIT_F2: usize = 0x1_4807_5ce8;
const INIT_F3: usize = 0x1_4807_5cec;
const INIT_SCALE: usize = 0x1_4035_4698;
const INIT_DIM_A: usize = 0x1_43a1_58fc;
const INIT_DIM_B: usize = 0x1_43a1_3e5c;
const INIT_STR: [usize; 5] = [0x1_4035_2962, 0x1_4035_3b70, 0x1_4035_3b60, 0x1_4035_3b50, 0x1_4035_3628];
const INIT_ONE: usize = 0x1_4035_24d8; // f32 1.0
const BG_MINUS_ONE: usize = 0x1_4035_24ec; // f32 -1.0

/// FrameFunc: `call SomethingInputTask`.
const FRAME_SITE: usize = 0x1_401a_8ec2;
const FRAME_SITE_BYTES: [u8; 5] = [0xe8, 0x29, 0x4d, 0xfe, 0xff];
const INPUT_TASK: usize = 0x1_4018_dbf0;
/// GUI::_HandleClick, the ClickFunc arguments: `mov r8d, esi` (button); `mov rdx, rbx` (gui); `mov rcx, rdi`. xmm3 is
/// already loaded. No jump of the function lands inside.
const CLICK_SITE: usize = 0x1_4012_d15f;
const CLICK_SITE_BYTES: [u8; 9] = [0x44, 0x8b, 0xc6, 0x48, 0x8b, 0xd3, 0x48, 0x8b, 0xcf];
/// `mov al, 1` right after the ClickFunc call: the click is done.
const CLICK_DONE: usize = 0x1_4012_d16d;
const CLICK_DONE_BYTES: [u8; 2] = [0xb0, 0x01];

// ---- Object offsets ----
const OFF_ACTIVE: usize = 0x48; // Node::state: 0 hidden, 2 shown, 1 removed/dying
const OFF_MASTER: usize = 0x88; // Node::master link target
const OFF_POS_X: usize = 0x128;
const OFF_SIZE_W: usize = 0x218;
const OFF_SIZE_H: usize = 0x21c;
const OFF_SPRITES: usize = 0x8c0; // Body::sprites (begin, end, capacity)
const OFF_NAME: usize = 0xa40; // Gui::identifier
const OFF_REGISTRY: usize = 0xba8;
const OFF_LINK: usize = 0xbc0; // Gui::gui_l1 target: the card's ship property
const GUI_SIZE: usize = 0xe70;
const SPRITE_MEDIA: usize = 0x78;
/// v1.28.4: Sprite::animationFileName (std::string, length +0x10) and the "animation created here" flag. With a file
/// name set (setBodyOwnerString's asFileName = 1), SpriteLoad (0x1402dfef0) skips the media lookup by name and loads
/// the file as a texture through HGE (vtable +0x310), one frame of the texture's own size, centred.
const SPRITE_FILE_LEN: usize = 0xc0;
const SPRITE_CREATED: usize = 0xd0;

// ---- Layout (same grid as hf_ally's ALLY buttons; ours sits one row under the ALLY button) ----
const GRID_X0: f32 = -790.0;
const GRID_STEP: f32 = 190.0;
const GRID_Y: f32 = -275.0;
const BUTTON_DX: f32 = 70.0;
const BUTTON_SIZE: f32 = 64.0;
const BUTTON_MIN_SIZE: f32 = 40.0;
const NUMBER_WIDTH: f32 = 44.0;
const ROW_GAP: f32 = 3.0;
const CLICK_DEBOUNCE_MS: u64 = 120;
const NAME_LIMIT: usize = 48;

/// Button names, one per card slot 2..=9 (slot 1 is the flagship the player flies). NUL-terminated.
const BUTTON_NAMES: [&[u8]; 8] = [
    b"BEHAVIOR_2\0",
    b"BEHAVIOR_3\0",
    b"BEHAVIOR_4\0",
    b"BEHAVIOR_5\0",
    b"BEHAVIOR_6\0",
    b"BEHAVIOR_7\0",
    b"BEHAVIOR_8\0",
    b"BEHAVIOR_9\0",
];
static BUTTONS: [AtomicUsize; 8] = [const { AtomicUsize::new(0) }; 8];
/// The ship each button was last placed for (the click changes that ship's profile).
static BUTTON_SHIPS: [AtomicUsize; 8] = [const { AtomicUsize::new(0) }; 8];
/// What each button shows now: (ship, profile + 1); 0 = must be (re)painted.
static PAINTED: [AtomicU64; 8] = [const { AtomicU64::new(0) }; 8];
static LAST_CLICK_MS: [AtomicU64; 8] = [const { AtomicU64::new(0) }; 8];

struct Settings {
    /// The button picture of each profile, by profile id (`crate::ALL` order): the game sprite, and optionally a
    /// picture file (relative to the game folder, v1.28.4 Artillerie, v1.36.0 Standard) loaded over it.
    pictures: Vec<(Vec<u8>, Option<Vec<u8>>)>,
    offset: (f32, f32),
}

/// What a button shows: a game sprite name, and optionally a picture file loaded on that sprite.
struct Picture {
    name: Vec<u8>,
    file: Option<Vec<u8>>,
    /// Index in FILE_BROKEN of this file (the profile id).
    slot: usize,
}

/// Set when a picture file failed to load once: the named sprite is used from then on (by profile id).
static FILE_BROKEN: [AtomicBool; ALL.len()] = [const { AtomicBool::new(false) }; ALL.len()];
static SETTINGS: Mutex<Option<Settings>> = Mutex::new(None);

/// NUL-terminated printable ASCII for the native sprite setter.
fn sprite_name(text: &str) -> Vec<u8> {
    text.bytes().filter(|b| (0x21..0x7f).contains(b)).chain([0]).collect()
}

/// A picture file for one button, if it exists (the game resolves a relative file name from its own folder).
fn picture_file(file: &str, button: &str, sprite: &str) -> Option<Vec<u8>> {
    let file = file.trim();
    if file.is_empty() {
        return None;
    }
    let found = std::env::current_exe().ok().and_then(|exe| exe.parent().map(|dir| dir.join(file))).is_some_and(|p| p.is_file());
    if found {
        log::info!("hf_elite_pilots: {button} button picture: {file}");
        Some(sprite_name(file))
    } else {
        log::warn!("hf_elite_pilots: button picture {file} not found, the {button} button keeps {sprite}");
        None
    }
}

/// `pictures`: (sprite, picture file) of each profile, by profile id.
pub fn configure(pictures: &[(&str, &str)], offset_x: f32, offset_y: f32) {
    let pictures = pictures
        .iter()
        .enumerate()
        .map(|(id, &(sprite, file))| (sprite_name(sprite), picture_file(file, sheet(id as u32).button, sprite)))
        .collect();
    if let Ok(mut settings) = SETTINGS.lock() {
        *settings = Some(Settings {
            pictures,
            offset: (
                if offset_x.is_finite() { offset_x } else { 0.0 },
                if offset_y.is_finite() { offset_y } else { 0.0 },
            ),
        });
    }
}

fn sprite_for(profile: u32) -> Picture {
    let slot = profile as usize;
    if let Ok(guard) = SETTINGS.lock() {
        if let Some((name, file)) = guard.as_ref().and_then(|settings| settings.pictures.get(slot)) {
            let file = file.clone().filter(|_| !FILE_BROKEN.get(slot).is_some_and(|b| b.load(Ordering::Relaxed)));
            return Picture { name: name.clone(), file, slot };
        }
    }
    Picture { name: sheet(profile).fallback_sprite.to_vec(), file: None, slot }
}

fn offset() -> (f32, f32) {
    match SETTINGS.lock() {
        Ok(guard) => match &*guard {
            Some(settings) => settings.offset,
            None => (0.0, 0.0),
        },
        Err(_) => (0.0, 0.0),
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

// ---- Memory helpers ----
unsafe fn read<T: Copy>(address: usize) -> T {
    (address as *const T).read_unaligned()
}

fn plausible(p: usize) -> bool {
    p >= 0x10000 && p < 0x7fff_ffff_0000 && p % 8 == 0
}

/// Whether the printable name at `address` equals `expected` (without its NUL).
unsafe fn name_is(address: usize, expected: &[u8]) -> bool {
    let expected = expected.strip_suffix(&[0]).unwrap_or(expected);
    if expected.len() >= NAME_LIMIT {
        return false;
    }
    expected.iter().enumerate().all(|(i, &b)| read::<u8>(address + i) == b)
        && !(0x20..0x7f).contains(&read::<u8>(address + expected.len()))
}

/// Our button slot (2..=9) from a GUI element's name.
unsafe fn button_slot(gui: usize) -> Option<usize> {
    (2..=9usize).find(|&slot| name_is(gui + OFF_NAME, BUTTON_NAMES[slot - 2]))
}

// ---- Native calls ----
type NewFn = unsafe extern "C" fn(usize) -> *mut u8;
type CtorFn = unsafe extern "C" fn(*mut u8, i32) -> *mut u8;
type GuiInitFn = unsafe extern "C" fn(
    *mut u8,
    *const u8,
    f32,
    f32,
    f32,
    f32,
    *const u8,
    *const u8,
    *const u8,
    *const u8,
    *const u8,
    f32,
);
type NodeAddFn = unsafe extern "C" fn(*mut u8, *mut u8, usize, usize);
type SetBgFn = unsafe extern "C" fn(*mut u8, i32, *const u8, f32, u8, i32) -> *mut u8;
type SetSpriteNameFn = unsafe extern "C" fn(*mut u8, *const u8, u8);
type ClearSpritesFn = unsafe extern "C" fn(*mut u8);
type ResetFn = unsafe extern "C" fn(*mut u8);
type SetPosFn = unsafe extern "C" fn(*mut u8, *const f32);
type LinkedObjectFn = unsafe extern "win64" fn(usize) -> usize;

// ---- GUI list ----
struct GuiScan {
    elements: Vec<usize>,
    /// False when the walk stopped before the sentinel: nothing may be hidden or created from it.
    complete: bool,
}

unsafe fn scan_gui_list() -> GuiScan {
    let head: usize = read(GUI_LIST);
    let count: usize = read(GUI_COUNT);
    let limit = count.saturating_add(16).clamp(256, 4096);
    let mut elements = Vec::new();
    let mut complete = false;
    if plausible(head) {
        let mut node: usize = read(head);
        for _ in 0..limit {
            if node == head || !plausible(node) {
                break;
            }
            let element: usize = read(node + 0x10);
            if !plausible(element) {
                break;
            }
            elements.push(element);
            node = read(node);
        }
        complete = node == head;
    }
    GuiScan { elements, complete }
}

/// The player's ship cards (`PRECOMBAT_A`), left to right: (x, ship).
unsafe fn player_cards(elements: &[usize]) -> Vec<(f32, usize)> {
    let linked: LinkedObjectFn = std::mem::transmute(LINKED_OBJECT);
    let mut cards: Vec<(f32, usize)> = elements
        .iter()
        .filter(|&&e| read::<i32>(e + OFF_ACTIVE) != 0 && name_is(e + OFF_NAME, b"PRECOMBAT_A"))
        .map(|&e| {
            let link: usize = read(e + OFF_LINK);
            let ship = if plausible(link) && ((link >> 47) == 0 || (link >> 47) == 0x1ffff) { linked(link) } else { 0 };
            (read::<f32>(e + OFF_POS_X), if plausible(ship) { ship } else { 0 })
        })
        .collect();
    cards.sort_by(|a, b| a.0.total_cmp(&b.0));
    // cards that all report one spot are not laid out yet: use the grid hf_ally reads off the screenshots
    if cards.len() > 1 && cards.iter().all(|c| (c.0 - cards[0].0).abs() < 1.0) {
        for (i, card) in cards.iter_mut().enumerate() {
            card.0 = GRID_X0 + GRID_STEP * i as f32;
        }
    }
    cards
}

/// x offset and size of the button of card `index` (0-based), from the gap to the next card (hf_ally's rule).
fn geometry(cards: &[(f32, usize)], index: usize) -> (f32, f32) {
    let gap = cards.get(index + 1).map(|next| next.0 - cards[index].0);
    let dx = gap.map_or(BUTTON_DX, |gap| BUTTON_DX.min(gap * 0.5));
    let size = gap.map_or(BUTTON_SIZE, |gap| (gap - NUMBER_WIDTH).clamp(BUTTON_MIN_SIZE, BUTTON_SIZE));
    (dx, size)
}

// ---- Our elements ----
unsafe fn set_active(gui: usize, active: bool) {
    (gui as *mut i32).byte_add(OFF_ACTIVE).write_unaligned(if active { 2 } else { 0 });
}

/// A listed element that is ours, registered, a child of the root and not dying (hf_ally's reuse rule).
unsafe fn reusable(gui: usize, name: &[u8]) -> bool {
    if !plausible(gui) || !name_is(gui + OFF_NAME, name) || !matches!(read::<i32>(gui + OFF_ACTIVE), 0 | 2) {
        return false;
    }
    let root: usize = read(GUI_ROOT);
    read::<usize>(gui + OFF_REGISTRY) != 0 && plausible(root) && read::<usize>(gui + OFF_MASTER) == root
}

unsafe fn make_gui(name: &[u8]) -> *mut u8 {
    let root: usize = read(GUI_ROOT);
    if !plausible(root) {
        return std::ptr::null_mut();
    }
    let new: NewFn = std::mem::transmute(GUI_NEW);
    let ctor: CtorFn = std::mem::transmute(GUI_CTOR);
    let mem = new(GUI_SIZE);
    if mem.is_null() {
        return mem;
    }
    let gui = ctor(mem, 0);
    if gui.is_null() {
        return gui;
    }
    let vtable: usize = read(gui as usize);
    let init: GuiInitFn = std::mem::transmute(read::<usize>(vtable + 0x2c0));
    let scale = read::<f32>(INIT_SCALE);
    let s = INIT_STR.map(|a| a as *const u8);
    init(
        gui,
        name.as_ptr(),
        read::<f32>(INIT_F2),
        read::<f32>(INIT_F3),
        read::<i32>(INIT_DIM_A) as f32 * scale,
        read::<i32>(INIT_DIM_B) as f32 * scale,
        s[0],
        s[1],
        s[2],
        s[3],
        s[4],
        read::<f32>(INIT_ONE),
    );
    let add: NodeAddFn = std::mem::transmute(read::<usize>(read::<usize>(root) + 0x50));
    add(root as *mut u8, gui, 0, 0);
    let reset: ResetFn = std::mem::transmute(GUI_RESET);
    reset(gui);
    gui
}

/// The button of `slot`: the kept one if the current complete list still holds it, else a listed one with our
/// name, else a new one. A cached pointer is never read before the list proves it is alive.
unsafe fn get_or_make(slot: usize, listed: &[usize]) -> Option<usize> {
    let name = BUTTON_NAMES[slot - 2];
    let kept_slot = &BUTTONS[slot - 2];
    let kept = kept_slot.load(Ordering::Relaxed);
    if kept != 0 && listed.contains(&kept) && reusable(kept, name) {
        return Some(kept);
    }
    PAINTED[slot - 2].store(0, Ordering::Relaxed);
    if let Some(&gui) = listed.iter().find(|&&gui| gui != kept && reusable(gui, name)) {
        kept_slot.store(gui, Ordering::Relaxed);
        return Some(gui);
    }
    kept_slot.store(0, Ordering::Relaxed);
    let gui = make_gui(name);
    if gui.is_null() {
        return None;
    }
    log::info!("hf_elite_pilots: button {slot} created");
    kept_slot.store(gui as usize, Ordering::Relaxed);
    Some(gui as usize)
}

unsafe fn sprite_bounds(gui: usize) -> Option<(usize, usize)> {
    let begin: usize = read(gui + OFF_SPRITES);
    let end: usize = read(gui + OFF_SPRITES + 8);
    let capacity: usize = read(gui + OFF_SPRITES + 16);
    if begin == 0 && end == 0 && capacity == 0 {
        return Some((0, 0));
    }
    if !plausible(begin) || end < begin || capacity < end || (end - begin) % 8 != 0 || (capacity - begin) / 8 > 4096 {
        return None;
    }
    Some((begin, end))
}

/// Calls the element's `GUI::Load` (vtable +0x88): loads its sprites' resources.
unsafe fn load_gui(gui: usize) {
    let vtable: usize = read(gui);
    if plausible(vtable) {
        let load: ResetFn = std::mem::transmute(read::<usize>(vtable + 0x88));
        load(gui as *mut u8);
    }
}

/// Keeps exactly one sprite on the button showing `picture`: the named sprite (hf_ally's paint_button), then, with a
/// file, that file loaded on the same sprite. A file that does not load is dropped for good (FILE_BROKEN).
unsafe fn paint(gui: usize, picture: &Picture) -> bool {
    if !paint_name(gui, &picture.name) {
        return false;
    }
    let Some(file) = &picture.file else {
        load_gui(gui);
        return true;
    };
    let Some((begin, end)) = sprite_bounds(gui) else { return false };
    if end - begin != 8 {
        return false;
    }
    let sprite: usize = read(begin);
    if !plausible(sprite) {
        return false;
    }
    // A named animation is the media manager's (shared): forget it without freeing, so that SpriteLoad takes the
    // file branch. One loaded from a file or created by the sprite is freed by setBodyOwnerString itself.
    if read::<usize>(sprite + SPRITE_FILE_LEN) == 0 && read::<u8>(sprite + SPRITE_CREATED) == 0 {
        (sprite as *mut usize).byte_add(SPRITE_MEDIA).write_unaligned(0);
    }
    let set_name: SetSpriteNameFn = std::mem::transmute(SET_SPRITE_NAME);
    set_name(sprite as *mut u8, file.as_ptr(), 1);
    load_gui(gui);
    if read::<usize>(sprite + SPRITE_MEDIA) == 0 && !FILE_BROKEN.get(picture.slot).is_some_and(|b| b.swap(true, Ordering::Relaxed)) {
        let shown = String::from_utf8_lossy(&file[..file.len() - 1]).into_owned();
        log::warn!("hf_elite_pilots: button picture {shown} did not load, the named sprite is used instead");
        return paint(gui, &Picture { name: picture.name.clone(), file: None, slot: picture.slot });
    }
    true
}

/// Keeps exactly one sprite on the button, named `name` (hf_ally's paint_button). Not loaded yet.
unsafe fn paint_name(gui: usize, name: &[u8]) -> bool {
    let Some((begin, end)) = sprite_bounds(gui) else { return false };
    let count = (end - begin) / 8;
    if count == 1 {
        let sprite: usize = read(begin);
        if !plausible(sprite) {
            return false;
        }
        let set_name: SetSpriteNameFn = std::mem::transmute(SET_SPRITE_NAME);
        set_name(sprite as *mut u8, name.as_ptr(), 0);
    } else {
        if count > 1 {
            for address in (begin..end).step_by(8) {
                let sprite: usize = read(address);
                if !plausible(sprite) || !plausible(read::<usize>(sprite)) {
                    return false;
                }
            }
            let clear: ClearSpritesFn = std::mem::transmute(OBJECT_ARRAY_DELETE_ALL);
            clear(gui as *mut u8);
        }
        let set_bg: SetBgFn = std::mem::transmute(GUI_SETBG);
        if set_bg(gui as *mut u8, 0, name.as_ptr(), read::<f32>(BG_MINUS_ONE), 0, -1).is_null() {
            return false;
        }
    }
    true
}

/// 2 = the newest sprite's media is loaded.
unsafe fn sprite_loaded(gui: usize) -> bool {
    match sprite_bounds(gui) {
        Some((begin, end)) if end > begin => {
            let sprite: usize = read(end - 8);
            plausible(sprite) && read::<usize>(sprite + SPRITE_MEDIA) != 0
        }
        _ => false,
    }
}

unsafe fn move_gui(gui: usize, pos: [f32; 2], size: f32) {
    let set_pos: SetPosFn = std::mem::transmute(GUI_SETPOS);
    set_pos(gui as *mut u8, pos.as_ptr());
    (gui as *mut f32).byte_add(OFF_SIZE_W).write_unaligned(size);
    (gui as *mut f32).byte_add(OFF_SIZE_H).write_unaligned(size);
}

fn painted_key(ship: usize, profile: u32) -> u64 {
    (ship as u64).wrapping_mul(64).wrapping_add(profile as u64 + 1)
}

/// Paints the button of `slot` for `ship` when what it shows is out of date.
unsafe fn refresh(slot: usize, gui: usize, ship: usize) {
    let profile = profile_of(ship);
    let key = painted_key(ship, profile);
    if PAINTED[slot - 2].load(Ordering::Relaxed) == key && sprite_loaded(gui) {
        return;
    }
    if paint(gui, &sprite_for(profile)) {
        PAINTED[slot - 2].store(key, Ordering::Relaxed);
    } else {
        PAINTED[slot - 2].store(0, Ordering::Relaxed);
    }
}

/// Hides every button of ours that the (complete) list still holds.
unsafe fn hide_all(listed: &[usize], from_slot: usize) {
    for slot in from_slot..=9 {
        let gui = BUTTONS[slot - 2].load(Ordering::Relaxed);
        if gui != 0 && listed.contains(&gui) && reusable(gui, BUTTON_NAMES[slot - 2]) && read::<i32>(gui + OFF_ACTIVE) == 2 {
            set_active(gui, false);
        }
        BUTTON_SHIPS[slot - 2].store(0, Ordering::Relaxed);
    }
}

// ---- Per-frame tick ----
static LOGGED_PANIC: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

unsafe extern "C" fn on_frame() {
    if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| tick())).is_err()
        && !LOGGED_PANIC.swap(true, Ordering::Relaxed)
    {
        log::error!("hf_elite_pilots: a panic was caught in the frame tick and ignored");
    }
}

unsafe fn tick() {
    let scan = scan_gui_list();
    if !scan.complete {
        return; // no creation or hiding from a partial list
    }
    let cards = player_cards(&scan.elements);
    if cards.is_empty() {
        hide_all(&scan.elements, 2);
        return;
    }
    let (ox, oy) = offset();
    for slot in 2..=9usize {
        let index = slot - 1;
        let Some(&(x, ship)) = cards.get(index) else {
            hide_all(&scan.elements, slot);
            break;
        };
        if ship != 0 {
            crate::leave::restore(ship); // back in the fleet: the role it had before being ordered out
        }
        if ship == 0 {
            // no ship link on this card (yet): nothing to choose for
            let gui = BUTTONS[slot - 2].load(Ordering::Relaxed);
            if gui != 0 && scan.elements.contains(&gui) && reusable(gui, BUTTON_NAMES[slot - 2]) {
                set_active(gui, false);
            }
            BUTTON_SHIPS[slot - 2].store(0, Ordering::Relaxed);
            continue;
        }
        let Some(gui) = get_or_make(slot, &scan.elements) else { continue };
        set_active(gui, true);
        BUTTON_SHIPS[slot - 2].store(ship, Ordering::Relaxed);
        let (dx, size) = geometry(&cards, index);
        // one row under hf_ally's ALLY button (the plane-armament column is to its right)
        move_gui(gui, [x + dx + ox, GRID_Y + size + ROW_GAP + oy], size);
        refresh(slot, gui, ship);
    }
}

// ---- Clicks ----
/// Called just before the ClickFunc call with the clicked element; true = it was one of ours (ClickFunc skipped).
unsafe extern "C" fn on_click(gui: usize, button: usize) -> bool {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| click(gui, button))) {
        Ok(ours) => ours,
        Err(_) => {
            if !LOGGED_PANIC.swap(true, Ordering::Relaxed) {
                log::error!("hf_elite_pilots: a panic was caught in the click hook and ignored");
            }
            false
        }
    }
}

unsafe fn click(gui: usize, button: usize) -> bool {
    if !plausible(gui) {
        return false;
    }
    let Some(slot) = button_slot(gui) else { return false };
    // the game delivers one click twice (press and release): one change per debounce window
    let now = now_ms();
    let last = &LAST_CLICK_MS[slot - 2];
    if button as u32 != 1 || now.wrapping_sub(last.load(Ordering::Relaxed)) <= CLICK_DEBOUNCE_MS {
        return true;
    }
    last.store(now, Ordering::Relaxed);
    let ship = BUTTON_SHIPS[slot - 2].load(Ordering::Relaxed);
    if ship == 0 {
        return true;
    }
    let next = next_profile(profile_of(ship));
    set_profile(ship, next);
    if paint(gui, &sprite_for(next)) {
        PAINTED[slot - 2].store(painted_key(ship, next), Ordering::Relaxed);
    } else {
        PAINTED[slot - 2].store(0, Ordering::Relaxed);
    }
    log::info!("hf_elite_pilots: card {slot} ship {ship:#x} -> {}", profile_name(next));
    true
}

// ---- Installation ----
unsafe fn check(name: &str, address: usize, expected: &[u8]) -> Result<(), String> {
    let found = std::slice::from_raw_parts(address as *const u8, expected.len());
    if found != expected {
        return Err(format!("{name} at {address:#x}: unexpected bytes {found:02x?} (another mod or game version?)"));
    }
    Ok(())
}

/// The click detour up to the jump back to the game: call `handler`, leave to CLICK_DONE when it returns true, else
/// replay the replaced instructions.
fn click_code(handler: u64) -> Vec<u8> {
    let mut code: Vec<u8> = vec![
        0x48, 0x83, 0xec, 0x30, // sub rsp, 0x30 (shadow space + xmm3)
        0xf3, 0x0f, 0x7f, 0x5c, 0x24, 0x20, // movdqu [rsp+0x20], xmm3
        0x48, 0x89, 0xd9, // mov rcx, rbx (gui)
        0x89, 0xf2, // mov edx, esi (button)
        0x48, 0xb8, // mov rax, handler
    ];
    code.extend_from_slice(&handler.to_le_bytes());
    code.extend_from_slice(&[
        0xff, 0xd0, // call rax
        0xf3, 0x0f, 0x6f, 0x5c, 0x24, 0x20, // movdqu xmm3, [rsp+0x20]
        0x48, 0x83, 0xc4, 0x30, // add rsp, 0x30
        0x84, 0xc0, // test al, al
        0x74, 0x0e, // jz +14: not ours
        0xff, 0x25, 0x00, 0x00, 0x00, 0x00, // jmp [rip]: CLICK_DONE
    ]);
    code.extend_from_slice(&(CLICK_DONE as u64).to_le_bytes());
    code.extend_from_slice(&CLICK_SITE_BYTES);
    code
}

pub unsafe fn install(session: &mut PatchSession) -> Result<(), String> {
    check("gui new", GUI_NEW, &GUI_NEW_PROLOGUE)?;
    check("gui ctor", GUI_CTOR, &GUI_CTOR_PROLOGUE)?;
    check("gui setpos", GUI_SETPOS, &GUI_SETPOS_PROLOGUE)?;
    check("gui setbg", GUI_SETBG, &GUI_SETBG_PROLOGUE)?;
    check("sprite name", SET_SPRITE_NAME, &SET_SPRITE_NAME_PROLOGUE)?;
    check("sprite clear", OBJECT_ARRAY_DELETE_ALL, &OBJECT_ARRAY_DELETE_ALL_PROLOGUE)?;
    check("gui reset", GUI_RESET, &GUI_RESET_PROLOGUE)?;
    check("linked object", LINKED_OBJECT, &LINKED_OBJECT_PROLOGUE)?;
    check("FrameFunc input call", FRAME_SITE, &FRAME_SITE_BYTES)?;
    check("HandleClick click", CLICK_SITE, &CLICK_SITE_BYTES)?;
    check("HandleClick end", CLICK_DONE, &CLICK_DONE_BYTES)?;

    // Frame: our tick, then the original call. At a call site RSP is 16-byte aligned, as patchy's saver wants.
    let mut t = Trampoline::new();
    t.preserved_call(on_frame as *const (), &[], &[], ReturnType::None);
    t.absolute_call(INPUT_TASK as *const ());
    t.relative_jump(FRAME_SITE + FRAME_SITE_BYTES.len());
    session.detour_trampoline(FRAME_SITE, FRAME_SITE_BYTES.len(), t).map_err(|e| e.to_string())?;

    // Click: ask on_click(gui = rbx, button = esi); if it says "ours", skip ClickFunc. Only xmm3 is live here, and RSP
    // is 16-byte aligned (one push + 0x20 in the prologue).
    let mut t = Trampoline::new();
    t.bytes(&click_code(on_click as *const () as u64));
    t.absolute_jump(CLICK_SITE + CLICK_SITE_BYTES.len());
    session.detour_trampoline(CLICK_SITE, CLICK_SITE_BYTES.len(), t).map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs the detour's code inside a small function that sets rbx, esi and xmm3 like the game, with CLICK_DONE's jump
    /// pointed at an "ours" exit: right arguments, right way out, xmm3 kept for ClickFunc.
    #[test]
    fn click_detour_takes_the_right_exit() {
        use windows_sys::Win32::System::Memory::{VirtualAlloc, MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE};
        unsafe extern "C" fn handler(gui: usize, button: usize) -> bool {
            std::arch::asm!("xorps xmm3, xmm3", out("xmm3") _);
            button == 1 && *((gui + 0xa80) as *const f32) == 1.0
        }
        let mut gui = vec![0f32; 0xb00 / 4];
        unsafe {
            let page = VirtualAlloc(std::ptr::null(), 4096, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) as usize;
            assert!(page != 0);
            // push rbx; push rsi; sub rsp, 0x28; mov rbx, rcx; mov esi, edx; movss xmm3, [rbx+0xa80]
            let mut code: Vec<u8> = vec![0x53, 0x56, 0x48, 0x83, 0xec, 0x28, 0x48, 0x89, 0xcb, 0x89, 0xd6];
            code.extend_from_slice(&[0xf3, 0x0f, 0x10, 0x9b, 0x80, 0x0a, 0x00, 0x00]);
            let mut detour = click_code(handler as *const () as u64);
            let exit = [0x48, 0x83, 0xc4, 0x28, 0x5e, 0x5b, 0xc3]; // add rsp, 0x28; pop rsi; pop rbx; ret
            let game = [&[0xf3, 0x0f, 0x2c, 0xc3][..], &exit[..]].concat(); // not ours: return xmm3 (cvttss2si)
            let ours = (page + code.len() + detour.len() + game.len()) as u64;
            let slot = detour.windows(8).position(|w| w == (CLICK_DONE as u64).to_le_bytes()).unwrap();
            detour[slot..slot + 8].copy_from_slice(&ours.to_le_bytes());
            code.extend_from_slice(&detour);
            code.extend_from_slice(&game);
            code.extend_from_slice(&[0xb8, 99, 0, 0, 0]); // ours: return 99
            code.extend_from_slice(&exit);
            std::ptr::copy_nonoverlapping(code.as_ptr(), page as *mut u8, code.len());
            let run: extern "C" fn(usize, u32) -> u32 = std::mem::transmute(page);
            gui[0xa80 / 4] = 1.0;
            assert_eq!(run(gui.as_ptr() as usize, 1), 99);
            gui[0xa80 / 4] = 7.0;
            assert_eq!(run(gui.as_ptr() as usize, 1), 7);
        }
    }
}
