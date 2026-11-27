//! LOCAL (11/26): the F1 settings menu, drawn (11/27, Julio) like a GTA V mod
//! menu: a banner, the submenu's name and the line's number, the lines with
//! the picked one lit, and a footer. F1 shows and hides it while our window
//! has the focus; Up/Down pick, Enter opens a submenu or changes a setting,
//! Left/Right change a setting, Backspace (or Esc) goes back, Esc on the main
//! page closes. While it is shown the title sees no keyboard
//! (`crate::SETTINGS_MENU_OPEN`, read by the input module); a pad still works.
//!
//! Most settings are read once at start, so a change is saved to the file
//! `VICTORY_MENU_FILE` names (play-nvidia.ps1 applies it at every start) and
//! takes effect at the next start; "SAVE AND RESTART" starts the launcher again
//! (`VICTORY_MENU_PLAY`, with `VICTORY_MENU_ARGS`) and ends this run. Lines
//! marked LIVE change at once.
//!
//! Drawn on the CPU into an upload buffer, copied onto the swap chain's buffer
//! at the picture's top left.

use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_BACK, VK_DOWN, VK_ESCAPE, VK_F1, VK_LEFT, VK_RETURN, VK_RIGHT, VK_UP,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

use super::panel::glyph;
use super::{Host, HostList, transition};

/// The panel in its own pixels (times the scale on the screen).
const W: u32 = 300;
const HEADER: u32 = 46;
const ROW: u32 = 13;
/// Lines shown at once (more scroll).
const VISIBLE: usize = 14;
const H: u32 = HEADER + ROW + VISIBLE as u32 * ROW + 2 * ROW;
const COLUMNS: usize = ((W - 12) / 6) as usize;
const UPLOADS: usize = 4;

/// A setting: the variable, its name in the menu, the values it takes
/// (`""`: not set, the build's own default), whether a change applies at once,
/// and the submenu it is in ([`PAGES`]).
struct Item {
    var: &'static str,
    label: &'static str,
    values: &'static [(&'static str, &'static str)],
    live: bool,
    page: u8,
}

const OFF_ON: &[(&str, &str)] = &[("0", "OFF"), ("1", "ON")];
const UNSET_ON: &[(&str, &str)] = &[("", "OFF"), ("1", "ON")];

/// The submenus of the main page, by `Item::page`.
const PAGES: [&str; 6] = ["GRAPHICS AND DLSS", "FRAME RATE", "LIGHTING", "TEXTURES", "SYSTEM", "ENGINE (ADVANCED)"];

#[rustfmt::skip]
const ITEMS: &[Item] = &[
    Item { page: 0, var: "VICTORY_UPSCALE", label: "UPSCALER", values: &[("dlss", "DLSS"), ("stretch", "STRETCH"), ("", "GAME FSR4 (SLOW)")], live: false },
    Item { page: 0, var: "VICTORY_DISPLAY_MODE", label: "OUTPUT RESOLUTION", values: &[("1920x1080", "1080P"), ("2560x1440", "1440P (TEST)"), ("3840x2160", "4K (TEST)")], live: false },
    Item { page: 0, var: "VICTORY_DLSS_PRESET", label: "DLSS MODEL", values: &[("", "DEFAULT (K)"), ("K", "K TRANSFORMER"), ("J", "J TRANSFORMER"), ("M", "M TRANSFORMER"), ("L", "L TRANSFORMER")], live: false },
    Item { page: 0, var: "VICTORY_DLSS_SHARPNESS", label: "DLSS SHARPNESS", values: &[("0", "0"), ("0.25", "0.25"), ("0.5", "0.5"), ("0.75", "0.75"), ("1", "1")], live: true },
    Item { page: 0, var: "VICTORY_RENDER_SCALE", label: "RENDER SCALE", values: &[("", "GAME (720P)"), ("0.5", "0.5 (540P)"), ("0.75", "0.75 (810P SHARPER)")], live: false },
    Item { page: 0, var: "VICTORY_OWN_UPSCALER", label: "GAME OWN UPSCALER", values: UNSET_ON, live: false },
    Item { page: 1, var: "VICTORY_FRAME_GEN", label: "FRAME GENERATION", values: &[("", "OFF"), ("2", "2X (RTX 40)"), ("3", "3X (RTX 50)"), ("4", "4X (RTX 50)"), ("5", "5X (RTX 50)"), ("6", "6X (RTX 50)")], live: false },
    Item { page: 1, var: "VICTORY_FPS_CAP", label: "FRAME RATE CAP", values: &[("", "GAME (30)"), ("60", "60"), ("120", "120"), ("0", "NONE")], live: true },
    Item { page: 1, var: "VICTORY_MENU_SMOOTH_MOTION", label: "SMOOTH MOTION", values: &[("1", "ON"), ("0", "OFF")], live: false },
    Item { page: 1, var: "VICTORY_PANEL", label: "STATS PANEL (F3)", values: UNSET_ON, live: true },
    Item { page: 2, var: "VICTORY_BVH_BUILDER", label: "RAY TRACING", values: &[("", "OFF"), ("1", "ON (SLOW, NO FG)")], live: false },
    Item { page: 2, var: "VICTORY_RT_MISS", label: "RAYS MISS (FAST)", values: &[("1", "ON"), ("", "OFF")], live: false },
    Item { page: 2, var: "VICTORY_AMBIENT", label: "AMBIENT STAND-IN", values: OFF_ON, live: false },
    Item { page: 2, var: "VICTORY_AMBIENT_AIR", label: "FOG CAP", values: &[("1.0", "1.0"), ("1.5", "1.5"), ("2", "2"), ("", "NONE")], live: false },
    Item { page: 2, var: "VICTORY_NAN_SCRUB", label: "BLACK BLOB FIX", values: OFF_ON, live: false },
    Item { page: 3, var: "VICTORY_TEXTURE_NO_WAIT", label: "TEXTURE NO WAIT", values: OFF_ON, live: false },
    Item { page: 3, var: "VICTORY_HEAP_RECHECK_EVERY", label: "TEXTURE RECHECK", values: &[("300", "EVERY 300 FRAMES"), ("60", "EVERY 60 FRAMES"), ("15", "EVERY 15 FRAMES"), ("", "OFF")], live: false },
    Item { page: 3, var: "VICTORY_TEXTURE_STAGE_MB", label: "TEXTURE MB A FRAME", values: &[("384", "384"), ("768", "768"), ("", "GAME DEFAULT")], live: false },
    Item { page: 3, var: "VICTORY_SHOW_AFTER", label: "SHOW AFTER UPLOAD", values: OFF_ON, live: false },
    Item { page: 3, var: "VICTORY_NULL_SAMPLER_LINEAR", label: "LINEAR STAND-IN SAMPLER", values: UNSET_ON, live: false },
    Item { page: 4, var: "VICTORY_MENU_CONSOLE", label: "CONSOLE", values: &[("series-s", "SERIES S"), ("series-x", "SERIES X (NO DLSS)")], live: false },
    Item { page: 4, var: "VICTORY_ADAPTER", label: "GRAPHICS CARD", values: &[("", "WINDOWS DEFAULT"), ("#0", "CARD 0"), ("#1", "CARD 1"), ("#2", "CARD 2")], live: false },
    Item { page: 4, var: "VICTORY_DYNAMIC_SLOTS", label: "DESCRIPTOR SLOTS", values: &[("196608", "196608 (FACES)"), ("131072", "131072"), ("262144", "262144"), ("524288", "524288")], live: false },
    Item { page: 4, var: "VICTORY_D3D12_DRED", label: "CRASH BREADCRUMBS", values: &[("light", "LIGHT"), ("", "OFF")], live: false },
    Item { page: 5, var: "VICTORY_RELAY", label: "RELAY", values: &[("2", "2"), ("1", "1"), ("0", "0 OFF")], live: false },
    Item { page: 5, var: "VICTORY_RELAY_COPY", label: "RELAY COPY QUEUE", values: OFF_ON, live: false },
    Item { page: 5, var: "VICTORY_FETCH_CHECK", label: "FETCH CHECK", values: OFF_ON, live: false },
    Item { page: 5, var: "VICTORY_WIDE_BACK", label: "WIDE COPY BACK", values: OFF_ON, live: false },
    Item { page: 5, var: "VICTORY_CARD_STEPS", label: "CARD STEPS", values: &[("2", "2"), ("1", "1"), ("0", "0 OFF")], live: false },
    Item { page: 5, var: "VICTORY_PORT_CONSTANTS", label: "32-BIT HEAP IN PLACE", values: &[("1", "ON"), ("", "OFF")], live: false },
    Item { page: 5, var: "VICTORY_ASYNC_SUBMIT", label: "ASYNC SUBMIT", values: UNSET_ON, live: false },
    Item { page: 5, var: "VICTORY_THIN", label: "THIN", values: OFF_ON, live: false },
    Item { page: 5, var: "VICTORY_JOIN_PARTS", label: "JOIN PARTS", values: &[("8", "8"), ("4", "4"), ("16", "16"), ("1", "1")], live: false },
    Item { page: 5, var: "VICTORY_JOIN_COPIES", label: "JOIN COPIES", values: OFF_ON, live: false },
    Item { page: 5, var: "VICTORY_UPLOAD_AHEAD", label: "UPLOAD AHEAD", values: OFF_ON, live: false },
    Item { page: 5, var: "VICTORY_INDIRECT_WINDOW", label: "INDIRECT WINDOW", values: OFF_ON, live: false },
    Item { page: 5, var: "VICTORY_INDIRECT_BATCH", label: "INDIRECT BATCH", values: &[("2", "2"), ("1", "1"), ("0", "0 OFF")], live: false },
    Item { page: 5, var: "VICTORY_CARD_REHASH_RUNS", label: "CARD REHASH RUNS", values: OFF_ON, live: false },
    Item { page: 5, var: "VICTORY_MAP_THREADS", label: "MAP THREADS", values: OFF_ON, live: false },
    Item { page: 5, var: "VICTORY_TITLE_PRIORITIES", label: "TITLE THREAD PRIORITIES", values: OFF_ON, live: false },
    Item { page: 5, var: "VICTORY_CARD_AWAKE", label: "KEEP CARD AWAKE", values: OFF_ON, live: false },
    Item { page: 5, var: "VICTORY_PIPELINE_WAIT_MS", label: "SHADER WAIT MS", values: &[("10000", "10000"), ("30000", "30000"), ("1000", "1000"), ("0", "0 SKIP")], live: false },
    Item { page: 5, var: "VICTORY_CARD_BUFFERS_MB", label: "CARD BUFFERS MB", values: &[("1536", "1536"), ("1024", "1024"), ("2048", "2048"), ("512", "512"), ("0", "0 OFF")], live: false },
];

/// The lines after the settings.
const ACTIONS: [&str; 4] = ["SAVE AND RESTART NOW", "SAVE FOR NEXT START", "RESET ALL TO PLAY DEFAULTS", "CLOSE"];

fn get(var: &str) -> String {
    std::env::var(var).unwrap_or_default()
}

/// Whether a change of `item` shows at once.
fn live(item: &Item) -> bool {
    item.live || (item.var == "VICTORY_FRAME_GEN" && crate::fg::active())
}

/// The index of `value` among the item's values (an unknown value: shown as
/// itself, at the end).
fn index_of(item: &Item, value: &str) -> Option<usize> {
    item.values.iter().position(|(v, _)| *v == value)
}

/// Keys pressed, gathered on a thread of their own every 10 ms: a frame
/// lasts 50 ms and more, and a short press would fall between two frames.
fn keys() -> &'static Mutex<Vec<u16>> {
    static KEYS: OnceLock<Mutex<Vec<u16>>> = OnceLock::new();
    KEYS.get_or_init(|| {
        let _ = std::thread::Builder::new().name("settings menu keys".into()).spawn(|| {
            const WATCHED: [u16; 8] = [VK_F1, VK_UP, VK_DOWN, VK_LEFT, VK_RIGHT, VK_RETURN, VK_ESCAPE, VK_BACK];
            let mut was = [false; WATCHED.len()];
            loop {
                std::thread::sleep(Duration::from_millis(10));
                let mut process = 0;
                // SAFETY: plain queries; room for the answer.
                unsafe { GetWindowThreadProcessId(GetForegroundWindow(), &mut process) };
                let ours = process == std::process::id();
                for (i, &vk) in WATCHED.iter().enumerate() {
                    // SAFETY: a plain query.
                    let down = ours && unsafe { GetAsyncKeyState(i32::from(vk)) } < 0;
                    if down && !was[i] {
                        keys().lock().unwrap_or_else(|e| e.into_inner()).push(vk);
                    }
                    was[i] = down;
                }
            }
        });
        Mutex::new(Vec::new())
    })
}

/// The panel's size on the screen.
const fn size(scale: u32) -> (u32, u32) {
    (W * scale, H * scale)
}

type Rgb = [u8; 3];

/// The banner's colours, left to right.
const BANNER: [Rgb; 2] = [[96, 24, 168], [24, 120, 210]];
const BAR: Rgb = [0, 0, 0];
const LINE: Rgb = [18, 18, 24];
const PICKED: Rgb = [236, 236, 236];
const TEXT: Rgb = [235, 235, 235];
const DIM: Rgb = [150, 150, 160];
const DARK: Rgb = [10, 10, 14];
const GOLD: Rgb = [255, 196, 40];

/// The panel in its own pixels, one colour each.
struct Canvas {
    px: Vec<Rgb>,
}

impl Canvas {
    fn new() -> Canvas {
        Canvas { px: vec![LINE; (W * H) as usize] }
    }

    fn fill(&mut self, x: u32, y: u32, w: u32, h: u32, colour: Rgb) {
        for row in y..(y + h).min(H) {
            for col in x..(x + w).min(W) {
                self.px[(row * W + col) as usize] = colour;
            }
        }
    }

    /// Text in the panel's 5x7 letters, each `big` times larger, from `x` (left) at `y` (top).
    fn text(&mut self, x: u32, y: u32, text: &str, colour: Rgb, big: u32) {
        for (n, c) in text.bytes().enumerate() {
            let rows = glyph(c.to_ascii_uppercase());
            let left = x + n as u32 * 6 * big;
            for (gy, bits) in rows.iter().enumerate() {
                for gx in 0..5u32 {
                    if (bits >> (4 - gx)) & 1 != 0 {
                        self.fill(left + gx * big, y + gy as u32 * big, big, big, colour);
                    }
                }
            }
        }
    }

    /// Text that ends at `right`.
    fn text_right(&mut self, right: u32, y: u32, text: &str, colour: Rgb) {
        let w = text.len() as u32 * 6;
        self.text(right.saturating_sub(w), y, text, colour, 1);
    }
}

/// f32 to a half (0 to a few; no signs, no infinities needed here).
fn half(v: f32) -> u16 {
    if v <= 0.0 {
        return 0;
    }
    let bits = v.to_bits();
    let exp = ((bits >> 23) & 0xff) as i32 - 127 + 15;
    if exp <= 0 {
        return 0;
    }
    ((exp.min(30) as u16) << 10) | ((bits >> 13) & 0x3ff) as u16
}

/// A colour as the swap chain's format stores it.
fn encoded(format: DXGI_FORMAT, [r, g, b]: Rgb) -> Option<Vec<u8>> {
    Some(match format {
        DXGI_FORMAT_R8G8B8A8_UNORM => vec![r, g, b, 0xFF],
        DXGI_FORMAT_B8G8R8A8_UNORM => vec![b, g, r, 0xFF],
        DXGI_FORMAT_R10G10B10A2_UNORM => {
            let ten = |c: u8| u32::from(c) * 1023 / 255;
            (ten(r) | ten(g) << 10 | ten(b) << 20 | 3 << 30).to_le_bytes().to_vec()
        }
        // scRGB: linear light, 1 the white of the desktop.
        DXGI_FORMAT_R16G16B16A16_FLOAT => {
            let lin = |c: u8| (f32::from(c) / 255.0).powf(2.2);
            [half(lin(r)), half(lin(g)), half(lin(b)), half(1.0)].iter().flat_map(|h| h.to_le_bytes()).collect()
        }
        _ => return None,
    })
}

/// The canvas as rows of `pitch` bytes, `scale` times larger.
fn painted(canvas: &Canvas, format: DXGI_FORMAT, scale: u32, pitch: usize) -> Option<Vec<u8>> {
    let (width, height) = size(scale);
    let bytes = encoded(format, [0, 0, 0])?.len();
    let mut cache: HashMap<Rgb, Vec<u8>> = HashMap::new();
    let mut out = vec![0; pitch * height as usize];
    for y in 0..H {
        let top = pitch * (y * scale) as usize;
        for x in 0..W {
            let c = canvas.px[(y * W + x) as usize];
            let colour = match cache.get(&c) {
                Some(v) => v.clone(),
                None => {
                    let v = encoded(format, c)?;
                    cache.insert(c, v.clone());
                    v
                }
            };
            for i in 0..scale {
                let at = top + (x * scale + i) as usize * bytes;
                out[at..at + bytes].copy_from_slice(&colour);
            }
        }
        for i in 1..scale as usize {
            out.copy_within(top..top + pitch, top + i * pitch);
        }
        let _ = width;
    }
    Some(out)
}

struct Buffers {
    format: DXGI_FORMAT,
    scale: u32,
    pitch: u32,
    uploads: Vec<(ID3D12Resource, *mut u8)>,
    card: ID3D12Resource,
    turn: usize,
    fresh: bool,
    /// The card's buffer was copied into before (it is in the copy-source state;
    /// at first it is in the common state, promoted by the first copy).
    used: bool,
}

// SAFETY: free-threaded resources, and memory only written under the presenter's lock.
unsafe impl Send for Buffers {}

impl Buffers {
    fn new(host: &Host, format: DXGI_FORMAT, scale: u32) -> Option<Buffers> {
        let (width, height) = size(scale);
        let pitch = (width * encoded(format, [0, 0, 0])?.len() as u32).next_multiple_of(256);
        let bytes = u64::from(pitch) * u64::from(height);
        let uploads = (0..UPLOADS).map(|_| host.upload_buffer(bytes)).collect::<Option<Vec<_>>>()?;
        let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: bytes,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            ..Default::default()
        };
        let mut card: Option<ID3D12Resource> = None;
        // SAFETY: plain creation of a buffer.
        unsafe {
            host.device
                .CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COMMON, None, &mut card)
                .ok()?;
        }
        Some(Buffers { format, scale, pitch, uploads, card: card?, turn: 0, fresh: false, used: false })
    }

    fn write(&mut self, canvas: &Canvas) {
        let Some(picture) = painted(canvas, self.format, self.scale, self.pitch as usize) else { return };
        self.turn = (self.turn + 1) % UPLOADS;
        // SAFETY: a mapped upload buffer of the picture's size, which the card read frames ago.
        unsafe { std::ptr::copy_nonoverlapping(picture.as_ptr(), self.uploads[self.turn].1, picture.len()) };
        self.fresh = true;
    }
}

/// The menu of a presenter.
pub(super) struct Menu {
    /// The values chosen, by item (as at start until changed).
    values: Vec<String>,
    /// The values at start.
    started: Vec<String>,
    /// The submenu shown (`PAGES`), or the main page.
    page: Option<usize>,
    /// The line picked on the page shown.
    at: usize,
    /// The line picked on the main page, for going back to it.
    main_at: usize,
    note: String,
    changed: bool,
    buffers: Option<Buffers>,
    failed: bool,
}

impl Menu {
    pub(super) fn new() -> Menu {
        // Start the key thread now: F1 must be seen while the menu is closed.
        let _ = keys();
        let values: Vec<String> = ITEMS.iter().map(|i| get(i.var)).collect();
        Menu { started: values.clone(), values, page: None, at: 0, main_at: 0, note: String::new(), changed: true, buffers: None, failed: false }
    }

    fn open() -> bool {
        crate::SETTINGS_MENU_OPEN.load(Ordering::Relaxed)
    }

    /// The items of the submenu shown, by their index in `ITEMS`.
    fn items(&self) -> Vec<usize> {
        match self.page {
            Some(page) => (0..ITEMS.len()).filter(|&i| usize::from(ITEMS[i].page) == page).collect(),
            None => Vec::new(),
        }
    }

    /// Lines on the page shown.
    fn count(&self) -> usize {
        match self.page {
            Some(_) => self.items().len(),
            None => PAGES.len() + ACTIONS.len(),
        }
    }

    /// The value of item `i` as shown, and its mark.
    fn shown(&self, i: usize) -> (String, &'static str) {
        let item = &ITEMS[i];
        let value = &self.values[i];
        let shown = index_of(item, value).map_or(value.to_ascii_uppercase(), |n| item.values[n].1.to_owned());
        let mark = if *value != self.started[i] { if live(item) { "*" } else { "*" } } else { "" };
        (shown, mark)
    }

    /// Changed settings in a submenu, for the main page.
    fn changed_in(&self, page: usize) -> usize {
        (0..ITEMS.len()).filter(|&i| usize::from(ITEMS[i].page) == page && self.values[i] != self.started[i]).count()
    }

    fn canvas(&self) -> Canvas {
        let mut c = Canvas::new();
        // The banner: two colours blended left to right, the title large.
        for x in 0..W {
            let t = x as f32 / (W - 1) as f32;
            let mix = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * t) as u8;
            let colour = [mix(BANNER[0][0], BANNER[1][0]), mix(BANNER[0][1], BANNER[1][1]), mix(BANNER[0][2], BANNER[1][2])];
            c.fill(x, 0, 1, HEADER, colour);
        }
        let title = "JULIO MENU";
        let tw = title.len() as u32 * 18;
        c.text((W - tw) / 2 + 2, 7, title, [0, 0, 0], 3);
        c.text((W - tw) / 2, 5, title, [255, 255, 255], 3);
        let sub = "GTA VI ON PC  -  DLSS EDITION";
        c.text((W - sub.len() as u32 * 6) / 2, 33, sub, [230, 230, 255], 1);
        // The bar: where we are, and which line of how many.
        let y = HEADER;
        c.fill(0, y, W, ROW, BAR);
        let name = self.page.map_or("MAIN MENU", |p| PAGES[p]);
        c.text(6, y + 3, name, GOLD, 1);
        c.text_right(W - 6, y + 3, &format!("{}/{}", self.at + 1, self.count()), TEXT);
        // The lines.
        let total = self.count();
        let first = self.at.saturating_sub(VISIBLE / 2).min(total.saturating_sub(VISIBLE));
        let items = self.items();
        for (row, n) in (first..(first + VISIBLE).min(total)).enumerate() {
            let y = HEADER + ROW + row as u32 * ROW;
            let picked = n == self.at;
            let (bg, fg, dim) = if picked { (PICKED, DARK, [70, 70, 80]) } else { (LINE, TEXT, DIM) };
            c.fill(0, y, W, ROW, bg);
            if picked {
                c.fill(0, y, 3, ROW, BANNER[0]);
            }
            let (label, right, mark): (String, String, &str) = match self.page {
                Some(_) => {
                    let i = items[n];
                    let (shown, mark) = self.shown(i);
                    let live = if live(&ITEMS[i]) { " LIVE" } else { "" };
                    (format!("{}{live}", ITEMS[i].label), format!("< {shown} >"), mark)
                }
                None if n < PAGES.len() => {
                    let changed = self.changed_in(n);
                    let right = if changed > 0 { format!("{changed} CHANGED  >") } else { ">".to_owned() };
                    (PAGES[n].to_owned(), right, "")
                }
                None => (ACTIONS[n - PAGES.len()].to_owned(), String::new(), ""),
            };
            let room = COLUMNS.saturating_sub(right.len() + 2);
            let label: String = label.chars().take(room).collect();
            c.text(8, y + 3, &label, fg, 1);
            c.text_right(W - 6, y + 3, &right, if mark.is_empty() { dim } else { GOLD });
            if !mark.is_empty() {
                c.text(W - 6 - right.len() as u32 * 6 - 8, y + 3, mark, GOLD, 1);
            }
        }
        // The footer: the keys, and a note.
        let y = HEADER + ROW + VISIBLE as u32 * ROW;
        c.fill(0, y, W, 2 * ROW, BAR);
        let keys = if self.page.is_some() { "ENTER/ARROWS CHANGE  BACKSPACE BACK" } else { "ENTER OPENS  F1 OR ESC CLOSES" };
        c.text(6, y + 3, keys, DIM, 1);
        let note = if self.note.is_empty() { "* = CHANGED: APPLIES AT NEXT START UNLESS LIVE" } else { &self.note };
        let note: String = note.chars().take(COLUMNS).collect();
        c.text(6, y + ROW + 2, &note, if self.note.is_empty() { DIM } else { GOLD }, 1);
        c
    }

    /// Changes item `i` by `step` (+1 / -1) through its values.
    fn change(&mut self, i: usize, step: isize) {
        let item = &ITEMS[i];
        let n = item.values.len() as isize;
        let now = index_of(item, &self.values[i]).map_or(-1, |x| x as isize);
        let next = if now < 0 { if step > 0 { 0 } else { n - 1 } } else { (now + step).rem_euclid(n) };
        self.values[i] = item.values[next as usize].0.to_owned();
        if live(item) {
            self.apply_live(i);
        }
        self.note.clear();
    }

    /// With a start that had frame generation on, its amount (and off) changes while running;
    /// from a start without it, turning it on needs the restart (Streamline's swap chain).
    fn apply_live(&self, i: usize) {
        let (var, value) = (ITEMS[i].var, &self.values[i]);
        // SAFETY: the variables changed here are read by this build with
        // std::env::var at each use; Windows' environment block is locked by
        // the process heap's routines, and std holds its own lock.
        unsafe {
            if value.is_empty() {
                std::env::remove_var(var);
            } else {
                std::env::set_var(var, value);
            }
        }
        if var == "VICTORY_FPS_CAP" {
            crate::frame::set_cap(value);
        }
        if var == "VICTORY_PANEL" {
            super::panel::shown().store(!value.is_empty(), Ordering::Relaxed);
        }
    }

    /// Writes the changed values over those in the settings file.
    fn save(&mut self) -> bool {
        let Some(path) = std::env::var_os("VICTORY_MENU_FILE") else {
            self.note = "NO SETTINGS FILE: START THE GAME WITH PLAY.PS1".to_owned();
            return false;
        };
        let mut kept: Vec<(String, String)> = std::fs::read_to_string(&path)
            .unwrap_or_default()
            .lines()
            .filter_map(|l| l.split_once('=').map(|(k, v)| (k.trim().to_owned(), v.trim().to_owned())))
            .filter(|(k, _)| k.starts_with("VICTORY_"))
            .collect();
        for (i, item) in ITEMS.iter().enumerate() {
            if self.values[i] == self.started[i] {
                continue;
            }
            kept.retain(|(k, _)| k != item.var);
            kept.push((item.var.to_owned(), self.values[i].clone()));
        }
        let mut text = String::from("# Saved by the F1 menu; play.ps1 applies these after its own settings (an empty value: unset).\r\n");
        for (k, v) in &kept {
            text.push_str(&format!("{k}={v}\r\n"));
        }
        match std::fs::write(&path, text) {
            Ok(()) => {
                tracing::info!(path = %std::path::Path::new(&path).display(), "settings menu: saved");
                self.started = self.values.clone();
                self.note = "SAVED. APPLIES AT THE NEXT START".to_owned();
                true
            }
            Err(e) => {
                tracing::warn!(error = %e, "settings menu: not saved");
                self.note = "COULD NOT SAVE THE SETTINGS FILE".to_owned();
                false
            }
        }
    }

    /// Starts play.ps1 again in a new console, a few seconds on, and ends this run.
    fn restart(&mut self) {
        use std::os::windows::process::CommandExt;
        let Some(play) = std::env::var_os("VICTORY_MENU_PLAY") else {
            self.note = "SAVED. RESTART PLAY.PS1 YOURSELF".to_owned();
            return;
        };
        let play = play.to_string_lossy().replace('\'', "''");
        let args = get("VICTORY_MENU_ARGS");
        let command = format!("Start-Sleep 3; & '{play}' {args}");
        const CREATE_NEW_CONSOLE: u32 = 0x10;
        match std::process::Command::new("powershell.exe")
            .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &command])
            .creation_flags(CREATE_NEW_CONSOLE)
            .spawn()
        {
            Ok(_) => {
                tracing::info!(command, "settings menu: restarting");
                // Ended at once: std::process::exit runs the DLLs' unloading, and with Streamline
                // loaded that never came back (11/26: a windowless leftover with one thread
                // and 27 GB, which also kept the new build from being put in place).
                // SAFETY: this process, with nothing of its own left to save.
                unsafe {
                    use windows_sys::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
                    TerminateProcess(GetCurrentProcess(), 0);
                }
                std::process::exit(0);
            }
            Err(e) => {
                tracing::warn!(error = %e, "settings menu: restart failed");
                self.note = "SAVED, BUT THE RESTART FAILED".to_owned();
            }
        }
    }

    /// Empties the settings file: play.ps1's own settings at the next start.
    fn reset(&mut self) {
        if let Some(path) = std::env::var_os("VICTORY_MENU_FILE") {
            let _ = std::fs::remove_file(path);
        }
        self.note = "RESET. PLAY DEFAULTS AT THE NEXT START".to_owned();
    }

    /// A frame was presented: the keys pressed since the last one.
    pub(super) fn frame(&mut self) {
        let pressed = std::mem::take(&mut *keys().lock().unwrap_or_else(|e| e.into_inner()));
        if pressed.is_empty() {
            return;
        }
        for vk in pressed {
            let open = Self::open();
            if vk == VK_F1 || (open && vk == VK_ESCAPE && self.page.is_none()) {
                crate::SETTINGS_MENU_OPEN.store(!open && vk == VK_F1, Ordering::Relaxed);
                self.note.clear();
                self.changed = true;
                continue;
            }
            if !open {
                continue;
            }
            let total = self.count().max(1);
            match vk {
                VK_UP => self.at = (self.at + total - 1) % total,
                VK_DOWN => self.at = (self.at + 1) % total,
                VK_BACK | VK_ESCAPE => {
                    if self.page.take().is_some() {
                        self.at = self.main_at;
                    }
                }
                VK_LEFT | VK_RIGHT | VK_RETURN if self.page.is_some() => {
                    let i = self.items()[self.at];
                    self.change(i, if vk == VK_LEFT { -1 } else { 1 });
                }
                VK_RETURN if self.at < PAGES.len() => {
                    self.main_at = self.at;
                    self.page = Some(self.at);
                    self.at = 0;
                    self.note.clear();
                }
                VK_RETURN => match self.at - PAGES.len() {
                    0 => {
                        if self.save() {
                            self.restart();
                        }
                    }
                    1 => {
                        self.save();
                    }
                    2 => self.reset(),
                    _ => crate::SETTINGS_MENU_OPEN.store(false, Ordering::Relaxed),
                },
                _ => {}
            }
            self.changed = true;
        }
    }

    /// Records the copy of the box onto `back` (in the copy-destination state).
    pub(super) fn draw(&mut self, host: &Host, list: &HostList, back: &ID3D12Resource, (width, height): (u32, u32), format: DXGI_FORMAT) {
        if !Self::open() || self.failed {
            return;
        }
        let _ours = crate::replay::record::unrecorded();
        let scale = (height / 540).max(1);
        if self.buffers.as_ref().is_none_or(|b| (b.format, b.scale) != (format, scale)) {
            std::mem::forget(self.buffers.take());
            self.buffers = Buffers::new(host, format, scale);
            self.failed = self.buffers.is_none();
            self.changed = true;
        }
        let canvas = if self.changed { Some(self.canvas()) } else { None };
        let Some(buffers) = &mut self.buffers else { return };
        if let Some(canvas) = canvas {
            self.changed = false;
            buffers.write(&canvas);
        }
        let (w, h) = size(scale);
        let (w, h) = (w.min(width), h.min(height));
        // Top left, as the GTA V menus sit.
        let (x, y) = ((width / 32).min(width - w), (height / 18).min(height - h));
        let list = &list.list;
        // SAFETY: an open list and live resources; the box lies within both.
        unsafe {
            if std::mem::take(&mut buffers.fresh) {
                if std::mem::replace(&mut buffers.used, true) {
                    list.ResourceBarrier(&[transition(&buffers.card, D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_COPY_DEST)]);
                }
                list.CopyResource(&buffers.card, &buffers.uploads[buffers.turn].0);
                list.ResourceBarrier(&[transition(&buffers.card, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
            }
            let from = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(&buffers.card),
                Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                    PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                        Offset: 0,
                        Footprint: D3D12_SUBRESOURCE_FOOTPRINT { Format: format, Width: size(scale).0, Height: size(scale).1, Depth: 1, RowPitch: buffers.pitch },
                    },
                },
            };
            let to = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(back),
                Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
            };
            let part = D3D12_BOX { left: 0, top: 0, front: 0, right: w, bottom: h, back: 1 };
            list.CopyTextureRegion(&to, x, y, 0, &from, Some(&part));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn menu() -> Menu {
        let values: Vec<String> = ITEMS.iter().map(|i| i.values[0].0.to_owned()).collect();
        Menu { started: values.clone(), values, page: None, at: 0, main_at: 0, note: String::new(), changed: false, buffers: None, failed: false }
    }

    #[test]
    fn every_label_and_value_has_letters_for_it() {
        let texts = ITEMS.iter().flat_map(|i| std::iter::once(i.label).chain(i.values.iter().map(|v| v.1)));
        for t in texts.chain(PAGES).chain(ACTIONS) {
            for c in t.bytes() {
                assert_ne!(glyph(c.to_ascii_uppercase()), glyph(b'#'), "{t}: {}", c as char);
            }
        }
        assert!(ITEMS.iter().all(|i| usize::from(i.page) < PAGES.len()));
    }

    #[test]
    fn every_page_draws() {
        let mut m = menu();
        let _ = m.canvas();
        for p in 0..PAGES.len() {
            m.page = Some(p);
            for at in 0..m.count() {
                m.at = at;
                let _ = m.canvas();
            }
        }
    }

    #[test]
    fn values_cycle_both_ways() {
        let mut m = menu();
        let n = ITEMS[0].values.len();
        for _ in 0..n {
            m.change(0, 1);
        }
        assert_eq!(m.values[0], ITEMS[0].values[0].0);
        m.change(0, -1);
        assert_eq!(m.values[0], ITEMS[0].values[n - 1].0);
    }
}
