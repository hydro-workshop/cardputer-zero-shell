"""Compile the maintained Cardputer bitmap assets into raster span tables."""
import json
from pathlib import Path
import sys


def spans(row):
    start = 0
    while start < len(row):
        if row[start] == "0":
            start += 1
            continue
        end = start + 1
        while end < len(row) and row[end] == "1":
            end += 1
        yield start, end - start
        start = end


def glyph(columns, height=7):
    bits = bytes.fromhex(columns)
    return [[x, y, length] for y in range(height)
            for x, length in spans("".join("1" if column & (1 << y) else "0" for column in bits))]


def icon(rows):
    return [[x, y, length] for y, row in enumerate(rows) for x, length in spans(row)]


data = json.loads(Path(__file__).with_name("assets").joinpath("bitmap.json").read_text(encoding="ascii"))
font = data["font"]
icons = data["icons"]
with open(sys.argv[1], "w", encoding="ascii") as out:
    def rows(name, values):
        print(f"const {name}: &[&[[u16; 3]]] = &[", file=out)
        for row in values:
            print("    &" + repr(row) + ",", file=out)
        print("];", file=out)

    rows("GLYPHS", [glyph(font.get(chr(b).upper(), font["?"])) for b in range(32, 127)])
    rows("TERMINAL_LOWERCASE", [glyph(data["terminal_lowercase"][letter], 8)
                                for letter in "abcdefghijklmnopqrstuvwxyz"])
    rows("ICONS", [icon(rows) for rows in (data["home_apps_icon"], *icons[1:])])
    print(f"const TERMINAL_ICON: &[[u16; 3]] = &{icon(icons[0])};", file=out)
    print("pub const DIGITS: [[&str; 5]; 11] = [", file=out)
    for digit in "0123456789:":
        print("    " + json.dumps(data["digits"][digit]) + ",", file=out)
    print("];", file=out)
    print(f'const PALETTE: [[u8; 3]; 8] = {data["palette"]};', file=out)
