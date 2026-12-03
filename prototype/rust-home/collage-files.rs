use super::{Pixel, Rect, CARD_LABELS, STATUS_LETTERS, CARD_TYPE, TILE_INK,
            dirty, fill, fit_label, glyph, palette, rgb565, status_bar, text, width};
use super::paper::{BACK, FOLDER, PAPER_TINT, QUIET, SHEET, TEAL, icon, page, rule};
use crate::{Config, Frame, files::{Body, Kind}};
use super::super::{GLYPHS, TERMINAL_LOWERCASE};

const TOP: u16 = 66;
const ROW_H: u16 = 21;
const HIGHLIGHT_INSET: u16 = 1;
const HIGHLIGHT_H: u16 = ROW_H - 2 * HIGHLIGHT_INSET;
const VISIBLE: usize = super::super::LIST_VISIBLE;
const ROW_X: u16 = 15;
const ROW_W: u16 = 290;
const DOC_X: u16 = 17;
const FILE: &[u16] = &[0x03e,0x042,0x0c2,0x0fa,0x082,0x0ba,0x082,0x0ba,0x082,0x0fe];
const OTHER: &[u16] = &[0x03c,0x042,0x081,0x099,0x091,0x089,0x081,0x089,0x042,0x03c];

// Keep the end of long paths and names (including file extensions).
fn middle(value: &str, room: usize, face: &[super::Glyph]) -> String {
    if width(value, face) <= room { return value.into(); }
    let dots = width("...", face);
    let mut left = 0;
    let mut right = value.len();
    let mut remaining = room.saturating_sub(dots);
    let mut used = [0,0];
    loop {
        let from_left = used[0] <= used[1];
        let rest = &value[left..right];
        let ch = if from_left { rest.chars().next() } else { rest.chars().next_back() };
        let Some(ch) = ch else { break; };
        let w = glyph(ch,face).1;
        if w > remaining { break; }
        remaining -= w;
        if from_left { left += ch.len_utf8(); used[0] += w; }
        else { right -= ch.len_utf8(); used[1] += w; }
    }
    format!("{}...{}", &value[..left], &value[right..])
}

// The handwritten masks share a baseline, but visible ink varies by label.
fn name_y(y: u16, name: &str) -> usize {
    let top = usize::from(y + HIGHLIGHT_INSET);
    let mut bounds: Option<(usize, usize)> = None;
    for ch in name.chars() {
        let (start, w, h) = glyph(ch, CARD_LABELS);
        for (row, pixels) in CARD_TYPE[start..start + w * h].chunks_exact(w).enumerate() {
            if pixels.iter().any(|&alpha| alpha != 0) {
                bounds = Some(bounds.map_or((row, row), |(first, last)| (first.min(row), last.max(row))));
            }
        }
    }
    bounds.map_or(top, |(first, last)| {
        let ink_h = last - first + 1;
        top + (usize::from(HIGHLIGHT_H) - ink_h) / 2 - first
    })
}

fn reader_text(p: &mut Pixel, mut x: u16, y: u16, line: &str, ink: u16) {
    for byte in line.bytes().take(47) {
        let strokes = match byte {
            b'a'..=b'z' => TERMINAL_LOWERCASE[usize::from(byte-b'a')],
            32..=126 => GLYPHS[usize::from(byte-32)],
            _ => GLYPHS[usize::from(b'?' - 32)],
        };
        p.spans(x, y, strokes, 1, ink);
        x += 6;
    }
}

pub(in super::super) fn draw(p: &mut Pixel, cfg: &Config, f: &Frame<'_>) {
    let files = f.files.as_ref().expect("Files view");
    let (bg, status_ink) = palette(cfg);
    let quiet = rgb565(QUIET);
    if p.full {
        p.data.fill(bg);
        page(p, SHEET, bg, PAPER_TINT, false);
        icon(p, 17, 36, BACK, TILE_INK, 1);
        let title = fit_label(&cfg.files_label, 156, CARD_LABELS);
        text(p, CARD_TYPE, 33, 30, &title, CARD_LABELS, TILE_INK);
        if files.body.preview() {
            let tag = "Read only";
            let w = width(tag, STATUS_LETTERS);
            page(p, [(303-w-10) as u16, 30, (w+10) as u16, 19], bg, [235,219,185], true);
            text(p, CARD_TYPE, 298-w, 32, tag, STATUS_LETTERS, TILE_INK);
        }
        rule(p, 63, quiet);
    }
    status_bar(p, cfg, f, 16, bg, status_ink);
    let path = middle(&files.location, 279, STATUS_LETTERS);
    let path_zone = [15,47,290,16];
    if dirty(p, 14, path_zone, &path) {
        page(p, path_zone, bg, PAPER_TINT, false);
        text(p, CARD_TYPE, 17, 47, &path, STATUS_LETTERS, quiet);
    }

    match &files.body {
        Body::Directory { rows, first, count } => {
            for slot in 0..VISIBLE {
                let y = TOP + slot as u16 * ROW_H;
                let area = [ROW_X, y, ROW_W, ROW_H];
                let row = rows.get(slot);
                let key = row.map_or(String::new(), |r| format!("{}:{}:{}", r.selected, r.kind.marker(), r.name));
                if !dirty(p, slot, area, &key) { continue; }
                page(p, area, bg, PAPER_TINT, false);
                let Some(row) = row else { continue; };
                if row.selected { page(p, [ROW_X,y+HIGHLIGHT_INSET,ROW_W,HIGHLIGHT_H],bg,TEAL,true); }
                else if slot > 0 { fill(p,[ROW_X+3,y,ROW_W-6,1],rgb565([226,210,182])); }
                let symbol = match row.kind { Kind::Directory => FOLDER, Kind::File => FILE, Kind::Other => OTHER };
                icon(p, 24, usize::from(y)+5, symbol, TILE_INK, 1);
                let name = middle(&row.name, 256, CARD_LABELS);
                text(p, CARD_TYPE, 43, name_y(y, &name), &name, CARD_LABELS, TILE_INK);
            }
            let rail = [307, TOP+1, 3, ROW_H*VISIBLE as u16-2];
            let key = format!("{first}:{count}");
            if dirty(p, 15, rail, &key) {
                page(p, rail, bg, PAPER_TINT, false);
                if *count > VISIBLE {
                    fill(p, rail, rgb565([223,209,179]));
                    let length = usize::from(rail[3]);
                    let begin = (length*first/count) as u16;
                    let end = (length*(first+VISIBLE)/count) as u16;
                    fill(p,[rail[0],rail[1]+begin,3,(end-begin).max(1)],rgb565([95,139,122]));
                }
            }
        }
        Body::Preview(lines) => for i in 0..11 {
            let y = TOP + (i as u16)*8;
            let area: Rect = [15,y,290,8];
            let line = lines.get(i).map_or("", String::as_str);
            if dirty(p, i, area, line) {
                page(p, area, bg, PAPER_TINT, false);
                reader_text(p, DOC_X, y, line, TILE_INK);
            }
        },
    }
    let warning = files.status.chars().take(47).collect::<String>();
    let foot = [15,154,290,8];
    if dirty(p, 17, foot, &warning) {
        page(p, foot, bg, PAPER_TINT, false);
        reader_text(p, DOC_X, 154, &warning, quiet);
    }
}
