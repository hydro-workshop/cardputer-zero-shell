#!/usr/bin/env python3
"""Render the fixed demo fixtures as a 2x terminal-cell illustration."""
from html import escape
from pathlib import Path
import runpy
import subprocess
import time

ROOT = Path(__file__).resolve().parents[1]
ui_module = runpy.run_path(str(ROOT / "bin/cardputer-zero-ui"))
screens = ("home", "lock", "settings", "apps")
palette = {"base": "#a5f68a", "selected": "#b4ff92", "black": "#060a06"}
parts = ['<svg xmlns="http://www.w3.org/2000/svg" width="1328" height="720">',
         '<rect width="100%" height="100%" fill="#182019"/>']
for index, name in enumerate(screens):
    view = ui_module["Interface"](ui_module["read_config"](ROOT / "config.example.ini", True),
                                  True, [])
    view.screen = name
    view.status = ui_module["collect_status"](True)
    canvas = view.render(64, 21, time.gmtime(ui_module["SAMPLE_TIME"]))
    left = 16 + index % 2 * 656
    top = 16 + index // 2 * 352
    parts.append(f'<rect x="{left}" y="{top}" width="640" height="336" fill="{palette["black"]}"/>')
    for row, (chars, styles) in enumerate(canvas.rows):
        for column, (char, selected) in enumerate(zip(chars, styles)):
            x = left + column * 10
            y = top + row * 16
            if selected:
                parts.append(f'<rect x="{x}" y="{y}" width="10" height="16" fill="{palette["selected"]}"/>')
            if char != " ":
                color = palette["black"] if selected else palette["base"]
                parts.append(f'<text x="{x + 1}" y="{y + 13}" font-family="Noto Sans Mono" '
                             f'font-size="14" fill="{color}">{escape(char)}</text>')
parts.append("</svg>")
subprocess.run(["magick", "svg:-", "-strip", str(ROOT / "extras/preview.png")],
               input="\n".join(parts), text=True, check=True)
