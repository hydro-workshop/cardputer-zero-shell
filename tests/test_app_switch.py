"""Exercise app switching through the Shell's ANSI and pixel entry points."""
import json
import os
from pathlib import Path
import sys
import tempfile
import time
import zlib

ROOT = Path(__file__).resolve().parents[1]
RUST = ROOT / "prototype/rust-home"
sys.path.insert(0, str(RUST))
from test_pty import Screen
from verify import Pty, bitmap_matches, memory_argv, png_rgb

BIN = Path(sys.argv[1]).resolve()
FONT = json.loads((RUST / "assets/bitmap.json").read_text())["font"]
SWITCH = b"\x00"

def ansi_test(work):
    work.mkdir()
    (work / "sample.txt").write_text("Preview persists across switches\n")
    screen = Screen(64, 21)
    with Pty([str(BIN), "--demo", "home", "--renderer", "ansi"], work) as ui:
        def expect(text, *, selected=False):
            end = time.monotonic() + 4
            while not (screen.selected(text) if selected else text in screen.text()):
                try:
                    screen.feed(ui.receive(max(.01, end - time.monotonic())))
                except TimeoutError as err:
                    raise AssertionError(f"Waiting for {text!r}:\n{screen.text()}") from err
        expect("System")
        ui.send(b"R")
        expect("No apps running")
        ui.send(b"\x1b")
        expect("System")
        ui.send(b"x\r")
        expect("Ctrl-]")
        ui.send(b"state=retained; echo $$ > term.pid; sleep 0.8; printf '%s\\n' BG_SURVIVED\r")
        ui.send(SWITCH + b"ignored-control-tail\r")
        expect("System")
        ui.send(SWITCH * 3)
        ui.send(b"f\r\r")
        expect("sample.txt")
        ui.send(b"\r")
        expect("Preview persists across switches")
        ui.send(SWITCH)
        expect("System")
        ui.send(b"R")
        expect("> Running apps")
        expect("Files", selected=True)
        expect("Term")
        ui.send(b"x\r")
        expect("BG_SURVIVED")
        assert "ignored-control-tail" not in screen.text()
        ui.send(b"printf '%s:%s\\n' ACTIVE \"$state\"; echo $$ > resumed.pid\r")
        expect("ACTIVE:retained")
        assert (work / "term.pid").read_text() == (work / "resumed.pid").read_text()
        ui.send(b"\x1e")
        expect("Tab then Enter")
        ui.send(SWITCH)
        screen.feed(ui.drain(quiet=.13))
        assert "Tab then Enter" in screen.text() and "Running apps" not in screen.text()
        ui.send(b"\t\r")
        expect("Ctrl-]")
        ui.send(SWITCH)
        expect("System")
        ui.send(b"R")
        expect("Term", selected=True)
        ui.send(b"f\r")
        expect("Preview persists across switches")
        ui.send(SWITCH)
        expect("System")
        ui.send(b"x\r")
        expect("ACTIVE:retained")
        ui.send(b"while [ ! -e term-go ]; do sleep .04; done; exit\r")
        ui.send(SWITCH)
        expect("System")
        ui.send(b"R")
        expect("Term", selected=True)
        (work / "term-go").touch()
        expect("Files", selected=True)
        assert "Term" not in screen.text()
        ui.send(b"\r")
        expect("Preview persists across switches")
        ui.send(b"\x1b")
        expect("sample.txt")
        ui.send(b"b")
        expect("No apps running")

def pixel_test(work):
    work.mkdir()
    png = work / "screen.png"
    with Pty(memory_argv(BIN, True, ["--demo", "home"]), work, pixels=True,
             env_extra={"CZ_TEST_MEMORY_IMAGE": str(png)}) as ui:
        def expect(text, x, y, scale):
            end = time.monotonic() + 4
            while True:
                ui.receive(max(.01, end - time.monotonic()))
                try:
                    if bitmap_matches(png_rgb(png), text, x, y, FONT, scale):
                        return
                except (OSError, ValueError, AssertionError, zlib.error):
                    pass  # The next frame may already be being written.
        ui.receive()
        ui.send(b"R")
        expect("Running apps", 3, 3, 2)
        assert bitmap_matches(png_rgb(png), "No apps running", (320 - (15 * 12 - 2)) // 2, 73, FONT, 2)
        ui.send(b"\x1bx\r")
        expect("Term", 3, 3, 2)
        ui.send(b"while [ ! -e output-go ]; do sleep .04; done; printf '%s' BACKGROUND\r")
        ui.send(SWITCH)
        ui.receive()
        ui.send(b"R")
        expect("Running apps", 3, 3, 2)
        ui.drain()
        (work / "output-go").touch()
        assert not ui.drain(quiet=.25), "hidden PTY output drew a visible frame"
        ui.send(b"\r")
        expect("Term", 3, 3, 2)
        ui.send(b"\x04")
        expect("Running apps", 3, 3, 2)

with tempfile.TemporaryDirectory() as tmp:
    ansi_test(Path(tmp) / "ansi")
    pixel_test(Path(tmp) / "pixel")
    print("Term session, hidden output, Files preview, lock, and Running apps passed")
