//! Switches that can change while the title runs: each starts from its
//! `VICTORY_*` variable (read on first use, as before) and is then an
//! atomic the code reads where it acts, which the F1 menu sets
//! ([`reload`]; each change logs "menu: NAME = VALUE"). The other switches
//! are read once at the start and the menu only shows them.

// (`set` is the overlay's in ReVIctory; here the F1 menu reloads from the
// environment: `reload`.)
#![allow(dead_code)]

use std::sync::atomic::{AtomicU8, AtomicU64, Ordering::Relaxed};

/// An on/off switch.
pub(crate) struct LiveBool {
    pub(crate) name: &'static str,
    init: fn() -> bool,
    /// 0: not read yet; 1: off; 2: on.
    state: AtomicU8,
    /// 0: not read yet; 1: off; 2: on.
    start: AtomicU8,
}

impl LiveBool {
    pub(crate) const fn new(name: &'static str, init: fn() -> bool) -> LiveBool {
        LiveBool { name, init, state: AtomicU8::new(0), start: AtomicU8::new(0) }
    }

    fn begin(&self) -> u8 {
        let at_start = 1 + u8::from((self.init)());
        let _ = self.start.compare_exchange(0, at_start, Relaxed, Relaxed);
        let _ = self.state.compare_exchange(0, at_start, Relaxed, Relaxed);
        self.state.load(Relaxed)
    }

    #[inline]
    pub(crate) fn get(&self) -> bool {
        match self.state.load(Relaxed) {
            0 => self.begin() == 2,
            s => s == 2,
        }
    }

    /// What the run started with.
    pub(crate) fn start(&self) -> bool {
        self.get();
        self.start.load(Relaxed) == 2
    }

    /// Sets it without a line (a hotkey that says its own).
    pub(crate) fn store(&self, on: bool) {
        self.get();
        self.state.store(1 + u8::from(on), Relaxed);
    }

    /// Sets it from the menu.
    pub(crate) fn set(&self, on: bool) {
        if self.get() != on {
            self.store(on);
            tracing::info!("menu: {} = {}", self.name, u8::from(on));
        }
    }
}

/// A number.
pub(crate) struct LiveF32 {
    pub(crate) name: &'static str,
    init: fn() -> f32,
    /// The f32's bits; above `u32::MAX`: not read yet.
    bits: AtomicU64,
    start: AtomicU64,
}

const UNREAD: u64 = u64::MAX;

impl LiveF32 {
    pub(crate) const fn new(name: &'static str, init: fn() -> f32) -> LiveF32 {
        LiveF32 { name, init, bits: AtomicU64::new(UNREAD), start: AtomicU64::new(UNREAD) }
    }

    fn begin(&self) -> u64 {
        let at_start = u64::from((self.init)().to_bits());
        let _ = self.start.compare_exchange(UNREAD, at_start, Relaxed, Relaxed);
        let _ = self.bits.compare_exchange(UNREAD, at_start, Relaxed, Relaxed);
        self.bits.load(Relaxed)
    }

    #[inline]
    pub(crate) fn get(&self) -> f32 {
        let bits = match self.bits.load(Relaxed) {
            UNREAD => self.begin(),
            bits => bits,
        };
        f32::from_bits(bits as u32)
    }

    pub(crate) fn start(&self) -> f32 {
        self.get();
        f32::from_bits(self.start.load(Relaxed) as u32)
    }

    pub(crate) fn store(&self, v: f32) {
        self.get();
        self.bits.store(u64::from(v.to_bits()), Relaxed);
    }

    pub(crate) fn set(&self, v: f32) {
        if self.get() != v {
            self.store(v);
            tracing::info!("menu: {} = {}", self.name, v);
        }
    }
}

fn env_f32(name: &str) -> Option<f32> {
    std::env::var(name).ok()?.trim().parse::<f32>().ok().filter(|v| v.is_finite())
}

/// The stand-in's level for the indirect light (`crate::ambient`): the
/// estimate's share or the constant, whichever `VICTORY_AMBIENT` set.
pub(crate) static AMBIENT_LEVEL: LiveF32 = LiveF32::new("VICTORY_AMBIENT", ambient_at_start);

#[cfg(windows)]
fn ambient_at_start() -> f32 {
    crate::ambient::level_at_start()
}

#[cfg(not(windows))]
fn ambient_at_start() -> f32 {
    0.0
}

/// The stand-in reads the camera's near plane and vertical field of view from
/// each view's constants (`crate::ambient`, `VICTORY_AMBIENT_CAMERA`; on, `0`
/// or `off`: the fixed 0.1 m and 0.45 as before).
pub(crate) static AMBIENT_CAMERA: LiveBool = LiveBool::new("VICTORY_AMBIENT_CAMERA", || {
    std::env::var("VICTORY_AMBIENT_CAMERA").map_or(true, |v| !matches!(v.trim(), "0" | "off"))
});

/// The creases' shade is on.
pub(crate) static AMBIENT_SHADED: LiveBool = LiveBool::new("VICTORY_AMBIENT_SHADE on", || true);
/// The creases' shade: strength and radius in metres (`VICTORY_AMBIENT_SHADE`).
pub(crate) static AMBIENT_STRENGTH: LiveF32 = LiveF32::new("VICTORY_AMBIENT_SHADE strength", || shade_set()[0]);
pub(crate) static AMBIENT_RADIUS: LiveF32 = LiveF32::new("VICTORY_AMBIENT_SHADE radius", || shade_set()[1]);
/// The most the air scatters, as a multiple of the light around (0: what the
/// title has; `VICTORY_AMBIENT_AIR`).
pub(crate) static AMBIENT_AIR: LiveF32 =
    LiveF32::new("VICTORY_AMBIENT_AIR", || env_f32("VICTORY_AMBIENT_AIR").filter(|v| *v > 0.0).unwrap_or(0.0));
/// The most the alpha light froxels hold indoors (glass, smoke, particles and
/// haze), as a multiple of the light around (`VICTORY_AMBIENT_ALPHA`, default 2;
/// `0` or `off`: what the title has).
pub(crate) static AMBIENT_ALPHA: LiveF32 = LiveF32::new("VICTORY_AMBIENT_ALPHA", alpha_at_start);

#[cfg(windows)]
fn alpha_at_start() -> f32 {
    crate::ambient::alpha_at_start()
}

#[cfg(not(windows))]
fn alpha_at_start() -> f32 {
    0.0
}
/// How fast the slow mean of the light around follows (time constant in ms;
/// 0: 0.04 of the way a frame) and the factor of a change taken at once
/// (`VICTORY_AMBIENT_SETTLE=<ms>,<jump>`).
pub(crate) static AMBIENT_SETTLE_MS: LiveF32 = LiveF32::new("VICTORY_AMBIENT_SETTLE ms", || settle_set()[0]);
pub(crate) static AMBIENT_JUMP: LiveF32 = LiveF32::new("VICTORY_AMBIENT_SETTLE jump", || settle_set()[1]);

/// The reflections' stand-in (`crate::ambient`, `VICTORY_REFLECT_STANDIN`):
/// the estimate's share (0: the title's reflections), the most a pixel
/// reflects as a multiple of it (`VICTORY_REFLECT_STANDIN_MOST`, 2) and the
/// least (`VICTORY_REFLECT_STANDIN_LEAST`, 0).
pub(crate) static REFLECT_LEVEL: LiveF32 = LiveF32::new("VICTORY_REFLECT_STANDIN", reflect_at_start);
/// The glass reflections' stand-in (`crate::ambient`, `VICTORY_REFLECT_GLASS`,
/// on by default at 1; `0` or `off`: off; shares limit/floor/sky-lit test with
/// opaque).
pub(crate) static REFLECT_GLASS: LiveF32 = LiveF32::new("VICTORY_REFLECT_GLASS", glass_reflect_at_start);
/// The water reflections' stand-in (`crate::ambient`, `VICTORY_REFLECT_WATER`,
/// on by default at 1; `0` or `off`: off; shares limit/floor/sky-lit test with
/// opaque).
pub(crate) static REFLECT_WATER: LiveF32 = LiveF32::new("VICTORY_REFLECT_WATER", water_reflect_at_start);
/// Post-`CS_RayMiss` reflection bound (`crate::ambient`, `VICTORY_REFLECT_RAYMISS`,
/// on by default at 1; `0` or `off`: off; bounds missed rays at half-res before
/// spatial/temporal denoising using the ray's own packed direction).
pub(crate) static REFLECT_RAYMISS: LiveF32 = LiveF32::new("VICTORY_REFLECT_RAYMISS", raymiss_reflect_at_start);
/// Secondary views' ambient stand-in (`crate::ambient`, `VICTORY_AMBIENT_SECONDARY`,
/// on by default at 1; `0` or `off`: off; pause menu, wardrobe, and mirrors via
/// `CS_ApplyProbeIrradiance`).
pub(crate) static AMBIENT_SECONDARY: LiveF32 = LiveF32::new("VICTORY_AMBIENT_SECONDARY", secondary_at_start);
/// Off-screen local light gathering (`crate::ambient`, `VICTORY_AMBIENT_LIGHTS`,
/// on by default at 1; `0` or `off`: off; injects nearby behind-camera lamps and
/// signs from the title's uploaded light list into the ambient estimate).
pub(crate) static AMBIENT_LIGHTS: LiveF32 = LiveF32::new("VICTORY_AMBIENT_LIGHTS", lights_at_start);
/// Depth-buffer ray march for laser sights (`crate::ambient`, `VICTORY_LASER_DEPTH`,
/// on by default; `0` or `off`: off).
pub(crate) static LASER_DEPTH: LiveBool = LiveBool::new("VICTORY_LASER_DEPTH", || {
    std::env::var("VICTORY_LASER_DEPTH").map_or(true, |v| !matches!(v.trim(), "0" | "off"))
});
/// Depth-buffer collision stand-in for GPU particles (`crate::ambient`,
/// `VICTORY_PARTICLE_DEPTH`, on by default; `0` or `off`: off).
pub(crate) static PARTICLE_DEPTH: LiveBool = LiveBool::new("VICTORY_PARTICLE_DEPTH", || {
    std::env::var("VICTORY_PARTICLE_DEPTH").map_or(true, |v| !matches!(v.trim(), "0" | "off"))
});
pub(crate) static REFLECT_MOST: LiveF32 = LiveF32::new("VICTORY_REFLECT_STANDIN_MOST", || {
    env_f32("VICTORY_REFLECT_STANDIN_MOST").filter(|v| *v >= 0.0).unwrap_or(2.0)
});
pub(crate) static REFLECT_LEAST: LiveF32 = LiveF32::new("VICTORY_REFLECT_STANDIN_LEAST", || {
    env_f32("VICTORY_REFLECT_STANDIN_LEAST").filter(|v| *v >= 0.0).unwrap_or(0.0)
});
/// The reflections' stand-in counts a view as out of doors (where the
/// title's reflections stay) only where the title's own diffuse light is
/// the sky's, a fair part of what its sky probe gives (`crate::ambient`,
/// `VICTORY_REFLECT_SKYLIT`; on, `0` or `off`: by sky in the view or the
/// title's light against the screen's alone, as before).
pub(crate) static REFLECT_SKYLIT: LiveBool = LiveBool::new("VICTORY_REFLECT_SKYLIT", || {
    std::env::var("VICTORY_REFLECT_SKYLIT").map_or(true, |v| !matches!(v.trim(), "0" | "off"))
});
/// Reflections and alpha froxels evaluate the outdoors/sky-lit gate per place
/// from the smoothed local title diffuse light (`crate::ambient`,
/// `VICTORY_AMBIENT_LOCAL_GATE`; on, `0` or `off`: whole-view median as before).
pub(crate) static AMBIENT_LOCAL_GATE: LiveBool = LiveBool::new("VICTORY_AMBIENT_LOCAL_GATE", || {
    std::env::var("VICTORY_AMBIENT_LOCAL_GATE").map_or(true, |v| !matches!(v.trim(), "0" | "off"))
});

#[cfg(windows)]
fn reflect_at_start() -> f32 {
    crate::ambient::reflect_at_start()
}

#[cfg(not(windows))]
fn reflect_at_start() -> f32 {
    0.0
}

#[cfg(windows)]
fn glass_reflect_at_start() -> f32 {
    crate::ambient::glass_reflect_at_start()
}

#[cfg(not(windows))]
fn glass_reflect_at_start() -> f32 {
    0.0
}

#[cfg(windows)]
fn water_reflect_at_start() -> f32 {
    crate::ambient::water_reflect_at_start()
}

#[cfg(not(windows))]
fn water_reflect_at_start() -> f32 {
    0.0
}

#[cfg(windows)]
fn raymiss_reflect_at_start() -> f32 {
    crate::ambient::raymiss_reflect_at_start()
}

#[cfg(not(windows))]
fn raymiss_reflect_at_start() -> f32 {
    0.0
}

#[cfg(windows)]
fn secondary_at_start() -> f32 {
    crate::ambient::secondary_at_start()
}

#[cfg(not(windows))]
fn secondary_at_start() -> f32 {
    0.0
}

#[cfg(windows)]
fn lights_at_start() -> f32 {
    crate::ambient::lights_at_start()
}

#[cfg(not(windows))]
fn lights_at_start() -> f32 {
    0.0
}

fn shade_set() -> [f32; 2] {
    // With real camera distances (near 0.05 m in play instead of the old fixed
    // 0.1 m), 0.3 m in real metres matches the reach 0.6 m had before.
    let default_radius = if AMBIENT_CAMERA.start() { 0.3 } else { 0.6 };
    let mut shade = [1.0, default_radius];
    let set = std::env::var("VICTORY_AMBIENT_SHADE").unwrap_or_default();
    for (to, v) in shade.iter_mut().zip(set.split(',')) {
        if let Ok(v) = v.trim().parse() {
            *to = v;
        }
    }
    shade
}

fn settle_set() -> [f32; 2] {
    let set = std::env::var("VICTORY_AMBIENT_SETTLE").unwrap_or_else(|_| "250,3".to_owned());
    let mut parts = set.split(',').map(|p| p.trim().parse::<f32>().ok());
    let ms = parts.next().flatten().filter(|v| v.is_finite() && *v > 0.0).unwrap_or(0.0);
    let jump = parts.next().flatten().filter(|v| v.is_finite() && *v >= 0.0).unwrap_or(3.0);
    [ms, jump]
}

impl LiveBool {
    /// Read again from its variable (the F1 menu changed it).
    fn reload(&self) {
        self.state.store(1 + u8::from((self.init)()), Relaxed);
    }
}

impl LiveF32 {
    /// Read again from its variable (the F1 menu changed it).
    fn reload(&self) {
        self.bits.store(u64::from((self.init)().to_bits()), Relaxed);
    }
}

/// The F1 menu set `var` in the environment: the switches it starts from
/// read it again.
pub(crate) fn reload(var: &str) {
    let of = |name: &str| name == var || name.split(' ').next() == Some(var);
    for v in [
        &AMBIENT_LEVEL,
        &AMBIENT_STRENGTH,
        &AMBIENT_RADIUS,
        &AMBIENT_AIR,
        &AMBIENT_ALPHA,
        &AMBIENT_SETTLE_MS,
        &AMBIENT_JUMP,
        &REFLECT_LEVEL,
        &REFLECT_GLASS,
        &REFLECT_WATER,
        &REFLECT_RAYMISS,
        &AMBIENT_SECONDARY,
        &AMBIENT_LIGHTS,
        &REFLECT_MOST,
        &REFLECT_LEAST,
    ] {
        if of(v.name) {
            if v.name == "VICTORY_AMBIENT" {
                // The level of the mode the run started with (`constant:` or not).
                let set = std::env::var("VICTORY_AMBIENT").unwrap_or_default();
                let level = set.trim().trim_start_matches("constant:").trim().parse::<f32>().ok();
                v.store(level.filter(|l| l.is_finite() && *l > 0.0).unwrap_or(0.0));
            } else {
                v.reload();
            }
            tracing::info!("menu: {} = {}", v.name, v.get());
        }
    }
    for v in [&AMBIENT_CAMERA, &AMBIENT_SHADED, &LASER_DEPTH, &PARTICLE_DEPTH, &REFLECT_SKYLIT, &AMBIENT_LOCAL_GATE] {
        if of(v.name) {
            v.reload();
            tracing::info!("menu: {} = {}", v.name, u8::from(v.get()));
        }
    }
}
