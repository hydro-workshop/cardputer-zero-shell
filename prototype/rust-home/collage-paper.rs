use super::{Pixel, Rect, W, rgb565, blend};

pub(super) const SHEET: Rect = [6, 23, 308, 142];
const PAPER: &[u8] = include_bytes!("assets/collage-sheet.bin");
pub(super) const FOLDER: &[u16] = &[0x01c,0x022,0x3c2,0x7ff,0x401,0x401,0x401,0x401,0x401,0x7ff];
pub(super) const BACK: &[u16] = &[0x008,0x004,0x002,0x1ff,0x002,0x004,0x008];

pub(super) const PAPER_TINT: [u8;3] = [247,237,218];
pub(super) const TEAL: [u8;3] = [151,212,201];
pub(super) const QUIET: [u8;3] = [113,93,67];

pub(super) fn icon(p: &mut Pixel, x: usize, y: usize, rows: &[u16], color: u16, scale: usize) {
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

pub(super) fn page(p: &mut Pixel, rect: Rect, bg: u16, tint: [u8;3], pasted: bool) {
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

pub(super) fn rule(p: &mut Pixel, y: usize, ink: u16) {
    for x in 16..303 {
        let y = y + usize::from(x>104) - usize::from(x>240);
        let at = y*W+x;
        p.data[at] = blend(p.data[at], ink, if x%13==0 { 56 } else { 110 });
    }
}
