#!/usr/bin/env python3
"""Exercise the live pixel renderer at its 320×170 LCD resolution."""
from pathlib import Path
from ast import literal_eval
import re
import struct
import subprocess
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "prototype/rust-home"))
from verify import Pty, memory_argv, png_rgb, collage_selection, verify_home_menu, sample

ASSETS = Path(__file__).resolve().parents[1] / "prototype/rust-home/assets"
SLOTS = [(15, 74, 97), (90, 73, 108), (164, 73, 101), (237, 75, 107)]
TOP, BOTTOM = 94, 167
NOTE_H = 59
NOTES = literal_eval(re.search(r"const NOTES: [^=]*= (\[.*?\]);",
                              (ASSETS / "collage-notes.rs").read_text(), re.S)[1])
PAPER = (ASSETS / "collage-notes.bin").read_bytes()
LABELS = ("Apps", "Term", "System", "Settings")


def data_table(file, name):
    return literal_eval(re.search(rf"const {name}: [^=]*= &(\[.*?\]);",
                                  (ASSETS / file).read_text(), re.S)[1])


def check_labels(screen):
    face = data_table("collage-type.rs", "CARD_LABELS")
    mask = (ASSETS / "collage-type.bin").read_bytes()
    for name, (left, width, top), (offset, cx, cy, slope) in zip(LABELS, SLOTS, NOTES):
        letters = [face[ord(ch) - 32] for ch in name]
        advance = sum(glyph[1] for glyph in letters)
        assert advance <= 53, name
        center = left + cx
        x = center - (advance + 1) // 2
        for start, w, h in letters:
            for row in range(h):
                for col in range(w):
                    if mask[start + row * w + col] < 225:
                        continue
                    xx = x + col
                    shift = (xx - center) * slope
                    dy = (abs(shift) + 32) // 64 * (-1 if shift < 0 else 1)
                    yy = cy + row + dy
                    assert max(sample(screen, xx, top + yy)) < 72, (name, xx, yy)
                    for margin in (-3, 3):
                        lx = xx - left + margin
                        assert 0 <= lx < width and 0 <= yy < NOTE_H
                        assert PAPER[offset + 2*(yy*width + lx)] >= 192, (name, yy, col, margin)
            x += w


def sprite_spec(file, name):
    return literal_eval(re.search(rf"const {name}: Glyph = (.*?);",
                                  (ASSETS / file).read_text())[1])


def check_art(screen):
    art = (ASSETS / "collage-sprites.bin").read_bytes()
    paper, width, height = sprite_spec("collage-assets.rs", "TITLE")
    tape, tw, th = sprite_spec("collage-assets.rs", "TAPE")

    def paper_alpha(x, y):
        x, y = x - 80, y - 27
        if 0 <= x < width and 0 <= y < height:
            return art[paper + 3 * (y * width + x) + 2]
        return 0

    contact = overhang = 0
    for ty in range(th):
        for tx in range(tw):
            start = tape + 3 * (ty * tw + tx)
            lo, hi, alpha = art[start:start + 3]
            if alpha != 255:
                continue
            x, y = 138 + tx, 25 + ty
            rgb = hi << 8 | lo
            r, g, b = rgb >> 11, rgb >> 5 & 63, rgb & 31
            assert sample(screen, x, y) == bytes((r << 3 | r >> 2, g << 2 | g >> 4, b << 3 | b >> 2))
            contact += paper_alpha(x, y) >= 220
            overhang += paper_alpha(x, y) <= 32
    assert tw >= 3 * th and contact >= 40 and overhang >= 30, (tw, th, contact, overhang)

    # Texture spans the note surface rather than drawing a bright band
    # across the top. Tabs/cutouts stay within their own damage bounds.
    bg = sample(screen, 0, 169)
    for (left, slot_width, top), (at, cx, cy, slope) in zip(SLOTS, NOTES):
        assert all(sample(screen, x, top - 1) == bg for x in range(left, left + slot_width))
        assert slope
        shade = [sample(screen, x, y) for x in range(left + cx - 15, left + cx + 15)
                 for y in range(top + cy - 20, top + cy - 16)]
        assert len(set(shade)) >= 3, "paper lost its texture"
    # The two former accent areas may contain paper shading, but no yellow marks.
    for x in (*range(114, 131), *range(194, 211)):
        for y in range(57, 86):
            r, g, b = sample(screen, x, y)
            assert not (r > 185 and g > 108 and r - b > 86), (x, y, r, g, b)
    assert sum(max(sample(screen, x, y)) < 145 for x in range(145, 185)
               for y in range(80, 87)) >= 25, "the black underline is missing"
    # Both pen flicks at either end cross the stroke and sit on the paper.
    for x, y in ((35, 62), (138, 49), (42, 56), (45, 67), (51, 55), (53, 66),
                 (129, 46), (125, 57), (138, 45), (135, 55)):
        assert paper_alpha(80 + x, 27 + y) >= 230
        assert max(sample(screen, 80 + x, 27 + y)) < 76, (x, y)
    for x in (45, 51):
        assert paper_alpha(80 + x, 27 + 71) >= 230
        assert min(sample(screen, 80 + x, 27 + 71)) > 160


binary = str(Path(sys.argv[1]).resolve())
with tempfile.TemporaryDirectory() as d:
    work = Path(d)
    verify_home_menu(binary, work)
    snapshots = {}
    for palette in ("dark", "light"):
        for selected, name in enumerate(LABELS):
            config = work / "label-check.ini"
            config.write_text(f"[display]\nhome_theme={palette}\n[navigation]\ndefault_item={name.lower()}\n")
            snapshot = work / "labels.png"
            subprocess.run([binary, "--demo", "home", "--config", config, "--snapshot", snapshot], check=True)
            screen = png_rgb(snapshot)
            snapshots[palette, selected] = screen
            assert collage_selection(screen) == [i == selected for i in range(4)]
            check_labels(screen)
            check_art(screen)
            if palette == "dark" and selected == 3:
                default_settings = screen
    config.write_text("[labels]\nsettings=WWWWWWWWWWWWWW\n[navigation]\ndefault_item=settings\n")
    subprocess.run([binary, "--demo", "home", "--config", config, "--snapshot", snapshot], check=True)
    custom = png_rgb(snapshot)
    assert collage_selection(custom) == [False, False, False, True]
    assert custom != default_settings
    left, width, _ = SLOTS[-1]
    for y in range(170):
        row = y * 320 * 3
        if TOP <= y < BOTTOM:
            assert custom[row:row + 3 * left] == default_settings[row:row + 3 * left]
            end = row + 3 * (left + width)
            assert custom[end:row + 960] == default_settings[end:row + 960]
        else:
            assert custom[row:row + 960] == default_settings[row:row + 960]
    image = work / "live-home.png"
    buttons = [
        (b"c", 1), (b"c", 2), (b"c", 3), (b"z", 2), (b"z", 1), (b"z", 0),
        (b"\x1b[D", 3), (b"\x1b[C", 0), (b"x", 1), (b"f", 0),
    ]
    def frame(ui):
        data = b""
        while len(data) < 8:
            data += ui.receive()
        return struct.unpack("<Q", data)[0], png_rgb(image)
    for palette in ("dark", "light"):
        config.write_text(f"[display]\nhome_theme={palette}\n")
        with Pty(memory_argv(binary, True, ["--demo", "home", "--config", str(config)]), work, pixels=True,
                 env_extra={"CZ_TEST_MEMORY_IMAGE": str(image)}) as ui:
            copied, home = frame(ui)
            assert copied == 108800
            assert home == snapshots[palette, 0]
            slots = [(left, width) for left, width, _ in SLOTS]
            area = [2 * width * NOTE_H for _, width, _ in SLOTS]
            prior_focus = 0
            prior_frame = home
            for button, focus in buttons:
                ui.send(button)
                copied, screen = frame(ui)
                expected = area[prior_focus] + area[focus]
                assert copied == expected, (button, copied, expected)
                assert home[:TOP*960] == screen[:TOP*960], "focus must leave the title and status intact"
                for slot, (left, width) in enumerate(slots):
                    if slot not in (prior_focus, focus):
                        for y in range(TOP, BOTTOM):
                            start = (y * 320 + left) * 3
                            end = start + width * 3
                            assert prior_frame[start:end] == screen[start:end], (button, slot)
                prior_focus, prior_frame = focus, screen
                assert screen == snapshots[palette, focus], (palette, button)
                assert collage_selection(screen) == [i==focus for i in range(4)]
            ui.send(b"?")
            assert ui.drain() == b"", "no-op input must produce no damage"
            ui.send(b"\r")
            _, apps = frame(ui)
            assert apps[:121*960] != home[:121*960]
            ui.send(b"b")
            _, restored = frame(ui)
            assert restored == home
print("Title tape, underline, sticky-note label margins, both palettes, status, directional movement, damage and app return passed")
