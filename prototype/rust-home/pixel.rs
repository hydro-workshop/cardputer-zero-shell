use crate::{Config, Frame, Screen, layout::Layout, store::Store};
use std::time::Instant;
#[path = "collage.rs"]
mod collage;

pub const W: usize = 320;
pub const H: usize = 170;
pub const LIST_VISIBLE: usize = 4;
const CONTENT_MARGIN: u16 = 2;
const CONTENT_RIGHT: u16 = W as u16 - CONTENT_MARGIN;
const CONTENT_WIDTH: u16 = CONTENT_RIGHT - CONTENT_MARGIN;
const LIST_LABEL_X: u16 = 20;
const LIST_VALUE_RIGHT: u16 = 293;
const STORE_NAME_WIDTH: u16 = 320 - 2 * LIST_LABEL_X;
const STORE_TOP: u16 = 32;
const STORE_ROW: u16 = 25;

pub fn store_motion(store: &Store, now: Instant) -> (u16, Option<Instant>) {
    let Some((_, name)) = store.view.active_name() else { return (0, None); };
    store.marquee(now, Pixel::width(name, 2).saturating_sub(STORE_NAME_WIDTH))
}

pub type Rect = [u16; 4];
const FULL: Rect = [0, 0, W as u16, H as u16];
const HOLD_POPUP: Rect = [78, 65, 164, 40];
fn intersects([x, y, w, h]: Rect, [a, b, c, d]: Rect) -> bool {
    x < a + c && a < x + w && y < b + d && b < y + h
}
include!(env!("CZ_ASSETS"));

fn content_row(y: u16, height: u16) -> Rect {
    [CONTENT_MARGIN, y, CONTENT_WIDTH, height]
}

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
    fn terminal_text(&mut self, mut x: u16, y: u16, value: &str) {
        for byte in value.bytes() {
            let glyph = match byte {
                b'a'..=b'z' => TERMINAL_LOWERCASE[usize::from(byte - b'a')],
                32..=126 => GLYPHS[usize::from(byte - 32)],
                _ => GLYPHS[usize::from(b'?' - 32)],
            };
            self.spans(x, y, glyph, 1, self.ink);
            x += 6;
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
    fn footer(&mut self, keys: &[(&str, &str)], notice: &str) {
        self.zone(41, [2, 152, 316, 16], &format!("{keys:?}\n{notice}"), |p| {
            p.rect(2, 152, 316, 1, p.quiet);
            if !notice.is_empty() { p.text(3, 158, notice, p.ink, 1); return; }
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
    fn right(&mut self, edge: u16, y: u16, text: &str, color: u16, scale: u16) {
        self.text(edge.saturating_sub(Self::width(text, scale)), y, text, color, scale);
    }
    fn header(&mut self, title: &str, mode: &str) {
        self.zone(40, content_row(2, 19), &format!("{title}\n{mode}"), |p| {
            p.text(3, 3, title, p.ink, 2);
            if !mode.is_empty() {
                let width = Self::width(mode, 1) + 8;
                p.rect(CONTENT_RIGHT - width, 4, width, 12, p.accent);
                p.right(314, 6, mode, p.bg, 1);
            }
            p.rect(2, 20, 316, 1, p.quiet);
        });
    }
    fn selection(&mut self, [x, y, width, height]: Rect, selected: bool) -> u16 {
        if selected {
            self.rect(x, y, width, height, self.accent);
            self.bg
        } else { self.ink }
    }
    fn menu_row(&mut self, slot: usize, bounds: Rect, selected: bool, content: &str,
                rail: Option<ScrollRail>, paint: impl FnOnce(&mut Self, u16)) {
        self.zone(slot, bounds, &format!("{selected}\n{content}\n{rail:?}"), |p| {
            let [x, y, width, height] = bounds;
            let color = p.selection([x, y + 1, width, height - 2], selected);
            paint(p, color);
            // Repaint the overlapping rail whenever this row is redrawn.
            if let Some(rail) = rail { p.paint_scroll_rail(rail); }
        });
    }
    fn list_row(&mut self, slot: usize, y: u16, height: u16, (label, value): (&str, &str),
                selected: bool, rail: Option<ScrollRail>) {
        self.menu_row(slot, content_row(y, height), selected, &format!("{label}\n{value}"), rail, |p, color| {
            // Keep the existing text columns when the background extends to the right edge.
            let room = LIST_VALUE_RIGHT - LIST_LABEL_X;
            let gap = if value.is_empty() { 0 } else { 12 };
            let label_width = Self::width(label, 2);
            let value_scale = if label_width + gap + Self::width(value, 2) <= room { 2 } else { 1 };
            let label_scale = if label_width + gap + Self::width(value, value_scale) <= room { 2 } else { 1 };
            let text_y = |scale| y + (height - 7 * scale) / 2;
            p.text(LIST_LABEL_X, text_y(label_scale), label, color, label_scale);
            p.right(LIST_VALUE_RIGHT, text_y(value_scale), value, color, value_scale);
        });
    }
    fn selection_tint(&self) -> u16 {
        let bg = rgb888(self.bg);
        let accent = rgb888(self.accent);
        rgb565(std::array::from_fn(|i| ((u16::from(bg[i]) * 5 + u16::from(accent[i])) / 6) as u8))
    }
    fn paint_scroll_rail(&mut self, rail: ScrollRail) {
        self.rect(310, rail.top, 2, rail.height, self.selection_tint());
        self.rect(310, rail.thumb_top, 2, rail.thumb_height, self.quiet);
    }
    fn store_name(&mut self, y: u16, name: &str, offset: u16, color: u16) {
        let clip = self.clip;
        self.clip = [LIST_LABEL_X, y, STORE_NAME_WIDTH, 14];
        self.text(LIST_LABEL_X - offset % 12, y, &name[usize::from(offset / 12)..], color, 2);
        self.clip = clip;
    }

    fn store_details(&mut self, detail: &crate::store::Details, offset: u16) {
        self.header("Store", "Details");
        self.zone(0, [2, 27, 316, 20], &format!("{offset}\n{}", detail.name), |p| {
            p.store_name(30, &detail.name, offset, p.ink);
        });
        for (i, version) in detail.versions.iter().enumerate() {
            let y = 52 + i as u16 * 10;
            self.zone(1 + i, [2, y, 316, 9], version, |p| p.text(LIST_LABEL_X, y, version, p.ink, 1));
        }
        for (i, line) in detail.description.iter().enumerate() {
            let y = 79 + i as u16 * 9;
            self.zone(3 + i, [2, y, 316, 9], line, |p| p.text(LIST_LABEL_X, y, line, p.quiet, 1));
        }
        for (i, line) in [&detail.notice, &detail.command].into_iter().enumerate() {
            let y = 131 + i as u16 * 10;
            self.zone(8 + i, [2, y, 316, 9], line, |p| p.text(LIST_LABEL_X, y, line, p.ink, 1));
        }
        let mut keys = vec![("R", "Refresh"), ("Esc", "Back")];
        if let Some(action) = detail.action { keys.insert(0, ("Enter", action)); }
        self.footer(&keys, "");
    }

    fn store(&mut self, cfg: &Config, f: &Frame<'_>) {
        let view = &f.state.store.as_ref().unwrap().view;
        if let Some(detail) = &view.details {
            self.store_details(detail, f.store_offset);
            return;
        }
        self.header("Store", "");
        self.zone(11, [2, 22, 316, 10], &view.heading, |p| p.text(LIST_LABEL_X, 23, &view.heading, p.quiet, 1));
        let rail = ScrollRail::new(STORE_TOP, STORE_ROW * LIST_VISIBLE as u16, view.first, view.count, LIST_VISIBLE);
        for slot in 0..LIST_VISIBLE {
            let (label, status, selected) = view.rows.get(slot)
                .map_or(("", "", false), |row| (row.label.as_str(), row.status.as_str(), row.selected));
            let y = STORE_TOP + slot as u16 * STORE_ROW;
            if view.catalogue {
                let offset = if selected { f.store_offset } else { 0 };
                self.menu_row(slot, content_row(y, STORE_ROW), selected, &format!("{offset}\n{label}"),
                              rail, |p, color| p.store_name(y + (STORE_ROW - 14) / 2, label, offset, color));
            } else {
                self.list_row(slot, y, STORE_ROW, (label, status), selected, rail);
            }
        }
        if !view.catalogue {
            for (i, detail) in view.detail.iter().enumerate() {
                let y = 133 + i as u16 * 9;
                self.zone(12 + i, [2, y, 316, 9], detail, |p| p.text(3, y, detail, p.quiet, 1));
            }
        }
        let enter = if view.catalogue { "Details" } else { "Get" };
        let exit = crate::app_exit_keys(cfg, f.escape_hold);
        self.footer(&[(&cfg.movement(), "Move"), ("Enter", enter), ("R", "Refresh"), (&exit.0, exit.1)], "");
    }

    fn terminal(&mut self, f: &Frame<'_>) {
        let pane = &f.state.terminal.as_ref().unwrap().view;
        self.header(crate::TERM_LABEL, if pane.offset > 0 { "History" } else { "" });
        for row in 0..15 {
            let y = 25 + row as u16 * 8;
            let empty = if row == 0 { pane.message } else { "" };
            let text = pane.lines.get(row).map_or(empty, String::as_str);
            let cursor = pane.cursor.filter(|&(at, col)| at == row && col < 52).map(|(_, col)| col);
            self.zone(row, [3, y, 313, 8], &format!("{cursor:?}:{text}"), |p| {
                p.terminal_text(3, y, &text[..text.len().min(52)]);
                if let Some(col) = cursor { p.rect(3 + 6 * col as u16, y + 7, 5, 1, p.accent); }
            });
        }
        self.footer(&[(if f.escape_hold { "Hold Esc" } else { "Ctrl-]" }, "Exit"), ("Ctrl-^", "Lock"), ("Alt+Tab", "Switch")], "");
    }
    fn system(&mut self, cfg: &Config, f: &Frame<'_>) {
        self.header(&cfg.labels[2], "");
        let value = &f.status.battery;
        self.zone(0, [3, 30, 150, 45], value, |p| {
            p.text(3, 30, "Battery", p.quiet, 1);
            p.text(3, 42, value, p.ink, 2);
            if let Some(capacity) = value.split_once('%').and_then(|(n, _)| n.parse::<u16>().ok()) {
                let count = ((capacity * 5 + 50) / 100).max(u16::from(capacity > 0));
                let segment = (150 - 8) / 5;
                p.rect(3, 62, 5 * segment + 2, 11, p.quiet);
                p.rect(5 + 5 * segment, 65, 3, 5, p.quiet);
                p.rect(4, 63, 5 * segment, 9, p.bg);
                for index in 0..count { p.rect(5 + index * segment, 64, segment - 2, 7, p.accent); }
            }
        });
        for (id, y, name, value) in [(1, 85, "Wi-Fi", f.status.wifi), (2, 116, "Uptime", &*f.status.uptime)] {
            self.zone(id, [2, y, 316, 29], value, |p| {
                p.rect(2, y, 316, 1, p.quiet);
                p.text(3, y + 7, name, p.quiet, 1);
                p.right(317, y + 7, value, p.ink, 2);
            });
        }
        self.footer(&[("Esc", "Back")], "");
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
                if view.details.is_some() { 2 } else { u8::from(view.catalogue) }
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
            Screen::Updates => u8::from(cfg.home_light) | (u8::from(cfg.visible) << 1),
            _ => 0,
        };
        let layout = cfg.layout.for_screen(screen);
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
            if layout == Layout::Retro || !matches!(frame.screen, Screen::Home | Screen::Apps | Screen::Files | Screen::Settings
                         | Screen::Wifi | Screen::Updates | Screen::Timezone | Screen::Lock(_)) {
                self.rect(0, 0, 320, 170, if frame.screen == Screen::Sleep { 0 } else { self.bg });
            }
            self.damage.push(FULL);
        }
        match frame.screen {
            Screen::Home if layout == Layout::Retro => self.retro_home(cfg, frame),
            Screen::Home => collage::draw(self, cfg, frame),
            Screen::Apps => collage::draw_apps(self, cfg, frame),
            Screen::Files => collage::draw_files(self, cfg, frame),
            Screen::Terminal => self.terminal(frame),
            Screen::Store => self.store(cfg, frame),
            Screen::System => self.system(cfg, frame),
            Screen::Settings | Screen::Wifi | Screen::Updates | Screen::Timezone =>
                collage::draw_settings(self, cfg, frame),
            Screen::Lock(armed) => collage::draw_lock(self, cfg, frame, armed),
            Screen::Sleep => {}
        }
        if let Some((kind, remaining)) = frame.hold_popup {
            if self.full || self.hold_overlay != Some((kind, remaining))
                || self.damage.iter().any(|r| intersects(*r, HOLD_POPUP)) {
                self.hold_popup(kind, remaining);
                if !self.full { self.damage.push(HOLD_POPUP); }
            }
        }
        self.hold_overlay = frame.hold_popup;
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
