//! Flat, damage-tracked pixel Home. Palettes change roles, not geometry.
use super::{Pixel, Rect, W, rgb565};

type Glyph = (usize, usize, usize);
include!("assets/collage-assets.rs");
include!("assets/collage-cards.rs");
const MASKS: &[u8] = include_bytes!("assets/collage-masks.bin");
const SPRITES: &[u8] = include_bytes!("assets/collage-sprites.bin");
const TILE_INK: u16 = 0x18c3;
const CARDS: &[u8] = include_bytes!("assets/collage-cards.bin");
// Left, width, paper top, and the independent icon/label baselines.
const SLOTS: [(usize, usize, usize, usize, usize); 4] = [
    (20, 75, 110, 121, 140), (96, 66, 121, 131, 144),
    (163, 70, 116, 127, 141), (234, 69, 113, 124, 139),
];
const CARDS_TOP: u16 = 98;
const CARDS_BOTTOM: u16 = 167;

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
fn fit_label(value: &str, room: usize, face: &[Glyph]) -> String {
    if width(value, face) <= room { return value.to_owned(); }
    let mut remaining = room.saturating_sub(width("...", face));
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
        sprite(p, SPRITES, 43, 30, TAPE);
    }
    let short_date = frame.date.rsplit_once(' ').map_or(frame.date.as_str(), |(date, _)| date);
    let date_x = 15 + width(&frame.clock, BODY);
    let short_date = fit_label(short_date, 120usize.saturating_sub(date_x), BODY);
    if cfg.visible {
        let status = frame.status;
        let network = fit_label(&status.name(32), 119, BODY);
        let battery = status.battery_percent();
        let zone = [6, 4, 308, 18];
        if dirty(p, 4, zone, &format!("{}\n{short_date}\n{network}\n{battery}\n{}", frame.clock, status.signal)) {
            if !p.full { fill(p, zone, bg); }
            text(p, 8, 5, &frame.clock, BODY, ink);
            text(p, date_x, 5, &short_date, BODY, ink);
            let battery_x = 312-width(battery,BODY);
            let network_x = battery_x-13-width(&network,BODY);
            let strong = if status.wifi != "Connected" { rgb565([133,128,119]) } else { ink };
            mask(p, network_x-16, 8, ICONS[4], strong, 8);
            text(p, network_x, 5, &network, BODY, ink);
            text(p, battery_x, 5, battery, BODY, ink);
        }
    } else {
        let zone = [6, 4, 116, 18];
        if dirty(p, 4, zone, &format!("{}\n{short_date}", frame.clock)) {
            if !p.full { fill(p,zone,bg); }
            text(p,8,5,&frame.clock,BODY,ink);
            text(p,date_x,5,&short_date,BODY,ink);
        }
    }
    for (index, &(left, width, top, icon_top, label_top)) in SLOTS.iter().enumerate() {
        let zone = [left as u16, CARDS_TOP, width as u16, CARDS_BOTTOM - CARDS_TOP];
        let selected = index == frame.selected;
        let label = fit_label(&cfg.labels[index], width - 4, LABEL);
        if !dirty(p, index, zone, &format!("{selected}\n{label}")) { continue; }
        fill(p, zone, bg);
        let tile = TILES[index][usize::from(selected)];
        sprite(p, CARDS, left + (width - tile.1) / 2, top, tile);
        if index == 3 {
            sprite(p, CARDS, left + width - SIDE_TAPE.1, top - 15, SIDE_TAPE);
        }
        if selected {
            sprite(p, CARDS, left + (width - FOCUS_TAPE.1) / 2, top - 9, FOCUS_TAPE);
        }
        let icon = ICONS[index];
        mask(p, left + (width - icon.1) / 2, icon_top, icon, TILE_INK, icon.2);
        text(p, left + (width - self::width(&label, LABEL)) / 2, label_top, &label, LABEL, TILE_INK);
    }
}
