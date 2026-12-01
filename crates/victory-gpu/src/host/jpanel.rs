//! The run's numbers on the picture, in every build (`VICTORY_PANEL=1`; off
//! by default; F3 or the settings menu shows and hides it while our window
//! has the focus; the time spent recording is counted in diagnostics builds
//! only): white
//! text on a black box in the upper left corner of what is shown, so that a
//! screenshot carries them, with what it costs itself on the submitting
//! thread. Made again twice a second from the counters of
//! the frame-rate line, memory and textures; a frame itself only copies the
//! box out of a buffer in the card's memory. Copied onto the swap chain's
//! buffer, behind the title's picture: saved frames and the frame recorder
//! see the title's own.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_F3};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

use super::font::{colours, glyph};
use super::{Host, HostList, transition};

/// How often the numbers change.
const EVERY: Duration = Duration::from_millis(500);

/// A character's dots, and with the space beside and below it.
const GLYPH: (u32, u32) = (5, 7);
const CELL: (u32, u32) = (6, 9);
/// Characters in a line, lines, and the box's rim in dots.
const COLUMNS: u32 = 46;
/// Lines at most: the text, the cores' bars and the frame-time graph's rows.
const LINES: u32 = 18;
/// The frame-time graph's rows (the last lines), and the frames it shows.
const GRAPH_ROWS: u8 = 3;
const HISTORY: usize = 120;
const RIM: u32 = 3;

/// The texts are put into one of these in turn: the card reads the others,
/// at most half a second old.
const UPLOADS: usize = 4;

fn asked() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::switch::on("VICTORY_PANEL"))
}

/// Whether it is shown now.
pub(super) fn shown() -> &'static AtomicBool {
    static SHOWN: OnceLock<AtomicBool> = OnceLock::new();
    SHOWN.get_or_init(|| AtomicBool::new(asked()))
}

/// Whether, with the panel hidden, its frame-rate line alone is shown at the
/// top right (`VICTORY_FPS_LINE=1`; the menu changes it at once).
pub(super) fn fps_line() -> &'static AtomicBool {
    static ON: OnceLock<AtomicBool> = OnceLock::new();
    ON.get_or_init(|| AtomicBool::new(std::env::var_os("VICTORY_FPS_LINE").is_some_and(|v| v == "1")))
}

/// Whether the frame-time graph is shown under the numbers (`VICTORY_PANEL_GRAPH=0`: not; the
/// F1 menu changes it at once).
pub(super) fn graph_on() -> &'static AtomicBool {
    static ON: OnceLock<AtomicBool> = OnceLock::new();
    ON.get_or_init(|| AtomicBool::new(std::env::var_os("VICTORY_PANEL_GRAPH").is_none_or(|v| v != "0")))
}

/// A line of bars: `marker` (1 to [`GRAPH_ROWS`]: a row of the frame-time graph, 4: the cores'
/// one-row bars), then a height in dots (`b'0'` + n) for each dot column of the box.
fn bars_line(marker: u8, heights: &[u8]) -> String {
    let mut line = String::with_capacity(heights.len() + 1);
    line.push(marker as char);
    for &h in heights {
        line.push((b'0' + h.min(60)) as char);
    }
    line
}

/// Whether anything of it is drawn.
fn any() -> bool {
    shown().load(Ordering::Relaxed) || fps_line().load(Ordering::Relaxed)
}

/// F3 was pressed since the last call, with one of our windows in front.
fn pressed() -> bool {
    static DOWN: AtomicBool = AtomicBool::new(false);
    // SAFETY: a plain query.
    let down = unsafe { GetAsyncKeyState(i32::from(VK_F3)) } < 0;
    if DOWN.swap(down, Ordering::Relaxed) || !down {
        return false;
    }
    let mut process = 0;
    // SAFETY: plain queries; room for the answer.
    unsafe { GetWindowThreadProcessId(GetForegroundWindow(), &mut process) };
    process == std::process::id()
}

/// The box's height in dots for `lines` lines.
fn used_height(lines: usize) -> u32 {
    (lines as u32).min(LINES) * CELL.1 + 2 * RIM
}

/// The box's size in pixels, a dot being `scale` of them each way.
const fn size(scale: u32) -> (u32, u32) {
    ((COLUMNS * CELL.0 + 2 * RIM) * scale, (LINES * CELL.1 + 2 * RIM) * scale)
}

/// Pixels to a dot for a picture that high: a 720-line screenshot of it
/// shows one and a third.
fn scale(height: u32) -> u32 {
    let auto = (height / 540).max(1);
    // `VICTORY_PANEL_SCALE` (F1 menu, live): a multiple of the automatic size.
    if SIZE.load(std::sync::atomic::Ordering::Relaxed) == u32::MAX {
        set_size(&std::env::var("VICTORY_PANEL_SCALE").unwrap_or_default());
    }
    let size = SIZE.load(std::sync::atomic::Ordering::Relaxed);
    let s = match size {
        1 => auto.saturating_sub(1).max(1),
        3 => auto + 1,
        4 => auto * 2,
        _ => auto,
    };
    s.clamp(1, 8)
}

/// The overlay's background opacity in percent (`VICTORY_PANEL_OPACITY`,
/// F1 menu, live): 100, the default, copies the box as before; less draws it
/// over the picture with that much of its dark background (the letters and
/// the rim stay whole).
static OPACITY: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(u32::MAX);

/// Sets the overlay's background opacity from the F1 menu or the start.
pub(super) fn set_opacity(value: &str) {
    let percent = value.trim().trim_end_matches('%').parse::<u32>().unwrap_or(100).min(100);
    OPACITY.store(percent, std::sync::atomic::Ordering::Relaxed);
}

fn opacity() -> u32 {
    if OPACITY.load(std::sync::atomic::Ordering::Relaxed) == u32::MAX {
        set_opacity(&std::env::var("VICTORY_PANEL_OPACITY").unwrap_or_default());
    }
    OPACITY.load(std::sync::atomic::Ordering::Relaxed)
}

/// `pixel` (one of `format`'s, as `menu::encoded` makes them) with alpha `a`
/// (0 to 1).
fn with_alpha(mut pixel: Vec<u8>, format: DXGI_FORMAT, a: f32) -> Vec<u8> {
    match format {
        DXGI_FORMAT_R8G8B8A8_UNORM | DXGI_FORMAT_B8G8R8A8_UNORM => pixel[3] = (a * 255.0).round() as u8,
        DXGI_FORMAT_R10G10B10A2_UNORM => {
            let v = u32::from_le_bytes([pixel[0], pixel[1], pixel[2], pixel[3]]) & 0x3fff_ffff | ((a * 3.0).round() as u32) << 30;
            pixel.copy_from_slice(&v.to_le_bytes());
        }
        DXGI_FORMAT_R16G16B16A16_FLOAT => {
            pixel[6..8].copy_from_slice(&half_float(a).to_le_bytes());
        }
        _ => {}
    }
    pixel
}

/// An f32 as a half float (values 0 to 1).
fn half_float(v: f32) -> u16 {
    let bits = v.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exp = ((bits >> 23) & 0xff) as i32 - 127 + 15;
    if v == 0.0 || exp <= 0 {
        return sign;
    }
    sign | ((exp as u16) << 10) | ((bits >> 13) & 0x3ff) as u16
}

/// The overlay's size ([`scale`]): 0 or 2 automatic, 1 smaller, 3 larger,
/// 4 double (`VICTORY_PANEL_SCALE`: small, normal, large, double).
static SIZE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(u32::MAX);

/// Sets the overlay's size from the F1 menu or the start's setting.
pub(super) fn set_size(value: &str) {
    let n = match value.trim() {
        "small" => 1,
        "large" => 3,
        "double" => 4,
        _ => 2,
    };
    SIZE.store(n, std::sync::atomic::Ordering::Relaxed);
}

/// Whether a dot of the picture of `lines` is white.
fn lit(lines: &[String], x: u32, y: u32) -> bool {
    let (Some(x), Some(y)) = (x.checked_sub(RIM), y.checked_sub(RIM)) else {
        return false;
    };
    if x / CELL.0 >= COLUMNS {
        return false;
    }
    // A line of bars: lit up to its column's height from the bottom of its rows.
    if let Some(line) = lines.get((y / CELL.1) as usize)
        && let Some(&marker) = line.as_bytes().first()
        && (1..=4).contains(&marker)
    {
        let (row, rows) = if marker == 4 { (0, 1) } else { (u32::from(marker) - 1, u32::from(GRAPH_ROWS)) };
        let from_top = row * CELL.1 + y % CELL.1;
        let height = u32::from(line.as_bytes().get(1 + x as usize).map_or(0, |&b| b.saturating_sub(b'0')));
        return rows * CELL.1 - 1 - from_top < height;
    }
    // The generated frames' line is underlined (the row under the letters).
    if y % CELL.1 == GLYPH.1 {
        let line = lines.get((y / CELL.1) as usize);
        return line.is_some_and(|l| underlined(l) && l.as_bytes().get((x / CELL.0) as usize).is_some_and(|&c| c != b' '));
    }
    if x % CELL.0 >= GLYPH.0 || y % CELL.1 >= GLYPH.1 {
        return false;
    }
    let Some(&c) = lines.get((y / CELL.1) as usize).and_then(|l| l.as_bytes().get((x / CELL.0) as usize)) else {
        return false;
    };
    (glyph(c.to_ascii_uppercase())[(y % CELL.1) as usize] >> (GLYPH.0 - 1 - x % CELL.0)) & 1 != 0
}

/// A bright colour of the rainbow, `t` from 0 to 1 around it.
fn rainbow(t: f32) -> super::jmenu::Rgb {
    let h = t.rem_euclid(1.0) * 6.0;
    let x = 1.0 - (h % 2.0 - 1.0).abs();
    let (r, g, b) = match h as u32 {
        0 => (1.0, x, 0.0),
        1 => (x, 1.0, 0.0),
        2 => (0.0, 1.0, x),
        3 => (0.0, x, 1.0),
        4 => (x, 0.0, 1.0),
        _ => (1.0, 0.0, x),
    };
    // Pastel enough to read on the dark box.
    let c = |v: f32| (90.0 + v * 165.0) as u8;
    [c(r), c(g), c(b)]
}

/// The box as rows of `pitch` bytes (Julio, 11/27: rainbow letters on a dark box, a rainbow rim).
fn painted(lines: &[String], scale: u32, format: DXGI_FORMAT, pitch: usize, opacity: u32) -> Vec<u8> {
    let (width, height) = size(scale);
    let (w, h) = (width / scale, height / scale);
    let Some(bg) = super::jmenu::encoded(format, [14, 10, 28]) else { return vec![0; pitch * height as usize] };
    let bg = with_alpha(bg, format, opacity as f32 / 100.0);
    let bytes = bg.len();
    let mut cache: std::collections::HashMap<super::jmenu::Rgb, Vec<u8>> = std::collections::HashMap::new();
    let mut out = vec![0; pitch * height as usize];
    // The box ends under its last line (the rest is not copied: [`Panel::draw`]).
    let used = used_height(lines.len()).min(h);
    for y in 0..h {
        let top = pitch * (y * scale) as usize;
        let line = y.saturating_sub(RIM) / CELL.1;
        for x in 0..w {
            let rim = y == 0 || y + 1 == used || x == 0 || x + 1 == w;
            let colour = if rim || lit(lines, x, y) {
                let t = x as f32 / w as f32 * 0.8 + line as f32 * 0.07 + if rim { y as f32 / h as f32 } else { 0.0 };
                let c = rainbow(t);
                cache.entry(c).or_insert_with(|| super::jmenu::encoded(format, c).unwrap_or_else(|| bg.clone())).clone()
            } else {
                bg.clone()
            };
            for i in 0..scale {
                let at = top + (x * scale + i) as usize * bytes;
                out[at..at + bytes].copy_from_slice(&colour);
            }
        }
        for i in 1..scale as usize {
            out.copy_within(top..top + pitch, top + i * pitch);
        }
    }
    out
}

/// The counters read for it. They grow, and go back to 0 with the frame-rate
/// line (right behind a look of ours).
#[derive(Clone, Copy, Default)]
struct Counters([u64; COUNTERS]);

const COUNTERS: usize = 11;

impl Counters {
    fn now() -> Counters {
        use super::{CARD_CLOCK_US, COPY_BACK, PREPARING};
        #[cfg(feature = "diagnostics")]
        let recording = crate::copystat::peek(crate::copystat::C::RecordNs);
        #[cfg(not(feature = "diagnostics"))]
        let recording = 0;
        let get = |a: &std::sync::atomic::AtomicU64| a.load(Ordering::Relaxed);
        Counters([
            super::worked(),
            get(&CARD_CLOCK_US[0]),
            get(&CARD_CLOCK_US[1]),
            get(&CARD_CLOCK_US[2]),
            get(&PREPARING[3]),
            get(&COPY_BACK[0]),
            get(&COPY_BACK[1]),
            get(&crate::shadow::CARD_STATS[0]),
            crate::draw::dropped_now(),
            recording,
            crate::draw::drawn(),
        ])
    }

    /// What came since `before`, per frame.
    fn since(self, before: Counters, frames: f64) -> [f64; COUNTERS] {
        let mut out = [0.0; COUNTERS];
        for (i, out) in out.iter_mut().enumerate() {
            let (was, is) = (before.0[i], self.0[i]);
            *out = if is >= was { is - was } else { is } as f64 / frames;
        }
        out
    }
}




/// Whether a line is drawn underlined: the generated frames' when frame generation is on.
fn underlined(line: &str) -> bool {
    line.starts_with("FRAME GEN ") && !line.ends_with("OFF")
}

/// The DLSS line: what it renders and what it makes of it.
fn upscaled() -> String {
    // (The mode asked for: the engine here does not say its sizes.)
    match std::env::var("VICTORY_DLSS_MODE") {
        Ok(mode) if std::env::var_os("VICTORY_DLSS").is_some_and(|v| v == "1") => {
            format!("DLSS {} {}", mode.trim().to_ascii_uppercase(), dlss_model())
        }
        _ => "DLSS OFF".to_owned(),
    }
}

/// The DLSS model asked for (`VICTORY_DLSS_PRESET`): its letter, or DEF for
/// NVIDIA's own default.
fn dlss_model() -> &'static str {
    static MODEL: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    MODEL.get_or_init(|| match std::env::var("VICTORY_DLSS_PRESET") {
        Ok(v) if !v.trim().is_empty() && !v.trim().eq_ignore_ascii_case("default") => v.trim().to_ascii_uppercase(),
        _ => "DEF".to_owned(),
    })
}

/// Whether the title's ray tracing runs (`VICTORY_BVH_BUILDER=1`).
fn ray_tracing() -> &'static str {
    if std::env::var_os("VICTORY_BVH_BUILDER").is_some_and(|v| v == "1") || std::env::var_os("VICTORY_RT_RESOLVE").is_some_and(|v| v == "1") { "RT ON" } else { "RT OFF" }
}

/// The frame generation line: `per` frames shown for each one rendered.
fn generated(fps: f64, per: u32) -> String {
    match per {
        0 | 1 => "FRAME GEN OFF".to_owned(),
        per => format!("FRAME GEN {per}X  SHOWN {:.1} FPS", fps * f64::from(per)),
    }
}

/// The text. `c`: [`Counters`] per frame, `ms` a frame's time, `worst` the
/// longest frame's, `cost` what this takes of a frame, in microseconds.
fn text(c: &[f64; COUNTERS], ms: f64, worst: f64, cost: f64, host: &Host) -> Vec<String> {
    let _ = host;
    let idle = (c[1] / 1e3).min(ms);
    let fps = 1e3 / ms.max(0.001);
    vec![
        format!("FPS {fps:.1}  FRAME {ms:.1} MS  LONGEST {worst:.0}"),
        // The PC's processors, the graphics card's share of the frame, the PC's memory.
        generated(fps, crate::streamline::shown_per_frame()),
        upscaled(),
        ray_tracing().to_owned(),
        format!("SUBMIT BUSY {:.1}  WAITS FOR GPU {:.1}", c[0] / 1e3, c[3] / 1e3),
        format!("GPU BUSY {:.1}  IDLE BEHIND US {:.1}", ms - idle, c[2] / 1e3),
        if cfg!(feature = "diagnostics") {
            format!("RECORDING {:.0} MS  COPY BACK {:.1}", c[9] / 1e6, c[5] / 1e3)
        } else {
            format!("COPY BACK {:.1} MS", c[5] / 1e3)
        },
        format!("MB UP {:.0}  TEXTURES {:.0}  BACK {:.0}", c[7] / 1e6, c[4] / 1e6, c[6] / 1e6),
        format!("THIS PANEL {:.0} US A FRAME", cost),
    ]
}

/// The lines Whiplash's overlay had (Julio, 11/30): the frame's times with the 1% low and the
/// longest, the picture's size, the card and its memory (and what holds it), the processor and
/// its cores, the game's memory and the PC's. In place of the first line of [`text`].
fn more_lines(
    c: &[f64; COUNTERS],
    ms: f64,
    worst: f64,
    history: &std::collections::VecDeque<f32>,
    (width, height): (u32, u32),
    cpu: &super::jstats::CpuMeter,
    host: &Host,
) -> Vec<String> {
    let gb = |bytes: u64| bytes as f64 / (1u64 << 30) as f64;
    let fps = 1e3 / ms.max(0.001);
    let idle = (c[1] / 1e3).min(ms);
    let gpu_ms = (ms - idle).max(0.0);
    let low = {
        let mut sorted: Vec<f32> = history.iter().copied().collect();
        sorted.sort_by(|a, b| a.total_cmp(b));
        sorted.get((sorted.len() * 99 / 100).min(sorted.len().saturating_sub(1))).map_or(fps, |&m| 1e3 / f64::from(m).max(0.001))
    };
    let [local, shared] = super::jstats::video_memory(host);
    let (gpu_name, dedicated) = super::jstats::gpu_info(host);
    let all_tex = crate::resource::HOST_TEXTURES[1].load(Ordering::Relaxed);
    let filled_tex = crate::resource::KINDS[1].load(Ordering::Relaxed);
    let rt = all_tex.saturating_sub(filled_tex);
    let tex = filled_tex.max(crate::pool::memory()[0] << 20) + crate::tiles::given_total();
    let [buf, bvh] = [crate::shadow::live_span_bytes(), 0u64];
    let other = local.map_or(0, |l| l.CurrentUsage.saturating_sub(rt + tex + buf + bvh));
    let (sys_used, sys_total, sys_commit, _) = super::jstats::system_memory();
    let private = super::jstats::process_private_bytes();
    let cut = |text: String, most: usize| text.chars().take(most).collect::<String>();
    let cores: Vec<u8> = {
        let n = cpu.cores_pct.len().max(1);
        let dots = (COLUMNS * CELL.0) as usize;
        (0..dots)
            .map(|x| {
                let i = x * n / dots;
                // A dot's gap between cores.
                if (x * n) % dots < n { 0 } else { ((cpu.cores_pct.get(i).copied().unwrap_or(0.0) / 100.0) * (CELL.1 - 1) as f32).round() as u8 }
            })
            .collect()
    };
    vec![
        format!("FPS {fps:.1}  FRAME {ms:.1}  1% {low:.0}  MAX {worst:.0}"),
        format!("{width}X{height}  DRAWS {:.0}  DROP {:.0}", c[10], c[8]),
        format!("GPU {gpu_ms:.1} MS  SUB {:.1}  WAITS {:.1}", c[0] / 1e3, c[3] / 1e3),
        cut(format!("{} {:.0}%", gpu_name.to_ascii_uppercase(), (100.0 * gpu_ms / ms.max(0.001)).clamp(0.0, 100.0)), COLUMNS as usize),
        format!(
            "VRAM {:.1}/{:.1}  CAP {:.1}  SHARED {:.1}",
            gb(local.map_or(0, |l| l.CurrentUsage)),
            gb(local.map_or(0, |l| l.Budget)),
            gb(dedicated.unwrap_or(0)),
            gb(shared.map_or(0, |s| s.CurrentUsage))
        ),
        format!("RT {:.1} TX {:.1} BF {:.1} BV {:.1} O {:.1}", gb(rt), gb(tex), gb(buf), gb(bvh), gb(other)),
        cut(format!("{} {:.0}%", super::jstats::cpu_name().to_ascii_uppercase(), cpu.total_pct), COLUMNS as usize),
        bars_line(4, &cores),
        format!("RAM {:.1}/{:.1} GB  CMT {:.1}  GAME {:.1}", gb(sys_used), gb(sys_total), gb(sys_commit), gb(private)),
    ]
}

/// The frame-time graph: the last [`HISTORY`] frames, newest on the right, as [`GRAPH_ROWS`]
/// lines of bars scaled to the longest (at least 50 ms).
fn graph_lines(history: &std::collections::VecDeque<f32>) -> Vec<String> {
    let dots = (COLUMNS * CELL.0) as usize;
    let tall = u32::from(GRAPH_ROWS) * CELL.1 - 1;
    let top = history.iter().copied().fold(50.0f32, f32::max);
    let n = history.len().max(1);
    let heights: Vec<u8> = (0..dots)
        .map(|x| {
            let i = x * n / dots;
            history.get(i).map_or(0, |&ms| ((ms / top) * tall as f32).round() as u8)
        })
        .collect();
    (1..=GRAPH_ROWS).map(|row| bars_line(row, &heights)).collect()
}

/// The buffers of a box that size and format.
struct Buffers {
    format: DXGI_FORMAT,
    scale: u32,
    /// The background opacity it was painted with ([`opacity`]).
    opacity: u32,
    /// Below full opacity: the box as a texture, and what draws it blended.
    blend: Option<Blend>,
    pitch: u32,
    uploads: Vec<(ID3D12Resource, *mut u8)>,
    card: ID3D12Resource,
    /// The upload written last.
    turn: usize,
    /// It is not in the card's buffer yet.
    fresh: bool,
}

// SAFETY: free-threaded resources, and memory only written under the presenter's lock.
unsafe impl Send for Buffers {}

impl Buffers {
    fn new(host: &Host, format: DXGI_FORMAT, scale: u32) -> Option<Buffers> {
        let (width, height) = size(scale);
        let pitch = (width * colours(format)?[0].len() as u32).next_multiple_of(256);
        let bytes = u64::from(pitch) * u64::from(height);
        let uploads = (0..UPLOADS).map(|_| host.upload_buffer(bytes)).collect::<Option<Vec<_>>>()?;
        let heap = D3D12_HEAP_PROPERTIES {
            Type: D3D12_HEAP_TYPE_DEFAULT,
            ..Default::default()
        };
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
        let opacity = opacity();
        let blend = if opacity < 100 { Blend::new(host, format, width, height) } else { None };
        Some(Buffers { format, scale, opacity, blend, pitch, uploads, card: card?, turn: 0, fresh: false })
    }

    fn write(&mut self, lines: &[String]) {
        let picture = painted(lines, self.scale, self.format, self.pitch as usize, self.opacity);
        self.turn = (self.turn + 1) % UPLOADS;
        // SAFETY: a mapped upload buffer of the picture's size, which the card read a second or more ago.
        unsafe { std::ptr::copy_nonoverlapping(picture.as_ptr(), self.uploads[self.turn].1, picture.len()) };
        self.fresh = true;
    }
}

/// The panel of a presenter.
pub(super) struct Panel {
    since: Instant,
    frames: u32,
    last: Instant,
    worst: f64,
    /// What this took since the last text.
    cost: Duration,
    before: Counters,
    lines: Vec<String>,
    changed: bool,
    buffers: Option<Buffers>,
    failed: bool,
    /// The last frames' times (ms), the picture's size, the processors' meter.
    history: std::collections::VecDeque<f32>,
    size: (u32, u32),
    cpu: super::jstats::CpuMeter,
}

impl Panel {
    pub(super) fn new() -> Panel {
        let now = Instant::now();
        Panel {
            since: now,
            frames: 0,
            last: now,
            worst: 0.0,
            cost: Duration::ZERO,
            before: Counters::default(),
            lines: Vec::new(),
            changed: false,
            buffers: None,
            failed: false,
            history: std::collections::VecDeque::with_capacity(HISTORY),
            size: (0, 0),
            cpu: super::jstats::CpuMeter::default(),
        }
    }

    /// A frame was presented; `line`: the counters go back to 0 right behind
    /// this call. (Not shown it asks for the key's state and no more.)
    pub(super) fn frame(&mut self, line: bool) {
        if pressed() {
            shown().fetch_xor(true, Ordering::Relaxed);
        }
        if !any() {
            self.frames = 0;
            return;
        }
        let now = Instant::now();
        if self.frames == 0 && now - self.last > 2 * EVERY {
            // (Shown from here on.)
            (self.since, self.last, self.worst, self.before) = (now, now, 0.0, Counters::now());
            self.frames = 0;
        }
        self.frames += 1;
        let this = (now - self.last).as_secs_f64() * 1e3;
        if self.history.len() == HISTORY {
            self.history.pop_front();
        }
        self.history.push_back(this as f32);
        self.worst = self.worst.max(this);
        self.last = now;
        let elapsed = now - self.since;
        if elapsed < EVERY && !(line && elapsed * 2 >= EVERY) {
            return;
        }
        let Some(host) = super::host() else { return };
        let frames = f64::from(self.frames);
        let counters = Counters::now();
        let c = counters.since(self.before, frames);
        self.before = counters;
        let cost = self.cost.as_secs_f64() * 1e6 / frames;
        self.cpu.sample();
        let mut lines = text(&c, elapsed.as_secs_f64() * 1e3 / frames, self.worst, cost, host);
        lines.splice(0..1, more_lines(&c, elapsed.as_secs_f64() * 1e3 / frames, self.worst, &self.history, self.size, &self.cpu, host));
        if graph_on().load(Ordering::Relaxed) {
            lines.extend(graph_lines(&self.history));
        }
        lines.truncate(LINES as usize);
        self.lines = lines;
        if !shown().load(Ordering::Relaxed) {
            // The frame-rate line alone, with frame generation's.
            let fps = 1e3 * frames / (elapsed.as_secs_f64() * 1e3).max(0.001);
            self.lines = vec![match crate::streamline::shown_per_frame() {
                0 | 1 => format!("FPS {fps:.1}"),
                per => format!("FPS {fps:.1}  SHOWN {:.1}", fps * f64::from(per)),
            }];
        }
        self.changed = true;
        (self.since, self.frames, self.worst) = (now, 0, 0.0);
        self.cost = now.elapsed();
    }

    /// Records the copy of the box onto `back`, a buffer of the swap chain of
    /// that size and format in the state to be copied into.
    pub(super) fn draw(
        &mut self,
        host: &Host,
        list: &HostList,
        back: &ID3D12Resource,
        (width, height): (u32, u32),
        format: DXGI_FORMAT,
    ) {
        if !any() || self.lines.is_empty() || self.failed {
            return;
        }
        let whole = shown().load(Ordering::Relaxed);
        self.size = (width, height);
        let began = Instant::now();
        // Not the title's: the frame recorder leaves it out.
        #[cfg(feature = "diagnostics")]
        let _ours = crate::replay::record::unrecorded();
        let scale = scale(height);
        if self.buffers.as_ref().is_none_or(|b| (b.format, b.scale, b.opacity) != (format, scale, opacity())) {
            // (What the card may still read stays: a picture's size changes once or twice in a run.)
            std::mem::forget(self.buffers.take());
            self.buffers = Buffers::new(host, format, scale);
            self.failed = self.buffers.is_none();
            self.changed = true;
        }
        let Some(buffers) = &mut self.buffers else { return };
        if std::mem::take(&mut self.changed) {
            buffers.write(&self.lines);
        }
        let (w, h) = size(scale);
        let list = &list.list;
        let bottom = if whole { (used_height(self.lines.len()) * scale).min(h) } else { ((CELL.1 + RIM + 1) * scale).min(h) }.min(height);
        if let Some(blend) = &buffers.blend {
            let fresh = std::mem::take(&mut buffers.fresh);
            let upload = &buffers.uploads[buffers.turn].0;
            // SAFETY: an open list and live resources; the box lies within both.
            unsafe { blend.record(host, list, back, upload, buffers.pitch, fresh, (width, height), (w, h), bottom, format) };
            self.cost += began.elapsed();
            return;
        }
        // SAFETY: an open list and live resources; the box lies within both.
        unsafe {
            if std::mem::take(&mut buffers.fresh) {
                list.CopyResource(&buffers.card, &buffers.uploads[buffers.turn].0);
                list.ResourceBarrier(&[transition(
                    &buffers.card,
                    D3D12_RESOURCE_STATE_COPY_DEST,
                    D3D12_RESOURCE_STATE_COPY_SOURCE,
                )]);
            }
            let from = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(&buffers.card),
                Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                    PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                        Offset: 0,
                        Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                            Format: format,
                            Width: w,
                            Height: h,
                            Depth: 1,
                            RowPitch: buffers.pitch,
                        },
                    },
                },
            };
            let to = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(back),
                Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
            };
            let part = D3D12_BOX {
                left: 0,
                top: 0,
                front: 0,
                right: w.min(width),
                // The frame-rate line alone: its row and the rim above it.
                bottom,
                back: 1,
            };
            // Julio: top right (his menu is top left).
            list.CopyTextureRegion(&to, width.saturating_sub(w), 0, 0, &from, Some(&part));
        }
        self.cost += began.elapsed();
    }
}

/// The box drawn over the picture with its alpha (background opacity below
/// 100 %): a texture of it, a pipeline that blends it, a view of it and a
/// render-target view of the swap chain's buffer.
struct Blend {
    texture: ID3D12Resource,
    root: ID3D12RootSignature,
    pso: ID3D12PipelineState,
    views: ID3D12DescriptorHeap,
    targets: ID3D12DescriptorHeap,
    /// The texture has been filled once (its state is the shaders' then).
    filled: std::cell::Cell<bool>,
}

// SAFETY: free-threaded objects, used under the presenter's lock.
unsafe impl Send for Blend {}

const BLEND_SOURCE: &str = r#"
#define RS "RootConstants(num32BitConstants=2, b0), DescriptorTable(SRV(t0), visibility=SHADER_VISIBILITY_PIXEL)"
Texture2D<float4> box_ : register(t0);
cbuffer At : register(b0) { uint ox; uint oy; };
[RootSignature(RS)]
float4 vs(uint id : SV_VertexID) : SV_Position {
    float2 uv = float2((id << 1) & 2, id & 2);
    return float4(uv * float2(2, -2) + float2(-1, 1), 0, 1);
}
[RootSignature(RS)]
float4 ps(float4 p : SV_Position) : SV_Target {
    return box_.Load(int3(int2(p.xy) - int2(ox, oy), 0));
}
"#;

fn blend_code(entry: windows::core::PCSTR, target: windows::core::PCSTR) -> Option<windows::Win32::Graphics::Direct3D::ID3DBlob> {
    use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
    let mut code = None;
    // SAFETY: the source and names live through the call.
    unsafe {
        D3DCompile(BLEND_SOURCE.as_ptr().cast(), BLEND_SOURCE.len(), windows::core::s!("panel"), None, None, entry, target, 0, 0, &mut code, None)
            .ok()?;
    }
    code
}

impl Blend {
    fn new(host: &Host, format: DXGI_FORMAT, width: u32, height: u32) -> Option<Blend> {
        use windows::core::s;
        let (vs, ps) = (blend_code(s!("vs"), s!("vs_5_1"))?, blend_code(s!("ps"), s!("ps_5_1"))?);
        // SAFETY: plain creation; the blobs live through the calls.
        unsafe {
            let bytes = |b: &windows::Win32::Graphics::Direct3D::ID3DBlob| {
                std::slice::from_raw_parts(b.GetBufferPointer().cast::<u8>(), b.GetBufferSize())
            };
            let device = &host.device;
            let root: ID3D12RootSignature = device.CreateRootSignature(0, bytes(&vs)).ok()?;
            let code = |b: &windows::Win32::Graphics::Direct3D::ID3DBlob| D3D12_SHADER_BYTECODE {
                pShaderBytecode: b.GetBufferPointer(),
                BytecodeLength: b.GetBufferSize(),
            };
            let mut desc = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::transmute_copy(&root),
                VS: code(&vs),
                PS: code(&ps),
                SampleMask: u32::MAX,
                RasterizerState: D3D12_RASTERIZER_DESC { FillMode: D3D12_FILL_MODE_SOLID, CullMode: D3D12_CULL_MODE_NONE, ..Default::default() },
                PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
                NumRenderTargets: 1,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                ..Default::default()
            };
            desc.RTVFormats[0] = format;
            let target = &mut desc.BlendState.RenderTarget[0];
            target.BlendEnable = true.into();
            target.SrcBlend = D3D12_BLEND_SRC_ALPHA;
            target.DestBlend = D3D12_BLEND_INV_SRC_ALPHA;
            target.BlendOp = D3D12_BLEND_OP_ADD;
            target.SrcBlendAlpha = D3D12_BLEND_ZERO;
            target.DestBlendAlpha = D3D12_BLEND_ONE;
            target.BlendOpAlpha = D3D12_BLEND_OP_ADD;
            target.RenderTargetWriteMask = D3D12_COLOR_WRITE_ENABLE_ALL.0 as u8;
            let pso: ID3D12PipelineState = device.CreateGraphicsPipelineState(&desc).ok()?;
            let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
            let tdesc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                Width: u64::from(width),
                Height: height,
                DepthOrArraySize: 1,
                MipLevels: 1,
                Format: format,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                ..Default::default()
            };
            let mut texture: Option<ID3D12Resource> = None;
            device
                .CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &tdesc, D3D12_RESOURCE_STATE_COPY_DEST, None, &mut texture)
                .ok()?;
            let texture = texture?;
            let views: ID3D12DescriptorHeap = device
                .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                    Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                    NumDescriptors: 1,
                    Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                    NodeMask: 0,
                })
                .ok()?;
            device.CreateShaderResourceView(&texture, None, views.GetCPUDescriptorHandleForHeapStart());
            let targets: ID3D12DescriptorHeap = device
                .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                    Type: D3D12_DESCRIPTOR_HEAP_TYPE_RTV,
                    NumDescriptors: 1,
                    Flags: D3D12_DESCRIPTOR_HEAP_FLAG_NONE,
                    NodeMask: 0,
                })
                .ok()?;
            Some(Blend { texture, root, pso, views, targets, filled: std::cell::Cell::new(false) })
        }
    }

    /// Records the box drawn blended onto `back` (in the copy destination
    /// state, left in it): first the newest picture from `upload` if `fresh`.
    #[allow(clippy::too_many_arguments)]
    unsafe fn record(
        &self,
        host: &Host,
        list: &ID3D12GraphicsCommandList,
        back: &ID3D12Resource,
        upload: &ID3D12Resource,
        pitch: u32,
        fresh: bool,
        (width, height): (u32, u32),
        (w, h): (u32, u32),
        bottom: u32,
        format: DXGI_FORMAT,
    ) {
        // SAFETY: the caller's: an open list, live resources.
        unsafe {
            if fresh || !self.filled.get() {
                if self.filled.get() {
                    list.ResourceBarrier(&[transition(&self.texture, D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE, D3D12_RESOURCE_STATE_COPY_DEST)]);
                }
                let from = D3D12_TEXTURE_COPY_LOCATION {
                    pResource: std::mem::transmute_copy(upload),
                    Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                    Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                        PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                            Offset: 0,
                            Footprint: D3D12_SUBRESOURCE_FOOTPRINT { Format: format, Width: w, Height: h, Depth: 1, RowPitch: pitch },
                        },
                    },
                };
                let to = D3D12_TEXTURE_COPY_LOCATION {
                    pResource: std::mem::transmute_copy(&self.texture),
                    Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                    Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
                };
                list.CopyTextureRegion(&to, 0, 0, 0, &from, None);
                list.ResourceBarrier(&[transition(&self.texture, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE)]);
                self.filled.set(true);
            }
            let rtv = self.targets.GetCPUDescriptorHandleForHeapStart();
            host.device.CreateRenderTargetView(back, None, rtv);
            list.ResourceBarrier(&[transition(back, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_RENDER_TARGET)]);
            let left = width.saturating_sub(w);
            list.OMSetRenderTargets(1, Some(&rtv), false, None);
            list.RSSetViewports(&[D3D12_VIEWPORT { TopLeftX: 0.0, TopLeftY: 0.0, Width: width as f32, Height: height as f32, MinDepth: 0.0, MaxDepth: 1.0 }]);
            list.RSSetScissorRects(&[windows::Win32::Foundation::RECT {
                left: left as i32,
                top: 0,
                right: width.min(left + w) as i32,
                bottom: bottom as i32,
            }]);
            list.SetDescriptorHeaps(&[Some(self.views.clone())]);
            list.SetGraphicsRootSignature(&self.root);
            list.SetPipelineState(&self.pso);
            list.SetGraphicsRoot32BitConstants(0, 2, [left, 0u32].as_ptr().cast(), 0);
            list.SetGraphicsRootDescriptorTable(1, self.views.GetGPUDescriptorHandleForHeapStart());
            list.IASetPrimitiveTopology(windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            list.DrawInstanced(3, 1, 0, 0);
            list.ResourceBarrier(&[transition(back, D3D12_RESOURCE_STATE_RENDER_TARGET, D3D12_RESOURCE_STATE_COPY_DEST)]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every character the lines use has its own picture, and no two look
    /// alike.
    #[test]
    fn characters_differ() {
        let used: Vec<u8> = (b'0'..=b'9').chain(b'A'..=b'Z').chain(*b"./- ").collect();
        for (i, a) in used.iter().enumerate() {
            assert_ne!(glyph(*a), glyph(b'#'), "{} has a picture", *a as char);
            assert!(glyph(*a).iter().all(|row| row >> GLYPH.0 == 0));
            for b in &used[i + 1..] {
                assert_ne!(glyph(*a), glyph(*b), "{} {}", *a as char, *b as char);
            }
        }
    }

    /// The frame generation line fits the box and says what is shown.
    #[test]
    fn generated_frames_are_told() {
        assert_eq!(generated(27.5, 1), "FRAME GEN OFF");
        assert_eq!(generated(27.5, 6), "FRAME GEN 6X  SHOWN 165.0 FPS");
        assert!(generated(999.9, 6).len() <= COLUMNS as usize);
    }

    #[test]
    fn a_box_is_painted() {
        let lines = vec!["I".to_owned(), " i".to_owned()];
        for scale in [1, 2, 4] {
            let (width, height) = size(scale);
            let pitch = (width * 4).next_multiple_of(256) as usize;
            let picture = painted(&lines, scale, DXGI_FORMAT_R10G10B10A2_UNORM, pitch, 100);
            assert_eq!(picture.len(), pitch * height as usize);
        }
    }

    #[test]
    fn counters_that_went_back_to_nothing_count_from_there() {
        let (mut a, mut b) = (Counters::default(), Counters::default());
        (a.0[0], b.0[0]) = (10, 30);
        (a.0[1], b.0[1]) = (50, 20);
        let c = b.since(a, 10.0);
        assert_eq!((c[0], c[1]), (2.0, 2.0));
    }
}
