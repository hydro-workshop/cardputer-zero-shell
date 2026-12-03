use super::{Pixel, Rect, W, rgb565, palette, status_bar, dirty, fill, blend,
            width, fit_label, glyph, note_ink, text, CARD_TYPE, CARD_LABELS, STATUS_LETTERS, TILE_INK};
use crate::{Config, Frame, state::viewport_start};

const SHEET: Rect = [6, 23, 308, 142];
const PAPER: &[u8] = include_bytes!("assets/collage-sheet.bin");
const BODY_TOP: u16 = 55;
const GRID_W: u16 = 95;
const GRID_H: u16 = 51;
const STICKER_MASKS: &[u8] = include_bytes!("assets/collage-stickers.bin");
include!("assets/collage-stickers.rs");

const ROW_H: u16 = 26;
const LEFT: u16 = 15;
const BODY_W: u16 = 290;

const FOLDER: &[u16] = &[0x01c,0x022,0x3c2,0x7ff,0x401,0x401,0x401,0x401,0x401,0x7ff];
const PROMPT: &[u16] = &[0x001,0x002,0x004,0x008,0x004,0x002,0x3c1];
const BAG: &[u16] = &[0x070,0x088,0x088,0x3fe,0x302,0x202,0x202,0x202,0x202,0x3fe];
const BOX: &[u16] = &[0x020,0x0d8,0x107,0x1ff,0x121,0x121,0x121,0x0fe];
const BACK: &[u16] = &[0x008,0x004,0x002,0x1ff,0x002,0x004,0x008];

fn icon(p: &mut Pixel, x: usize, y: usize, rows: &[u16], color: u16, scale: usize) {
    for (dy, &bits) in rows.iter().enumerate() {
        for dx in 0..11 {
            if bits & (1 << dx) != 0 {
                for sy in 0..scale {
                    let at = (y + dy*scale + sy)*W + x + dx*scale;
                    p.data[at..at+scale].fill(color);
                }
            }
        }
    }
}

fn page(p: &mut Pixel, rect: Rect, bg: u16, tint: [u8;3], pasted: bool) {
    let [x,y,w,h] = rect.map(usize::from);
    let [sx,sy,sw,_] = SHEET.map(usize::from);
    let colors: [u16; 16] = std::array::from_fn(|i| {
        let shift = (i as i16 - 8) * 3;
        rgb565(tint.map(|c| (c as i16 + shift).clamp(0,255) as u8))
    });
    let shadow = rgb565([83,61,40]);
    for row in 0..h {
        let source = ((y + row - sy)*sw + x - sx)*2;
        let start = (y+row)*W+x;
        for (col,(dst, a)) in p.data[start..start+w].iter_mut()
            .zip(PAPER[source..source+w*2].chunks_exact(2)).enumerate() {
            let grain = usize::from(a[1] >> 4);
            let opacity = a[0];
            if !pasted {
                let beneath = blend(bg, shadow, (a[1] & 15)*8);
                *dst = blend(beneath, colors[grain], opacity);
                continue;
            }
            // Lost corners and soft lower edges read as scraps, not UI chrome.
            let lip = if (row == 0 || row+1 == h) && (col < 3 || col+3 >= w) { 0 }
                      else if row+1 == h || col+1 == w { 135 } else if row == 0 { 200 } else { 255 };
            *dst = blend(*dst, colors[grain], lip);
        }
    }
}

// Place every sticker in its own redraw zone. The fixed pose, rim and shadow
// stay put when focus moves; only the printed face changes colour.
fn sticker(p: &mut Pixel, x: usize, y: usize, slot: usize, selected: bool, marker: &[u16], name: &str) {
    let (cx, cy, lean, room) = STICKERS[slot];
    let w = usize::from(GRID_W);
    let h = usize::from(GRID_H);
    let rim = rgb565([255, 250, 234]);
    let shadow = rgb565([85, 63, 42]);
    let face = rgb565(if selected { [117, 195, 181] } else {
        [[246, 221, 162], [220, 218, 238], [221, 231, 191],
         [238, 211, 197], [220, 231, 222], [249, 226, 179]][slot]
    });
    for row in 0..h {
        let start = (slot * h + row) * w * 2;
        let target = (y + row) * W + x;
        for (dst, px) in p.data[target..target+w].iter_mut()
            .zip(STICKER_MASKS[start..start+w*2].chunks_exact(2)) {
            let outer = px[0];
            if outer < 255 { *dst = blend(*dst, shadow, (px[1] & 15) * 7); }
            if outer != 0 {
                *dst = blend(*dst, rim, outer);
                *dst = blend(*dst, face, ((px[1] >> 4) * 17).min(outer));
            }
        }
    }
    let center = x + cx;
    let marker_w = marker.iter().copied().fold(0, |a, b| a | b);
    let marker_w = (u16::BITS - marker_w.leading_zeros()) as usize;
    // Draw the existing pixel-art icons at 1.5x, leaving clear space
    // between the icon and handwriting even for the taller stock icons.
    let ink_w = (3*marker_w).div_ceil(2);
    let ink_h = (3*marker.len()).div_ceil(2);
    for col in 0..ink_w {
        let dx = col as isize - (ink_w/2) as isize;
        let skew = dx * lean;
        let dy = (skew + skew.signum()*32) / 64;
        let py = (y + cy - ink_h - 1).saturating_add_signed(dy);
        let px = center - ink_w/2 + col;
        for row in 0..ink_h {
            if marker[row*2/3] & (1 << (col*2/3)) != 0 {
                p.data[(py+row)*W+px] = TILE_INK;
            }
        }
    }
    let label = fit_label(name, room, CARD_LABELS);
    let mut tx = center - width(&label, CARD_LABELS).div_ceil(2);
    for ch in label.chars() {
        let g = glyph(ch, CARD_LABELS);
        note_ink(p, tx, y + cy + 2, g, center, lean);
        tx += g.1;
    }
}

fn app_icon(installed: bool, index: usize) -> &'static [u16] {
    if !installed { return BOX; }
    match index { 0 => FOLDER, 1 => PROMPT, 2 => BAG, _ => BOX }
}

pub(in super::super) fn draw(p: &mut Pixel, cfg: &Config, f: &Frame<'_>) {
    let (bg,status_ink) = palette(cfg);
    let paper = [248,239,221];
    let quiet = rgb565([113,93,67]);
    let teal = [151,212,201];
    if p.full {
        p.data.fill(bg);
        page(p, SHEET, bg, paper, false);
        icon(p, 17, 36, BACK, TILE_INK, 1);
        let title = fit_label(&cfg.labels[0], 156, CARD_LABELS);
        text(p, CARD_TYPE, 33, 30, &title, CARD_LABELS, TILE_INK);
        let mode = format!("{}  {}", cfg.key(6).to_ascii_uppercase(), if cfg.grid { "List" } else { "Grid" });
        let w = width(&mode, STATUS_LETTERS);
        page(p, [(303-w-10) as u16, 30, (w+10) as u16, 19], bg, [235,219,185], true);
        text(p, CARD_TYPE, 298-w, 32, &mode, STATUS_LETTERS, TILE_INK);
        for x in 16..303 {
            let y = 51 + usize::from(x>104) - usize::from(x>240);
            let at = y*W+x;
            p.data[at] = blend(p.data[at], quiet, if x%13==0 { 56 } else { 110 });
        }
    }
    status_bar(p, cfg, f, 8, bg, status_ink);
    let state = f.state;
    let (cols, rows) = if cfg.grid {(3,2)} else {(1,4)};
    let first = viewport_start(state.app, state.apps.len(), cols, rows);
    if state.apps.is_empty() {
        let area = [LEFT,BODY_TOP,BODY_W,104];
        if dirty(p, 0, area, "empty") {
            page(p, area, bg, paper, false);
            let msg = "No apps installed";
            text(p, CARD_TYPE, (W-width(msg,CARD_LABELS))/2, 98, msg, CARD_LABELS, quiet);
        }
    } else {
        for slot in 0..cols*rows {
            let area = if cfg.grid { [LEFT + (slot%3) as u16*97, BODY_TOP+(slot/3) as u16*GRID_H, GRID_W, GRID_H] }
                       else { [LEFT,BODY_TOP+slot as u16*ROW_H,BODY_W,ROW_H] };
            let [x,y,w,h] = area;
            let name = state.apps.get(first+slot);
            let selected = state.app == first+slot;
            if !dirty(p, slot, area, &format!("{}\n{selected}\n{}",first+slot,name.map_or("",String::as_str))) { continue; }
            page(p, area, bg, paper, false);
            let Some(name) = name else { continue; };
            let marker = app_icon(state.installed, first+slot);
            if cfg.grid {
                sticker(p, x.into(), y.into(), slot, selected, marker, name);
            } else {
                let label = fit_label(name, (w - 48) as usize, CARD_LABELS);
                if selected { page(p,[x,y+1,w,h-2],bg,teal,true); }
                else if slot>0 { fill(p,[x+3,y,w-6,1],rgb565([226,210,182])); }
                icon(p,(x+9) as usize,(y+8) as usize,marker,TILE_INK,1);
                text(p,CARD_TYPE,(x+28) as usize,(y+5) as usize,&label,CARD_LABELS,TILE_INK);
            }
        }
    }
    let rail = [307,BODY_TOP+2,3,100];
    let count = state.apps.len().div_ceil(cols);
    let offset = first/cols;
    if dirty(p, 7, rail, &format!("{offset}/{count}")) {
        page(p,rail,bg,paper,false);
        if count>rows {
            fill(p,rail,rgb565([223,209,179]));
            let start = (100*offset/count) as u16;
            let end = (100*(offset+rows)/count) as u16;
            fill(p,[rail[0],rail[1]+start,rail[2],(end-start).max(1)],rgb565([95,139,122]));
        }
    }
}
