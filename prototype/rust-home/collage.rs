//! Flat, damage-tracked pixel Home. Palettes change roles, not geometry.
use super::{Pixel, Rect, W, rgb565};

type Glyph = (usize, usize, usize);
include!("assets/collage-assets.rs");
include!("assets/collage-type.rs");
include!("assets/collage-notes.rs");
const SPRITES: &[u8] = include_bytes!("assets/collage-sprites.bin");
const TILE_INK: u16 = 0x18c3;
const CARD_TYPE: &[u8] = include_bytes!("assets/collage-type.bin");
const NOTE_INK_W: usize = 53;
const NOTE_MASKS: &[u8] = include_bytes!("assets/collage-notes.bin");
const TITLE_AT: (usize, usize) = (80, 27);
const TAPE_AT: (usize, usize) = (138, 25);
// Left, width, paper top. Each cutout has a separate dirty rectangle.
const SLOTS: [(usize, usize, usize); 4] = [
    (15, 74, 97), (90, 73, 108), (164, 73, 101), (237, 75, 107),
];
const ICON_ABOVE_LABEL: usize = 11;

fn glyph(ch: char, face: &[Glyph]) -> Glyph {
    face[if (' '..='~').contains(&ch) { ch as usize - 32 } else { b'?' as usize - 32 }]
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

fn mask(p: &mut Pixel, data: &[u8], x: usize, y: usize, (offset, w, h): Glyph, color: u16, height: usize) {
    debug_assert!(x + w <= W && y + h <= super::H);
    for row in 0..h.min(height) {
        let pstart = (y + row) * W + x;
        let mstart = offset + row * w;
        for (dest, &alpha) in p.data[pstart..pstart + w].iter_mut().zip(&data[mstart..mstart + w]) {
            if alpha != 0 { *dest = blend(*dest, color, alpha); }
        }
    }
}

fn text(p: &mut Pixel, data: &[u8], mut x: usize, y: usize, value: &str, face: &[Glyph], color: u16) {
    for ch in value.chars() {
        let mask_glyph = glyph(ch, face);
        mask(p, data, x, y, mask_glyph, color, mask_glyph.2);
        x += mask_glyph.1;
    }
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


fn sprite(p: &mut Pixel, data: &[u8], x: usize, y: usize, (offset,w,h): Glyph) {
    debug_assert!(x+w<=W && y+h<=super::H);
    for iy in 0..h {
        let source = offset + 3*iy*w;
        let row = &mut p.data[(y+iy)*W+x..(y+iy)*W+x+w];
        for (dst, sample) in row.iter_mut().zip(data[source..source+3*w].chunks_exact(3)) {
            if sample[2] != 0 {
                *dst = blend(*dst, u16::from_le_bytes([sample[0],sample[1]]), sample[2]);
            }
        }
    }
}
// Two baked bytes per pixel: paper opacity and packed grain/shadow.
// The four paper shapes never move on focus, so no layout or rotation work
// is needed while navigating on the device.
fn note(p: &mut Pixel, x: usize, y: usize, w: usize, index: usize, selected: bool) {
    let paper = if selected { [148,215,207] } else {
        [[246,229,177], [247,237,211], [241,230,197], [249,224,174]][index]
    };
    let palette: [u16; 16] = std::array::from_fn(|i| {
        let shade = (i as i16 - 8) * 4;
        rgb565(paper.map(|c| (c as i16 + shade).clamp(0, 255) as u8))
    });
    let shadow_color = rgb565([15,12,10]);
    let start = NOTES[index].0;
    for row in 0..NOTE_H {
        let source = start + row*w*2;
        let target = (y + row)*W + x;
        for (dst, px) in p.data[target..target+w].iter_mut()
            .zip(NOTE_MASKS[source..source+w*2].chunks_exact(2)) {
            let shadow = (px[1] & 15) * 8;
            if shadow > 0 && px[0] < 255 { *dst = blend(*dst, shadow_color, shadow); }
            if px[0] > 0 { *dst = blend(*dst, palette[usize::from(px[1] >> 4)], px[0]); }
        }
    }
}

// Gently tilt the handwriting with the sheet, rather than leaving digital
// horizontal labels floating on rotating paper. No intermediate surface.
fn note_ink(p: &mut Pixel, x: usize, y: usize, (at, w, h): Glyph, center: usize, slope: isize) {
    for col in 0..w {
        let offset = ((x + col) as isize - center as isize) * slope;
        let dy = (offset + offset.signum() * 32) / 64;
        let start = (y as isize + dy) as usize * W + x + col;
        for row in 0..h {
            let alpha = CARD_TYPE[at + row*w + col];
            if alpha != 0 {
                let dest = &mut p.data[start + row*W];
                *dest = blend(*dest, TILE_INK, alpha);
            }
        }
    }
}

fn signal_bars(p: &mut Pixel, x: usize, bottom: u16, level: u8, ink: u16, bg: u16) {
    let muted = blend(bg, ink, 95);
    for (index, height) in [3u16, 5, 8, 11].into_iter().enumerate() {
        fill(p, [(x + index * 4) as u16, bottom - height, 3, height],
             if index < usize::from(level) { ink } else { muted });
    }
}

fn fit_label(value: &str, room: usize, face: &[Glyph]) -> String {
    if width(value, face) <= room { return value.to_owned(); }
    let Some(mut remaining) = room.checked_sub(width("...", face)) else { return String::new(); };
    let mut out = String::new();
    for ch in value.chars() {
        let w = glyph(ch,face).1;
        if w > remaining { break; }
        remaining -= w;
        out.push(ch);
    }
    out.push_str("...");
    out
}

fn palette(cfg: &crate::Config) -> (u16, u16) {
    let bg = rgb565(if cfg.home_light { [232,221,203] } else { [28,27,28] });
    let ink = rgb565(if cfg.home_light { [33,27,21] } else if cfg.bright { [254,244,222] } else { [212,201,186] });
    (bg, ink)
}

fn status_bar(p: &mut Pixel, cfg: &crate::Config, frame: &crate::Frame<'_>, slot: usize, bg: u16, ink: u16) {
    let short_date = frame.date.rsplit_once(' ').map_or(frame.date.as_str(), |(date, _)| date);
    let date_x = 15 + width(&frame.clock, STATUS_LETTERS);
    let short_date = fit_label(short_date, 120usize.saturating_sub(date_x), STATUS_LETTERS);
    if cfg.visible {
        let status = frame.status;
        let battery = status.battery_percent();
        let battery_x = 312-width(battery, STATUS_LETTERS);
        let name_end = battery_x - 12;
        let name_start = (date_x + width(&short_date, STATUS_LETTERS) + 29).max(149);
        let network = fit_label(status.home_network(), name_end.saturating_sub(name_start), STATUS_LETTERS);
        let strength = status.home_bars();
        let zone = [6, 4, 308, 18];
        if dirty(p, slot, zone, &format!("{}\n{short_date}\n{network}\n{battery}\n{strength}", frame.clock)) {
            if !p.full { fill(p, zone, bg); }
            text(p, CARD_TYPE, 8, 5, &frame.clock, STATUS_LETTERS, ink);
            text(p, CARD_TYPE, date_x, 5, &short_date, STATUS_LETTERS, ink);
            let network_x = name_end - width(&network, STATUS_LETTERS);
            signal_bars(p, network_x - 20, 16, strength, ink, bg);
            text(p, CARD_TYPE, network_x, 5, &network, STATUS_LETTERS, ink);
            text(p, CARD_TYPE, battery_x, 5, battery, STATUS_LETTERS, ink);
        }
    } else {
        let zone = [6, 4, 116, 18];
        if dirty(p, slot, zone, &format!("{}\n{short_date}", frame.clock)) {
            if !p.full { fill(p,zone,bg); }
            text(p, CARD_TYPE, 8, 5, &frame.clock,STATUS_LETTERS,ink);
            text(p, CARD_TYPE, date_x, 5, &short_date,STATUS_LETTERS,ink);
        }
    }
}

pub(super) fn draw(p: &mut Pixel, cfg: &crate::Config, frame: &crate::Frame<'_>) {
    let (bg, ink) = palette(cfg);
    if p.full {
        p.data.fill(bg);
        sprite(p, SPRITES, TITLE_AT.0, TITLE_AT.1, TITLE);
        sprite(p, SPRITES, TAPE_AT.0, TAPE_AT.1, TAPE);
    }
    status_bar(p, cfg, frame, 4, bg, ink);
    for (index, &(left, width, top)) in SLOTS.iter().enumerate() {
        let selected = index == frame.selected;
        let zone = [left as u16, top as u16, width as u16, NOTE_H as u16];
        let label = fit_label(&cfg.labels[index], NOTE_INK_W, CARD_LABELS);
        if !dirty(p, index, zone, &format!("{selected}\n{label}")) { continue; }
        fill(p, zone, bg);
        note(p, left, top, width, index, selected);
        let (_, cx, row, slope) = NOTES[index];
        let center = left + cx;
        let icon = CARD_ICONS[index];
        note_ink(p, center - icon.1.div_ceil(2), top + row - ICON_ABOVE_LABEL - icon.2.div_ceil(2),
                 icon, center, slope);
        let mut x = center - self::width(&label, CARD_LABELS).div_ceil(2);
        for ch in label.chars() {
            let mask = glyph(ch, CARD_LABELS);
            note_ink(p, x, top + row, mask, center, slope);
            x += mask.1;
        }
    }
}


// Apps: one torn notebook sheet, with die-cut stickers in grid mode and
// full-width highlighted handwriting in list mode. It shares Home's ink
// and status bar but has its own independent dirty regions.
#[path = "collage-apps.rs"]
mod apps;
pub(super) use apps::draw as draw_apps;

#[path = "collage-paper.rs"]
mod paper;

#[path = "collage-files.rs"]
mod files;
pub(super) use files::draw as draw_files;

#[path = "collage-settings.rs"]
mod settings;
pub(super) use settings::draw as draw_settings;

#[path = "collage-lock.rs"]
mod lock;
pub(super) use lock::draw as draw_lock;

#[path = "collage-remaining.rs"]
mod remaining;
pub(super) use remaining::{hold, store, store_width, STORE_NAME_WIDTH, system, terminal};
