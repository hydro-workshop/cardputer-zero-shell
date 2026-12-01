use crate::{Config, Frame, Screen};
use std::{fs::File, io::{self, Write}, path::Path};

pub const W: usize = 320;
pub const H: usize = 170;
pub type Rect = [u16; 4];
const FULL: Rect = [0, 0, W as u16, H as u16];
include!(env!("CZ_ASSETS"));

unsafe extern "C" {
    fn cz_rects(surface: *mut u16, commands: *const [u16; 5], count: usize);
}
fn rgb565([r, g, b]: [u8; 3]) -> u16 {
    u16::from(r >> 3) << 11 | u16::from(g >> 2) << 5 | u16::from(b >> 3)
}
fn rgb888(pixel: u16) -> [u8; 3] {
    let (r, g, b) = ((pixel >> 11) as u8, (pixel >> 5 & 63) as u8, (pixel & 31) as u8);
    [(r << 3) | (r >> 2), (g << 2) | (g >> 4), (b << 3) | (b >> 2)]
}

pub struct Pixel {
    pub data: Vec<u16>,
    pub damage: Vec<Rect>,
    batch: Vec<[u16; 5]>,
    cache: [String; 9],
    layout: Option<Screen>,
    clip: Rect,
    full: bool,
    bg: u16, ink: u16, quiet: u16, accent: u16,
}

impl Pixel {
    pub fn new(cfg: &Config) -> Self {
        let fg = PALETTE[cfg.fg];
        Self { data: vec![0; W * H], damage: Vec::with_capacity(9), batch: Vec::new(),
            cache: Default::default(), layout: None, clip: FULL, full: true,
            bg: rgb565(if cfg.bg == 0 { [4, 10, 5] } else { PALETTE[cfg.bg].map(|c| c / 7) }),
            ink: rgb565(if cfg.bright { fg } else { fg.map(|c| (u16::from(c) * 4 / 5) as u8) }),
            quiet: rgb565(fg.map(|c| (u16::from(c) * 3 / 5) as u8)), accent: rgb565(fg) }
    }

    pub fn invalidate(&mut self) { self.layout = None; }

    fn rect(&mut self, x: u16, y: u16, w: u16, h: u16, color: u16) {
        let [left, top, width, height] = self.clip;
        let (right, bottom) = ((x + w).min(left + width), (y + h).min(top + height));
        let (x, y) = (x.max(left), y.max(top));
        if x < right && y < bottom { self.batch.push([x, y, right - x, bottom - y, color]); }
    }
    fn spans(&mut self, x: u16, y: u16, spans: &[[u16; 3]], scale: u16, color: u16) {
        for &[dx, dy, length] in spans {
            self.rect(x + dx * scale, y + dy * scale, length * scale, scale, color);
        }
    }
    fn width(text: &str, scale: u16) -> u16 { (text.len() as u16 * 6).saturating_sub(1) * scale }
    fn text(&mut self, mut x: u16, y: u16, value: &str, color: u16, scale: u16) {
        for byte in value.bytes() {
            let glyph = if (32..=126).contains(&byte) { byte } else { b'?' };
            self.spans(x, y, GLYPHS[usize::from(glyph - 32)], scale, color);
            x += 6 * scale;
        }
    }
    fn center(&mut self, y: u16, value: &str, color: u16, scale: u16) {
        self.text(320_u16.saturating_sub(Self::width(value, scale)) / 2, y, value, color, scale);
    }
    fn zone(&mut self, id: usize, bounds: Rect, value: &str, paint: impl FnOnce(&mut Self)) {
        if !self.full && self.cache[id] == value { return; }
        self.cache[id].clear();
        self.cache[id].push_str(value);
        self.clip = bounds;
        if !self.full {
            let [x, y, w, h] = bounds;
            self.rect(x, y, w, h, self.bg);
            self.damage.push(bounds);
        }
        paint(self);
        self.clip = FULL;
    }
    fn footer(&mut self, keys: &[(&str, &str)]) {
        self.zone(8, [2, 152, 316, 16], "footer", |p| {
            p.rect(2, 152, 316, 1, p.quiet);
            let mut x = 3;
            for &(key, action) in keys {
                let width = Self::width(key, 1) + 4;
                p.rect(x, 156, width, 11, p.accent);
                p.text(x + 2, 158, key, p.bg, 1);
                p.text(x + width + 4, 158, action, p.ink, 1);
                x += width + Self::width(action, 1) + 13;
            }
        });
    }
    fn home(&mut self, cfg: &Config, frame: &Frame<'_>) {
        let menu = if cfg.visible { 190 } else { 316 };
        for (index, icon) in ICONS.iter().enumerate() {
            let y = 3 + 37 * index as u16;
            let selected = index == frame.selected;
            self.zone(index, [2, y, menu, 32], if selected { "1" } else { "0" }, |p| {
                let color = if selected {
                    p.rect(2, y, menu, 32, p.accent);
                    p.bg
                } else { p.ink };
                p.spans(10, y + 7, icon, 2, color);
                let label = &cfg.labels[index];
                let scale = if Self::width(label, 2) > menu - 44 { 1 } else { 2 };
                p.text(41, y + if scale == 2 { 9 } else { 12 }, label, color, scale);
            });
        }
        if cfg.visible {
            self.zone(4, [196, 3, 1, 144], "split", |p| p.rect(196, 3, 1, 144, p.quiet));
            let status = frame.status;
            self.zone(5, [205, 3, 113, 45], &status.battery, |p| {
                p.text(205, 3, "Battery", p.quiet, 1);
                p.text(205, 15, &status.battery, p.ink, 2);
            });
            let name = status.name(19);
            self.zone(6, [205, 58, 113, 44], &format!("{name}\n{}", status.signal), |p| {
                p.rect(205, 58, 113, 1, p.quiet);
                p.text(205, 65, "Wi-Fi", p.quiet, 1);
                p.text(205, 78, &name, p.ink, if Self::width(&name, 2) <= 113 { 2 } else { 1 });
                p.text(205, 94, &status.signal, p.quiet, 1);
            });
            self.zone(7, [205, 103, 113, 45], &format!("{}\n{}", frame.clock, frame.date), |p| {
                p.rect(205, 103, 113, 1, p.quiet);
                p.text(205, 115, &frame.clock, p.ink, 2);
                p.text(205, 137, &frame.date, p.quiet, 1);
            });
        }
        self.footer(&[(&cfg.movement(), "Move"), ("Enter", "Open"), (&cfg.lock_key(), "Lock")]);
    }
    pub fn draw(&mut self, cfg: &Config, frame: &Frame<'_>) {
        self.damage.clear();
        self.full = self.layout != Some(frame.screen);
        self.layout = Some(frame.screen);
        if self.full {
            self.rect(0, 0, 320, 170, if frame.screen == Screen::Sleep { 0 } else { self.bg });
            self.damage.push(FULL);
        }
        match frame.screen {
            Screen::Home => self.home(cfg, frame),
            Screen::Lock(armed) => {
                self.zone(7, [2, 3, 316, 145], &frame.clock, |p| {
                    p.center(15, "LOCKED", p.quiet, 2);
                    p.center(52, &frame.clock, p.ink, 4);
                    p.center(96, &frame.date, p.quiet, 2);
                });
                self.footer(if armed { &[("Enter", "Unlock")] } else { &[("Tab", "Then Enter")] });
            }
            Screen::Scope(index) => {
                self.zone(7, [2, 2, 316, 146], &cfg.labels[index], |p| {
                    p.text(3, 3, &cfg.labels[index], p.ink, 2);
                    p.rect(2, 20, 316, 1, p.quiet);
                    p.center(78, "Outside the Home prototype", p.quiet, 1);
                });
                self.footer(&[("Esc", "Back")]);
            }
            Screen::Sleep => {}
        }
        if !self.batch.is_empty() {
            // Every nonempty rectangle is clipped within this 320×170 u16 surface.
            unsafe { cz_rects(self.data.as_mut_ptr(), self.batch.as_ptr(), self.batch.len()); }
            self.batch.clear();
        }
    }

    pub fn snapshot(&self, path: &Path) -> io::Result<()> {
        let mut output = File::create(path)?;
        write!(output, "P6\n{W} {H}\n255\n")?;
        let rgb: Vec<u8> = self.data.iter().flat_map(|&pixel| rgb888(pixel)).collect();
        output.write_all(&rgb)
    }
}

pub fn copy(frame: &Pixel, target: &mut [u8], pitch: usize, bytes: usize) -> usize {
    let mut copied = 0;
    for &rect in &frame.damage {
        let [x, y, w, h] = rect.map(usize::from);
        for row in y..y + h {
            let source = &frame.data[row * W + x..row * W + x + w];
            let dest = &mut target[row * pitch + x * bytes..row * pitch + (x + w) * bytes];
            if bytes == 2 {
                // The supported native ABI is little-endian, and source contains w u16s.
                dest.copy_from_slice(unsafe {
                    std::slice::from_raw_parts(source.as_ptr().cast::<u8>(), w * 2)
                });
            } else {
                for (&pixel, out) in source.iter().zip(dest.chunks_exact_mut(4)) {
                    let [r, g, b] = rgb888(pixel);
                    out.copy_from_slice(&[b, g, r, 0]);
                }
            }
            copied += dest.len();
        }
    }
    copied
}
