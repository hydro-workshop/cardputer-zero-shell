use super::{CARD_LABELS, CARD_TYPE, Glyph, Pixel, STATUS_LETTERS, TILE_INK, dirty, fill,
            fit_label, glyph, mask, palette, rgb565, status_bar, width};
use super::paper::{BACK, PAPER_TINT, QUIET, SHEET, TEAL, icon, page, rule};
use super::super::{GLYPHS, ScrollRail, TERMINAL_LOWERCASE};
use crate::{Config, Frame, Screen, wifi::Layout};

const X: u16 = 15;
const END: u16 = 305;
const TOP: u16 = 47;
const ROW: u16 = 19;
const BODY_END: u16 = 143;
const CHEVRON: &[u16] = &[0x004,0x008,0x010,0x008,0x004];

fn center_y(y: u16, height: u16, label: &str, face: &[Glyph]) -> usize {
    let (mut first, mut last) = (usize::MAX, 0);
    for ch in label.chars() {
        let (at, w, h) = glyph(ch, face);
        for (row, px) in CARD_TYPE[at..at + w*h].chunks_exact(w).enumerate() {
            if px.iter().any(|&a| a != 0) {
                first = first.min(row);
                last = last.max(row);
            }
        }
    }
    if first == usize::MAX { return usize::from(y); }
    usize::from(y) + (usize::from(height).saturating_sub(last+1-first))/2 - first
}

pub(super) fn ink_text(p: &mut Pixel, mut x: usize, y: u16, h: u16, label: &str, face: &[Glyph], ink: u16) {
    let at = center_y(y, h, label, face);
    let clip = usize::from(y + h).saturating_sub(at);
    for ch in label.chars() {
        let shape = glyph(ch, face);
        mask(p, CARD_TYPE, x, at, shape, ink, clip);
        x += shape.1;
    }
}

pub(super) struct Sheet { pub(super) bg: u16, pub(super) quiet: u16 }

impl Sheet {
    pub(super) fn row(&self, p: &mut Pixel, slot: usize, y: u16, h: u16,
           (label, value): (&str, &str), selected: bool, opens: bool) {
        let area = [X,y,END-X,h];
        if !dirty(p, slot, area, &format!("{selected}:{opens}:{label}\n{value}")) { return; }
        page(p, area, self.bg, PAPER_TINT, false);
        if label.is_empty() && value.is_empty() && !selected { return; }
        if selected { page(p, [X,y+1,END-X,h-2], self.bg, TEAL, true); }
        let right = if opens { 284 } else { 296 };
        if opens { icon(p, 287, usize::from(y + (h-5)/2), CHEVRON, self.quiet, 1); }
        let detail = fit_label(value, 156, STATUS_LETTERS);
        let dw = width(&detail, STATUS_LETTERS);
        let left = fit_label(label, right-22-dw-if dw > 0 { 10 } else { 0 }, CARD_LABELS);
        ink_text(p, 22, y, h, &left, CARD_LABELS, TILE_INK);
        ink_text(p, right-dw, y, h, &detail, STATUS_LETTERS, if selected { TILE_INK } else { self.quiet });
    }

    pub(super) fn line(&self, p: &mut Pixel, slot: usize, y: u16, h: u16,
            line: &str, face: &[Glyph], ink: u16) {
        let area = [X,y,END-X,h];
        if !dirty(p, slot, area, line) { return; }
        page(p, area, self.bg, PAPER_TINT, false);
        let label = fit_label(line, 274, face);
        ink_text(p, 22, y, h, &label, face, ink);
    }

    fn mono(&self, p: &mut Pixel, slot: usize, y: u16, msg: &str) {
        let area = [X,y,END-X,8];
        if !dirty(p, slot, area, msg) { return; }
        page(p, area, self.bg, PAPER_TINT, false);
        for (i, ch) in msg.bytes().take(46).enumerate() {
            let strokes = match ch {
                b'a'..=b'z' => TERMINAL_LOWERCASE[usize::from(ch - b'a')],
                32..=126 => GLYPHS[usize::from(ch - 32)],
                _ => GLYPHS[usize::from(b'?' - 32)],
            };
            p.spans(22 + (i as u16)*6, y, strokes, 1, TILE_INK);
        }
    }

    pub(super) fn footer(&self, p: &mut Pixel, notice: &str, keys: &[(&str, &str)]) {
        self.mono(p, 11, BODY_END, notice);
        let hint = keys.iter().map(|(key, action)| format!("{key} {action}")).collect::<Vec<_>>().join("   ");
        self.mono(p, 12, 153, &hint);
    }

    pub(super) fn rail(&self, p: &mut Pixel, top: u16, h: u16, first: usize, count: usize, visible: usize) {
        let rail = ScrollRail::new(top,h,first,count,visible);
        let edge = [316,TOP,4,BODY_END-TOP];
        if !dirty(p, 13, edge, &format!("{rail:?}")) { return; }
        fill(p, edge, self.bg);
        if let Some(r) = rail {
            fill(p, [316,r.top,4,r.height], rgb565([130,119,99]));
            fill(p, [316,r.thumb_top,4,r.thumb_height], rgb565(TEAL));
        }
    }
}

pub(in super::super) fn draw(p: &mut Pixel, cfg: &Config, f: &Frame<'_>) {
    let (bg, ink) = palette(cfg);
    let book = Sheet { bg, quiet: rgb565(QUIET) };
    if p.full {
        p.data.fill(bg);
        page(p, SHEET, bg, PAPER_TINT, false);
    }
    let title = match f.screen {
        Screen::Settings => f.state.settings_title(cfg),
        Screen::Wifi => f.wifi.as_ref().map_or("Wi-Fi", |view| view.title),
        Screen::Timezone => "Timezone",
        _ => "Updates",
    };
    if dirty(p, 15, [15,26,290,21], title) {
        page(p, [15,26,290,21], bg, PAPER_TINT, false);
        icon(p, 17, 34, BACK, TILE_INK, 1);
        let heading = fit_label(title, 266, CARD_LABELS);
        ink_text(p, 33, 27, 17, &heading, CARD_LABELS, TILE_INK);
        rule(p, 44, book.quiet);
    }
    status_bar(p, cfg, f, 16, bg, ink);
    match f.screen {
        Screen::Settings => {
            const VISIBLE: usize = 5;
            let rows = f.state.values(cfg);
            let first = (f.state.settings + 1).saturating_sub(VISIBLE);
            for (slot, row) in rows.iter().skip(first).take(VISIBLE).enumerate() {
                book.row(p, slot, TOP + (slot as u16)*ROW, ROW, (row.label, &row.value),
                         first + slot == f.state.settings, row.opens);
            }
            book.rail(p, TOP, ROW*VISIBLE as u16, first, rows.len(), VISIBLE);
            let movement = cfg.movement();
            let mut keys = vec![(movement.as_str(), "Move")];
            if let Some(action) = f.state.settings_action(cfg) { keys.push(("Enter",action)); }
            keys.push(("Esc","Back"));
            book.footer(p, &f.state.notice, &keys);
        }
        Screen::Wifi => {
            let Some(view) = &f.wifi else { return; };
            match view.layout {
                Layout::List { first, count, pinned, label_columns } => {
                    let height = 24;
                    let slots = super::super::LIST_VISIBLE;
                    for slot in 0..slots {
                        let (row, selected) = view.rows.get(slot).map_or(("",false), |(s,active)| (s.as_str(),*active));
                        let (label, detail) = if count != 0 && slot >= pinned && row.len() > label_columns {
                            let (name, value) = row.split_at(label_columns);
                            (name.trim_end(), value.trim_start())
                        } else { (row, "") };
                        book.row(p, slot, TOP + (slot as u16)*height, height, (label, detail),
                                 selected, slot < pinned);
                    }
                    book.rail(p, TOP+pinned as u16*height, (slots-pinned) as u16*height, first, count, slots-pinned);
                }
                Layout::Menu { lead } => {
                    for (slot, (line,_)) in view.rows[..lead].iter().enumerate() {
                        book.mono(p, 5+slot, 48+slot as u16*8, line);
                    }
                    let top = 49 + 8 * lead as u16;
                    for (slot, (line,selected)) in view.rows[lead..].iter().enumerate() {
                        book.row(p, slot, top + slot as u16*ROW, ROW, (line,""), *selected, false);
                    }
                }
                Layout::Compact => {
                    for slot in 0..6 {
                        let (line,selected) = view.rows.get(slot).map_or(("",false), |(s,active)| (s.as_str(),*active));
                        book.row(p, slot, TOP + slot as u16*16, 16, (line,""), selected, false);
                    }
                }
            }
            let movement = cfg.movement();
            let mut keys = view.actions.clone();
            if view.movement { keys.insert(0, (&movement,"Move")); }
            book.footer(p, view.notice, &keys);
        }
        Screen::Timezone => {
            let Some(view) = &f.timezone else { return; };
            book.line(p, 5, 47, 13, &view.current, STATUS_LETTERS, book.quiet);
            if let Some(zone) = &view.confirm {
                book.line(p, 6, 64, 16, "Set system timezone to", STATUS_LETTERS, book.quiet);
                book.row(p, 0, 84, 24, (zone,""), true, false);
                book.line(p, 7, 111, 17, "System authorization may be required", STATUS_LETTERS, book.quiet);
            } else {
                book.line(p, 6, 60, 15, &view.heading, STATUS_LETTERS, book.quiet);
                for slot in 0..4 {
                    let (label,selected,current) = view.rows.get(slot).map_or(
                        (if slot == 0 { view.message } else { "" },false,false),
                        |(s,sel,cur)| (s.as_str(),*sel,*cur));
                    book.row(p, slot, 75 + slot as u16*17, 17, (label,if current { "Current" } else { "" }),
                             selected, false);
                }
                book.rail(p, 75, 68, view.first, view.count, 4);
            }
            book.footer(p, view.notice, &view.actions);
        }
        Screen::Updates => {
            let rows = f.state.updates.rows();
            for (slot, y) in [47,67,88,107,126].into_iter().enumerate() {
                let line = rows.get(slot).map_or("", String::as_str);
                if line.starts_with("cd ") || line.starts_with("sudo ") {
                    if dirty(p, slot, [X,y,END-X,17], line) {
                        page(p, [X,y,END-X,17], bg, PAPER_TINT, false);
                    }
                    book.mono(p, slot + 5, y+4, line);
                } else {
                    book.line(p, slot, y, 17, line, if slot == 0 { STATUS_LETTERS } else { CARD_LABELS },
                              if slot == 0 { book.quiet } else { TILE_INK });
                    // The same command can reappear after Check/Download.
                    p.cache[slot+5].clear();
                }
            }
            let mut keys = Vec::new();
            if let Some(action) = f.state.updates.action() { keys.push(("Enter",action)); }
            keys.push(("Esc","Back"));
            book.footer(p, "", &keys);
        }
        _ => {}
    }
}
