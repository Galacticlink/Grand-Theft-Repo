//! A coloured progress bar on the console (stderr), for the long steps the
//! launcher runs before the game (making the shader pipelines). Drawn only
//! when stderr is a console; a redirected run gets the plain lines alone.
//! (The launcher's window shows colour codes: cmd turns them on for its own
//! colours, and the console's mode is shared.)

use std::io::{IsTerminal, Write};
use std::time::Instant;

pub struct Bar {
    label: &'static str,
    total: usize,
    began: Instant,
    last: Option<Instant>,
    on: bool,
}

/// The bar's colours, left to right: blue, violet, magenta, pink, orange,
/// gold (a sunset over the water).
const STOPS: [(f32, f32, f32); 6] =
    [(64.0, 110.0, 230.0), (130.0, 70.0, 220.0), (220.0, 40.0, 210.0), (240.0, 90.0, 160.0), (245.0, 140.0, 90.0), (250.0, 205.0, 110.0)];

fn colour(t: f32) -> (u8, u8, u8) {
    let t = t.clamp(0.0, 1.0) * (STOPS.len() - 1) as f32;
    let i = (t as usize).min(STOPS.len() - 2);
    let f = t - i as f32;
    let (a, b) = (STOPS[i], STOPS[i + 1]);
    let mix = |x: f32, y: f32| (x + (y - x) * f).round() as u8;
    (mix(a.0, b.0), mix(a.1, b.1), mix(a.2, b.2))
}

fn clock(s: f64) -> String {
    let s = s.max(0.0) as u64;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

/// The text of the bar at `done` of `total` after `secs` seconds, `width`
/// cells wide (with colour codes when `colour_on`).
pub fn line(label: &str, done: usize, total: usize, secs: f64, width: usize, colour_on: bool) -> String {
    let share = if total == 0 { 1.0 } else { (done as f64 / total as f64).min(1.0) };
    // Eighths of a cell, for a smooth front.
    const PARTS: [char; 8] = [' ', '▏', '▎', '▍', '▌', '▋', '▊', '▉'];
    let eighths = (share * width as f64 * 8.0).round() as usize;
    let mut bar = String::new();
    for cell in 0..width {
        let fill = eighths.saturating_sub(cell * 8).min(8);
        let ch = if fill == 8 { '█' } else { PARTS[fill] };
        if colour_on {
            let (r, g, b) = colour(cell as f32 / (width.max(2) - 1) as f32);
            if fill == 0 {
                bar.push_str("\x1b[38;2;70;55;90m░");
                continue;
            }
            bar.push_str(&format!("\x1b[38;2;{r};{g};{b}m{ch}"));
        } else {
            bar.push(if fill == 0 { '-' } else if fill == 8 { '#' } else { '>' });
        }
    }
    let eta = if done > 0 && done < total { format!(", {} left", clock(secs / done as f64 * (total - done) as f64)) } else { String::new() };
    if colour_on {
        let (r, g, b) = colour(share as f32);
        format!(
            "\x1b[1;38;2;245;120;200m{label}\x1b[0m \x1b[38;2;90;60;120m▕{bar}\x1b[38;2;90;60;120m▏\x1b[0m \x1b[1;38;2;{r};{g};{b}m{:>3.0}%\x1b[0m {done}/{total} \x1b[2m{}{eta}\x1b[0m",
            share * 100.0,
            clock(secs)
        )
    } else {
        format!("{label} [{bar}] {:>3.0}% {done}/{total} {}{eta}", share * 100.0, clock(secs))
    }
}

impl Bar {
    pub fn new(label: &'static str, total: usize) -> Bar {
        let on = std::io::stderr().is_terminal() && std::env::var_os("VICTORY_NO_PROGRESS").is_none();
        Bar { label, total, began: Instant::now(), last: None, on }
    }

    /// Redrawn at most ten times a second, and always at the end.
    pub fn set(&mut self, done: usize) {
        if !self.on {
            return;
        }
        let now = Instant::now();
        if done < self.total && self.last.is_some_and(|t| now.duration_since(t).as_millis() < 100) {
            return;
        }
        self.last = Some(now);
        let text = line(self.label, done, self.total, self.began.elapsed().as_secs_f64(), 36, true);
        let mut err = std::io::stderr().lock();
        let _ = write!(err, "\r\x1b[2K{text}");
        let _ = err.flush();
    }

    pub fn finish(&mut self) {
        if self.on && self.last.is_some() {
            self.set(self.total);
            let _ = writeln!(std::io::stderr());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::line;

    #[test]
    fn the_bar_fills_with_the_share_done() {
        assert_eq!(line("X", 0, 10, 0.0, 4, false), "X [----]   0% 0/10 0:00");
        assert_eq!(line("X", 5, 10, 10.0, 4, false), "X [##--]  50% 5/10 0:10, 0:10 left");
        assert_eq!(line("X", 10, 10, 20.0, 4, false), "X [####] 100% 10/10 0:20");
        assert_eq!(line("X", 0, 0, 0.0, 2, false), "X [##] 100% 0/0 0:00");
        assert!(line("X", 3, 10, 1.0, 8, true).contains('%'));
    }
}
