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


def check_labels(screen, selected):
    face = data_table("collage-type.rs", "CARD_LABELS")
    mask = (ASSETS / "collage-type.bin").read_bytes()
    cutouts = data_table("collage-cards.rs", "TILES")
    paper = (ASSETS / "collage-cards.bin").read_bytes()
    for slot, (name, (left, width, top)) in enumerate(zip(LABELS, SLOTS)):
        letters = [face[ord(ch) - 32] for ch in name]
        advance = sum(glyph[1] for glyph in letters)
        offset, cutout_width, _ = cutouts[slot][slot == selected]
        assert advance <= cutout_width - 18, name
        x = left + width // 2 + (2 if slot == 3 else 0) - (advance + 1) // 2
        y = top + LABEL_TOP
        paper_x = left + (width - cutout_width) // 2
        for start, w, h in letters:
            for row in range(h):
                for col in range(w):
                    if mask[start + row * w + col] < 225:
                        continue
                    assert max(sample(screen, x + col, y + row)) < 72, (name, x, row, col)
                    for margin in (-5, 5):
                        px = x + col - paper_x + margin
                        assert 0 <= px < cutout_width, name
                        alpha = paper[offset + 3 * ((LABEL_TOP + row) * cutout_width + px) + 2]
                        assert alpha >= 192, (name, row, col, margin)
            x += w


def sprite_spec(file, name):
    return literal_eval(re.search(rf"const {name}: Glyph = (.*?);",
                                  (ASSETS / file).read_text())[1])


def check_tapes(screen, focus):
    cards = (ASSETS / "collage-cards.bin").read_bytes()
    art = (ASSETS / "collage-sprites.bin").read_bytes()
    cutouts = data_table("collage-cards.rs", "TILES")
    strip = sprite_spec("collage-cards.rs", "FOCUS_TAPE")
    side = sprite_spec("collage-cards.rs", "SIDE_TAPE")

    def crosses_edge(sticker, paper, at_paper, tape, at_tape, corner=False):
        offset, width, height = paper
        tape_offset, tape_width, tape_height = tape
        def paper_alpha(x, y):
            x, y = x - at_paper[0], y - at_paper[1]
            if 0 <= x < width and 0 <= y < height:
                return sticker[offset + 3 * (y * width + x) + 2]
            return 0

        visible = set()
        on_paper = on_background = 0
        for y in range(tape_height):
            for x in range(tape_width):
                start = tape_offset + 3 * (y * tape_width + x)
                lo, hi, alpha = sticker[start:start + 3]
                if alpha != 255:
                    continue
                xx, yy = at_tape[0] + x, at_tape[1] + y
                value = hi << 8 | lo
                r, g, b = value >> 11, value >> 5 & 63, value & 31
                expected = (r << 3 | r >> 2, g << 2 | g >> 4, b << 3 | b >> 2)
                if sample(screen, xx, yy) != bytes(expected):
                    continue
                visible.add((xx, yy))
                a = paper_alpha(xx, yy)
                on_paper += a >= 220
                on_background += a <= 32
        assert on_paper >= 40 and on_background >= 40, (on_paper, on_background, at_tape)
        if corner:
            for dx, dy in ((-3, 0), (0, -3)):
                samples = sum(paper_alpha(x, y) >= 220 and (x + dx, y + dy) in visible
                              and paper_alpha(x + dx, y + dy) <= 40 for x, y in visible)
                assert samples >= 4, ("title tape must cross each adjoining edge", dx, dy, samples)

    crosses_edge(art, sprite_spec("collage-assets.rs", "TITLE"), (80, 27),
                 sprite_spec("collage-assets.rs", "TAPE"), (69, 24), corner=True)
    for i in sorted({0, 3, focus}):
        left, width, top = SLOTS[i]
        cut = cutouts[i][i == focus]
        at_paper = (left + (width - cut[1]) // 2, top)
        if i == 3 and i != focus:
            crosses_edge(cards, cut, at_paper, side, (left + width - side[1] - 2, top - 12))
        else:
            crosses_edge(cards, cut, at_paper, strip, (left + (width - strip[1]) // 2, top - 5))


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
            check_labels(screen, selected)
            check_tapes(screen, selected)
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
            tiles = data_table("collage-cards.rs", "TILES")
            area = [2 * width * (tiles[i][0][2] + (12 if i == 3 else 5) + (palette == "light"))
                    for i, (_, width, _) in enumerate(SLOTS)]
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
print("Collage tape contact, label margins, both palettes, status, directional movement, damage and app return passed")
