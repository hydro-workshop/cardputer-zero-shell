"""Native 320x170 pixel coverage for both layouts and both palettes."""
import json
import os
from pathlib import Path
import sys
import subprocess
import tempfile
import time
import zlib

RUST = Path(__file__).resolve().parents[1] / "prototype/rust-home"
sys.path.insert(0, str(RUST))
from verify import Pty, bitmap_matches, memory_argv, png_rgb, sample, verify_layouts

BITMAP = json.loads((RUST / "assets/bitmap.json").read_text())
FONT = BITMAP["font"]


def palette_ok(frame, light):
    return (sum(sample(frame, 0, 0)) > 595) == light


def retro_title(frame, title):
    return bitmap_matches(frame, title, 3, 3, FONT, 2)


def static(binary, work):
    pages = ("home", "apps", "files", "system", "settings", "wifi", "timezone", "updates", "lock")
    env = dict(os.environ, HOME=str(work), XDG_CONFIG_HOME=str(work), XDG_STATE_HOME=str(work))
    for page in pages:
        for mode in ("grid", "list") if page == "apps" else ("grid",):
            seen = {}
            for theme in ("retro", "collage"):
                for palette in ("dark", "light"):
                    ini = work / "theme.ini"
                    ini.write_text(f"[display]\nlayout={theme}\nhome_theme={palette}\n[navigation]\napps_view={mode}\n")
                    img = work / f"{page}-{mode}-{theme}-{palette}.png"
                    subprocess.run([binary, "--config", ini, "--demo", page, "--snapshot", img],
                                   env=env, check=True)
                    frame = seen[theme, palette] = png_rgb(img)
                    assert palette_ok(frame, palette == "light"), img.name
                    colours = set(zip(frame[::3], frame[1::3], frame[2::3]))
                    if theme == "retro":
                        assert 3 <= len(colours) <= 6, (img.name, colours)
                        if page != "home":
                            assert retro_title(frame, {"wifi":"Wi-Fi", "lock":"Locked"}.get(page, page))
                    else:
                        assert len(colours) > 15, img.name
            assert len(set(seen.values())) == 4, page


def live(binary, work, theme, palette, apps):
    work.mkdir()
    img = work / "frame.png"
    label = work / "demo.ini"
    label.write_text(f"[display]\nlayout={theme}\nhome_theme={palette}\nlock_timeout_seconds=0\n")
    (work / "case.txt").write_text("Read me: aBc XYZ\n" * 20)
    env = {"CZ_TEST_MEMORY_IMAGE": str(img), "CZ_TEST_APPS_DIR": str(apps)}
    with Pty(memory_argv(binary, True, ["--demo", "apps", "--config", str(label)]), work,
             pixels=True, env_extra=env) as ui:
        def expect(check=lambda frame: True, keys=None):
            if keys is not None:
                ui.send(keys)
            limit = time.monotonic() + 4
            while time.monotonic() < limit:
                ui.receive(max(.01, limit - time.monotonic()))
                try:
                    frame = png_rgb(img)
                    if check(frame):
                        assert palette_ok(frame, palette == "light")
                        return frame
                except (OSError, ValueError, zlib.error):
                    pass
            raise AssertionError("Expected screen did not arrive")

        def either(title, x, y):
            from verify import paper_matches
            return lambda frame: retro_title(frame, title) if theme == "retro" else paper_matches(frame, title, x, y)

        def has_mono(frame, text, x, y):
            from verify import reader_letters
            if theme == "collage":
                if palette == "dark" and x == 3:
                    # Terminal uses light ink on a dark canvas.
                    return bitmap_mono(frame, text, x, y)
                return reader_letters(frame, text, x, y, BITMAP)
            return bitmap_mono(frame, text, x, y)

        expect()
        expect(either("Files", 33, 30), b"\r")
        # The real Files pane preserves case, and returns from Reader to the
        # same directory selection when Esc is tapped.
        row_y = 36 if theme == "retro" else 66
        row_x = 3 if theme == "retro" else 17
        expect(lambda f: has_mono(f, "Read me: aBc XYZ", row_x, row_y), b"\r")
        expect(either("Files", 33, 30), b"\x1b")
        expect(keys=b"b")
        expect(either("Term", 12, 8), b"c\r")
        ui.send(b"stty -echo; clear; printf 'aBcDef'; sleep 2\r")
        expect(lambda f: has_mono(f, "aBcDef", 3, 25))
        expect(keys=b"\x1b\t")  # Alt+Tab goes to Home without discarding the running app.
        expect(either("System", 33, 27), b"cc\r")


def bitmap_mono(frame, text, x, y):
    bg = sample(frame, x + 5, y)
    for ch in text:
        lower = 'a' <= ch <= 'z'
        bits = bytes.fromhex((BITMAP["terminal_lowercase"] if lower else FONT)[ch if lower else ch.upper()])
        for col, mask in enumerate(bits):
            for row in range(7):
                if (sample(frame, x+col, y+row) != bg) != bool(mask & (1 << row)):
                    return False
        x += 6
    return True


if __name__ == "__main__":
    binary, fixture, stock = (Path(p).resolve() for p in sys.argv[1:])
    with tempfile.TemporaryDirectory(prefix="cz-layout-surfaces-") as scratch:
        root = Path(scratch)
        static(binary, root)
        verify_layouts(fixture, root / "round-trip")
        for layout in ("retro", "collage"):
            for palette in ("dark", "light"):
                live(fixture, root / f"{layout}-{palette}", layout, palette, stock)
    print("Both palettes and layouts verified across native screens, live stock panes, and in-place switching")
