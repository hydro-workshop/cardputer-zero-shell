use super::{CARD_LABELS, CARD_TYPE, Glyph, Pixel, STATUS_LETTERS, TILE_INK, dirty, fill,
            fit_label, mask, palette, rgb565, signal_bars, text, width};
use super::paper::{PAPER_TINT, QUIET, SHEET, TEAL, icon, page};
use crate::{Config, Frame};

include!("assets/collage-clock.rs");
const CLOCK: &[u8] = include_bytes!("assets/collage-clock.bin");
const LOCK: &[u16] = &[0x038,0x044,0x044,0x044,0x1ff,0x101,0x111,0x111,0x101,0x1ff];
const AMBER: [u8; 3] = [245,224,180];

fn centered(p: &mut Pixel, y: usize, value: &str, face: &[Glyph], ink: u16) {
    text(p, CARD_TYPE, (320-width(value,face))/2, y, value, face, ink);
}

fn status(p: &mut Pixel, f: &Frame<'_>, bg: u16, ink: u16) {
    let battery = f.status.battery_percent();
    let battery_x = 312 - width(battery, STATUS_LETTERS);
    let network_end = battery_x - 12;
    let network = fit_label(f.status.home_network(), network_end - 90, STATUS_LETTERS);
    let bars = f.status.home_bars();
    let zone = [60,4,254,18];
    if !dirty(p, 0, zone, &format!("{network}\n{battery}\n{bars}")) { return; }
    fill(p, zone, bg);
    let x = network_end - width(&network, STATUS_LETTERS);
    signal_bars(p, x-20, 16, bars, ink, bg);
    text(p, CARD_TYPE, x, 5, &network, STATUS_LETTERS, ink);
    text(p, CARD_TYPE, battery_x, 5, battery, STATUS_LETTERS, ink);
}

pub(in super::super) fn draw(p: &mut Pixel, cfg: &Config, f: &Frame<'_>, armed: bool) {
    let (bg, ink) = palette(cfg);
    let quiet = rgb565(QUIET);
    if p.full {
        p.data.fill(bg);
        page(p, SHEET, bg, PAPER_TINT, false);
        icon(p, 19, 34, LOCK, TILE_INK, 1);
        text(p, CARD_TYPE, 34, 33, "Locked", CARD_LABELS, TILE_INK);
    }
    if cfg.visible { status(p, f, bg, ink); }
    let (date, meridiem) = if cfg.twelve {
        f.lock_date.rsplit_once("  ").map_or((f.lock_date.as_str(), ""), |(date, suffix)| (date,suffix.trim()))
    } else { (f.lock_date.as_str(),"") };

    let clock_zone = [22,49,276,54];
    let components = format!("{} {meridiem}", f.lock_clock);
    if dirty(p, 1, clock_zone, &components) {
        page(p, clock_zone, bg, PAPER_TINT, false);
        let digits = f.lock_clock.bytes().filter_map(|ch| match ch {
            b'0'..=b'9' => Some(DIGITS[usize::from(ch-b'0')]),
            b':' => Some(DIGITS[10]),
            _ => None,
        });
        let am = fit_label(meridiem, 40, CARD_LABELS);
        let w = digits.clone().map(|(_,w,_)| w).sum::<usize>();
        let mut x = (320-w-if am.is_empty() { 0 } else { 7+width(&am,CARD_LABELS) })/2;
        for digit in digits {
            mask(p, CLOCK, x, 49+(54-digit.2)/2, digit, TILE_INK, digit.2);
            x += digit.1;
        }
        if !am.is_empty() { text(p, CARD_TYPE, x+7, 79, &am, CARD_LABELS, quiet); }
    }
    let date_zone = [24,103,272,17];
    if dirty(p, 2, date_zone, date) {
        page(p, date_zone, bg, PAPER_TINT, false);
        centered(p, 103, &fit_label(date, 264, CARD_LABELS), CARD_LABELS, quiet);
    }

    let confirm = f.state.confirm;
    let controls = if confirm { "Enter  Sign out   /   Esc  Cancel" }
        else if armed { "Enter  to unlock" } else { "Tab  then  Enter" };
    let control_zone = [46,121,228,24];
    if dirty(p, 3, control_zone, controls) {
        page(p, control_zone, bg, PAPER_TINT, false);
        let w = (width(controls,CARD_LABELS) + 24).clamp(132,226) as u16;
        page(p, [(320-w)/2,122,w,22], bg, if confirm { AMBER } else { TEAL }, true);
        centered(p, 126, controls, CARD_LABELS, TILE_INK);
    }
    let caption = if confirm { "Sign out of this session?" }
        else if f.state.managed { "Shift+S  Sign out" } else { "" };
    let caption_zone = [46,146,228,18];
    if dirty(p, 4, caption_zone, caption) {
        page(p, caption_zone, bg, PAPER_TINT, false);
        centered(p, 147, caption, STATUS_LETTERS, quiet);
    }
}
