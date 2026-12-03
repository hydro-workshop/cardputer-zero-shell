use super::{Pixel, Rect, W, rgb565, palette, status_bar, dirty, fill, blend,
            width, fit_label, glyph, text, CARD_TYPE, CARD_LABELS, STATUS_LETTERS, TILE_INK};
use crate::{Config, Frame, state::{PIXEL_APP_COLUMNS, viewport_start}};

const SHEET: Rect = [6, 23, 308, 142];
const PAPER: &[u8] = include_bytes!("assets/collage-sheet.bin");
const BODY_TOP: u16 = 55;
// A compact, centred grid. Each sticker is cut to its artwork, but
// all captions share a baseline and five equally spaced column centres.
const GRID_LEFT: u16 = 10;
const GRID_W: u16 = 59;
const GRID_H: u16 = 48;
const STICKER_Y: usize = 24;
const STICKER_LABEL_W: usize = 48;
const CELL_W: usize = GRID_W as usize;
const CELL_H: usize = GRID_H as usize;
const PALETTE: [[u8; 3]; PIXEL_APP_COLUMNS * 2] = [
    [246, 221, 162], [220, 218, 238], [221, 231, 191], [238, 211, 197],
    [220, 231, 222], [249, 226, 179], [242, 213, 224], [214, 228, 240],
    [237, 223, 197], [233, 217, 224],
];
type Span = (i16, i16); // left and right inclusive, or left > right if empty
const EMPTY_SPAN: Span = (CELL_W as i16, -1);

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
        let shift = i as i16 - 8;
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

// Grow the ink's horizontal profile by a small circular margin. Quarter-pixel
// extents soften the edges without a temporary image, font changes, or a
// generic box. Taking the span per row closes the holes inside the artwork
// and keeps a single backing behind the icon and word.
fn contour(ink: &[Span; CELL_H], row: i16, radii: &[i16]) -> Span {
    let mut bounds = (i16::MAX, i16::MIN);
    let r = (radii.len() - 1) as i16;
    for iy in (row-r).max(0)..=(row+r).min(CELL_H as i16-1) {
        let (left, right) = ink[iy as usize];
        if left > right { continue; }
        let spread = radii[(iy-row).unsigned_abs() as usize];
        bounds.0 = bounds.0.min(left*4-spread);
        bounds.1 = bounds.1.max(right*4+spread);
    }
    bounds
}

fn coverage((left, right): Span, x: i16) -> u8 {
    if left > right { return 0; }
    let x = x*4;
    let overlap = (right+2).min(x+2) - (left-2).max(x-2);
    (overlap.clamp(0,4)*255/4) as u8
}

fn sticker(p: &mut Pixel, x: usize, y: usize, slot: usize, selected: bool, marker: &[u16], name: &str) {
    let (cx, cy) = (CELL_W / 2, STICKER_Y);
    let mut ink = [0u8; CELL_W*CELL_H];
    let mut spans = [EMPTY_SPAN; CELL_H];
    let mut mark = |col: usize, row: usize, alpha: u8| {
        ink[row*CELL_W+col] = alpha;
        if alpha >= 48 {
            let span = &mut spans[row];
            span.0 = span.0.min(col as i16);
            span.1 = span.1.max(col as i16);
        }
    };
    let marker_w = marker.iter().copied().fold(0, |a, b| a | b);
    let marker_w = (u16::BITS - marker_w.leading_zeros()) as usize;
    let ink_w = (3*marker_w).div_ceil(2);
    let ink_h = (3*marker.len()).div_ceil(2);
    for row in 0..ink_h {
        for col in 0..ink_w {
            if marker[row*2/3] & (1 << (col*2/3)) != 0 {
                mark(cx - ink_w/2 + col, cy - ink_h - 1 + row, 255);
            }
        }
    }
    let label = fit_label(name, STICKER_LABEL_W, CARD_LABELS);
    let mut tx = cx - width(&label, CARD_LABELS).div_ceil(2);
    for ch in label.chars() {
        let (start,w,h) = glyph(ch, CARD_LABELS);
        for row in 0..h {
            for col in 0..w {
                let alpha = CARD_TYPE[start+row*w+col];
                if alpha != 0 { mark(tx+col, cy+1+row, alpha); }
            }
        }
        tx += w;
    }

    const EDGE: &[i16] = &[21,20,19,17,13,6];
    const FACE: &[i16] = &[13,12,10,5];
    let rim = rgb565([255, 250, 234]);
    let shadow = rgb565([85, 63, 42]);
    let face = rgb565(if selected { [117, 195, 181] } else { PALETTE[slot] });
    for row in 0..CELL_H {
        let edge = contour(&spans, row as i16, EDGE);
        let inside = contour(&spans, row as i16, FACE);
        let cast = contour(&spans, row as i16-2, EDGE);
        let first = ((edge.0.min(cast.0.saturating_add(4)) - 2) / 4).max(0) as usize;
        let last = ((edge.1.max(cast.1.saturating_add(4)) + 2) / 4).clamp(0,CELL_W as i16-1) as usize;
        if first > last { continue; }
        let target = (y+row)*W+x;
        for col in first..=last {
            let outer = coverage(edge, col as i16);
            let dst = &mut p.data[target+col];
            if outer < 255 { *dst = blend(*dst, shadow, coverage(cast, col as i16-1)/3); }
            if outer != 0 {
                *dst = blend(*dst, rim, outer);
                *dst = blend(*dst, face, coverage(inside, col as i16).min(outer));
                *dst = blend(*dst, TILE_INK, ink[row*CELL_W+col]);
            }
        }
    }
}

fn app_icon(installed: bool, index: usize) -> &'static [u16] {
    if !installed { return BOX; }
    match index { 0 => FOLDER, 1 => PROMPT, 2 => BAG, _ => BOX }
}

pub(in super::super) fn draw(p: &mut Pixel, cfg: &Config, f: &Frame<'_>) {
    let (bg,status_ink) = palette(cfg);
    let paper = [247,237,218];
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
    status_bar(p, cfg, f, PALETTE.len()+1, bg, status_ink);
    let state = f.state;
    let (cols, rows) = if cfg.grid {(PIXEL_APP_COLUMNS,2)} else {(1,4)};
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
            let area = if cfg.grid { [GRID_LEFT + (slot%cols) as u16*GRID_W, BODY_TOP+(slot/cols) as u16*GRID_H, GRID_W, GRID_H] }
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
    if dirty(p, PALETTE.len(), rail, &format!("{offset}/{count}")) {
        page(p,rail,bg,paper,false);
        if count>rows {
            fill(p,rail,rgb565([223,209,179]));
            let start = (100*offset/count) as u16;
            let end = (100*(offset+rows)/count) as u16;
            fill(p,[rail[0],rail[1]+start,rail[2],(end-start).max(1)],rgb565([95,139,122]));
        }
    }
}
