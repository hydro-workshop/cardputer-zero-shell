"""Reuse the baseline's glyphs, icons, and palette at build time."""
from pathlib import Path
import sys
import runpy

sys.path.insert(0, str(Path(sys.argv[1]) / "libexec/cardputer-zero-ui"))
from cz_pixel import GLYPHS, HOME_APPS_ICON, ICONS, PALETTE, spans

with open(sys.argv[2], "w", encoding="ascii") as out:
    def rows(name, values):
        print(f"const {name}: &[&[[u16; 3]]] = &[", file=out)
        for row in values:
            print("    &" + repr([list(span) for span in row]) + ",", file=out)
        print("];", file=out)

    rows("GLYPHS", [GLYPHS.get(chr(b).upper(), GLYPHS["?"]) for b in range(32, 127)])
    rows("ICONS", [[(x, y, length) for y, row in enumerate(icon) for x, length in spans(row)]
                   for icon in (HOME_APPS_ICON, *ICONS[1:])])
    print("const TERMINAL_ICON: &[[u16; 3]] = &" + repr([
        [x, y, length] for y, row in enumerate(ICONS[0]) for x, length in spans(row)
    ]) + ";", file=out)
    digits = runpy.run_path(str(Path(sys.argv[1]) / "bin/cardputer-zero-ui"))["DIGITS"]
    print("pub const DIGITS: [[&str; 5]; 11] = [", file=out)
    for digit in "0123456789:":
        import json
        print("    " + json.dumps(digits[digit]) + ",", file=out)
    print("];", file=out)
    print("const PALETTE: [[u8; 3]; 8] = " + repr([list(row) for row in PALETTE.values()]) + ";", file=out)

with open(sys.argv[3], "w", encoding="ascii") as out:
    print("const FOLD: &[(char, &str)] = &[", file=out)
    for n in range(0x110000):
        char = chr(n)
        folded = char.casefold()
        if folded != char:
            chars = "".join(f"\\u{{{ord(part):x}}}" for part in folded)
            print(f"    ('\\u{{{n:x}}}', \"{chars}\"),", file=out)
    print("];", file=out)
