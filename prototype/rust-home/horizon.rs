//! Home-only art and drawing. A baked RGB565 sky is copied only for dirty
//! regions; the dock and its glyph masks do not allocate new frame buffers.
use super::{Pixel, Rect, W, rgb565};

type Glyph = (usize, usize, usize);
include!("assets/horizon-masks.rs");
const MASKS: &[u8] = include_bytes!("assets/horizon-masks.bin");
const SKY: &[u8; W * 121 * 2] = include_bytes!("assets/horizon-sky.rgb565");
const DOCK_Y: usize = 121;
const CARD: usize = 80;
const FG: u16 = 0xffdf;
const QUIET: u16 = 0xdebc;
const INK: u16 = 0x08c7;
const DOCK: u16 = 0x0864;
const ACCENTS: [[u8; 3]; 4] = [[174, 94, 249], [255, 170, 45], [31, 237, 243], [89, 249, 176]];
const FOCUS: [[u8; 3]; 4] = [[191, 138, 255], [255, 193, 82], [69, 240, 247], [102, 250, 177]];

fn glyph(ch: char, face: &[Glyph]) -> Glyph {
    if face.len() == BODY.len() {
        BODY[if (' '..='~').contains(&ch) { ch as usize - 32 } else { b'?' as usize - 32 }]
    } else {
        CLOCK[if ('0'..=':').contains(&ch) { ch as usize - 48 } else { 10 }]
    }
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

fn fit(value: &str, available: usize) -> String {
    if width(value, BODY) <= available { return value.to_owned(); }
    let mut remaining = available.saturating_sub(width("...", BODY));
    let mut out = String::new();
    for ch in value.chars() {
        let w = glyph(ch, BODY).1;
        if w > remaining { break; }
        remaining -= w;
        out.push(ch);
    }
    out.push_str("...");
    out
}

fn sky(p: &mut Pixel, [x, y, w, h]: Rect) {
    let [x, y, w, h] = [x, y, w, h].map(usize::from);
    debug_assert!(y + h <= DOCK_Y);
    for row in y..y+h {
        let start = row * W + x;
        for (dest, rgb) in p.data[start..start+w].iter_mut().zip(SKY[2*start..2*(start+w)].chunks_exact(2)) {
            *dest = u16::from_le_bytes([rgb[0], rgb[1]]);
        }
    }
}

fn dirty(p: &mut Pixel, slot: usize, area: Rect, key: &str) -> bool {
    if !p.full && p.cache[slot] == key { return false; }
    p.cache[slot].clear();
    p.cache[slot].push_str(key);
    if !p.full { p.damage.push(area); }
    true
}

fn signal_rows(signal: &str) -> usize {
    match signal.split_ascii_whitespace().next().and_then(|s| s.parse::<i8>().ok()) {
        Some(n) if n < -78 => 10,
        Some(n) if n < -64 => 14,
        _ => 15,
    }
}

pub(super) fn draw(p: &mut Pixel, cfg: &crate::Config, frame: &crate::Frame<'_>) {
    if p.full { sky(p, [0, 0, W as u16, DOCK_Y as u16]); }
    let display = if cfg.bright { FG } else { QUIET };
    let zone = [12, 28, 146, 66];
    let key = format!("{}\n{}", frame.clock, frame.home_date);
    if dirty(p, 4, zone, &key) {
        if !p.full { sky(p, zone); }
        let (time, period) = frame.clock.split_once(' ').unwrap_or((&frame.clock, ""));
        text(p, 16, 32, time, CLOCK, display);
        if !period.is_empty() { text(p, 154 - width(period, BODY), 70, period, BODY, QUIET); }
        text(p, 19, 76, &fit(&frame.home_date, 113), BODY, QUIET);
    }
    if cfg.visible {
        let status = frame.status;
        let name = fit(&status.name(32), 120);
        let battery = status.battery_percent();
        let zone = [158, 18, 154, 40];
        if dirty(p, 5, zone, &format!("{name}\n{battery}\n{}\n{}", status.wifi, status.signal)) {
            if !p.full { sky(p, zone); }
            let x = 308 - width(&name,BODY);
            let icon_x = x - 26;
            let connected = status.wifi == "Connected";
            let cyan = rgb565(ACCENTS[2]);
            mask(p, icon_x, 22, ICONS[4], if connected { cyan } else { 0x9496 }, 15);
            if connected {
                let rows = signal_rows(&status.signal);
                if rows < 15 {
                    // Dim the outer arcs rather than adding another status line.
                    let dim = 15 - rows;
                    let area = [icon_x as u16, 22, 20, dim as u16];
                    sky(p, area);
                    mask(p, icon_x, 22, ICONS[4], 0x67bc, dim);
                }
            }
            text(p, x, 23, &name, BODY, display);
            text(p, 308 - width(battery,BODY), 40, battery, BODY, display);
        }
    }

    for index in 0..4 {
        let left = index * CARD;
        let zone = [left as u16, DOCK_Y as u16, CARD as u16, 49];
        let selected = index == frame.selected;
        let label = fit(&cfg.labels[index], CARD - 8);
        if !dirty(p, index, zone, &format!("{selected}\n{label}")) { continue; }
        let focus = if cfg.theme == 0 && cfg.fg == 2 { rgb565(FOCUS[index]) } else {
            rgb565(super::PALETTE[cfg.fg].map(|c| c.max(74)))
        };
        for y in DOCK_Y..super::H {
            let row = &mut p.data[y*W+left..y*W+left+CARD];
            row.fill(DOCK);
            let top_distance = y - DOCK_Y;
            let bottom_distance = super::H - 1 - y;
            if selected && top_distance > 0 && bottom_distance > 0 {
                let inset = [5, 4, 3, 2, 1][top_distance.min(bottom_distance).min(4)];
                row[inset..CARD-inset].fill(focus);
            }
        }
        let h = ICONS[index].2;
        let w = ICONS[index].1;
        mask(p, left + (CARD-w)/2, 136-h/2, ICONS[index], if selected { INK } else { rgb565(ACCENTS[index]) }, h);
        text(p, left+(CARD-width(&label,BODY))/2, 148, &label, BODY, if selected { INK } else { display });
    }
}
