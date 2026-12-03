#!/usr/bin/env python3
"""Bake the Collage title, lettering and shortcut glyphs. Pillow/NumPy are dev-only."""
from pathlib import Path
import sys
import re
import numpy as np
from PIL import Image, ImageDraw, ImageFont, ImageFilter

out = Path(__file__).parent
ref = Image.open(sys.argv[1]).convert("RGB")
assert ref.size == (1842, 208)
masks = bytearray()
sprites = bytearray()
meta = []
title_only = sys.argv[2:] == ["--title-only"]

def add_mask(img):
    entry = len(masks), *img.size
    masks.extend(img.tobytes())
    return entry

for face, size in ([] if title_only else [("BODY", 12), ("LABEL", 13)]):
    font = ImageFont.truetype(sys.argv[2], size)
    glyphs = []
    for n in range(32, 127):
        ch = chr(n)
        im = Image.new("L", (max(1, round(font.getlength(ch))), size+3))
        ImageDraw.Draw(im).text((0, -2), ch, font=font, fill=255)
        glyphs.append(str(add_mask(im)))
    meta.append("#[allow(dead_code)]")
    meta.append(f"const {face}: &[Glyph] = &[\n    " + ",\n    ".join(glyphs) + ",\n];")

def close_mask(mask, iterations):
    # Cross-shaped closing, then fill enclosed ink so paper remains opaque.
    for dilation in (True, False):
        for _ in range(iterations):
            pad = np.pad(mask, 1, constant_values=False)
            neighbors = (mask, pad[:-2, 1:-1], pad[2:, 1:-1], pad[1:-1, :-2], pad[1:-1, 2:])
            mask = (np.logical_or if dilation else np.logical_and).reduce(neighbors)
    height, width = mask.shape
    bordered = Image.new("L", (width + 2, height + 2))
    bordered.paste(Image.fromarray(mask.astype("uint8") * 255), (1, 1))
    ImageDraw.floodfill(bordered, (0, 0), 128)
    return np.asarray(bordered)[1:-1, 1:-1] != 128


def clean_title(crop):
    rgb = np.array(crop)
    r, g, b = rgb.astype("int16").transpose(2, 0, 1)
    yy, xx = np.indices(r.shape)
    bursts = (r - b > 78) & (r > 180) & (g > 110) & (yy >= 39) & (yy <= 88)
    bursts &= ((xx >= 51) & (xx <= 84)) | ((xx >= 181) & (xx <= 211))
    bursts = np.asarray(Image.fromarray(bursts).filter(ImageFilter.MaxFilter(5)))
    # Patch only the pigment and its antialiased fringe with nearby clean paper.
    untouched = ~bursts & (r > 214) & (g > 195) & (b > 165) & (r - b < 65)
    for y, x in np.argwhere(bursts):
        region = (slice(max(0, y-7), y+8), slice(max(0, x-7), x+8))
        samples = np.array(crop.crop((max(0, x-7), max(0, y-7),
                                     min(rgb.shape[1], x+8), min(rgb.shape[0], y+8))))
        legal = samples[untouched[region]]
        if len(legal):
            rgb[y, x] = np.median(legal, axis=0)
    return Image.fromarray(rgb)


def pen_underline(paper):
    # Keep the original lettering undistorted. Extend just the blank paper
    # below it so the ink, including the crossed ends, stays on the sheet.
    width, height = paper.size
    seam = 52
    extra_paper = 10
    tall = Image.new("RGBA", (width, height + extra_paper))
    tall.paste(paper.crop((0, 0, width, seam)), (0, 0))
    tail = paper.crop((0, seam, width, height))
    tall.paste(tail.resize((width, height + extra_paper - seam), Image.Resampling.BICUBIC), (0, seam))
    scale = 5
    stroke = Image.new("L", (width*scale, tall.height*scale))
    draw = ImageDraw.Draw(stroke)

    def line(points, widths):
        """Short rounded pen strokes with small, deliberate weight variation."""
        pts = [(round(x*scale), round(y*scale)) for x, y in points]
        for i, (start, end) in enumerate(zip(pts, pts[1:])):
            weight = max(1, round(widths[i] * scale))
            draw.line([start, end], fill=255, width=weight)
            for x, y in (start, end):
                r = (weight - 1) / 2
                draw.ellipse((x-r, y-r, x+r, y+r), fill=255)

    # Let the stroke bow gently before rising; it is not a ruled baseline.
    line([(33, 62.1), (48, 62.6), (65, 62.2), (85, 60.2),
          (105, 57), (123, 53), (141, 48.4)], [1.6,2.5,3,3.2,2.65,1.4])
    # Keep the outward flare, closer to upright than the main stroke's
    # previous framing marks.
    line([(42, 55.7), (43.6, 61.5), (46, 67.3)], [1.6,2.55])
    line([(50.5, 54.8), (51.4, 61), (54, 66.9)], [2.45,1.85])
    line([(129.4, 45.8), (127.4, 52.3), (125.6, 58.5)], [2.5,2])
    line([(138.6, 44), (136.8, 50.6), (134.9, 56.2)], [2.2,1.7])

    mask = stroke.resize(tall.size, Image.Resampling.LANCZOS)
    color = Image.composite(Image.new("RGB", tall.size, (23, 20, 18)), tall.convert("RGB"), mask)
    color.putalpha(tall.getchannel("A"))
    return color


def sticker(box, size, tape=False):
    crop = ref.crop(box)
    a = np.array(crop if tape else clean_title(crop), dtype=float)
    bright = a.max(2)
    # The cut edge is bright against charcoal. Fill enclosed ink holes so the
    # hand-lettered title is retained while the backdrop stays transparent.
    opaque = close_mask(bright > 86, 2)
    # Only keep edge coverage immediately next to the cutout. A faint line
    # in the reference background must not become visible in light mode.
    halo = np.asarray(Image.fromarray(opaque).filter(ImageFilter.MaxFilter(3)))
    alpha = np.where(opaque, 255, np.where(halo, ((bright-48)*255/75).clip(0,255), 0)).astype("uint8")
    if tape:
        warm = (a[:,:,0] - a[:,:,2] > 43) & (a[:,:,0] - a[:,:,1] > 13) & (a[:,:,1] > 121)
        opaque = close_mask(warm, 1)
        alpha = np.where(opaque,255,0).astype("uint8")
    rgba = np.dstack((a.clip(0,255).astype("uint8"),alpha))
    image = Image.fromarray(rgba).resize(size, Image.Resampling.LANCZOS)
    if not tape:
        image = pen_underline(image)
    entry = len(sprites), *image.size
    r,g,b,alpha = np.asarray(image).astype("uint16").transpose(2,0,1)
    px=((r>>3)<<11|(g>>2)<<5|(b>>3)).astype("<u2")
    packed=np.empty((*px.shape,3),"uint8")
    packed[:,:,0]=(px&255).astype("uint8"); packed[:,:,1]=(px>>8).astype("uint8")
    packed[:,:,2]=alpha.astype("uint8")
    sprites.extend(packed.tobytes())
    return entry

meta.append("const TITLE: Glyph = "+str(sticker((322,16,577,112),(160,65)))+";")
meta.append("const TAPE: Glyph = "+str(sticker((237,97,307,120),(44,13),tape=True))+";")
if title_only:
    (out/"collage-sprites.bin").write_bytes(sprites)
    index = out/"collage-assets.rs"
    prior = index.read_text()
    for item in meta:
        const = item.split()[1].rstrip(":")
        prior, count = re.subn(rf"^const {const}: Glyph = .*;$", item, prior, flags=re.M)
        assert count == 1, const
    index.write_text(prior)
    sys.exit()

def icon(box, size):
    arr=np.array(ref.crop(box))
    s=arr.mean(2)
    return add_mask(Image.fromarray((255*((145-s)/110).clip(0,1)).astype("uint8")).resize(size,Image.Resampling.LANCZOS))
apps=Image.new("L",(17,17))
draw=ImageDraw.Draw(apps)
for x,y in [(0,1),(9,0),(0,10),(9,9)]:
    draw.rounded_rectangle((x,y,x+7,y+6), radius=1, fill=255)
icons=[add_mask(apps), icon((248,123,293,151),(21,12)), icon((607,118,650,157),(18,17)),
       icon((483,122,532,160),(21,17)), icon((1381,56,1410,75),(13,9))]
meta.append("#[allow(dead_code)] // Source for collage-type.py.")
meta.append("const ICONS: &[Glyph] = &["+", ".join(map(str,icons))+"];")
(out/"collage-masks.bin").write_bytes(masks)
(out/"collage-sprites.bin").write_bytes(sprites)
(out/"collage-assets.rs").write_text("// Generated by generate-collage.py.\n"+"\n".join(meta)+"\n")
