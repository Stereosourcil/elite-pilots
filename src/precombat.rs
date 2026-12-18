//! Combat planning screen: one behaviour button per allied ship card (Standard / Artillerie), clicked like
//! hf_ally's plane-armament buttons.
//!
//! The GUI recipe (element creation, sprite painting, guarded reuse, card scan, card -> ship link) is adapted from
//! hf_ally's `precombat.rs` (MIT License, Copyright (c) 2026 mxtrnhf). hf_ally owns the ClickFunc entry
//! (0x14012f120), the SomethingInputTask entry (0x14018dbf0), the pre-combat builder seams and the render seam, so
//! this module uses two *other* sites:
//! * the CALL to SomethingInputTask in FrameFunc (0x1401a8ec2): per-frame tick on the game thread;
//! * the CALL to ClickFunc in GUI::_HandleClick (0x14012d168): our buttons' clicks are handled and swallowed there,
//!   every other click goes on to ClickFunc (and to hf_ally's entry hook) unchanged.

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Mutex;

use patchy::{PatchSession, ReturnType, Trampoline};

use crate::{profile_of, set_profile, PROFILE_ARTILLERY, PROFILE_STANDARD};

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
/// GUI::_HandleClick: `call ClickFunc` (rcx ctx, rdx gui, r8d button, xmm3 value). Its return value is unused.
const CLICK_SITE: usize = 0x1_4012_d168;
const CLICK_SITE_BYTES: [u8; 5] = [0xe8, 0xb3, 0x1f, 0x00, 0x00];
const CLICK_FUNC: usize = 0x1_4012_f120;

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
    sprite_standard: Vec<u8>,
    sprite_artillery: Vec<u8>,
    /// v1.28.4: picture file for the Artillerie button (relative to the game folder), loaded over the named sprite.
    file_artillery: Option<Vec<u8>>,
    /// v1.36.0: same for the Standard button.
    file_standard: Option<Vec<u8>>,
    offset: (f32, f32),
}

/// What a button shows: a game sprite name, and optionally a picture file loaded on that sprite.
struct Picture {
    name: Vec<u8>,
    file: Option<Vec<u8>>,
    /// Index in FILE_BROKEN of this file (0 Artillerie, 1 Standard).
    slot: usize,
}

/// Set when a picture file failed to load once: the named sprite is used from then on (0 Artillerie, 1 Standard).
static FILE_BROKEN: [AtomicBool; 2] = [const { AtomicBool::new(false) }; 2];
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

pub fn configure(
    sprite_standard: &str,
    sprite_artillery: &str,
    file_standard: &str,
    file_artillery: &str,
    offset_x: f32,
    offset_y: f32,
) {
    let file_artillery = picture_file(file_artillery, "Artillerie", sprite_artillery);
    let file_standard = picture_file(file_standard, "Standard", sprite_standard);
    if let Ok(mut settings) = SETTINGS.lock() {
        *settings = Some(Settings {
            sprite_standard: sprite_name(sprite_standard),
            sprite_artillery: sprite_name(sprite_artillery),
            file_artillery,
            file_standard,
            offset: (
                if offset_x.is_finite() { offset_x } else { 0.0 },
                if offset_y.is_finite() { offset_y } else { 0.0 },
            ),
        });
    }
}

fn sprite_for(profile: u32) -> Picture {
    if let Ok(guard) = SETTINGS.lock() {
        if let Some(settings) = &*guard {
            return if profile == PROFILE_ARTILLERY {
                let file = settings.file_artillery.clone().filter(|_| !FILE_BROKEN[0].load(Ordering::Relaxed));
                Picture { name: settings.sprite_artillery.clone(), file, slot: 0 }
            } else {
                let file = settings.file_standard.clone().filter(|_| !FILE_BROKEN[1].load(Ordering::Relaxed));
                Picture { name: settings.sprite_standard.clone(), file, slot: 1 }
            };
        }
    }
    let name = if profile == PROFILE_ARTILLERY { b"order_bombing_on\0".to_vec() } else { b"order_unset\0".to_vec() };
    Picture { name, file: None, slot: 0 }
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
    if read::<usize>(sprite + SPRITE_MEDIA) == 0 && !FILE_BROKEN[picture.slot].swap(true, Ordering::Relaxed) {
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
    (ship as u64).wrapping_mul(4).wrapping_add(profile as u64 + 1)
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
/// Called from the ClickFunc call site with the clicked element; true = it was one of ours (ClickFunc skipped).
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
    let next = if profile_of(ship) == PROFILE_ARTILLERY { PROFILE_STANDARD } else { PROFILE_ARTILLERY };
    set_profile(ship, next);
    if paint(gui, &sprite_for(next)) {
        PAINTED[slot - 2].store(painted_key(ship, next), Ordering::Relaxed);
    } else {
        PAINTED[slot - 2].store(0, Ordering::Relaxed);
    }
    log::info!("hf_elite_pilots: card {slot} ship {ship:#x} -> {}", crate::profile_name(next));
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
    check("HandleClick ClickFunc call", CLICK_SITE, &CLICK_SITE_BYTES)?;

    // Frame: our tick, then the original call. At a call site RSP is 16-byte aligned, as patchy's saver wants.
    let mut t = Trampoline::new();
    t.preserved_call(on_frame as *const (), &[], &[], ReturnType::None);
    t.absolute_call(INPUT_TASK as *const ());
    t.relative_jump(FRAME_SITE + FRAME_SITE_BYTES.len());
    session.detour_trampoline(FRAME_SITE, FRAME_SITE_BYTES.len(), t).map_err(|e| e.to_string())?;

    // Click: ask on_click(gui = rdx, button = r8); if it says "ours", skip ClickFunc. ClickFunc's arguments
    // (rcx, rdx, r8, r9 and the float in xmm3) are saved around our call and handed on unchanged.
    let mut code: Vec<u8> = vec![
        0x51, // push rcx
        0x52, // push rdx
        0x41, 0x50, // push r8
        0x41, 0x51, // push r9
        0x48, 0x83, 0xec, 0x30, // sub rsp, 0x30 (shadow space + xmm3 slot, stays 16-aligned)
        0xf3, 0x0f, 0x7f, 0x5c, 0x24, 0x20, // movdqu [rsp+0x20], xmm3
        0x48, 0x89, 0xd1, // mov rcx, rdx (gui)
        0x4c, 0x89, 0xc2, // mov rdx, r8 (button)
        0x48, 0xb8, // mov rax, on_click
    ];
    code.extend_from_slice(&(on_click as *const () as u64).to_le_bytes());
    code.extend_from_slice(&[
        0xff, 0xd0, // call rax
        0xf3, 0x0f, 0x6f, 0x5c, 0x24, 0x20, // movdqu xmm3, [rsp+0x20]
        0x48, 0x83, 0xc4, 0x30, // add rsp, 0x30
        0x41, 0x59, // pop r9
        0x41, 0x58, // pop r8
        0x5a, // pop rdx
        0x59, // pop rcx
        0x84, 0xc0, // test al, al
        0x75, 0x0c, // jnz +12: ours, skip ClickFunc
        0x48, 0xb8, // mov rax, ClickFunc
    ]);
    code.extend_from_slice(&(CLICK_FUNC as u64).to_le_bytes());
    code.extend_from_slice(&[0xff, 0xd0]); // call rax
    let mut t = Trampoline::new();
    t.bytes(&code);
    t.absolute_jump(CLICK_SITE + CLICK_SITE_BYTES.len());
    session.detour_trampoline(CLICK_SITE, CLICK_SITE_BYTES.len(), t).map_err(|e| e.to_string())?;
    Ok(())
}
