"""Exercise Evdev hold timing and the supported Shell app exit paths."""
from pathlib import Path
import runpy
import sys
import tempfile
import time
import struct
import zlib

ROOT = Path(__file__).resolve().parents[1]
RUST = ROOT / "prototype/rust-home"
sys.path.insert(0, str(RUST))
from test_pty import Screen
from test_tab_popup import put
from verify import Pty, memory_argv, png_rgb, popup_matches, sample

TITLE = "Hold Esc to exit"
THREE = 3_000_000_000

FIXTURE = r"""#!/usr/bin/python3 -I
from pathlib import Path
import socket
app = Path(__file__).name.removeprefix("cardputer-zero-")
link = socket.socket(fileno=0)
link.sendall(f"CZAPP 1 {app} 1.0-alpha".encode())
listing = {
    'files': b'D 0 1\nFixture folder\n \n1fTest.txt\n',
    'store': b'L 0 1\nFixture catalogue\n1Test',
    'terminal': b'T -1 -1 0\nFixture terminal',
}[app]
for p in iter(lambda: link.recv(256), b""):
    if p.startswith(b"V "):
        link.sendall(listing)
    elif app == "files":
        link.sendall(b"P\nTest.txt\n \nPreview line\n" if p == b"K e" else listing)
    elif app == "store":
        if p == b"K e":
            link.sendall(b"A 0\nTest\nVersion\n \nDetail line\n \n \n \n \n \n ")
        else:
            link.sendall(listing)
    elif p.startswith(b"I"):
        Path("terminal-input").write_bytes(p[1:])
"""


def helper_test():
    keys = runpy.run_path(str(ROOT / "integration/cardputer-console-keys"))
    for kind, code in keys["HOLD_KEYS"].items():
        hold = keys["KeyHold"](code)
        pack = keys["EVENT"].pack
        press, release, repeat = (pack(0, 0, 1, code, n) for n in (1, 0, 2))
        hold.process(press, 100)
        hold.process(repeat, 200)
        assert hold.fire(99 + THREE) is None
        assert hold.fire(100 + THREE) == 100
        hold.process(repeat, THREE + 200)
        assert hold.fire(2 * THREE + 200) is None
        hold.process(release, 2 * THREE + 201)
        hold.process(press, 2 * THREE + 300)
        hold.process(release, 2 * THREE + 400)
        assert hold.fire(3 * THREE + 400) is None
        hold.process(press, 3 * THREE + 500)
        hold.process(pack(0, 0, 0, 3, 0), 3 * THREE + 600)
        hold.process(press, 3 * THREE + 700)
        assert hold.fire(4 * THREE + 700) is None
        hold.process(pack(0, 0, 0, 0, 0), 4 * THREE + 800)
        hold.process(press, 4 * THREE + 900)
        assert hold.fire(5 * THREE + 900) == 4 * THREE + 900


def test(binary, work, pixel, kind, layout="collage"):
    work.mkdir()
    cfg, png, gesture, apps = (work / name for name in ("config.ini", "frame.png", "gestures", "apps"))
    cfg.write_text(f"[display]\nlayout={layout}\ntimeout_seconds=0\n[status]\nvisible=off\n[navigation]\nstart_screen=apps\n")
    apps.mkdir()
    for app in ("files", "store", "terminal"):
        dst = apps / ("cardputer-zero-" + app)
        dst.write_text(FIXTURE)
        dst.chmod(0o755)
    gesture.mkdir()
    put(gesture, "esc-progress", "0\n")
    args = ["--config", str(cfg)]
    argv = memory_argv(binary, True, args) if pixel else [str(binary), *args, "--renderer", "ansi"]
    ansi = Screen(64, 21)
    with Pty(argv, work, pixels=pixel, managed=True, env_extra={
        "CZ_TEST_GESTURE": str(gesture), "CZ_TEST_MEMORY_IMAGE": str(png), "CZ_TEST_APPS_DIR": str(apps),
    }) as ui:
        def feed(data):
            if not pixel:
                ansi.feed(data)

        def popup():
            if pixel:
                # A later countdown frame can be rewritten between notification
                # and read. Wait for a complete PNG, not a false "popup gone".
                for attempt in range(30):
                    try:
                        frame = png_rgb(png)
                        break
                    except (AssertionError, OSError, struct.error, zlib.error):
                        if attempt == 29:
                            raise
                        time.sleep(.01)
                if layout == "retro":
                    top = sample(frame, 78, 65)
                    return (top == sample(frame, 241, 65) == sample(frame, 78, 104)
                            and top != sample(frame, 79, 66))
                return popup_matches(frame, TITLE)
            return TITLE in ansi.text()

        def await_state(check):
            until = time.monotonic() + 3
            while not check():
                feed(ui.receive(max(.02, until - time.monotonic())))

        feed(ui.receive())
        home = png_rgb(png) if pixel else None
        # When the grid selection changes, the final comparison must use the
        # same selected row as after exit.
        selection = {"files": b"", "terminal": b"c", "store": b"cc"}[kind]
        if selection:
            ui.send(selection)
            feed(ui.receive())
            home = png_rgb(png) if pixel else None
        ui.send(b"\r")
        if pixel:
            feed(ui.receive())
        else:
            await_state(lambda: "Hold Esc Exit" in ansi.text())
        # A lone escape is still handled inside an app, not as a shell exit.
        if kind in ("files", "store") and not pixel:
            listing = "Fixture folder" if kind == "files" else "Fixture catalogue"
            detail = "Preview line" if kind == "files" else "Detail line"
            await_state(lambda: listing in ansi.text())
            ui.send(b"\r")
            await_state(lambda: detail in ansi.text())
            ui.send(b"\x1b")
            await_state(lambda: listing in ansi.text())
        else:
            ui.send(b"\x1b")
        time.sleep(.18)
        feed(ui.drain())
        assert not popup()
        if pixel:
            assert png_rgb(png) != home
        else:
            assert "Hold Esc Exit" in ansi.text()
        if kind == "terminal":
            record = work / "terminal-input"
            until = time.monotonic() + 3
            while (not record.exists() or record.stat().st_size == 0) and time.monotonic() < until:
                time.sleep(.01)
            assert record.read_bytes() == b"\x1b"
        # A hold released before 300 ms leaves no popup behind.
        start = time.monotonic_ns()
        put(gesture, "esc-progress", f"{start} {start + THREE}\n")
        time.sleep(.11)
        feed(ui.drain())
        assert not popup()
        put(gesture, "esc-progress", "0\n")
        time.sleep(.26)
        feed(ui.drain())
        assert not popup()
        # A visible countdown disappears on early release and stays in-app.
        start = time.monotonic_ns()
        put(gesture, "esc-progress", f"{start} {start + THREE}\n")
        await_state(popup)
        assert time.monotonic_ns() >= start + 300_000_000
        put(gesture, "esc-progress", "0\n")
        await_state(lambda: not popup())
        # Full 3 seconds, then only the real completion marker closes the app.
        start = time.monotonic_ns()
        put(gesture, "esc-progress", f"{start} {start + THREE}\n")
        await_state(popup)
        time.sleep(max(0, (start + THREE - time.monotonic_ns()) / 1_000_000_000))
        feed(ui.drain(.075))
        assert not popup()
        assert png_rgb(png) != home if pixel else "Hold Esc Exit" in ansi.text()
        put(gesture, "esc-progress", "0\n")
        put(gesture, "esc-hold", f"{start} {time.monotonic_ns()}\n")
        if pixel:
            await_state(lambda: png_rgb(png)[22*960:] == home[22*960:])
        else:
            await_state(lambda: "[GRID]" in ansi.text())
        assert not popup()


if __name__ == "__main__":
    helper_test()
    with tempfile.TemporaryDirectory(prefix="cz-esc-") as d:
        for pixel, app in ((False, "files"), (False, "store"), (False, "terminal"), (True, "files")):
            test(Path(sys.argv[1]).resolve(), Path(d) / f"{pixel}-{app}", pixel, app)
        test(Path(sys.argv[1]).resolve(), Path(d) / "retro-files", True, "files", "retro")
    print("Physical Esc timing, cancellation and app exit passed through the Shell")

