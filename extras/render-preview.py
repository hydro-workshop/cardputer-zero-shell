#!/usr/bin/env python3
"""Render the fixed demo fixtures as a 2x terminal-cell illustration."""
from html import escape
from pathlib import Path
import runpy
import subprocess
import time

ROOT = Path(__file__).resolve().parents[1]
ui_module = runpy.run_path(str(ROOT / "bin/cardputer-zero-ui"))
screens = (("home", 63, 20), ("lock", 64, 21), ("settings", 63, 20), ("apps", 64, 21))
palette = {"base": "#aaff89", "selected": "#91e768", "secondary": "#639857", "black": "#060a06"}
parts = ['<svg xmlns="http://www.w3.org/2000/svg" width="1328" height="720">',
         '<rect width="100%" height="100%" fill="#182019"/>']
for index, (name, cols, lines) in enumerate(screens):
    view = ui_module["Interface"](ui_module["read_config"](ROOT / "config.example.ini", True),
                                  True, [], managed=name == "settings")
    view.screen = name
    view.status = ui_module["collect_status"](True)
    if name == "settings":
        view.setting = 4
    canvas = view.render(cols, lines, time.gmtime(ui_module["SAMPLE_TIME"]))
    left = 16 + index % 2 * 656
    top = 16 + index // 2 * 352
    parts.append(f'<rect x="{left}" y="{top}" width="{cols * 10}" height="{lines * 16}" fill="{palette["black"]}"/>')
    for row, (chars, styles) in enumerate(canvas.rows):
        for column, (char, style) in enumerate(zip(chars, styles)):
            selected = style == ui_module["INVERSE"]
            x = left + column * 10
            y = top + row * 16
            if selected:
                parts.append(f'<rect x="{x}" y="{y}" width="10" height="16" fill="{palette["selected"]}"/>')
            if char != " ":
                color = palette["black"] if selected else palette["secondary" if style == ui_module["SECONDARY"] else "base"]
                parts.append(f'<text x="{x + 1}" y="{y + 13}" font-family="Noto Sans Mono" '
                             f'font-size="14" fill="{color}">{escape(char)}</text>')
parts.append("</svg>")
subprocess.run(["magick", "svg:-", "-strip", str(ROOT / "extras/preview.png")],
               input="\n".join(parts), text=True, check=True)
