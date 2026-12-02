//! Flat, damage-tracked pixel Home. Palettes change roles, not geometry.
use super::{Pixel, Rect, W, rgb565};

type Glyph = (usize, usize, usize);
include!("assets/collage-assets.rs");
include!("assets/collage-cards.rs");
include!("assets/collage-type.rs");
const SPRITES: &[u8] = include_bytes!("assets/collage-sprites.bin");
const TILE_INK: u16 = 0x18c3;
const CARD_TYPE: &[u8] = include_bytes!("assets/collage-type.bin");
const CARDS: &[u8] = include_bytes!("assets/collage-cards.bin");
// Left, width, paper top. Each cutout has a separate dirty rectangle.
const SLOTS: [(usize, usize, usize); 4] = [
    (15, 74, 108), (90, 73, 114), (164, 73, 112), (237, 75, 109),
];
const LABEL_TOP: usize = 28;
const ICON_CENTER: usize = 17;
const LABEL_INSET: usize = 9;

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
// A one-pixel cast edge is only needed on the low-contrast light paper.
fn paper_shadow(p: &mut Pixel, x: usize, y: usize, (offset, w, h): Glyph) {
    let shade = rgb565([126, 100, 76]);
    for row in 0..h {
        let start = offset + row * w * 3;
        let target = (y + row) * W + x;
        for (dest, sample) in p.data[target..target + w].iter_mut()
            .zip(CARDS[start..start + w * 3].chunks_exact(3)) {
            if sample[2] != 0 {
                *dest = blend(*dest, shade, sample[2] / 5);
            }
        }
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
        sprite(p, SPRITES, 80, 27, TITLE);
        // Span the upper-left corner, clear of the title lettering.
        sprite(p, SPRITES, 69, 24, TAPE);
    }
    let short_date = frame.date.rsplit_once(' ').map_or(frame.date.as_str(), |(date, _)| date);
    let date_x = 15 + width(&frame.clock, STATUS_LETTERS);
    let short_date = fit_label(short_date, 120usize.saturating_sub(date_x), STATUS_LETTERS);
    if cfg.visible {
        let status = frame.status;
        let network = fit_label(&status.name(32), 119, STATUS_LETTERS);
        let battery = status.battery_percent();
        let zone = [6, 4, 308, 18];
        if dirty(p, 4, zone, &format!("{}\n{short_date}\n{network}\n{battery}\n{}", frame.clock, status.signal)) {
            if !p.full { fill(p, zone, bg); }
            text(p, CARD_TYPE, 8, 5, &frame.clock, STATUS_LETTERS, ink);
            text(p, CARD_TYPE, date_x, 5, &short_date, STATUS_LETTERS, ink);
            let battery_x = 312-width(battery,STATUS_LETTERS);
            let network_x = battery_x-13-width(&network,STATUS_LETTERS);
            let strong = if status.wifi != "Connected" { rgb565([133,128,119]) } else { ink };
            mask(p, CARD_TYPE, network_x-16, 8, STATUS_WIFI, strong, 8);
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
        let tile = TILES[index][usize::from(selected)];
        // One strip per card. Settings swaps its diagonal strip on focus
        // so the static and focus cuts cannot leave overlapping fragments.
        let tape_room = if index == 3 { 12 } else { 5 };
        let height = tile.2 + tape_room + usize::from(cfg.home_light);
        let zone = [left as u16, (top - tape_room) as u16, width as u16, height as u16];
        let label = fit_label(&cfg.labels[index], tile.1 - 2 * LABEL_INSET, CARD_LABELS);
        if !dirty(p, index, zone, &format!("{selected}\n{label}")) { continue; }
        fill(p, zone, bg);
        let paper_x = left + (width - tile.1) / 2;
        if cfg.home_light { paper_shadow(p, paper_x, top + 1, tile); }
        sprite(p, CARDS, paper_x, top, tile);
        if index == 3 && !selected {
            sprite(p, CARDS, left + width - SIDE_TAPE.1 - 2, top - 12, SIDE_TAPE);
        }
        if selected || index == 0 {
            sprite(p, CARDS, left + (width - FOCUS_TAPE.1) / 2, top - 5, FOCUS_TAPE);
        }
        let icon = CARD_ICONS[index];
        let center = left + width / 2;
        let icon_x = center - icon.1.div_ceil(2);
        let icon_y = top + ICON_CENTER - icon.2.div_ceil(2);
        mask(p, CARD_TYPE, icon_x, icon_y, icon, TILE_INK, icon.2);
        // The rightmost cutout leans away from the start of the word.
        let label_x = center + if index == 3 { 2 } else { 0 }
            - self::width(&label, CARD_LABELS).div_ceil(2);
        text(p, CARD_TYPE, label_x, top + LABEL_TOP, &label, CARD_LABELS, TILE_INK);
    }
}
