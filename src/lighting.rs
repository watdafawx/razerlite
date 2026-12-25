//! Software lighting layers for the Huntsman V2 Analog.
//!
//! The keyboard's built-in effects run one at a time. Layers are drawn here instead and streamed
//! to the keyboard as custom frames (~20 fps, volatile: nothing is written to onboard memory).
//! Runs in the tray process. The window edits `Config::layers`; the engine re-reads the config
//! file when it changes.

use crate::config::Config;
use crate::proto::{cmd, transact};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant, SystemTime};

pub const ROWS: usize = 8; // 6 key rows + 2 underglow rows
pub const COLS: usize = 22;
const FRAME: Duration = Duration::from_millis(50);
/// An unchanged frame is still resent this often, which also notices a re-plugged keyboard.
const KEEPALIVE: Duration = Duration::from_secs(2);
/// Silence this long means the PC slept: the keyboard may have left custom mode.
const STALE: Duration = Duration::from_secs(10);

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Static,
    Spectrum,
    Wave,
    Breathing,
    Ripple,
    Reactive,
    Starlight,
}

impl Kind {
    pub const ALL: [Kind; 7] = [Kind::Static, Kind::Spectrum, Kind::Wave, Kind::Breathing, Kind::Ripple, Kind::Reactive, Kind::Starlight];
    pub fn name(self) -> &'static str {
        match self {
            Kind::Static => "Static",
            Kind::Spectrum => "Spectrum",
            Kind::Wave => "Wave",
            Kind::Breathing => "Breathing",
            Kind::Ripple => "Ripple",
            Kind::Reactive => "Reactive",
            Kind::Starlight => "Starlight",
        }
    }
    pub fn uses_color(self) -> bool {
        !matches!(self, Kind::Spectrum | Kind::Wave)
    }
    /// Effect layers only light some keys and let the layers below show through.
    pub fn is_overlay(self) -> bool {
        matches!(self, Kind::Ripple | Kind::Reactive | Kind::Starlight)
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Layer {
    pub kind: Kind,
    pub color: [u8; 3],
    /// 1 fast ..= 3 slow
    pub speed: u8,
    pub on: bool,
}

impl Layer {
    pub fn new(kind: Kind, color: [u8; 3]) -> Self {
        Self { kind, color, speed: 2, on: true }
    }
}

// ---------------------------------------------------------------- key positions

/// Matrix column of each key in a row (Razer's 22-column layout), in keymap order.
const MATRIX_COLS: [&[u8]; 6] = [
    &[1, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17],
    &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21],
    &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21],
    &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 14, 18, 19, 20],
    &[1, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 14, 16, 18, 19, 20, 21],
    &[1, 2, 3, 7, 11, 12, 13, 14, 15, 16, 17, 19, 20],
];

#[derive(Clone, Copy, Debug)]
pub struct KeyPos {
    pub id: u8,
    pub row: usize,
    pub col: usize,
    /// physical centre in key units
    pub x: f32,
    pub y: f32,
}

pub fn key_positions() -> Vec<KeyPos> {
    let mut out = Vec::new();
    for (r, row) in crate::keymap::ROWS.iter().enumerate() {
        let mut x = 0.0;
        let mut i = 0;
        for k in row.iter() {
            if k.id != 0 {
                let col = MATRIX_COLS[r].get(i).copied().unwrap_or(0) as usize;
                out.push(KeyPos { id: k.id, row: r, col, x: x + k.w / 2.0, y: r as f32 + k.h / 2.0 });
                i += 1;
            }
            x += k.w;
        }
    }
    out
}

/// Physical position of every matrix cell. Unmapped cells copy the nearest mapped cell in the row,
/// so an LED we don't know about still shows something sensible.
#[allow(clippy::needless_range_loop)] // indexes two rows/cols at once; iterators would obscure it
fn cell_positions(keys: &[KeyPos]) -> [[(f32, f32); COLS]; ROWS] {
    let mut p = [[(f32::NAN, 0.0); COLS]; ROWS];
    for k in keys {
        if k.row < ROWS && k.col < COLS {
            p[k.row][k.col] = (k.x, k.y);
        }
    }
    for r in 0..6 {
        for c in 0..COLS {
            if p[r][c].0.is_nan() {
                let near = (0..COLS).filter(|&j| !p[r][j].0.is_nan()).min_by_key(|&j| (j as i32 - c as i32).abs());
                p[r][c] = near.map(|j| p[r][j]).unwrap_or((c as f32, r as f32 + 0.5));
            }
        }
    }
    // Underglow strips: spread across the board's width, below the bottom row.
    for r in 6..ROWS {
        for c in 0..COLS {
            p[r][c] = (c as f32 / (COLS - 1) as f32 * 22.5, 6.0);
        }
    }
    p
}

// ---------------------------------------------------------------- renderer

pub type Frame = [[[u8; 3]; COLS]; ROWS];

pub struct Renderer {
    cells: [[(f32, f32); COLS]; ROWS],
    /// (x, y, time) of recent key presses
    presses: Vec<(f32, f32, f32)>,
}

fn speed_mul(s: u8) -> f32 {
    [1.6, 1.0, 0.6][s.clamp(1, 3) as usize - 1]
}

fn hsv(h: f32) -> [f32; 3] {
    let h = h.rem_euclid(1.0) * 6.0;
    let x = 1.0 - (h % 2.0 - 1.0).abs();
    match h as u32 {
        0 => [1.0, x, 0.0],
        1 => [x, 1.0, 0.0],
        2 => [0.0, 1.0, x],
        3 => [0.0, x, 1.0],
        4 => [x, 0.0, 1.0],
        _ => [1.0, 0.0, x],
    }
}

fn rgbf(c: [u8; 3]) -> [f32; 3] {
    c.map(|v| v as f32 / 255.0)
}

fn hash(a: u32) -> f32 {
    let mut x = a.wrapping_mul(0x9E37_79B9) ^ 0x85EB_CA6B;
    x ^= x >> 15;
    x = x.wrapping_mul(0x2C1B_3C6D);
    x ^= x >> 12;
    (x & 0xFFFF) as f32 / 65535.0
}

impl Default for Renderer {
    fn default() -> Self {
        Self::new()
    }
}

impl Renderer {
    pub fn new() -> Self {
        Self { cells: cell_positions(&key_positions()), presses: Vec::new() }
    }

    pub fn press(&mut self, x: f32, y: f32, t: f32) {
        self.presses.push((x, y, t));
        if self.presses.len() > 64 {
            self.presses.remove(0);
        }
    }

    /// Colour (0..1) of one point, layers composited bottom to top.
    pub fn color_at(&self, layers: &[Layer], x: f32, y: f32, t: f32) -> [f32; 3] {
        let mut out = [0.0f32; 3];
        for l in layers.iter().filter(|l| l.on) {
            let sp = speed_mul(l.speed);
            let col = rgbf(l.color);
            let (c, a): ([f32; 3], f32) = match l.kind {
                Kind::Static => (col, 1.0),
                Kind::Spectrum => (hsv(t * 0.08 * sp), 1.0),
                Kind::Wave => (hsv(t * 0.3 * sp - x / 22.0), 1.0),
                Kind::Breathing => {
                    let k = 0.5 - 0.5 * (t * 1.6 * sp).cos();
                    (col.map(|v| v * k), 1.0)
                }
                Kind::Ripple => {
                    let mut a = 0.0f32;
                    for &(px, py, pt) in &self.presses {
                        let age = t - pt;
                        let life = 1.4 / sp;
                        if age < 0.0 || age > life {
                            continue;
                        }
                        let d = ((x - px).powi(2) + ((y - py) * 1.1).powi(2)).sqrt();
                        let ring = (1.0 - (d - age * 14.0 * sp).abs() / 1.3).max(0.0);
                        a = a.max(ring * (1.0 - age / life));
                    }
                    (col, a)
                }
                Kind::Reactive => {
                    let mut a = 0.0f32;
                    for &(px, py, pt) in &self.presses {
                        let age = t - pt;
                        let life = 1.2 / sp;
                        if age >= 0.0 && age < life && (x - px).abs() < 0.6 && (y - py).abs() < 0.6 {
                            a = a.max(1.0 - age / life);
                        }
                    }
                    (col, a)
                }
                Kind::Starlight => {
                    // Each key twinkles in its own random slot.
                    let period = 2.4 / sp;
                    let seed = (x * 7.0) as u32 * 131 + (y * 3.0) as u32;
                    let phase = t / period + hash(seed);
                    let slot = phase.floor() as u32;
                    let a = if hash(seed ^ slot.wrapping_mul(7919)) < 0.18 { (std::f32::consts::PI * phase.fract()).sin() } else { 0.0 };
                    (col, a)
                }
            };
            let a = a.clamp(0.0, 1.0);
            for i in 0..3 {
                out[i] = out[i] * (1.0 - a) + c[i] * a;
            }
        }
        out
    }

    #[allow(clippy::needless_range_loop)] // indexes the cell grid and the frame buffer together
    pub fn frame(&mut self, layers: &[Layer], t: f32) -> Frame {
        self.presses.retain(|p| t - p.2 < 2.5);
        let mut f = [[[0u8; 3]; COLS]; ROWS];
        for r in 0..ROWS {
            for c in 0..COLS {
                let (x, y) = self.cells[r][c];
                f[r][c] = self.color_at(layers, x, y, t).map(|v| (v * 255.0).round() as u8);
            }
        }
        f
    }
}

// ---------------------------------------------------------------- engine (tray process)

/// Virtual-key code for a USB HID usage (page 7). Used to see which keys were pressed.
fn vk_for_hid(h: u8) -> Option<u16> {
    Some(match h {
        4..=29 => 0x41 + (h - 4) as u16,
        30..=38 => 0x31 + (h - 30) as u16,
        39 => 0x30,
        40 => 0x0D,
        41 => 0x1B,
        42 => 0x08,
        43 => 0x09,
        44 => 0x20,
        45 => 0xBD,
        46 => 0xBB,
        47 => 0xDB,
        48 => 0xDD,
        49 => 0xDC,
        51 => 0xBA,
        52 => 0xDE,
        53 => 0xC0,
        54 => 0xBC,
        55 => 0xBE,
        56 => 0xBF,
        57 => 0x14,
        58..=69 => 0x70 + (h - 58) as u16,
        70 => 0x2C,
        71 => 0x91,
        72 => 0x13,
        73 => 0x2D,
        74 => 0x24,
        75 => 0x21,
        76 => 0x2E,
        77 => 0x23,
        78 => 0x22,
        79 => 0x27,
        80 => 0x25,
        81 => 0x28,
        82 => 0x26,
        83 => 0x90,
        84 => 0x6F,
        85 => 0x6A,
        86 => 0x6D,
        87 => 0x6B,
        89..=97 => 0x61 + (h - 89) as u16,
        98 => 0x60,
        99 => 0x6E,
        101 => 0x5D,
        224 => 0xA2,
        225 => 0xA0,
        226 => 0xA4,
        227 => 0x5B,
        228 => 0xA3,
        229 => 0xA1,
        230 => 0xA5,
        _ => return None,
    })
}

pub fn send_frame(dev: &hidapi::HidDevice, f: &Frame) -> anyhow::Result<()> {
    for (r, row) in f.iter().enumerate() {
        let mut a = Vec::with_capacity(5 + COLS * 3);
        a.extend([0, 0, r as u8, 0, (COLS - 1) as u8]);
        for c in row {
            a.extend(c);
        }
        transact(dev, cmd((5 + COLS * 3) as u8, 0x0f, 0x03), &a, None)?;
    }
    Ok(())
}

/// Switch the keyboard to show custom frames (volatile).
pub fn custom_mode(dev: &hidapi::HidDevice) -> anyhow::Result<()> {
    transact(dev, cmd(0x0c, 0x0f, 0x02), &[0, 0, 0x08], None).map(|_| ())
}

/// Process list scan, at most every 3 s.
#[derive(Default)]
struct SynapseCheck(Option<(Instant, bool)>);
impl SynapseCheck {
    fn get(&mut self) -> bool {
        match self.0 {
            Some((at, v)) if at.elapsed() < Duration::from_secs(3) => v,
            _ => {
                let v = crate::state::synapse_running();
                self.0 = Some((Instant::now(), v));
                v
            }
        }
    }
}

fn config_mtime() -> Option<SystemTime> {
    std::fs::metadata(crate::config::path()).and_then(|m| m.modified()).ok()
}

/// `sent` is the last frame the keyboard accepted, `None` after an error, reconnect or config change.
fn needs_send(sent: Option<&(Frame, Instant)>, f: &Frame, now: Instant) -> bool {
    sent.is_none_or(|(last, at)| last != f || now.duration_since(*at) >= KEEPALIVE)
}

/// Background thread in the tray process. Sleeps (1 s checks) while layers are off.
pub fn spawn() {
    std::thread::Builder::new().name("layers".into()).spawn(engine).ok();
}

fn engine() {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
    let start = Instant::now();
    let mut cfg = Config::load();
    let mut mtime = config_mtime();
    let mut last_check = Instant::now();
    let mut dev: Option<hidapi::HidDevice> = None;
    let mut api: Option<hidapi::HidApi> = None;
    let mut retry_at = Instant::now();
    let mut sent: Option<(Frame, Instant)> = None;
    let mut r = Renderer::new();
    let mut synapse = SynapseCheck::default();
    let keys: Vec<(u16, f32, f32)> = key_positions().iter().filter_map(|k| crate::keymap::default_hid(k.id).and_then(vk_for_hid).map(|vk| (vk, k.x, k.y))).collect();

    loop {
        if last_check.elapsed() > Duration::from_secs(1) {
            last_check = Instant::now();
            let m = config_mtime();
            if m != mtime {
                mtime = m;
                cfg = Config::load();
                sent = None;
            }
        }
        let active = cfg.layers_on && cfg.layers.iter().any(|l| l.on);
        if !active || synapse.get() {
            dev = None;
            sent = None;
            std::thread::sleep(Duration::from_millis(500));
            continue;
        }
        let tick = Instant::now();
        let t = start.elapsed().as_secs_f32();
        for &(vk, x, y) in &keys {
            // Low bit: pressed since the last call.
            if unsafe { GetAsyncKeyState(vk as i32) } & 1 != 0 {
                r.press(x, y, t);
            }
        }
        if dev.is_none() && Instant::now() >= retry_at {
            if api.is_none() {
                api = hidapi::HidApi::new().ok();
            } else if let Some(a) = api.as_mut() {
                let _ = a.refresh_devices();
            }
            dev = api.as_ref().and_then(|a| crate::device::open(a, crate::device::KB_PID, crate::device::KB_IFACE).ok());
            retry_at = Instant::now() + Duration::from_secs(3);
        }
        if let Some(d) = &dev {
            let f = r.frame(&cfg.layers, t);
            if sent.is_some_and(|(_, at)| at.elapsed() > STALE) {
                sent = None;
            }
            if needs_send(sent.as_ref(), &f, Instant::now()) {
                // Custom mode goes out with the first frame after anything that reset `sent`.
                let ok = send_frame(d, &f).and_then(|_| if sent.is_some() { Ok(()) } else { custom_mode(d) });
                match ok {
                    Ok(()) => sent = Some((f, Instant::now())),
                    Err(_) => {
                        dev = None;
                        sent = None;
                    }
                }
            }
        }
        if let Some(rest) = FRAME.checked_sub(tick.elapsed()) {
            std::thread::sleep(rest);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_key_has_a_matrix_cell() {
        let keys = key_positions();
        assert_eq!(keys.len(), 104);
        let mut seen = std::collections::HashSet::new();
        for k in &keys {
            assert!(k.col > 0 && k.col < COLS, "key {} has no column", k.id);
            assert!(seen.insert((k.row, k.col)), "two keys on cell {:?}", (k.row, k.col));
        }
    }

    #[test]
    fn unchanged_frames_are_skipped() {
        let mut r = Renderer::new();
        let layers = [Layer::new(Kind::Static, [0, 0, 255])];
        let (first, later) = (r.frame(&layers, 0.0), r.frame(&layers, 9.0));
        let now = Instant::now();
        assert!(needs_send(None, &first, now), "first frame and after errors");
        let sent = Some((first, now));
        assert!(!needs_send(sent.as_ref(), &later, now + FRAME), "static layers don't stream");
        assert!(needs_send(sent.as_ref(), &later, now + KEEPALIVE), "keepalive");
        let moving = r.frame(&[Layer::new(Kind::Spectrum, [0; 3])], 1.0);
        assert!(needs_send(sent.as_ref(), &moving, now), "changed frame");
    }

    #[test]
    fn overlay_shows_base_through() {
        let r = Renderer::new();
        let layers = [Layer::new(Kind::Static, [0, 0, 255]), Layer::new(Kind::Ripple, [255, 0, 0])];
        // No presses: ripple is transparent, static blue shows.
        assert_eq!(r.color_at(&layers, 5.0, 2.0, 1.0), [0.0, 0.0, 1.0]);
    }

    #[test]
    fn ripple_reaches_neighbours() {
        let mut r = Renderer::new();
        let layers = [Layer::new(Kind::Static, [0, 0, 0]), Layer::new(Kind::Ripple, [255, 0, 0])];
        r.press(5.0, 2.0, 0.0);
        // Ring radius at t=0.2 with medium speed is 2.8 keys.
        assert!(r.color_at(&layers, 7.8, 2.0, 0.2)[0] > 0.5);
        assert!(r.color_at(&layers, 15.0, 2.0, 0.2)[0] < 0.01);
    }

    #[test]
    fn every_key_but_fn_has_a_vk() {
        for k in key_positions() {
            if k.id != crate::keymap::FN_KEY && k.id != 108 {
                let h = crate::keymap::default_hid(k.id).unwrap();
                assert!(vk_for_hid(h).is_some(), "no VK for key {} (hid {h})", k.id);
            }
        }
    }
}
