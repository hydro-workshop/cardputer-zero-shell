//! Last Collage screens: device notes, catalogue sheets and a compact terminal.
use super::{CARD_LABELS, CARD_TYPE, STATUS_LETTERS, TILE_INK, dirty, fill, fit_label,
            glyph, palette, rgb565, signal_bars, status_bar, text, width};
use super::paper::{BACK, PAPER_TINT, QUIET, SHEET, TEAL, icon, page, rule};
use super::settings::{Sheet, ink_text};
use super::super::{GLYPHS, HOLD_POPUP, LIST_VISIBLE, Pixel, TERMINAL_LOWERCASE};
use crate::{Config, Frame, gesture::Hold};

const STORE_NAME_X: usize = 20;
const STORE_NAME_END: usize = 300;
pub(in super::super) const STORE_NAME_WIDTH: u16 = (STORE_NAME_END - STORE_NAME_X) as u16;

fn sheet(p: &mut Pixel, cfg: &Config, f: &Frame<'_>, title: &str, back: bool) -> Sheet {
    let (bg, ink) = palette(cfg);
    let quiet = rgb565(QUIET);
    if p.full {
        p.data.fill(bg);
        page(p, SHEET, bg, PAPER_TINT, false);
        if back { icon(p, 17, 34, BACK, TILE_INK, 1); }
        let x = if back { 33 } else { 18 };
        let title = fit_label(title, 300-x, CARD_LABELS);
        ink_text(p, x, 27, 17, &title, CARD_LABELS, TILE_INK);
        rule(p, 44, quiet);
    }
    status_bar(p,cfg,f,16,bg,ink);
    Sheet { bg, quiet }
}

pub(in super::super) fn system(p: &mut Pixel, cfg: &Config, f: &Frame<'_>) {
    let book = sheet(p,cfg,f,&cfg.labels[2],true);
    let status = f.status;
    let battery = status.battery_percent();
    if dirty(p, 0, [15,48,290,28], &status.battery) {
        page(p,[15,48,290,28],book.bg,PAPER_TINT,false);
        page(p,[15,48,290,28],book.bg,[248,226,169],true);
        ink_text(p,24,48,27,"Battery",CARD_LABELS,TILE_INK);
        if status.battery.ends_with(" +") {
            ink_text(p,110,48,27,"Charging",STATUS_LETTERS,book.quiet);
        }
        ink_text(p,289-width(battery,CARD_LABELS),48,27,battery,CARD_LABELS,TILE_INK);
    }
    let strength = status.home_bars();
    let name = fit_label(status.home_network(), 198, CARD_LABELS);
    if dirty(p,1,[15,81,290,29],&format!("{name}\n{strength}\n{}",status.signal)) {
        page(p,[15,81,290,29],book.bg,PAPER_TINT,false);
        ink_text(p,24,81,26,"Wi-Fi",CARD_LABELS,TILE_INK);
        signal_bars(p,84,98,strength,TILE_INK,rgb565(PAPER_TINT));
        ink_text(p,289-width(&name,CARD_LABELS),81,26,&name,CARD_LABELS,TILE_INK);
        rule(p,108,book.quiet);
    }
    let uptime = &status.uptime;
    if dirty(p,2,[15,113,290,28],uptime) {
        page(p,[15,113,290,28],book.bg,PAPER_TINT,false);
        ink_text(p,24,113,26,"Uptime",CARD_LABELS,TILE_INK);
        ink_text(p,289-width(uptime,CARD_LABELS),113,26,uptime,CARD_LABELS,TILE_INK);
    }
    book.footer(p,"",&[("Esc","Back")]);
}

fn monospace(p: &mut Pixel, x: u16, y: u16, value: &str, max: usize, ink: u16) {
    for (i, ch) in value.chars().take(max).enumerate() {
        let strokes = match ch {
            'a'..='z' => TERMINAL_LOWERCASE[ch as usize - 'a' as usize],
            ' '..='~' => GLYPHS[ch as usize - ' ' as usize],
            _ => GLYPHS[b'?' as usize - b' ' as usize],
        };
        p.spans(x+6*i as u16,y,strokes,1,ink);
    }
}

fn store_mono(p: &mut Pixel, book: &Sheet, slot: usize, y: u16, value: &str, ink: u16) {
    let area = [12,y,296,8];
    if dirty(p,slot,area,value) {
        page(p,area,book.bg,PAPER_TINT,false);
        monospace(p,12,y,value,49,ink);
    }
}

fn store_name(p: &mut Pixel, book: &Sheet, slot: usize, y: u16,
              name: &str, selected: bool, offset: u16) {
    let area = [15,y,290,21];
    if !dirty(p,slot,area,&format!("{selected}:{offset}:{name}")) { return; }
    page(p,area,book.bg,PAPER_TINT,false);
    if selected { page(p,[15,y+1,290,19],book.bg,TEAL,true); }
    let mut x = STORE_NAME_X as isize - offset as isize;
    // Clip glyphs to the name lane, including partially visible letters.
    for ch in name.chars() {
        let (at,w,h) = glyph(ch,CARD_LABELS);
        if x >= STORE_NAME_END as isize { break; }
        let y0 = usize::from(y) + 2;
        for col in 0..w {
            let pos = x+col as isize;
            if !(STORE_NAME_X as isize..STORE_NAME_END as isize).contains(&pos) { continue; }
            for row in 0..h.min(17) {
                let alpha = CARD_TYPE[at+row*w+col];
                let pixel = &mut p.data[(y0+row)*super::W+pos as usize];
                *pixel = super::blend(*pixel,TILE_INK,alpha);
            }
        }
        x += w as isize;
    }
}

pub(in super::super) fn store_width(name: &str) -> u16 { width(name,CARD_LABELS) as u16 }

pub(in super::super) fn store(p: &mut Pixel, cfg: &Config, f: &Frame<'_>) {
    let view = &f.state.store.as_ref().unwrap().view;
    let book = sheet(p,cfg,f,"Store",view.details.is_some());
    if let Some(details) = &view.details {
        store_name(p,&book,0,47,&details.name,false,f.store_offset);
        for (i, line) in details.versions.iter().enumerate() {
            store_mono(p,&book,1+i,69+i as u16*9,line,TILE_INK);
        }
        for (i, line) in details.description.iter().enumerate() {
            store_mono(p,&book,3+i,88+i as u16*8,line,TILE_INK);
        }
        store_mono(p,&book,8,130,&details.notice,book.quiet);
        store_mono(p,&book,9,141,&details.command,TILE_INK);
        let mut keys = vec![("R","Refresh"),("Esc","Back")];
        if let Some(action) = details.action { keys.insert(0,("Enter",action)); }
        book.footer(p,"",&keys);
        return;
    }
    book.line(p,5,47,13,&view.heading,STATUS_LETTERS,book.quiet);
    for slot in 0..if view.catalogue { LIST_VISIBLE } else { 3 } {
        let (name, status, selected) = view.rows.get(slot)
            .map_or(("", "", false), |r| (r.label.as_str(), r.status.as_str(), r.selected));
        let y = 61+slot as u16*21;
        if view.catalogue {
            store_name(p,&book,slot,y,name,selected,if selected { f.store_offset } else { 0 });
        } else {
            book.row(p,slot,y,17,(name,status),selected,false);
        }
    }
    if view.catalogue {
        book.rail(p,61,82,view.first,view.count,LIST_VISIBLE);
    } else {
        // The old list protocol only ever carries up to three apps. Its
        // two detail lines fit below the third row.
        for (i,line) in view.detail.iter().enumerate() {
            store_mono(p,&book,6+i,126+i as u16*8,line,TILE_INK);
        }
    }
    let movement = cfg.movement();
    let exit = crate::app_exit_keys(cfg,f.escape_hold);
    book.footer(p,"",&[(movement.as_str(),"Move"),("Enter",if view.catalogue { "Open" } else { "Get" }),
                        ("R","Sync"),(&exit.0,exit.1)]);
}

pub(in super::super) fn terminal(p: &mut Pixel, cfg: &Config, f: &Frame<'_>) {
    let pane = &f.state.terminal.as_ref().unwrap().view;
    let (bg, _) = palette(cfg);
    let paper = [244,233,207];
    let canvas = rgb565(if cfg.home_light { [251,246,232] } else { [19,25,23] });
    let ink = rgb565(if cfg.home_light { [39,30,21] } else if cfg.bright { [233,244,223] } else { [204,216,199] });
    let accent = rgb565(if cfg.home_light { [28,100,84] } else { [152,216,204] });
    if p.full {
        p.data.fill(bg);
        fill(p,[3,3,95,17],rgb565(paper));
        fill(p,[4,2,93,19],rgb565(paper));
        ink_text(p,12,2,19,crate::TERM_LABEL,CARD_LABELS,TILE_INK);
        page(p,[6,149,308,16],bg,paper,false);
        fill(p,[1,23,318,124],rgb565(if cfg.home_light { [141,124,100] } else { [93,118,102] }));
        fill(p,[2,24,316,122],canvas);
    }
    let history = if pane.offset > 0 { "Scrollback" } else { "" };
    if dirty(p, 17,[110,3,199,16],history) {
        fill(p,[110,3,199,16],bg);
        let (_, label_ink) = palette(cfg);
        text(p,CARD_TYPE,304-width(history,STATUS_LETTERS),4,history,STATUS_LETTERS,label_ink);
    }
    for row in 0..15 {
        let y = 25+row as u16*8;
        let empty = if row == 0 { pane.message } else { "" };
        let line = pane.lines.get(row).map_or(empty,String::as_str);
        let cursor = pane.cursor.filter(|&(at,col)| at == row && col<52).map(|(_,col)| col);
        let area = [3,y,313,8];
        if dirty(p,row,area,&format!("{cursor:?}:{line}")) {
            fill(p,area,canvas);
            monospace(p,3,y,line,52,ink);
            if let Some(col) = cursor { p.rect(3+6*col as u16,y+7,5,1,accent); }
        }
    }
    let hint = if f.escape_hold { "Hold Esc Exit" } else { "Ctrl-] Exit" };
    if dirty(p,18,[15,151,290,12],hint) {
        page(p,[15,151,290,12],bg,paper,false);
        monospace(p,17,154,hint,16,TILE_INK);
        monospace(p,115,154,"Ctrl-^ Lock",16,TILE_INK);
        monospace(p,206,154,"Alt+Tab Switch",16,TILE_INK);
    }
}

pub(in super::super) fn hold(p: &mut Pixel, kind: Hold, remaining: u8) {
    let [x,y,w,h] = HOLD_POPUP;
    let shadow = rgb565([41,34,25]);
    let paper = rgb565([252,236,184]);
    fill(p,[x+4,y+4,w-4,h-4],shadow);
    fill(p,[x,y+2,w-3,h-5],paper);
    fill(p,[x+2,y,w-7,h-1],paper);
    let label = kind.title();
    let left = usize::from(x+w/2)-width(label,CARD_LABELS)/2;
    ink_text(p,left,y+4,19,label,CARD_LABELS,TILE_INK);
    let bar = w-28;
    fill(p,[x+13,y+27,bar,5],rgb565([174,156,122]));
    let done = bar*u16::from(remaining)/100;
    fill(p,[x+13,y+27,done.max(1),5],rgb565([34,119,103]));
}
