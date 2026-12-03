"""Play synthetic trusted marker events through both Shell renderers."""
from pathlib import Path
import json
import os
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parents[1]
RUST = ROOT / "prototype/rust-home"
sys.path.insert(0, str(RUST))
from verify import Pty, bitmap_matches, memory_argv, png_rgb, sample

FONT = json.loads((RUST / "assets/bitmap.json").read_text())["font"]
TITLE = "Hold Tab to lock"

def put(directory, name, payload, mode=0o600):
    tmp = directory / ".incoming"
    tmp.write_text(payload)
    tmp.chmod(mode)
    tmp.replace(directory / name)

def test(binary, destination, pixel):
    marker = destination / "gestures"
    marker.mkdir()
    image = destination / "current.png"
    cfg = destination / "settings.ini"
    cfg.write_text("[display]\ntimeout_seconds=0\n[status]\nvisible=no\n[navigation]\nstart_screen=settings\n")
    args = ["--config", str(cfg)]
    argv = memory_argv(binary, True, args) if pixel else [str(binary), *args, "--renderer", "ansi"]
    with Pty(argv, destination, pixels=pixel, managed=True, env_extra={
        "CZ_TEST_GESTURE": str(marker), "CZ_TEST_MEMORY_IMAGE": str(image),
    }) as p:
        if pixel:
            p.receive()
            before = png_rgb(image)
        else:
            p.until(b"Settings")
        start = time.monotonic_ns()
        end = start + 3_000_000_000
        put(marker, "tab-progress", f"{start} {end}\n", 0o666)
        time.sleep(.09)
        assert not p.drain()
        start = time.monotonic_ns()
        end = start + 3_000_000_000
        put(marker, "tab-progress", f"{start} {end}\n")
        time.sleep(.15)
        assert not p.drain(), "popup appeared before the 300 ms threshold"
        if pixel:
            p.receive()
            assert time.monotonic_ns() >= start + 300_000_000
            shown = png_rgb(image)
            assert bitmap_matches(shown, TITLE, (320 - (len(TITLE) * 6 - 1)) // 2, 75, FONT)
            assert sample(shown, 16, 34) == sample(before, 16, 34)
            tick = time.monotonic() + .55
            while time.monotonic() < tick:
                p.receive(max(.1, tick - time.monotonic() + .15))
            moved = png_rgb(image)
            assert sample(shown, 200, 91) != sample(moved, 200, 91)
        else:
            p.until(TITLE.encode())
            assert time.monotonic_ns() >= start + 300_000_000
            p.drain()
            diff = p.receive(.4)
            assert b"#" in diff
        put(marker, "tab-progress", "0\n")
        if pixel:
            cancel_deadline = time.monotonic() + 1
            while png_rgb(image) != before:
                p.receive(max(.01, cancel_deadline - time.monotonic()))
        else:
            p.receive()
            p.drain()
            assert p.process.poll() is None
        now = time.monotonic_ns()
        put(marker, "tab-progress", f"{now} {now + 3_000_000_000}\n")
        time.sleep(.15)
        put(marker, "tab-progress", "0\n")
        time.sleep(.45)
        assert not p.drain(), "short hold left a delayed popup behind"
        now = time.monotonic_ns()
        put(marker, "tab-progress", f"{now} {now + 3_000_000_000}\n")
        if pixel:
            p.receive()
        else:
            p.until(TITLE.encode())
        put(marker, "tab-hold", f"{time.monotonic_ns()}\n")
        if pixel:
            p.receive()
            locked = png_rgb(image)
            assert not bitmap_matches(locked, TITLE, (320 - (len(TITLE) * 6 - 1)) // 2, 75, FONT)
        else:
            p.until(b"[ LOCKED ]")

if __name__ == "__main__":
    fixture = Path(sys.argv[1]).resolve()
    with tempfile.TemporaryDirectory(prefix="cz-hold-ui-") as work:
        for pixel in (False, True):
            dest = Path(work) / str(pixel)
            dest.mkdir()
            test(fixture, dest, pixel)
    print("The live Tab popup moves, cancels, and defers to the real lock event in both renderers")
