//! Flat, damage-tracked pixel Home. Palettes change roles, not geometry.
use super::{Pixel, Rect, W, rgb565};

type Glyph = (usize, usize, usize);
include!("assets/collage-assets.rs");
include!("assets/collage-type.rs");
const SPRITES: &[u8] = include_bytes!("assets/collage-sprites.bin");
const TILE_INK: u16 = 0x18c3;
const CARD_TYPE: &[u8] = include_bytes!("assets/collage-type.bin");
const NOTE_W: usize = 65;
const NOTE_H: usize = 49;
const TITLE_AT: (usize, usize) = (80, 27);
const TAPE_AT: (usize, usize) = (138, 25);
// Left, width, paper top. Each cutout has a separate dirty rectangle.
const SLOTS: [(usize, usize, usize); 4] = [
    (15, 74, 108), (90, 73, 114), (164, 73, 112), (237, 75, 109),
];
const LABEL_TOP: usize = 28;
const ICON_CENTER: usize = 17;
const LABEL_INSET: usize = 6;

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
// A square memo with a peeled lower corner and just enough shadow
// to separate the paper from either backdrop. Fixed integer scanlines
// keep each hover repaint inside its original shortcut damage zone.
fn note(p: &mut Pixel, x: usize, y: usize, index: usize, selected: bool, bg: u16) {
    let papers = [
        ([246,231,183], [230,210,150]), ([247,236,211], [228,210,173]),
        ([241,230,196], [223,205,152]), ([246,226,186], [229,202,147]),
    ];
    let (paper, gum, fold, edge) = if selected {
        ([151,216,209], [171,228,218], [100,178,170], [58,111,106])
    } else {
        let (paper, fold) = papers[index];
        (paper, [253,241,203], fold, [169,146,106])
    };
    let shadow = blend(bg, rgb565([25,20,16]), if selected { 142 } else { 100 });
    let edge = rgb565(edge);
    let fold = rgb565(fold);
    let crease = blend(fold, edge, 88);
    for row in 0..NOTE_H {
        let cut = row.saturating_sub(NOTE_H - 10);
        let end = NOTE_W - cut;
        let left = usize::from(row == 0 || row == NOTE_H - 1);
        let w = end - left - usize::from(row == 0);
        let span = |p: &mut Pixel, lx: usize, yy: usize, width: usize, color| {
            fill(p, [lx as u16, yy as u16, width as u16, 1], color);
        };
        span(p, x + left + 2, y + row + 2, w, shadow);
    }
    for row in 0..NOTE_H {
        let end = NOTE_W - row.saturating_sub(NOTE_H - 10);
        let left = usize::from(row == 0 || row == NOTE_H - 1);
        let right = end - usize::from(row == 0);
        let line = (y + row) * W + x;
        let pixels = &mut p.data[line + left..line + right];
        pixels.fill(if row == 0 || row == NOTE_H - 1 { edge }
                     else if row < 7 { rgb565(gum) }
                     else { rgb565(paper) });
        pixels[0] = edge;
        *pixels.last_mut().unwrap() = edge;
        if row >= NOTE_H - 10 {
            let at = NOTE_W - 10 - left;
            pixels[at..].fill(fold);
            pixels[at] = crease;
        }
    }
}

fn signal_bars(p: &mut Pixel, x: usize, level: u8, ink: u16, bg: u16) {
    let muted = blend(bg, ink, 95);
    for (index, height) in [3u16, 5, 8, 11].into_iter().enumerate() {
        fill(p, [(x + index * 4) as u16, 16 - height, 3, height],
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

pub(super) fn draw(p: &mut Pixel, cfg: &crate::Config, frame: &crate::Frame<'_>) {
    let bg = rgb565(if cfg.home_light { [232,221,203] } else { [28,27,28] });
    let ink = rgb565(if cfg.home_light { [33,27,21] } else if cfg.bright { [254,244,222] } else { [212,201,186] });
    if p.full {
        p.data.fill(bg);
        sprite(p, SPRITES, TITLE_AT.0, TITLE_AT.1, TITLE);
        sprite(p, SPRITES, TAPE_AT.0, TAPE_AT.1, TAPE);
    }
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
        if dirty(p, 4, zone, &format!("{}\n{short_date}\n{network}\n{battery}\n{strength}", frame.clock)) {
            if !p.full { fill(p, zone, bg); }
            text(p, CARD_TYPE, 8, 5, &frame.clock, STATUS_LETTERS, ink);
            text(p, CARD_TYPE, date_x, 5, &short_date, STATUS_LETTERS, ink);
            let network_x = name_end - width(&network, STATUS_LETTERS);
            signal_bars(p, network_x - 20, strength, ink, bg);
            text(p, CARD_TYPE, network_x, 5, &network, STATUS_LETTERS, ink);
            text(p, CARD_TYPE, battery_x, 5, battery, STATUS_LETTERS, ink);
        }
    } else {
        let zone = [6, 4, 116, 18];
        if dirty(p, 4, zone, &format!("{}\n{short_date}", frame.clock)) {
            if !p.full { fill(p,zone,bg); }
            text(p, CARD_TYPE, 8, 5, &frame.clock,STATUS_LETTERS,ink);
            text(p, CARD_TYPE, date_x, 5, &short_date,STATUS_LETTERS,ink);
        }
    }
    for (index, &(left, width, top)) in SLOTS.iter().enumerate() {
        let selected = index == frame.selected;
        let zone = [left as u16, top as u16, width as u16, (NOTE_H + 2) as u16];
        let label = fit_label(&cfg.labels[index], NOTE_W - 2 * LABEL_INSET, CARD_LABELS);
        if !dirty(p, index, zone, &format!("{selected}\n{label}")) { continue; }
        fill(p, zone, bg);
        let paper_x = left + (width - NOTE_W) / 2;
        note(p, paper_x, top, index, selected, bg);
        let icon = CARD_ICONS[index];
        let center = paper_x + NOTE_W.div_ceil(2);
        let icon_x = center - icon.1.div_ceil(2);
        let icon_y = top + ICON_CENTER - icon.2.div_ceil(2);
        mask(p, CARD_TYPE, icon_x, icon_y, icon, TILE_INK, icon.2);
        let label_x = center - self::width(&label, CARD_LABELS).div_ceil(2);
        text(p, CARD_TYPE, label_x, top + LABEL_TOP, &label, CARD_LABELS, TILE_INK);
    }
}
