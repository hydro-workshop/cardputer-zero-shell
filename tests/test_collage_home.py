#!/usr/bin/env python3
"""Exercise the live pixel renderer at its 320×170 LCD resolution."""
from pathlib import Path
import struct
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "prototype/rust-home"))
from verify import Pty, memory_argv, png_rgb, collage_selection, verify_home_menu

binary = str(Path(sys.argv[1]).resolve())
with tempfile.TemporaryDirectory() as d:
    work = Path(d)
    verify_home_menu(binary, work)
    image = work / "live-home.png"
    buttons = [
        (b"c", 1), (b"c", 2), (b"c", 3), (b"z", 2), (b"z", 1), (b"z", 0),
        (b"\x1b[D", 3), (b"\x1b[C", 0), (b"x", 1), (b"f", 0),
    ]
    def frame(ui):
        data = b""
        while len(data) < 8:
            data += ui.receive()
        return struct.unpack("<Q", data)[0], png_rgb(image)
    with Pty(memory_argv(binary, True, ["--demo", "home"]), work, pixels=True,
             env_extra={"CZ_TEST_MEMORY_IMAGE": str(image)}) as ui:
        copied, home = frame(ui)
        assert copied == 108800
        slots = [(20, 75), (96, 66), (163, 70), (234, 69)]
        prior_focus = 0
        prior_frame = home
        for button, focus in buttons:
            ui.send(button)
            copied, screen = frame(ui)
            expected = 2 * (167 - 98) * (slots[prior_focus][1] + slots[focus][1])
            assert copied == expected, (button, copied, expected)
            assert home[:98*960] == screen[:98*960], "focus must leave the title and status intact"
            for slot, (left, width) in enumerate(slots):
                if slot not in (prior_focus, focus):
                    for y in range(98, 167):
                        start = (y * 320 + left) * 3
                        end = start + width * 3
                        assert prior_frame[start:end] == screen[start:end], (button, slot)
            prior_focus, prior_frame = focus, screen
            assert collage_selection(screen) == [i==focus for i in range(4)]
        ui.send(b"?")
        assert ui.drain() == b"", "no-op input must produce no damage"
        ui.send(b"\r")
        _, apps = frame(ui)
        assert apps[:121*960] != home[:121*960]
        ui.send(b"b")
        _, restored = frame(ui)
        assert restored == home
print("Collage dark/light layout, status visibility, directional movement, damage and app return passed")
