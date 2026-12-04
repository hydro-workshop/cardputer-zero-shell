use crate::{Config, Frame, Screen, layout::Layout, store::Store};
use std::time::Instant;
#[path = "collage.rs"]
mod collage;
#[path = "retro.rs"]
mod retro;

pub const W: usize = 320;
pub const H: usize = 170;
pub const LIST_VISIBLE: usize = 4;
const CONTENT_MARGIN: u16 = 2;
const CONTENT_RIGHT: u16 = W as u16 - CONTENT_MARGIN;
const CONTENT_WIDTH: u16 = CONTENT_RIGHT - CONTENT_MARGIN;
pub fn store_motion(store: &Store, layout: Layout, now: Instant) -> (u16, Option<Instant>) {
    let Some((_, name)) = store.view.active_name() else { return (0, None); };
    let travel = match layout {
        Layout::Collage => collage::store_width(name).saturating_sub(collage::STORE_NAME_WIDTH),
        Layout::Retro => retro::store_travel(name),
    };
    store.marquee(now, travel)
}

pub type Rect = [u16; 4];
const FULL: Rect = [0, 0, W as u16, H as u16];
const HOLD_POPUP: Rect = [78, 65, 164, 40];
fn intersects([x, y, w, h]: Rect, [a, b, c, d]: Rect) -> bool {
    x < a + c && a < x + w && y < b + d && b < y + h
}
include!(env!("CZ_ASSETS"));

#[derive(Clone, Copy, Debug)]
struct ScrollRail {
    top: u16,
    height: u16,
    thumb_top: u16,
    thumb_height: u16,
}

impl ScrollRail {
    fn new(top: u16, height: u16, first: usize, count: usize, visible: usize) -> Option<Self> {
        if count <= visible { return None; }
        let span = usize::from(height);
        let start = (span * first / count) as u16;
        let end = (span * (first + visible) / count) as u16;
        Some(Self { top, height, thumb_top: top + start, thumb_height: (end - start).max(1) })
    }
}

unsafe extern "C" {
    fn cz_rects(surface: *mut u16, commands: *const [u16; 5], count: usize);
}
fn rgb565([r, g, b]: [u8; 3]) -> u16 {
    u16::from(r >> 3) << 11 | u16::from(g >> 2) << 5 | u16::from(b >> 3)
}
pub fn rgb888(pixel: u16) -> [u8; 3] {
    let (r, g, b) = ((pixel >> 11) as u8, (pixel >> 5 & 63) as u8, (pixel & 31) as u8);
    [(r << 3) | (r >> 2), (g << 2) | (g >> 4), (b << 3) | (b >> 2)]
}

pub struct Pixel {
    pub data: Vec<u16>,
    pub damage: Vec<Rect>,
    batch: Vec<[u16; 5]>,
    cache: [String; 42],
    layout: Option<(Screen, Layout, usize, usize, bool, u8)>,
    clip: Rect,
    hold_overlay: Option<(crate::gesture::Hold, u8)>,
    full: bool,
    bg: u16, ink: u16, quiet: u16, accent: u16,
}

impl Pixel {
    pub fn new(cfg: &Config) -> Self {
        let mut pixel = Self {
            data: vec![0; W * H], damage: Vec::with_capacity(24), batch: Vec::new(),
            cache: std::array::from_fn(|_| String::new()), layout: None, clip: FULL, hold_overlay: None, full: true,
            bg: 0, ink: 0, quiet: 0, accent: 0,
        };
        pixel.palette(cfg);
        pixel
    }

    fn palette(&mut self, cfg: &Config) {
        let fg = PALETTE[cfg.fg];
        self.bg = rgb565(if cfg.bg == 0 { [4, 10, 5] } else { PALETTE[cfg.bg].map(|c| c / 7) });
        self.ink = rgb565(if cfg.bright { fg } else { fg.map(|c| (u16::from(c) * 4 / 5) as u8) });
        self.quiet = rgb565(fg.map(|c| (u16::from(c) * 3 / 5) as u8));
        self.accent = rgb565(fg);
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
    fn retro_home(&mut self, cfg: &Config, frame: &Frame<'_>) {
        let menu = if cfg.visible { 190 } else { CONTENT_WIDTH };
        for (index, icon) in [ICONS[0], TERMINAL_ICON, ICONS[2], ICONS[3]].into_iter().enumerate() {
            let y = 3 + 41 * index as u16;
            let selected = index == frame.selected;
            let bounds = [CONTENT_MARGIN, y, menu, 37];
            self.zone(index, bounds, if selected { "1" } else { "0" }, |p| {
                let color = p.selection(bounds, selected);
                p.spans(10, y + 10, icon, 2, color);
                let label = &cfg.labels[index];
                let scale = if Self::width(label, 2) > menu - 44 { 1 } else { 2 };
                p.text(41, y + if scale == 2 { 11 } else { 15 }, label, color, scale);
            });
        }
        if cfg.visible {
            self.zone(4, [196, 3, 1, 164], "split", |p| p.rect(196, 3, 1, 164, p.quiet));
            let status = frame.status;
            self.zone(5, [205, 3, 113, 45], status.battery_percent(), |p| {
                p.text(205, 3, "Battery", p.quiet, 1);
                p.text(205, 15, status.battery_percent(), p.ink, 2);
            });
            let name = status.name(19);
            self.zone(6, [205, 62, 113, 44], &format!("{name}\n{}", status.signal), |p| {
                p.rect(205, 62, 113, 1, p.quiet);
                p.text(205, 69, "Wi-Fi", p.quiet, 1);
                p.text(205, 82, &name, p.ink, if Self::width(&name, 2) <= 113 { 2 } else { 1 });
                p.text(205, 98, &status.signal, p.quiet, 1);
            });
            self.zone(7, [205, 112, 113, 54], &format!("{}\n{}", frame.clock, frame.date), |p| {
                p.rect(205, 112, 113, 1, p.quiet);
                p.text(205, 123, &frame.clock, p.ink, 2);
                p.text(205, 145, &frame.date, p.quiet, 1);
            });
        }
    }
    fn selection(&mut self, [x, y, width, height]: Rect, selected: bool) -> u16 {
        if selected {
            self.rect(x, y, width, height, self.accent);
            self.bg
        } else { self.ink }
    }
    fn selection_tint(&self) -> u16 {
        let bg = rgb888(self.bg);
        let accent = rgb888(self.accent);
        rgb565(std::array::from_fn(|i| ((u16::from(bg[i]) * 5 + u16::from(accent[i])) / 6) as u8))
    }
    fn hold_popup(&mut self, kind: crate::gesture::Hold, remaining: u8) {
        let [x, y, width, height] = HOLD_POPUP;
        self.rect(x, y, width, height, self.quiet);
        self.rect(x + 1, y + 1, width - 2, height - 2, self.bg);
        self.center(y + 10, kind.title(), self.ink, 1);
        const BAR: u16 = 128;
        let start = (W as u16 - BAR) / 2;
        self.rect(start, y + 24, BAR, 6, self.selection_tint());
        self.rect(start, y + 24, (BAR * u16::from(remaining) / 100).max(1), 6, self.accent);
    }
    pub fn draw(&mut self, cfg: &Config, frame: &Frame<'_>) {
        self.damage.clear();
        let screen = if matches!(frame.screen, Screen::Lock(_)) { Screen::Lock(false) } else { frame.screen };
        let option = match screen {
            Screen::Home => u8::from(cfg.visible) | (u8::from(cfg.home_light) << 1),
            Screen::Lock(_) => u8::from(cfg.visible) | (u8::from(cfg.home_light) << 1),
            Screen::Apps => u8::from(cfg.grid) | (u8::from(cfg.home_light) << 1) | (u8::from(cfg.visible) << 2),
            Screen::Files => u8::from(frame.files.as_ref().unwrap().body.preview())
                | (u8::from(cfg.home_light) << 1) | (u8::from(cfg.visible) << 2),
            Screen::Store => {
                let view = &frame.state.store.as_ref().unwrap().view;
                (if view.details.is_some() { 2 } else { u8::from(view.catalogue) })
                    | (u8::from(cfg.home_light) << 2) | (u8::from(cfg.visible) << 3)
            },
            Screen::Settings => frame.state.settings_section.map_or(0, |section| section as u8 + 1)
                | (u8::from(cfg.home_light) << 2) | (u8::from(cfg.visible) << 3),
            Screen::Timezone => u8::from(frame.timezone.as_ref().is_some_and(|view| view.confirm.is_some()))
                | (u8::from(cfg.home_light) << 2) | (u8::from(cfg.visible) << 3),
            Screen::Wifi => (match frame.wifi.as_ref().map(|view| view.layout) {
                Some(crate::wifi::Layout::List { pinned, .. }) => 1 + pinned as u8,
                Some(crate::wifi::Layout::Menu { lead }) => 3 + (lead as u8) * 4,
                _ => 0,
            }) | (u8::from(cfg.home_light) << 6) | (u8::from(cfg.visible) << 7),
            Screen::Updates | Screen::System => u8::from(cfg.home_light) | (u8::from(cfg.visible) << 1),
            Screen::Terminal => u8::from(cfg.home_light),
            _ => 0,
        };
        let layout = cfg.layout;
        let key = (screen, layout, cfg.fg, cfg.bg, cfg.bright, option);
        self.full = self.layout != Some(key)
            || (self.hold_overlay.is_some() && frame.hold_popup.is_none());
        self.layout = Some(key);
        if self.full {
            self.palette(cfg);
            if layout == Layout::Retro && cfg.home_light {
                let fg = PALETTE[cfg.fg];
                self.bg = rgb565([239, 244, 229]);
                self.ink = rgb565(fg.map(|c| (u16::from(c) / if cfg.bright { 3 } else { 2 }) as u8));
                self.accent = self.ink;
                self.quiet = rgb565([69, 89, 73]);
            }
        }
        if self.full {
            if layout == Layout::Retro || frame.screen == Screen::Sleep {
                self.rect(0, 0, 320, 170, if frame.screen == Screen::Sleep { 0 } else { self.bg });
            }
            self.damage.push(FULL);
        }
        match layout {
            Layout::Retro => self.draw_retro(cfg, frame),
            Layout::Collage => match frame.screen {
                Screen::Home => collage::draw(self, cfg, frame),
                Screen::Apps => collage::draw_apps(self, cfg, frame),
                Screen::Files => collage::draw_files(self, cfg, frame),
                Screen::Terminal => collage::terminal(self, cfg, frame),
                Screen::Store => collage::store(self, cfg, frame),
                Screen::System => collage::system(self, cfg, frame),
                Screen::Settings | Screen::Wifi | Screen::Updates | Screen::Timezone =>
                    collage::draw_settings(self, cfg, frame),
                Screen::Lock(armed) => collage::draw_lock(self, cfg, frame, armed),
                Screen::Sleep => {}
            },
        }
        if let Some((kind, remaining)) = frame.hold_popup {
            if self.full || self.hold_overlay != Some((kind, remaining))
                || self.damage.iter().any(|r| intersects(*r, HOLD_POPUP)) {
                if layout == Layout::Retro {
                    self.hold_popup(kind, remaining);
                } else {
                    self.flush();
                    collage::hold(self, kind, remaining);
                }
                if !self.full { self.damage.push(HOLD_POPUP); }
            }
        }
        self.hold_overlay = frame.hold_popup;
        self.flush();
    }

    fn flush(&mut self) {
        if !self.batch.is_empty() {
            // Every nonempty rectangle is clipped within this 320×170 u16 surface.
            unsafe { cz_rects(self.data.as_mut_ptr(), self.batch.as_ptr(), self.batch.len()); }
            self.batch.clear();
        }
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
