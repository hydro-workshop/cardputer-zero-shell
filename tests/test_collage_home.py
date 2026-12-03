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
SLOTS = [(15, 74, 108), (90, 73, 114), (164, 73, 112), (237, 75, 109)]
TOP, BOTTOM = 94, 167
LABEL_TOP = 28
LABELS = ("Apps", "Term", "System", "Settings")


def data_table(file, name):
    return literal_eval(re.search(rf"const {name}: [^=]*= &(\[.*?\]);",
                                  (ASSETS / file).read_text(), re.S)[1])


def check_labels(screen):
    face = data_table("collage-type.rs", "CARD_LABELS")
    mask = (ASSETS / "collage-type.bin").read_bytes()
    for slot, (name, (left, width, top)) in enumerate(zip(LABELS, SLOTS)):
        letters = [face[ord(ch) - 32] for ch in name]
        advance = sum(glyph[1] for glyph in letters)
        assert advance <= 65 - 12, name
        paper_x = left + (width - 65) // 2
        x = paper_x + 33 - (advance + 1) // 2
        y = top + LABEL_TOP
        for start, w, h in letters:
            for row in range(h):
                for col in range(w):
                    if mask[start + row * w + col] < 225:
                        continue
                    assert max(sample(screen, x + col, y + row)) < 72, (name, x, row, col)
                    for margin in (-5, 5):
                        px = x + col - paper_x + margin
                        assert 1 <= px < 64, (name, row, col, margin)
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

    # Above every square note should be bare backdrop, not a tape sprite.
    bg = sample(screen, 0, 169)
    for left, width, top in SLOTS:
        assert all(sample(screen, x, top - 1) == bg for x in range(left, left + width))
    # The two former accent areas may contain paper shading, but no yellow marks.
    for x in (*range(114, 131), *range(194, 211)):
        for y in range(57, 86):
            r, g, b = sample(screen, x, y)
            assert not (r > 185 and g > 108 and r - b > 86), (x, y, r, g, b)
    assert sum(max(sample(screen, x, y)) < 145 for x in range(145, 185)
               for y in range(80, 87)) >= 25, "the graphite underline is missing"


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
            area = [2 * width * 51 for _, width, _ in SLOTS]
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
