//! In-battle overlay (v0.34): under each allied AI ship, its live decisions, and an arrow toward where it is
//! steering, plus a marker on the point it is heading for (open space, maneuvering box).
//!
//! The steering hook stores one snapshot per ship each tick ([`record`]); the drawing runs at the end of the native
//! battle HUD pass `BattleHud_DrawCombatMarkers` (0x14029c5c0), at its stack-cookie check 0x1402a0785, which no
//! other mod uses (hf_ally wraps the call to the whole pass at 0x14029a8c1, a different site). That pass owns the
//! battle camera projection, so the same native helpers hf_ally's debug overlay uses are valid here: world to screen
//! 0x1401adfc0, the screen-space circle drawer 0x140244b00 and the `flash_large_shadow` font.

use std::collections::HashMap;
use std::ffi::{c_char, CStr};
use std::fmt::Write as _;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use patchy::{PatchSession, ReturnType, Trampoline};

/// `mov rcx, [rbp+0x90]; xor rcx, rsp; call __security_check_cookie` (0x1403345a0): the end of the HUD pass.
const SITE: usize = 0x1_402a_0785;
const SITE_BYTES: [u8; 15] = [0x48, 0x8b, 0x8d, 0x90, 0x00, 0x00, 0x00, 0x48, 0x33, 0xcc, 0xe8, 0x0c, 0x3e, 0x09, 0x00];
/// The two instructions before the call, replayed after our drawing.
const LOAD_COOKIE: [u8; 10] = [0x48, 0x8b, 0x8d, 0x90, 0x00, 0x00, 0x00, 0x48, 0x33, 0xcc];
const COOKIE_CHECK: usize = 0x1_4033_45a0;

const HUD_ENABLED: usize = 0x1_43a1_1961;
const WORLD_TO_SCREEN: usize = 0x1_401a_dfc0;
const FLOOR_POINT: usize = 0x1_402e_51c0;
const DRAW_CIRCLE: usize = 0x1_4024_4b00;
const MEDIA_RES: usize = 0x1_43a1_19e8;
const GET_FONT: usize = 0x1_4017_03e0;
const STYLE_FONT: usize = 0x1_401a_8710;
const FONT_RENDER: usize = 0x1_4016_eb40;
const FONT_NAME: &CStr = c"flash_large_shadow";
const FONT_SCALE: f32 = 1.0;
const LINE_SPACING: f32 = 14.0;
/// Text starts this far under the ship centre (hf_ally's own labels sit above it).
const TEXT_OFFSET_Y: f32 = 40.0;
/// The steering arrow: this many world units long, drawn as dots.
const ARROW_WORLD: f32 = 300.0;
/// Few dots: the native circle drawer builds every dot from line segments (v0.35: was 10 and 16, too slow).
const ARROW_STEPS: usize = 4;
const DEST_STEPS: usize = 5;
/// The text is rebuilt at most this often (game seconds); it is still drawn every frame.
const TEXT_REFRESH_S: f64 = 0.1;
const MAX_DRAWN: usize = 16;
/// A snapshot older than this (game seconds) is not drawn.
const STALE_S: f64 = 0.5;

pub const RED: u32 = 0xffff_5a5a;
pub const ORANGE: u32 = 0xffff_aa00;
pub const CYAN: u32 = 0xff00_e4ff;
pub const GREY: u32 = 0xffd0_d0d0;
pub const YELLOW: u32 = 0xffff_ee55;

static ENABLED: AtomicBool = AtomicBool::new(false);
static INSTALLED: AtomicBool = AtomicBool::new(false);
static LOGGED_PANIC: AtomicBool = AtomicBool::new(false);
static SNAPSHOTS: Mutex<Option<HashMap<usize, Snapshot>>> = Mutex::new(None);
/// Per ship: when its text was built, the lines and their colours.
static TEXTS: Mutex<Option<HashMap<usize, (f64, [Line; 3], [u32; 3])>>> = Mutex::new(None);

/// What one allied AI ship decided this tick.
#[derive(Clone, Copy)]
pub struct Snapshot {
    pub clock: f64,
    pub hp: f32,
    /// "COMBAT", "FALLBACK", "LEAVING", ... and its colour.
    pub state: &'static str,
    pub state_color: u32,
    /// "SIDEWAYS", "SLIDE", "CORNER" or "".
    pub escape: &'static str,
    /// Final steering direction (normalized; 0,0 = unknown).
    pub dir: (f32, f32),
    /// Total push of this mod, in units of the stock steering.
    pub push: f32,
    /// The strongest rules: name, strength, colour.
    pub top: [(&'static str, f32, u32); 3],
    /// Where it is heading, if a rule gave a point: (x, y, label).
    pub dest: Option<(f32, f32, &'static str)>,
    pub missiles: u32,
    pub soonest_missile: f32,
    pub shells: u32,
    /// Enemies with their magazines empty, left out of the threats.
    pub reloading: u32,
    pub fire: bool,
    /// The ship's position in the arena (v0.47).
    pub pos: (f32, f32),
}

pub fn configure(enabled: bool) {
    ENABLED.store(enabled, Ordering::Relaxed);
}

pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed) && INSTALLED.load(Ordering::Relaxed)
}

/// Keep the three strongest of `rules` (name, x, y, colour), by length.
pub fn strongest(rules: &[(&'static str, f32, f32, u32)]) -> [(&'static str, f32, u32); 3] {
    let mut out = [("", 0.0f32, 0u32); 3];
    for &(name, x, y, color) in rules {
        let s = x.hypot(y);
        if !(s > 0.05) {
            continue;
        }
        for i in 0..3 {
            if s > out[i].1 {
                for j in (i + 1..3).rev() {
                    out[j] = out[j - 1];
                }
                out[i] = (name, s, color);
                break;
            }
        }
    }
    out
}

pub fn record(ship: usize, snapshot: Snapshot) {
    if let Ok(mut guard) = SNAPSHOTS.try_lock() {
        let map = guard.get_or_insert_with(HashMap::new);
        if map.len() > 64 {
            let now = snapshot.clock;
            map.retain(|_, s| (now - s.clock).abs() < 5.0);
        }
        map.insert(ship, snapshot);
    }
}

type WorldToScreenFn = unsafe extern "win64" fn(*mut f32, u8, f32);
type FloorPointFn = unsafe extern "win64" fn(*mut f32);
type DrawCircleFn = unsafe extern "win64" fn(*const f32, f32, u32, u8, u8, u32, i32, *const f32, *const f32);
type GetFontFn = unsafe extern "win64" fn(*mut u8, *const c_char) -> *mut u8;
type StyleFn = unsafe extern "win64" fn(*const c_char, f32, i32, u32) -> *mut u8;
type RenderTextFn =
    unsafe extern "win64" fn(*mut u8, f32, f32, u32, *const c_char, *mut f32, *mut f32, i32, f32) -> f32;

unsafe fn rd<T: Copy>(address: usize) -> T {
    (address as *const T).read_unaligned()
}

/// Fixed-size text for one line, ASCII only (the game font).
#[derive(Clone)]
struct Line {
    bytes: [u8; 64],
    len: usize,
}

impl Line {
    fn new() -> Self {
        Self { bytes: [0; 64], len: 0 }
    }
    fn ptr(&mut self) -> *const c_char {
        let end = self.len.min(self.bytes.len() - 1);
        self.bytes[end] = 0;
        self.bytes.as_ptr() as *const c_char
    }
}

impl std::fmt::Write for Line {
    fn write_str(&mut self, text: &str) -> std::fmt::Result {
        for byte in text.bytes() {
            if self.len + 1 >= self.bytes.len() {
                break;
            }
            if byte.is_ascii_graphic() || byte == b' ' {
                self.bytes[self.len] = byte;
                self.len += 1;
            }
        }
        Ok(())
    }
}

unsafe fn project(point: [f32; 2]) -> Option<[f32; 2]> {
    let mut p = point;
    let to_screen: WorldToScreenFn = std::mem::transmute(WORLD_TO_SCREEN);
    let floor_point: FloorPointFn = std::mem::transmute(FLOOR_POINT);
    to_screen(p.as_mut_ptr(), 0, 1.0);
    floor_point(p.as_mut_ptr());
    (p[0].is_finite() && p[1].is_finite()).then_some(p)
}

fn on_screen(p: [f32; 2]) -> bool {
    (-100.0..=2020.0).contains(&p[0]) && (-100.0..=1180.0).contains(&p[1])
}

unsafe fn ring(x: f32, y: f32, radius: f32, argb: u32) {
    let centre = [x, y];
    let clip_min = [f32::MIN, f32::MIN];
    let clip_max = [f32::MAX, f32::MAX];
    let draw: DrawCircleFn = std::mem::transmute(DRAW_CIRCLE);
    draw(centre.as_ptr(), radius, argb, 0, 0, 3, 1, clip_min.as_ptr(), clip_max.as_ptr());
}

unsafe fn dots(from: [f32; 2], to: [f32; 2], steps: usize, argb: u32) {
    for step in 1..steps {
        let t = step as f32 / steps as f32;
        ring(from[0] + (to[0] - from[0]) * t, from[1] + (to[1] - from[1]) * t, 1.5, argb);
    }
}

unsafe fn text(font: *mut u8, x: f32, y: f32, color: u32, line: &mut Line) {
    let style: StyleFn = std::mem::transmute(STYLE_FONT);
    style(FONT_NAME.as_ptr(), FONT_SCALE, 2, color);
    let render: RenderTextFn = std::mem::transmute(FONT_RENDER);
    render(font, x, y, 2, line.ptr(), std::ptr::null_mut(), std::ptr::null_mut(), 0, 0.0);
}

unsafe fn draw_ship(ship: usize, s: &Snapshot, font: *mut u8) {
    let world = [rd::<f32>(ship + crate::OFF_POS_X), rd::<f32>(ship + crate::OFF_POS_Y)];
    if !world[0].is_finite() || !world[1].is_finite() {
        return;
    }
    let Some(centre) = project(world) else { return };
    if !on_screen(centre) {
        return;
    }

    // Where its own rules point it: a dotted arrow, in the colour of the strongest rule.
    let arrow_color = if s.top[0].1 > 0.0 { s.top[0].2 } else { GREY };
    if s.dir.0 != 0.0 || s.dir.1 != 0.0 {
        if let Some(tip) = project([world[0] + s.dir.0 * ARROW_WORLD, world[1] + s.dir.1 * ARROW_WORLD]) {
            dots(centre, tip, ARROW_STEPS, arrow_color);
            ring(tip[0], tip[1], 5.0, arrow_color);
        }
    }
    // The point it heads for.
    if let Some((x, y, label)) = s.dest {
        if let Some(p) = project([x, y]) {
            if on_screen(p) {
                dots(centre, p, DEST_STEPS, YELLOW & 0x90ff_ffff);
                ring(p[0], p[1], 7.0, YELLOW);
                let mut line = Line::new();
                let _ = write!(line, "{label}");
                text(font, p[0], (p[1] - 26.0).max(8.0), YELLOW, &mut line);
            }
        }
    }

    // The decisions, under the ship: rebuilt 10 times a second, drawn every frame.
    let now = s.clock;
    let Ok(mut guard) = TEXTS.try_lock() else { return };
    let map = guard.get_or_insert_with(HashMap::new);
    let stale = map.get(&ship).map_or(true, |(built, _, _)| (now - *built).abs() >= TEXT_REFRESH_S);
    if stale {
        let (lines, colors) = build_lines(s);
        map.insert(ship, (now, lines, colors));
    }
    if map.len() > 64 {
        map.retain(|_, (built, _, _)| (now - *built).abs() < 5.0);
    }
    let Some((_, lines, colors)) = map.get_mut(&ship) else { return };
    let mut y = (centre[1] + TEXT_OFFSET_Y).min(1060.0);
    for i in 0..3 {
        if lines[i].len == 0 {
            continue;
        }
        text(font, centre[0], y, colors[i], &mut lines[i]);
        y += LINE_SPACING;
    }
}

fn build_lines(s: &Snapshot) -> ([Line; 3], [u32; 3]) {
    let mut first = Line::new();
    let _ = write!(first, "{} {:.0}%", s.state, s.hp * 100.0);
    if !s.escape.is_empty() {
        let _ = write!(first, " {}", s.escape);
    }
    if s.fire {
        let _ = write!(first, " FIRE");
    }
    if s.push > 0.0 {
        let _ = write!(first, "  push {:.1}", s.push);
    }
    if s.pos.0.is_finite() && s.pos.1.is_finite() {
        let _ = write!(first, "  x {:.0} y {:.0}", s.pos.0, s.pos.1);
    }

    let mut second = Line::new();
    let second_color = if s.top[0].1 > 0.0 {
        for (i, &(name, strength, _)) in s.top.iter().enumerate() {
            if strength <= 0.0 {
                break;
            }
            if i > 0 {
                let _ = write!(second, "  ");
            }
            let _ = write!(second, "{name} {strength:.1}");
        }
        s.top[0].2
    } else {
        let _ = write!(second, "stock AI");
        GREY
    };

    let mut third = Line::new();
    if s.missiles > 0 {
        let _ = write!(third, "missiles {}", s.missiles);
        if s.soonest_missile.is_finite() {
            let _ = write!(third, " ({:.1}s)", s.soonest_missile);
        }
    }
    if s.shells > 0 {
        if s.missiles > 0 {
            let _ = write!(third, "  ");
        }
        let _ = write!(third, "shells {}", s.shells);
    }
    if s.reloading > 0 {
        if third.len > 0 {
            let _ = write!(third, "  ");
        }
        let _ = write!(third, "{} reloading", s.reloading);
    }
    ([first, second, third], [s.state_color, second_color, ORANGE])
}

unsafe fn draw() {
    if !ENABLED.load(Ordering::Relaxed) || rd::<u8>(HUD_ENABLED) == 0 {
        return;
    }
    let manager = rd::<usize>(MEDIA_RES) as *mut u8;
    if manager.is_null() {
        return;
    }
    let get_font: GetFontFn = std::mem::transmute(GET_FONT);
    let font = get_font(manager, FONT_NAME.as_ptr());
    if font.is_null() {
        return;
    }
    let base = font as usize;
    let (old_scale, old_color, old_blend): (f32, u32, i32) = (rd(base + 0x100c), rd(base + 0x1020), rd(base + 0x1028));

    let now = rd::<f64>(crate::CLOCK);
    // Copied out first: the steering hook must never wait for the drawing.
    let mut ships = [(0usize, None::<Snapshot>); MAX_DRAWN];
    let mut count = 0;
    if let Ok(guard) = SNAPSHOTS.try_lock() {
        if let Some(map) = guard.as_ref() {
            for (ship, s) in map.iter() {
                if count < MAX_DRAWN && (now - s.clock).abs() < STALE_S {
                    ships[count] = (*ship, Some(*s));
                    count += 1;
                }
            }
        }
    }
    for &(ship, s) in ships[..count].iter() {
        if let Some(s) = s {
            if crate::live_ship(ship) {
                draw_ship(ship, &s, font);
            }
        }
    }

    let style: StyleFn = std::mem::transmute(STYLE_FONT);
    style(FONT_NAME.as_ptr(), old_scale, old_blend, old_color);
}

extern "C" fn on_hud() {
    let result = std::panic::catch_unwind(|| unsafe { draw() });
    if result.is_err() && !LOGGED_PANIC.swap(true, Ordering::Relaxed) {
        log::error!("hf_elite_pilots: a panic was caught in the overlay and ignored");
    }
}

/// Installs the drawing hook in its own session: a clash with another mod only turns the overlay off.
pub unsafe fn install() -> Result<(), String> {
    if !ENABLED.load(Ordering::Relaxed) {
        return Ok(());
    }
    let found = std::slice::from_raw_parts(SITE as *const u8, SITE_BYTES.len());
    if found != &SITE_BYTES[..] {
        return Err(format!("battle HUD site {SITE:#x}: unexpected bytes {found:02x?} (another mod?)"));
    }
    // Our drawing first, then the original cookie load and check, replayed (nothing is assumed about rcx).
    // Before a call RSP is 16-byte aligned, as patchy's saver wants; the xor uses rsp, unchanged by then.
    let mut t = Trampoline::new();
    t.preserved_call(on_hud as *const (), &[], &[], ReturnType::None);
    t.bytes(&LOAD_COOKIE);
    t.absolute_call(COOKIE_CHECK as *const ());
    t.relative_jump(SITE + SITE_BYTES.len());
    let mut session = PatchSession::new();
    session.detour_trampoline(SITE, SITE_BYTES.len(), t).map_err(|e| e.to_string())?;
    session.install_permanently().map_err(|e| e.to_string())?;
    INSTALLED.store(true, Ordering::Relaxed);
    Ok(())
}
