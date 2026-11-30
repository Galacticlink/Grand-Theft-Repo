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

use super::font::glyph;
use super::{Host, HostList, transition};

/// The panel in its own pixels (times the scale on the screen).
const W: u32 = 300;
const HEADER: u32 = 46;
const ROW: u32 = 13;
/// The most lines shown at once (more scroll); a page with fewer is that
/// much shorter ([`Menu::rows`]).
const VISIBLE: usize = 28;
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

const UNSET_ON: &[(&str, &str)] = &[("", "OFF"), ("1", "ON")];

/// The submenus of the main page, by `Item::page`.
const PAGES: [&str; 6] = ["GRAPHICS AND DLSS", "FRAME RATE", "LIGHTING", "PICTURE", "CONTROLS", "ENGINE (ADVANCED)"];

const ON_UNSET: &[(&str, &str)] = &[("1", "ON"), ("", "OFF")];
const ON_OFF: &[(&str, &str)] = &[("1", "ON"), ("0", "OFF")];
const STAGES: &[(&str, &str)] = &[("2", "2"), ("1", "1"), ("0", "0 OFF")];

/// The first value of each is what the launcher starts with.
#[rustfmt::skip]
const ITEMS: &[Item] = &[
    Item { page: 0, var: "VICTORY_MENU_DLSS", label: "DLSS", values: &[("quality", "QUALITY"), ("balanced", "BALANCED"), ("performance", "PERFORMANCE"), ("dlaa", "DLAA (NATIVE)"), ("off", "OFF")], live: false },
    Item { page: 0, var: "VICTORY_MENU_RES", label: "RESOLUTION", values: &[("1440", "2560X1440"), ("4k", "3840X2160 (4K)"), ("1080to1440", "1080P TO 1440P")], live: false },
    Item { page: 0, var: "VICTORY_DLSS_PRESET", label: "DLSS MODEL", values: &[("k", "K (SHARP, LESS FLICKER)"), ("", "DRIVER DEFAULT"), ("j", "J"), ("m", "M"), ("l", "L")], live: false },
    Item { page: 0, var: "VICTORY_DLSS_SHARPNESS", label: "DLSS SHARPNESS", values: &[("", "0"), ("0.25", "0.25"), ("0.5", "0.5"), ("0.75", "0.75"), ("1", "1")], live: true },
    Item { page: 0, var: "VICTORY_ADAPTER", label: "GRAPHICS CARD", values: &[("", "WINDOWS DEFAULT"), ("#0", "CARD 0"), ("#1", "CARD 1"), ("#2", "CARD 2")], live: false },
    Item { page: 0, var: "VICTORY_MENU_CONSOLE", label: "CONSOLE", values: &[("series-x", "SERIES X"), ("series-s", "SERIES S (FASTER)")], live: false },
    Item { page: 1, var: "VICTORY_MENU_FRAMEGEN", label: "FRAME GENERATION", values: &[("0", "OFF"), ("2", "2X (RTX 40)"), ("3", "3X (RTX 50)"), ("4", "4X (RTX 50)"), ("5", "5X (RTX 50)"), ("6", "6X (RTX 50)")], live: false },
    Item { page: 1, var: "VICTORY_MENU_FPS", label: "FRAME RATE CAP", values: &[("1000", "NONE"), ("120", "120"), ("60", "60"), ("30", "30 (THE GAME)")], live: true },
    Item { page: 1, var: "VICTORY_FPS_LINE", label: "FPS AT THE TOP", values: &[("", "OFF"), ("1", "ON")], live: true },
    Item { page: 1, var: "VICTORY_PANEL", label: "STATS PANEL (F3)", values: &[("1", "ON"), ("0", "OFF")], live: true },
    Item { page: 1, var: "VICTORY_PANEL_SCALE", label: "STATS PANEL SIZE", values: &[("", "NORMAL"), ("small", "SMALL"), ("large", "LARGE"), ("double", "DOUBLE")], live: true },
    Item { page: 1, var: "VICTORY_PANEL_OPACITY", label: "STATS PANEL BACKGROUND", values: &[("", "SOLID"), ("75", "75%"), ("50", "50%"), ("25", "25%"), ("0", "NONE (TEXT ONLY)")], live: true },
    Item { page: 1, var: "VICTORY_FULLSCREEN", label: "FULLSCREEN (NO BORDER)", values: UNSET_ON, live: false },
    Item { page: 2, var: "VICTORY_AMBIENT", label: "LIGHT ESTIMATE", values: &[("0.8", "0.8"), ("1", "1.0 BRIGHTER"), ("0.5", "0.5 DARKER"), ("", "OFF")], live: true },
    Item { page: 2, var: "VICTORY_GLASS_SSR", label: "GLASS REFLECTIONS (WINDOWS)", values: &[("", "OFF"), ("1", "ON (TEST)")], live: false },
    Item { page: 2, var: "VICTORY_REFLECT_STANDIN", label: "REFLECTIONS (FLOORS, CARS)", values: &[("", "ON (DEFAULT)"), ("0.5", "HALF"), ("off", "OFF")], live: true },
    Item { page: 2, var: "VICTORY_REFLECT_GLASS", label: "GLASS REFLECTIONS LIGHT", values: &[("", "ON (DEFAULT)"), ("0.5", "HALF"), ("off", "OFF")], live: true },
    Item { page: 2, var: "VICTORY_REFLECT_WATER", label: "WATER REFLECTIONS LIGHT", values: &[("", "ON (DEFAULT)"), ("0.5", "HALF"), ("off", "OFF")], live: true },
    Item { page: 2, var: "VICTORY_REFLECT_RAYMISS", label: "NO SKY GLOW IN REFLECTIONS", values: &[("", "ON (DEFAULT)"), ("off", "OFF")], live: true },
    Item { page: 2, var: "VICTORY_AMBIENT_LIGHTS", label: "LAMPS LIGHT ROOMS (NIGHT)", values: &[("", "ON (DEFAULT)"), ("2", "STRONGER"), ("0.5", "WEAKER"), ("off", "OFF")], live: true },
    Item { page: 2, var: "VICTORY_AMBIENT_SECONDARY", label: "LIGHT IN PAUSE, WARDROBE, MIRRORS", values: &[("", "ON (DEFAULT)"), ("off", "OFF")], live: true },
    Item { page: 2, var: "VICTORY_AMBIENT_CAMERA", label: "LIGHT USES REAL CAMERA", values: &[("", "ON (DEFAULT)"), ("off", "OFF")], live: true },
    Item { page: 2, var: "VICTORY_LASER_DEPTH", label: "LASER SIGHTS STOP AT WALLS", values: &[("", "ON (DEFAULT)"), ("off", "OFF")], live: true },
    Item { page: 2, var: "VICTORY_PARTICLE_DEPTH", label: "SPARKS AND DEBRIS HIT THE GROUND", values: &[("", "ON (DEFAULT)"), ("off", "OFF")], live: true },
    Item { page: 2, var: "VICTORY_AMBIENT_AIR", label: "FOG CAP", values: &[("1.0", "1.0"), ("0.75", "0.75 THINNER"), ("0.5", "0.5 THINNEST"), ("1.5", "1.5"), ("2", "2"), ("", "NONE")], live: true },
    Item { page: 2, var: "VICTORY_AMBIENT_ALPHA", label: "GLASS AND SMOKE GLOW CAP", values: &[("", "2 (DEFAULT)"), ("1.5", "1.5 DIMMER"), ("3", "3 BRIGHTER"), ("off", "OFF")], live: true },
    Item { page: 2, var: "VICTORY_BVH_MISS", label: "NO PURPLE PLANTS (RAYS MISS)", values: &[("1", "ON (DEFAULT)"), ("", "OFF")], live: false },
    Item { page: 2, var: "VICTORY_WATER_LIGHT", label: "WATER LIGHT", values: &[("", "OFF (NO DARK BLOCKS)"), ("1", "ON (TEAL WATER)"), ("a", "HALF A (TEST)"), ("b", "HALF B (TEST)")], live: false },
    Item { page: 2, var: "VICTORY_BVH_BUILDER", label: "RAY TRACING (ON: NEXT START)", values: UNSET_ON, live: true },
    Item { page: 3, var: "VICTORY_LEAVE_OUT", label: "HEAT HAZE AND DECALS", values: &[("02384a60fda6f2d0,731a39171b568298", "LEFT OUT"), ("", "RUN (SLOWER)")], live: false },
    Item { page: 3, var: "VICTORY_EARLY_DEPTH", label: "EARLY DEPTH TEST", values: ON_UNSET, live: false },
    // The title's own detail settings (VictoryHydra's engine knobs, victory-loader engine.rs); stock first.
    Item { page: 3, var: "VICTORY_VRS", label: "SHADING RATE (VRS)", values: &[("", "FULL"), ("soft", "SOFT EDGES (FASTER)"), ("2x2", "HALF (FASTEST, SOFTER)")], live: false },
    Item { page: 3, var: "VICTORY_LOD_SCALE", label: "DETAIL DISTANCE", values: &[("", "STOCK"), ("1.0", "FAR (LESS POP-IN)"), ("0.5", "NEAR (FASTER)"), ("0.35", "NEARER"), ("0.25", "NEAREST (FASTEST)")], live: false },
    Item { page: 3, var: "VICTORY_SMALL_CULL", label: "SMALL FAR OBJECTS", values: &[("", "STOCK"), ("2.0", "FEWER (FASTER)"), ("3.0", "FEWEST (FASTEST)"), ("0.5", "MORE (SLOWER)")], live: false },
    Item { page: 3, var: "VICTORY_VEHICLE_LOD_BIAS", label: "CAR DETAIL", values: &[("", "STOCK"), ("-1.0", "HIGHER"), ("1.5", "LOWER (FASTER)")], live: false },
    Item { page: 3, var: "VICTORY_LOW_VOLUMETRIC", label: "FOG AND LIGHT SHAFTS", values: &[("", "STOCK"), ("1", "LOWER (FASTER)")], live: false },
    Item { page: 3, var: "VICTORY_LOW_SHADOWS", label: "SHADOW SIZE", values: &[("", "STOCK"), ("2048", "2048 SHARPER"), ("1280", "1280 FASTER"), ("1024", "1024 FASTEST")], live: false },
    Item { page: 3, var: "VICTORY_TREE_QUALITY", label: "TREE DETAIL", values: &[("", "STOCK"), ("ultra", "ULTRA (LESS POP-IN)"), ("high", "HIGH"), ("med", "MEDIUM (FASTER)"), ("low", "LOW (FASTEST)")], live: false },
    Item { page: 3, var: "VICTORY_TREE_TESS", label: "TREE TESSELLATION", values: &[("", "STOCK"), ("off", "OFF (FASTER)")], live: false },
    Item { page: 3, var: "VICTORY_GRASS_SHADOWS", label: "GRASS SHADOWS", values: &[("", "STOCK"), ("off", "LOW (FASTER)")], live: false },
    Item { page: 3, var: "VICTORY_SHADOW_EXTRAS", label: "GLASS AND PARTICLE SHADOWS", values: &[("", "STOCK"), ("off", "OFF (FASTER)")], live: false },
    Item { page: 3, var: "VICTORY_VOLUMETRIC_QUALITY", label: "FOG AND LIGHT SHAFT QUALITY", values: &[("", "STOCK"), ("ultra", "ULTRA"), ("high", "HIGH"), ("med", "MEDIUM (FASTER)"), ("low", "LOW (FASTEST)")], live: false },
    Item { page: 3, var: "VICTORY_TESS_LOW", label: "GROUND TESSELLATION", values: &[("", "STOCK"), ("1", "LOW (FASTER)")], live: false },
    Item { page: 3, var: "VICTORY_SMALL_WHEN_FULL", label: "FULL CARD: BLURRY NOT BLACK", values: &[("", "ON"), ("0", "OFF")], live: false },
    Item { page: 3, var: "VICTORY_SMALL_COPY_KB", label: "BLURRY TEXTURE SIZE (TREES)", values: &[("", "256 KB"), ("512", "512 KB"), ("1024", "1 MB (TEST)")], live: false },
    Item { page: 3, var: "VICTORY_NULL_SAMPLER_LINEAR", label: "LINEAR STAND-IN SAMPLER", values: &[("", "OFF"), ("1", "ON")], live: false },
    Item { page: 3, var: "VICTORY_RECHECK_EVERY", label: "TEXTURE RECHECK", values: &[("300", "EVERY 300 FRAMES"), ("60", "EVERY 60 FRAMES"), ("15", "EVERY 15 FRAMES"), ("0", "OFF")], live: false },
    Item { page: 3, var: "VICTORY_TEXTURE_NO_WAIT", label: "TEXTURE NO WAIT", values: &[("0", "OFF (NO RAINBOW)"), ("1", "ON (FASTER)")], live: false },
    Item { page: 4, var: "VICTORY_MNK_BINDINGS", label: "MOUSE AND KEYBOARD", values: &[("", "OFF (CONTROLLER)"), ("1", "ON (BINDINGS.INI)")], live: false },
    Item { page: 4, var: "VICTORY_MOUSE_CAPTURE", label: "MOUSE CAPTURE", values: UNSET_ON, live: false },
    Item { page: 4, var: "VICTORY_IME_ENGLISH", label: "ENGLISH KEYBOARD", values: UNSET_ON, live: false },
    Item { page: 5, var: "VICTORY_WC_NO_BACK", label: "SKIP BIG COPY-BACKS", values: ON_UNSET, live: false },
    Item { page: 5, var: "VICTORY_FRONT_SIFT", label: "SKIP UNCHANGED COPIES EARLY", values: ON_UNSET, live: false },
    Item { page: 5, var: "VICTORY_FLUSH_SIFT", label: "SKIP UNCHANGED COPIES IN STEPS", values: ON_UNSET, live: false },
    Item { page: 5, var: "VICTORY_SOFT_VIEWS", label: "SOFT VIEWS (NO CUT FREEZES)", values: &[("copies", "ON"), ("", "OFF")], live: false },
    Item { page: 5, var: "VICTORY_RELAY", label: "RELAY", values: STAGES, live: false },
    Item { page: 5, var: "VICTORY_CARD_STEPS", label: "CARD STEPS", values: STAGES, live: false },
    Item { page: 5, var: "VICTORY_INDIRECT_BATCH", label: "INDIRECT BATCH", values: STAGES, live: false },
    Item { page: 5, var: "VICTORY_CARD_BUFFERS_MIN_KB", label: "CARD COMPARES FROM KB", values: &[("64", "64"), ("1024", "1024")], live: false },
    Item { page: 5, var: "VICTORY_CARD_CPU_HEAP", label: "PAGEABLE COPIES (LESS RAM)", values: &[("1", "ON"), ("0", "OFF")], live: false },
    Item { page: 5, var: "VICTORY_WINDOW_KB", label: "MEMORY WINDOW SIZE (LESS RAM)", values: &[("1024", "1 MB"), ("4096", "4 MB (OLD)"), ("256", "256 KB (SLOWER)")], live: false },
    // Julio (11/29, RAM): VIctyx's shared prelude pool (they measured about 2 GB less private memory).
    Item { page: 5, var: "VICTORY_PRELUDE_POOL", label: "SHARED PRELUDES (LESS RAM)", values: &[("", "ON"), ("0", "OFF")], live: false },
    // Julio (11/29, RAM): VIctory-NVIDIA 1b4b6cd4e: idle lists and big fetch buffers let go under memory pressure, list scratch shared at landing.
    Item { page: 5, var: "VICTORY_IDLE_RECLAIM", label: "FREE IDLE LISTS WHEN RAM IS LOW", values: &[("", "ON"), ("0", "OFF")], live: false },
    Item { page: 5, var: "VICTORY_SCRATCH_AT_LANDING", label: "REUSE LIST SCRATCH EARLY", values: &[("", "ON"), ("0", "OFF")], live: false },
    Item { page: 5, var: "VICTORY_DSTORAGE_BUFFERS", label: "STREAMING BUFFER REUSE (FASTER LOADS)", values: &[("", "ON"), ("0", "OFF")], live: false },
    Item { page: 5, var: "VICTORY_ALLOCATOR_TRIM", label: "REFRESH COMMAND MEMORY (LESS RAM)", values: &[("", "OFF"), ("1", "ON (TEST)")], live: false },
    Item { page: 5, var: "VICTORY_WC_BAR", label: "WRITE-COMBINED COPIES ON CARD", values: &[("", "OFF"), ("1", "ON (TEST)")], live: false },
    Item { page: 5, var: "VICTORY_SAMPLED_MARKS", label: "TRACK TEXTURE USE (LESS VRAM+RAM)", values: &[("1", "ON (DEFAULT)"), ("0", "OFF (VRAM GROWS)")], live: false },
    Item { page: 5, var: "VICTORY_SLOT_EVICT", label: "FREE OLD TEXTURES WHEN CARD IS FULL", values: &[("", "ON"), ("0", "OFF")], live: false },
    Item { page: 5, var: "VICTORY_SWEEP_UNMAPPED", label: "FREE TEXTURES YOU DROVE AWAY FROM", values: &[("", "ON"), ("0", "OFF")], live: false },
    Item { page: 5, var: "VICTORY_CARD_WINDOWS_MB", label: "CARD ROOM FOR WINDOWS", values: &[("", "AUTO (1 GB)"), ("2048", "2 GB"), ("3072", "3 GB"), ("0", "OFF")], live: false },
    Item { page: 5, var: "VICTORY_INPLACE", label: "GAME MEMORY IN PLACE (LESS RAM)", values: &[("", "OFF"), ("1", "ON (TEST)")], live: false },
    Item { page: 5, var: "VICTORY_RESIDENCY_HIGH", label: "KEEP TARGETS ON CARD", values: &[("", "OFF"), ("1", "ON (TEST)")], live: false },
    Item { page: 5, var: "VICTORY_ROOM_REAL", label: "TEXTURE ROOM GUARD", values: &[("", "ON"), ("0", "OFF")], live: false },
    Item { page: 5, var: "VICTORY_MENU_MEMORY", label: "MEMORY PROFILE", values: &[("", "AUTO"), ("low", "LOW RAM/VRAM"), ("normal", "NORMAL")], live: false },
    Item { page: 5, var: "VICTORY_SECTION_MB", label: "MEMORY SECTIONS (FAST)", values: &[("", "2 MB (DEFAULT)"), ("0", "OFF")], live: false },
    Item { page: 5, var: "VICTORY_PORT_CONSTANTS", label: "CONSTANTS HEAP IN PLACE", values: UNSET_ON, live: false },
    // Julio (11/29): the rest of the engine switches the launcher sets, as his other build's menu had them.
    Item { page: 5, var: "VICTORY_D3D12_DRED", label: "CRASH BREADCRUMBS", values: &[("", "OFF"), ("light", "LIGHT")], live: false },
    Item { page: 5, var: "VICTORY_THIN", label: "THIN", values: ON_OFF, live: false },
    Item { page: 5, var: "VICTORY_JOIN_PARTS", label: "JOIN PARTS", values: &[("8", "8"), ("4", "4"), ("16", "16"), ("1", "1")], live: false },
    Item { page: 5, var: "VICTORY_JOIN_COPIES", label: "JOIN COPIES", values: ON_OFF, live: false },
    Item { page: 5, var: "VICTORY_RELAY_COPY", label: "RELAY COPY QUEUE", values: ON_OFF, live: false },
    Item { page: 5, var: "VICTORY_FETCH_CHECK", label: "FETCH CHECK", values: &[("", "OFF"), ("1", "ON")], live: false },
    Item { page: 5, var: "VICTORY_WIDE_BACK", label: "WIDE COPY BACK", values: ON_OFF, live: false },
    Item { page: 5, var: "VICTORY_UPLOAD_AHEAD", label: "UPLOAD AHEAD", values: ON_OFF, live: false },
    Item { page: 5, var: "VICTORY_INDIRECT_WINDOW", label: "INDIRECT WINDOW", values: ON_OFF, live: false },
    Item { page: 5, var: "VICTORY_CARD_REHASH_RUNS", label: "CARD REHASH RUNS", values: ON_OFF, live: false },
    Item { page: 5, var: "VICTORY_MAP_THREADS", label: "MAP THREADS", values: ON_OFF, live: false },
    Item { page: 5, var: "VICTORY_TITLE_PRIORITIES", label: "TITLE THREAD PRIORITIES", values: &[("", "OURS"), ("0", "AS THE GAME SETS")], live: false },
    Item { page: 5, var: "VICTORY_CARD_AWAKE", label: "KEEP CARD AWAKE", values: &[("", "OFF (FASTER)"), ("1", "ON")], live: false },
    Item { page: 5, var: "VICTORY_SHOW_AFTER", label: "SHOW AFTER", values: ON_OFF, live: false },
    Item { page: 5, var: "VICTORY_ASK_FIRST", label: "ASK FIRST (FASTER)", values: &[("", "ON"), ("0", "OFF")], live: false },
    Item { page: 5, var: "VICTORY_PIPELINE_WAIT_MS", label: "SHADER WAIT MS", values: &[("", "500"), ("1000", "1000"), ("10000", "10000"), ("0", "0 SKIP")], live: false },
    Item { page: 5, var: "VICTORY_DYNAMIC_SLOTS", label: "DESCRIPTOR SLOTS", values: &[("196608", "196608 (FACES)"), ("131072", "131072"), ("262144", "262144"), ("393216", "393216 (FEWER DROPS)"), ("524288", "524288")], live: false },
    Item { page: 5, var: "VICTORY_CARD_BUFFERS_MB", label: "CARD BUFFERS MB", values: &[("", "AUTO"), ("512", "512"), ("1024", "1024"), ("1536", "1536"), ("2048", "2048")], live: false },
];

/// The lines after the settings.
const ACTIONS: [&str; 6] = ["ULTRA PERFORMANCE (ALL LOW)", "SAVE AND RESTART NOW", "SAVE FOR NEXT START", "SAVE AND CLOSE GAME", "RESET ALL TO PLAY DEFAULTS", "CLOSE"];

/// What ULTRA PERFORMANCE picks (Julio, 11/29: one choice for slow PCs):
/// Series S's picture, DLSS performance, no ray tracing or water light, the
/// title's detail settings at their lowest, the low memory profile.
const ULTRA_PERFORMANCE: &[(&str, &str)] = &[
    ("VICTORY_MENU_CONSOLE", "series-s"),
    ("VICTORY_MENU_DLSS", "performance"),
    ("VICTORY_MENU_FPS", "1000"),
    ("VICTORY_BVH_BUILDER", ""),
    ("VICTORY_WATER_LIGHT", ""),
    ("VICTORY_AMBIENT_LIGHTS", "off"),
    ("VICTORY_LEAVE_OUT", "02384a60fda6f2d0,731a39171b568298"),
    ("VICTORY_VRS", "soft"),
    ("VICTORY_LOD_SCALE", "0.5"),
    ("VICTORY_SMALL_CULL", "2.0"),
    ("VICTORY_VEHICLE_LOD_BIAS", "1.5"),
    ("VICTORY_LOW_SHADOWS", "1024"),
    ("VICTORY_LOW_VOLUMETRIC", "1"),
    ("VICTORY_TREE_TESS", "off"),
    ("VICTORY_GRASS_SHADOWS", "off"),
    ("VICTORY_SHADOW_EXTRAS", "off"),
    ("VICTORY_TESS_LOW", "1"),
    ("VICTORY_TEXTURE_NO_WAIT", "1"),
    ("VICTORY_MENU_MEMORY", "low"),
];

fn get(var: &str) -> String {
    std::env::var(var).unwrap_or_default()
}

/// Whether a change of `item` shows at once.
fn live(item: &Item) -> bool {
    item.live || (item.var == "VICTORY_MENU_FRAMEGEN" && crate::streamline::framegen_live())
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

pub(super) type Rgb = [u8; 3];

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
pub(super) fn encoded(format: DXGI_FORMAT, [r, g, b]: Rgb) -> Option<Vec<u8>> {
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

    /// Lines this page shows: as many as it has, up to [`VISIBLE`] (Julio:
    /// the menu grows with the page, a short page stays short).
    fn rows(&self) -> usize {
        self.count().clamp(1, VISIBLE)
    }

    /// The menu's height in its own pixels for this page.
    fn height(&self) -> u32 {
        HEADER + ROW + self.rows() as u32 * ROW + 2 * ROW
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
        let title = "GTREPO MENU";
        let tw = title.len() as u32 * 18;
        c.text((W - tw) / 2 + 2, 7, title, [0, 0, 0], 3);
        c.text((W - tw) / 2, 5, title, [255, 255, 255], 3);
        let sub = "GTA VI ON PC  -  SERIES X DLSS";
        c.text((W - sub.len() as u32 * 6) / 2, 33, sub, [230, 230, 255], 1);
        // The bar: where we are, and which line of how many.
        let y = HEADER;
        c.fill(0, y, W, ROW, BAR);
        let name = self.page.map_or("MAIN MENU", |p| PAGES[p]);
        c.text(6, y + 3, name, GOLD, 1);
        c.text_right(W - 6, y + 3, &format!("{}/{}", self.at + 1, self.count()), TEXT);
        // The lines.
        let total = self.count();
        let rows = self.rows();
        let first = self.at.saturating_sub(rows / 2).min(total.saturating_sub(rows));
        let items = self.items();
        for (row, n) in (first..(first + rows).min(total)).enumerate() {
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
        let y = HEADER + ROW + rows as u32 * ROW;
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
        match var {
            // Off (0) or the frames shown for each one rendered, from the next present on.
            "VICTORY_MENU_FRAMEGEN" => crate::streamline::set_framegen(value.parse().unwrap_or(0)),
            "VICTORY_PANEL" => super::panel::shown().store(value == "1", Ordering::Relaxed),
            "VICTORY_PANEL_SCALE" => super::panel::set_size(value),
            "VICTORY_PANEL_OPACITY" => super::panel::set_opacity(value),
            "VICTORY_FPS_LINE" => super::panel::fps_line().store(value == "1", Ordering::Relaxed),
            "VICTORY_DLSS_SHARPNESS" => crate::streamline::set_sharpness(value.parse().unwrap_or(0.0)),
            v if v.starts_with("VICTORY_AMBIENT") || v.starts_with("VICTORY_REFLECT_") || v == "VICTORY_LASER_DEPTH" || v == "VICTORY_PARTICLE_DEPTH" => crate::live::reload(v),
            "VICTORY_MENU_FPS" => crate::frame::set_rate(value.parse().unwrap_or(1000)),
            // Off at once; on again only in a run that started with it.
            "VICTORY_BVH_BUILDER" => crate::pipeline::pause_ray_tracing(value != "1"),
            _ => {}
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

    /// Picks [`ULTRA_PERFORMANCE`]'s values (those that change at once do).
    fn ultra_performance(&mut self) {
        for &(var, value) in ULTRA_PERFORMANCE {
            if let Some(i) = ITEMS.iter().position(|it| it.var == var)
                && self.values[i] != value
            {
                self.values[i] = value.to_owned();
                if live(&ITEMS[i]) {
                    self.apply_live(i);
                }
            }
        }
        self.note = "ULTRA PERFORMANCE PICKED: SAVE AND RESTART".to_owned();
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
                    0 => self.ultra_performance(),
                    1 => {
                        if self.save() {
                            self.restart();
                        }
                    }
                    2 => {
                        self.save();
                    }
                    // (trustno1-coder/VIctory-NVIDIA cec481f45: saves and ends the process;
                    // progress since the last game save is lost.)
                    3 => {
                        if self.save() {
                            tracing::info!("settings menu: saved, closing the game");
                            // SAFETY: this process, with nothing of its own left to save.
                            #[cfg(windows)]
                            unsafe {
                                use windows_sys::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
                                TerminateProcess(GetCurrentProcess(), 0);
                            }
                            std::process::exit(0);
                        }
                    }
                    4 => self.reset(),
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
        #[cfg(feature = "diagnostics")]
        let _ours = crate::replay::record::unrecorded();
        let scale = (height / 540).max(1);
        if self.buffers.as_ref().is_none_or(|b| (b.format, b.scale) != (format, scale)) {
            std::mem::forget(self.buffers.take());
            self.buffers = Buffers::new(host, format, scale);
            self.failed = self.buffers.is_none();
            self.changed = true;
        }
        let canvas = if self.changed { Some(self.canvas()) } else { None };
        let page_height = self.height();
        let Some(buffers) = &mut self.buffers else { return };
        if let Some(canvas) = canvas {
            self.changed = false;
            buffers.write(&canvas);
        }
        let (w, h) = size(scale);
        // (The page's own height: the buffers are the tallest page's.)
        let h = h.min(page_height * scale);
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
