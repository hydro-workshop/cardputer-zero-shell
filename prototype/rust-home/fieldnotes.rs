//! Flat, damage-tracked pixel Home. Palettes change roles, not geometry.
use super::{Pixel, Rect, W, rgb565};

type Glyph = (usize, usize, usize);
include!("assets/fieldnotes-masks.rs");
const MASKS: &[u8] = include_bytes!("assets/fieldnotes-masks.bin");
const RAIL_LEFT: usize = 194;
const RAIL_TOP: usize = 6;
const ROW: usize = 40;

#[derive(Clone, Copy)]
struct Palette { bg: u16, ink: u16, quiet: u16, rail: u16, focus: u16, on_focus: u16 }
impl Palette {
    fn new(light: bool, bright: bool) -> Self {
        let colors = if light {
            [[250,244,233], [32,18,37], [77,66,88], [140,131,158], [167,58,42], [255,244,233]]
        } else {
            [[28,17,33], [255,245,223], [204,189,207], [126,112,142], [180,61,46], [255,247,225]]
        }.map(rgb565);
        let [bg, ink, quiet, rail, focus, on_focus] = colors;
        Self { bg, ink: if bright { ink } else { quiet }, quiet, rail, focus, on_focus }
    }
}

fn glyph(ch: char, face: &[Glyph]) -> Glyph {
    if face.len() == BODY.len() {
        face[if (' '..='~').contains(&ch) { ch as usize - 32 } else { b'?' as usize - 32 }]
    } else {
        CLOCK[if ('0'..=':').contains(&ch) { ch as usize - 48 } else { 10 }]
    }
}

fn width(value: &str, face: &[Glyph]) -> usize {
    value.chars().map(|ch| glyph(ch, face).1).sum()
}

fn blend(under: u16, over: u16, alpha: u8) -> u16 {
    if alpha == 255 { return over; }
    if alpha == 0 { return under; }
    let a = u16::from(alpha);
    let mix = |shift: u32, mask: u16| {
        let fg = (over >> shift) & mask;
        let bg = (under >> shift) & mask;
        ((fg * a + bg * (255 - a) + 127) / 255) << shift
    };
    mix(11, 31) | mix(5, 63) | mix(0, 31)
}

fn mask(p: &mut Pixel, x: usize, y: usize, (offset, w, h): Glyph, color: u16, height: usize) {
    debug_assert!(x + w <= W && y + h <= super::H);
    for row in 0..h.min(height) {
        let pstart = (y + row) * W + x;
        let mstart = offset + row * w;
        for (dest, &alpha) in p.data[pstart..pstart + w].iter_mut().zip(&MASKS[mstart..mstart + w]) {
            if alpha != 0 { *dest = blend(*dest, color, alpha); }
        }
    }
}

fn text(p: &mut Pixel, mut x: usize, y: usize, value: &str, face: &[Glyph], color: u16) {
    for ch in value.chars() {
        let mask_glyph = glyph(ch, face);
        mask(p, x, y, mask_glyph, color, mask_glyph.2);
        x += mask_glyph.1;
    }
}

fn fit(value: &str, available: usize) -> String {
    if width(value, BODY) <= available { return value.to_owned(); }
    let mut remaining = available.saturating_sub(width("...", BODY));
    let mut out = String::new();
    for ch in value.chars() {
        let w = glyph(ch, BODY).1;
        if w > remaining { break; }
        remaining -= w;
        out.push(ch);
    }
    out.push_str("...");
    out
}


fn dirty(p: &mut Pixel, slot: usize, area: Rect, key: &str) -> bool {
    if !p.full && p.cache[slot] == key { return false; }
    p.cache[slot].clear();
    p.cache[slot].push_str(key);
    if !p.full { p.damage.push(area); }
    true
}

fn fill(p: &mut Pixel, [x,y,w,h]: Rect, color: u16) {
    let [x,y,w,h] = [x,y,w,h].map(usize::from);
    for row in y..y+h { p.data[row*W+x..row*W+x+w].fill(color); }
}

// Two simple circuit traces hook into the navigation divider, like the mock.
// They are static and end before the damage-tracked list so focus changes do
// not repaint them. There is no wallpaper or gradient to allocate or blend.
fn traces(p: &mut Pixel, color: u16) {
    for (offset, start) in [(0, 124), (9, 131)] {
        for x in 9..RAIL_LEFT {
            let rise = x.saturating_sub(start).min(12) + x.saturating_sub(start+31).min(12);
            let y = 145 + offset - rise;
            p.data[y*W+x] = color;
            p.data[(y+1)*W+x] = color;
        }
    }
}

fn fit_label(value: &str, room: usize) -> String {
    if width(value, LABEL) <= room { return value.to_owned(); }
    let mut remaining = room.saturating_sub(width("...", LABEL));
    let mut out = String::new();
    for ch in value.chars() {
        let w = glyph(ch,LABEL).1;
        if w > remaining { break; }
        remaining -= w;
        out.push(ch);
    }
    out.push_str("...");
    out
}

pub(super) fn draw(p: &mut Pixel, cfg: &crate::Config, frame: &crate::Frame<'_>) {
    let Palette { bg, ink, quiet, rail, focus, on_focus } = Palette::new(cfg.home_light, cfg.bright);
    if p.full {
        p.data.fill(bg);
        traces(p, rail);
    }

    let clock_zone = [8, 38, 179, 81];
    if dirty(p, 4, clock_zone, &format!("{}\n{}", frame.clock, frame.home_date)) {
        if !p.full { fill(p, clock_zone, bg); }
        let (time, period) = frame.clock.split_once(' ').unwrap_or((&frame.clock, ""));
        text(p, 10, 40, time, CLOCK, ink);
        text(p, 12, 98, &fit_label(&frame.home_date, 132), LABEL, ink);
        if !period.is_empty() {
            text(p, 181-width(period,BODY), 101, period, BODY, quiet);
        }
    }
    if cfg.visible {
        let status = frame.status;
        let name = fit(&status.name(32), 97);
        let battery = status.battery_percent();
        let zone = [9, 7, 176, 20];
        if dirty(p, 5, zone, &format!("{name}\n{battery}\n{}\n{}", status.wifi, status.signal)) {
            if !p.full { fill(p, zone, bg); }
            let connected = status.wifi == "Connected";
            mask(p, 11, 9, ICONS[4], if connected { ink } else { rail }, 15);
            if connected {
                let dbm = status.signal.split_ascii_whitespace().next().and_then(|x| x.parse::<i8>().ok());
                let dim = match dbm { Some(n) if n < -78 => 5, Some(n) if n < -64 => 2, _ => 0 };
                if dim > 0 {
                    fill(p, [11,9,21,dim as u16], bg);
                    mask(p, 11, 9, ICONS[4], rail, dim);
                }
            }
            text(p, 37, 8, &name, BODY, ink);
            text(p, 180-width(battery,BODY), 8, battery, BODY, ink);
        }
    }

    for index in 0..4 {
        let top = RAIL_TOP + index*ROW;
        let zone = [RAIL_LEFT as u16, top as u16, (W-RAIL_LEFT) as u16, ROW as u16];
        let selected = index == frame.selected;
        let label = fit_label(&cfg.labels[index], 83);
        if !dirty(p, index, zone, &format!("{selected}\n{label}")) { continue; }
        for y in 0..ROW {
            let row = &mut p.data[(top+y)*W+RAIL_LEFT..(top+y+1)*W];
            row.fill(bg);
            row[0] = rail;
            if selected && y < ROW-1 {
                let lead = 15usize.saturating_sub(y/2);
                row[lead..].fill(focus);
            } else if y == ROW-1 && index != 3 {
                row[10..].fill(rail);
            }
        }
        let icon = ICONS[index];
        let color = if selected { on_focus } else { ink };
        mask(p, 206, top+(ROW-icon.2)/2, icon, color, icon.2);
        text(p, 231, top+10, &label, LABEL, color);
    }
}
