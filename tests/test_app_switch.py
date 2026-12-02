"""Exercise Alt+Tab with real stock app sessions and both Shell renderers."""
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
NEXT = b"\x1b\t"

def ansi_test(work):
    work.mkdir()
    (work / "sample.txt").write_text("Preview persists across switches\n")
    screen = Screen(64, 21)
    with Pty([str(BIN), "--demo", "home", "--renderer", "ansi"], work) as ui:
        def expect(text):
            end = time.monotonic() + 4
            while text not in screen.text():
                try:
                    screen.feed(ui.receive(max(.01, end - time.monotonic())))
                except TimeoutError as err:
                    raise AssertionError(f"Waiting for {text!r}:\n{screen.text()}") from err

        expect("System")
        ui.send(NEXT)
        assert b"Running apps" not in ui.drain(quiet=.09)
        ui.send(b"x\r")
        expect("Ctrl-]")
        (work / "keys.py").write_text(
            "import os, termios, tty\n"
            "from pathlib import Path\n"
            "original = termios.tcgetattr(0)\n"
            "tty.setraw(0)\n"
            "try:\n"
            "    os.write(1, b'RAW_KEY_READY\\r\\n')\n"
            "    data = bytearray()\n"
            "    while len(data) < 3: data.extend(os.read(0, 3-len(data)))\n"
            "    Path('keys.result').write_bytes(data)\n"
            "finally: termios.tcsetattr(0, termios.TCSANOW, original)\n"
        )
        ui.send(b"python3 keys.py\r")
        expect("RAW_KEY_READY")
        ui.send(b"\t\x00\x1b")  # Usual Tab and Ctrl+Space plus standalone Esc.
        until = time.monotonic() + 3
        while not (work / "keys.result").exists() and time.monotonic() < until:
            time.sleep(.01)
        assert (work / "keys.result").read_bytes() == b"\t\x00\x1b"
        (work / "keys.py").unlink()
        (work / "keys.result").unlink()
        ui.send(b"state=retained; echo $$ > term.pid; sleep 0.6; printf '%s\\n' BG_SURVIVED\r")
        ui.send(b"\x1b")
        time.sleep(.008)  # Linux's terminal may split the chord across reads.
        ui.send(b"\t")
        expect("System")
        ui.send(b"f\r\r")
        expect("sample.txt")
        ui.send(b"\r")
        expect("Preview persists across switches")
        ui.send(NEXT)
        expect("BG_SURVIVED")
        ui.send(b"printf '%s:%s\\n' ACTIVE \"$state\"; echo $$ > resumed.pid\r")
        expect("ACTIVE:retained")
        assert (work / "term.pid").read_text() == (work / "resumed.pid").read_text()
        ui.send(b"\x1e")
        expect("Tab then Enter")
        ui.send(NEXT)
        ui.send(b"\r")
        screen.feed(ui.drain(quiet=.13))
        assert "Tab then Enter" in screen.text(), "Alt+Tab armed or bypassed lock"
        ui.send(b"\t\r")
        expect("Ctrl-]")
        ui.send(NEXT)
        expect("System")
        ui.send(NEXT)
        expect("Preview persists across switches")
        ui.send(NEXT)
        expect("ACTIVE:retained")
        ui.send(b"while [ ! -e term-go ]; do sleep .04; done; exit\r")
        ui.send(NEXT)
        expect("System")
        (work / "term-go").touch()
        time.sleep(.3)
        ui.send(NEXT * 2)
        screen.feed(ui.drain(quiet=.12))
        assert "System" in screen.text(), "Term did not leave the cycle"
        ui.send(NEXT)
        expect("Preview persists across switches")
        ui.send(b"\x1b")
        expect("sample.txt")
        ui.send(b"b")
        expect("[GRID]")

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
        ui.send(b"x\r")
        expect("Term", 3, 3, 2)
        ui.send(b"while [ ! -e output-go ]; do sleep .04; done; printf '%s' BACKGROUND\r")
        ui.send(NEXT)
        ui.receive()
        ui.drain()
        (work / "output-go").touch()
        assert not ui.drain(quiet=.25), "hidden PTY output drew a visible frame"
        ui.send(NEXT)
        expect("Term", 3, 3, 2)

with tempfile.TemporaryDirectory() as tmp:
    ansi_test(Path(tmp) / "ansi")
    pixel_test(Path(tmp) / "pixel")
    print("Alt+Tab focus, split input, lock, Term passthrough and Files resume passed")
