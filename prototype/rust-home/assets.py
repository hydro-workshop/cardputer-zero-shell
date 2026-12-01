"""Reuse the baseline's glyphs, icons, and palette at build time."""
from pathlib import Path
import sys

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
    print("const PALETTE: [[u8; 3]; 8] = " + repr([list(row) for row in PALETTE.values()]) + ";", file=out)
