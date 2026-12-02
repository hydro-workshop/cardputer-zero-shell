"""Extract the owner's four paper cutouts, with their demo ink removed.

Usage: python3 collage-cards.py PRIVATE_REFERENCE.png
Pillow and NumPy are asset authoring tools, never runtime dependencies.
"""
from pathlib import Path
import sys

import numpy as np
from PIL import Image, ImageDraw, ImageFilter

OUT = Path(__file__).parent
REFERENCE = Image.open(sys.argv[1]).convert("RGB")
assert REFERENCE.size == (1842, 208)
PACKED = bytearray()


def silhouette(pixels):
    bright = (pixels.max(2) > 106).astype("uint8") * 255
    outline = Image.fromarray(bright).filter(ImageFilter.MaxFilter(3)).filter(ImageFilter.MinFilter(3))
    # Fill enclosed lettering holes without clipping the torn outline.
    exterior = Image.new("L", (outline.width + 2, outline.height + 2))
    exterior.paste(outline, (1, 1))
    ImageDraw.floodfill(exterior, (0, 0), 127)
    return np.asarray(exterior)[1:-1, 1:-1] != 127


def repair_ink(pixels, ink, paper):
    # Borrow nearby unmarked texture from the same row; the paper's edge and
    # specular fibres remain as photographed, even around the inset.
    original = pixels.copy()
    for y, x in zip(*np.nonzero(ink)):
        for step in range(1, 14):
            row = original[y, max(0, x - step): x + step + 1]
            clean = paper[y, max(0, x - step): x + step + 1]
            if clean.sum() < 2:
                continue
            pixels[y, x] = np.median(row[clean], axis=0)
            break
        else:
            pixels[y, x] = np.median(original[paper], axis=0)


def bake(pixels, alpha, scale, tilt=0):
    rgba = np.dstack((pixels.clip(0, 255).astype("uint8"), alpha))
    image = Image.fromarray(rgba)
    if tilt:
        image = image.rotate(tilt, Image.Resampling.BICUBIC, expand=True)
    size = tuple(round(n * scale) for n in image.size)
    image = image.resize(size, Image.Resampling.LANCZOS)
    r, g, b, a = np.asarray(image).astype("uint16").transpose(2, 0, 1)
    rgb = (r >> 3) << 11 | (g >> 2) << 5 | b >> 3
    entry = len(PACKED), *image.size
    PACKED.extend(np.dstack((rgb & 255, rgb >> 8, a)).astype("uint8").tobytes())
    return entry


def cards(box, scale, tilt, erase=None, detach_tape=False):
    rgb = np.asarray(REFERENCE.crop(box), dtype="int16")
    if detach_tape:
        # The mock's diagonal tape crosses the Settings paper. Remove its
        # baked pigment before extracting the paper; the two layers can
        # then be shown independently as focus moves onto this card.
        r, g, b = rgb.transpose(2, 0, 1)
        y, x = np.mgrid[:r.shape[0], :r.shape[1]]
        warm = (x >= 63) & (y < 15) & (r > g + 9) & (r > b + 35) & (g > 112)
        taped = np.asarray(Image.fromarray(warm.astype("uint8") * 255).filter(ImageFilter.MaxFilter(3))) > 0
        covered = taped & (y >= 4) & (x <= 94)
        repair_ink(rgb, covered, ~taped & (x > 15) & (rgb.min(2) > 200))
        rgb[taped & ~covered] = 0
    shape = silhouette(rgb)
    red, green, blue = rgb.transpose(2, 0, 1)
    teal = shape & (green > red + 22) & (blue > red + 14)
    tape = shape & (red > blue + 43) & (red > green + 15)
    y, x = np.mgrid[:shape.shape[0], :shape.shape[1]]
    interior = (x > 0.15 * shape.shape[1]) & (x < 0.88 * shape.shape[1]) & (y > 0.17 * shape.shape[0])
    if erase is None:
        # Use the actual blue paper, including its irregular cream perimeter.
        clean = rgb.copy()
        inset = shape & ((teal | (rgb.max(2) < 145)) & interior)
        ink = (green < 167) & inset
        repair_ink(clean, ink, teal & ~ink)
        flat = clean.copy()
        blue_paper = shape & (clean[:, :, 1] > clean[:, :, 0] + 19)
        shade = (clean[:, :, 1] - 191).clip(-14, 14)
        flat[blue_paper] = np.dstack((247 + shade, 239 + shade, 224 + shade))[blue_paper]
        # Reconstruct behind the focus tape so it can move independently.
        shape &= ~(tape & (y < 15) & (x > 18) & (x < shape.shape[1] - 12) & (y < 4))
        clean[tape] = (245, 232, 207)
        flat[tape] = (245, 232, 207)
        focused = clean
    else:
        flat = rgb.copy()
        # Erase the complete demo glyphs, including light halos and shadows.
        # Sample the untouched warm paper on the same scanline.
        x0, y0, x1, y1 = erase
        patch = (x >= x0 - box[0]) & (x < x1 - box[0]) & (y >= y0 - box[1]) & (y < y1 - box[1])
        inside = np.asarray(Image.fromarray(shape.astype("uint8") * 255).filter(ImageFilter.MinFilter(3))) > 0
        repair_ink(flat, patch & inside, shape & ~patch & (rgb.min(2) > 194))
        # An inset follows each card's own cut edge. Keep the original warm
        # perimeter instead of drawing a rounded box over it.
        inset = np.asarray(Image.fromarray(shape.astype("uint8") * 255).filter(ImageFilter.MinFilter(13))) > 0
        focused = np.where(inset[:, :, None], flat + [-120, -51, -32], flat)
    alpha = shape.astype("uint8") * 255
    return bake(flat, alpha, scale, tilt), bake(focused, alpha, scale, tilt)


def tape(box, scale):
    rgb = np.asarray(REFERENCE.crop(box), dtype="int16")
    r, g, b = rgb.transpose(2, 0, 1)
    mask = (r > b + 43) & (r > g + 13) & (g > 121)
    return bake(rgb, mask.astype("uint8") * 255, scale)


tiles = [
    cards((212, 106, 327, 189), .62, 0),
    cards((341, 118, 438, 187), .68, -2, (359, 125, 424, 178)),
    cards((454, 115, 561, 187), .65, 1, (469, 120, 551, 179)),
    cards((575, 112, 680, 187), .67, 2, (597, 118, 661, 179), detach_tape=True),
]
focus = tape((237, 97, 307, 123), .61)
side = tape((623, 86, 690, 128), .62)
(OUT / "collage-cards.bin").write_bytes(PACKED)
(OUT / "collage-cards.rs").write_text(
    "// Generated by collage-cards.py.\n"
    f"const FOCUS_TAPE: Glyph = {focus};\nconst SIDE_TAPE: Glyph = {side};\n"
    "const TILES: &[[Glyph; 2]] = &[\n"
    + "".join(f"    [{flat}, {selected}],\n" for flat, selected in tiles) + "];\n"
)
