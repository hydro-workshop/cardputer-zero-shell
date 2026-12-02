#!/usr/bin/env python3
"""Exercise the live pixel renderer at its 320×170 LCD resolution."""
from pathlib import Path
import struct
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "prototype/rust-home"))
from verify import Pty, memory_argv, png_rgb, sample, verify_home_menu

binary = str(Path(sys.argv[1]).resolve())
with tempfile.TemporaryDirectory() as d:
    work = Path(d)
    verify_home_menu(binary, work)
    image = work / "live-home.png"
    buttons = {
        b"c": 1, b"z": 0, b"\x1b[D": 3, b"\x1b[C": 0,
        b"x": 1, b"f": 0,
    }
    def frame(ui):
        data = b""
        while len(data) < 8:
            data += ui.receive()
        return struct.unpack("<Q", data)[0], png_rgb(image)
    with Pty(memory_argv(binary, True, ["--demo", "home"]), work, pixels=True,
             env_extra={"CZ_TEST_MEMORY_IMAGE": str(image)}) as ui:
        copied, home = frame(ui)
        assert copied == 108800
        for button, focus in buttons.items():
            ui.send(button)
            copied, screen = frame(ui)
            assert copied == 20160, (button, copied)
            assert all(home[y*960:y*960+194*3] == screen[y*960:y*960+194*3] for y in range(170))
            background = sample(screen, 300, 10+((focus+1)%4)*40)
            assert [sample(screen, 300, 10+i*40) != background for i in range(4)] == [i==focus for i in range(4)]
        ui.send(b"\r")
        _, apps = frame(ui)
        assert apps[:121*960] != home[:121*960]
        ui.send(b"b")
        _, restored = frame(ui)
        assert restored == home
print("Fieldnotes dark/light layout, status visibility, directional movement, damage and app return passed")
