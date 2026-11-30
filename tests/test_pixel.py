#!/usr/bin/env python3
"""Pixel and VT tests. All framebuffer writes target ordinary disposable files."""
from contextlib import contextmanager
import errno
import fcntl
import mmap
import os
from pathlib import Path
import pty
import re
import runpy
import select
import signal
import struct
import subprocess
import sys
import tempfile
import termios
import time
from types import SimpleNamespace
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]
ENTRY = ROOT / "bin/cardputer-zero-ui"
ui = runpy.run_path(str(ENTRY))
pixel = ui["load_pixel"]("cz_pixel")
fbdev = ui["load_pixel"]("cz_fbdev")
panel = ui["load_pixel"]("cz_panel")
NOW = time.gmtime(ui["SAMPLE_TIME"])


def view(**values):
    cfg = {**ui["DEFAULT_CONFIG"], **values}
    interface = ui["Interface"](cfg, True, [])
    interface.status = ui["collect_status"](True)
    return interface


def rasterize(native):
    renderer = pixel.Renderer(native=native)
    interface = view()
    frame = renderer.draw(interface, NOW)
    assert frame == [(0, 0, 320, 170)]
    assert len(renderer.surface.data) == 108800
    frames = [bytes(renderer.surface.data)]
    assert renderer.draw(interface, NOW) == []
    interface.move("down", 64)
    frame = renderer.draw(interface, NOW)
    assert frame == [(2, 3, 190, 32), (2, 40, 190, 32)]
    assert bytes(renderer.surface.data) != frames[0]
    frames.append(bytes(renderer.surface.data))
    interface.status = ("10%", *interface.status[1:])
    assert renderer.draw(interface, NOW) == [(205, 3, 113, 45)]
    frames.append(bytes(renderer.surface.data))
    later = time.gmtime(ui["SAMPLE_TIME"] + 60)
    assert renderer.draw(interface, later) == [(205, 103, 113, 45)]
    assert renderer.draw(interface, later) == []
    interface.config["clock"] = "12h"
    assert interface.home_time(later) == ("02:16 AM", "21 Jan 2025")
    assert renderer.draw(interface, later) == [(205, 103, 113, 45)]
    frames.append(bytes(renderer.surface.data))
    interface.screen = "apps"
    assert renderer.draw(interface, NOW) == [(0, 0, 320, 170)]
    interface.move("view", 64)
    assert renderer.draw(interface, NOW) == [(0, 0, 320, 170)]
    for screen in ("system", "settings", "lock"):
        interface.screen = screen
        assert renderer.draw(interface, NOW) == [(0, 0, 320, 170)]
        assert renderer.draw(interface, NOW) == []
        frames.append(bytes(renderer.surface.data))
    interface.move("tab", 64)
    assert renderer.draw(interface, NOW) == [(2, 152, 316, 16)]
    frames.append(bytes(renderer.surface.data))
    assert renderer.blank() == [(0, 0, 320, 170)]
    assert not any(renderer.surface.data)
    assert renderer.blank() == []
    return frames


def test_pixel_theme():
    r = pixel.Renderer()
    interface = view(fg="red")
    interface.screen, interface.setting = "settings", 4
    r.draw(interface, NOW)
    original = bytes(r.surface.data)
    interface.move("right", 64)
    assert interface.theme == "Amber"
    assert r.draw(interface, NOW) == [(0, 0, 320, 170)]
    assert bytes(r.surface.data) != original
    assert r.draw(interface, NOW) == []
    interface.move("left", 64)
    r.draw(interface, NOW)
    assert interface.config["fg"] == "red" and bytes(r.surface.data) == original
    assert pixel.Surface.text_width("IIII", 1) == pixel.Surface.text_width("WWWW", 1) == 23


def test_raster():
    assert rasterize(True) == rasterize(False)
    renderer = pixel.Renderer()
    renderer.draw(view(), NOW)
    cells = memoryview(renderer.surface.data).cast("H")
    icon = tuple(
        tuple(cells[y * 320 + x] for x in (12, 20, 22))
        for y in (10, 18, 20)
    )
    ink, fill = renderer.bg, renderer.accent
    assert icon == ((ink, fill, ink), (fill, fill, fill), (ink, fill, ink))
    surf = pixel.Surface()
    surf.clip = (-100, -100, 1000, 1000)
    surf.rect(-2, -2, 3, 3, 0xf800)
    surf.rect(319, 169, 3, 3, 0x07e0)
    surf.finish()
    pixels = memoryview(surf.data).cast("H")
    assert pixels[0] == 0xf800 and pixels[-1] == 0x07e0
    assert sum(bool(value) for value in pixels) == 2
    assert all(char.upper() in pixel.GLYPHS for char in map(chr, range(32, 127)))


def test_home_network():
    renderer = pixel.Renderer()
    interface = view()
    renderer.draw(interface, NOW)
    interface.status = ("78% +", *interface.status[1:])
    assert renderer.draw(interface, NOW) == []
    ansi = "\n".join("".join(chars) for chars, _ in interface.render(63, 20, NOW).rows)
    assert "78%" in ansi and "78% +" not in ansi
    assert ui["wireless_levels"]("header\nheader\nwlan0: 0000 50. -54. -90.\nwlan1: 0000 40. 65. 0.\n") == {
        "wlan0": "-54 dBm", "wlan1": ""}
    bad_name = ui["safe_network_name"](b"Long\x1b[1m network\xff fixture")
    assert bad_name == "Long?[1m network? fixture"
    interface.status = ("78%", "Connected", "2h 14m", bad_name, "-54 dBm")
    assert interface.home_wifi(13) == ("Long?[1m n...", "-54 dBm")
    assert renderer.draw(interface, NOW) == [(205, 58, 113, 44)]
    interface.status = ("78%", "Connected", "2h 14m", "", "")
    assert interface.home_wifi(19) == ("Connected", "")
    assert renderer.draw(interface, NOW) == [(205, 58, 113, 44)]
    interface.status = ("--", "Offline", "2h 14m", bad_name, "-54 dBm")
    assert interface.home_wifi(19) == ("Offline", "")
    for width, height in ((40, 14), (63, 20), (64, 21)):
        ansi = "\n".join("".join(chars) for chars, _ in interface.render(width, height, NOW).rows)
        assert "Offline" in ansi and "-54 dBm" not in ansi and "Long?" not in ansi
    assert renderer.draw(interface, NOW) == [(205, 3, 113, 45), (205, 58, 113, 44)]
    interface.status = ("--", "--", "2h 14m", "", "")
    assert interface.home_wifi(19) == ("--", "")
    assert renderer.draw(interface, NOW) == [(205, 58, 113, 44)]


def test_files_pixel(folder):
    home = folder / "files-home"
    home.mkdir()
    data = home / "a.txt"
    data.write_bytes(b"A" * 16383 + b"\xc3\xa9" + b"ending")
    (home / "name\x1b[2J").write_text("safe")
    with patch.dict(os.environ, {"HOME": str(home)}):
        interface = view()
        interface.open_files("apps")
        files = interface.files
        renderer = pixel.Renderer()
        try:
            assert renderer.draw(interface, NOW) == [(0, 0, 320, 170)]
            assert renderer.draw(interface, NOW) == []
            assert any("name?[2J" in row for row, _ in files.body(52, 11))
            interface.move("enter", 64)
            assert files.status() == "Showing first 16 KiB"
            assert files.preview[1] == ("A" * 16383,)
            assert renderer.draw(interface, NOW)
            assert renderer.draw(interface, NOW) == []
            interface.move("left", 64)
            # A stale regular-file listing must still reject a replacement FIFO.
            data.unlink()
            os.mkfifo(data)
            interface.move("enter", 64)
            assert files.status() == "Unsupported file type"
            interface.move("left", 64)
            data.unlink()
            interface.move("enter", 64)
            assert files.status() == "Cannot read file"
            interface.move("left", 64)
            interface.move("back", 64)
            assert interface.screen == "apps" and files.fd is None
        finally:
            interface.close_files()

    preview = folder / "files.png"
    env = dict(os.environ, HOME=str(home), XDG_CONFIG_HOME=str(folder))
    subprocess.run([ENTRY, "--demo", "files", "--snapshot", preview], env=env, check=True)
    assert struct.unpack(">II", preview.read_bytes()[16:24]) == (320, 170)

    with patch.dict(os.environ, {"HOME": str(home)}):
        with PixelSession(folder) as session:
            session.expect(b"home:108800\r\n")
            session.send(b"\r")
            session.expect(b"apps:108800\r\n")
            session.send(b"\r")
            session.expect(b"files:108800\r\n")
            session.send(b"c")
            session.expect(b"files:")
            session.send(b"z")
            session.expect(b"files:")
            session.send(b"\x1b")
            session.expect(b"apps:108800\r\n")
            session.proc.terminate()
            session.expect(b"restored")
            session.restored()


def test_snapshot(folder):
    png = folder / "home.png"
    env = dict(os.environ, XDG_CONFIG_HOME=str(folder))
    command = [ENTRY, "--demo", "home", "--snapshot", png]
    subprocess.run(command, check=True, env=env)
    data = png.read_bytes()
    assert data[:8] == b"\x89PNG\r\n\x1a\n"
    assert struct.unpack(">II", data[16:24]) == (320, 170)
    subprocess.run(command, check=True, env=env)
    assert png.read_bytes() == data
    invalid = subprocess.run([ENTRY, "--snapshot", png], env=env, capture_output=True)
    assert invalid.returncode == 2 and b"--snapshot requires --demo" in invalid.stderr
    symlink = folder / "linked.png"
    symlink.symlink_to(png)
    invalid = subprocess.run([ENTRY, "--demo", "home", "--snapshot", symlink],
                             env=env, capture_output=True)
    assert invalid.returncode == 1 and b"regular file" in invalid.stderr
    assert png.read_bytes() == data


def modes(bpp=16, padding=0, offset=0, swapped=False):
    fixed, var = fbdev.Fixed(), fbdev.Variable()
    fixed.visual = 2
    fixed.line_length = (320 + offset) * (bpp // 8) + padding
    fixed.smem_len = fixed.line_length * (170 + offset)
    var.xres, var.yres = 320, 170
    var.xres_virtual, var.yres_virtual = 320 + offset, 170 + offset
    var.xoffset = var.yoffset = offset
    var.bits_per_pixel = bpp
    if bpp == 16:
        var.red = fbdev.Bitfield(0 if swapped else 11, 5, 0)
        var.green = fbdev.Bitfield(5, 6, 0)
        var.blue = fbdev.Bitfield(11 if swapped else 0, 5, 0)
    else:
        var.red, var.green = fbdev.Bitfield(16, 8, 0), fbdev.Bitfield(8, 8, 0)
        var.blue, var.transp = fbdev.Bitfield(0, 8, 0), fbdev.Bitfield(24, 8, 0)
    return fixed, var


def rejects(call, detail):
    try:
        call()
    except OSError as exc:
        assert detail in str(exc), exc
    else:
        raise AssertionError(f"Accepted unsafe {detail}")


def test_formats(folder):
    assert struct.calcsize("@16sLIIIIHHHILIIHHH") <= fbdev.c.sizeof(fbdev.Fixed)
    assert fbdev.c.sizeof(fbdev.Variable) == 160
    for bpp, swapped, expected in ((16, False, b"\x00\xf8"), (16, True, b"\x1f\x00"),
                                   (32, False, b"\x00\x00\xff\xff")):
        fixed, var = modes(bpp, padding=8, offset=2, swapped=swapped)
        mode = fbdev.Mode(fixed, var)
        path = folder / "scanout"
        path.write_bytes(b"\xa5" * fixed.smem_len)
        fd = os.open(path, os.O_RDWR)
        mapping = mmap.mmap(fd, mode.end)
        framebuffer = fbdev.Framebuffer(fd, mode, mapping)
        try:
            surface = pixel.Surface()
            surface.rect(8, 12, 2, 1, 0xf800)
            surface.finish()
            pos = mode.start + 12 * mode.stride + 8 * mode.bytes
            assert framebuffer.present(surface, [(8, 12, 2, 1)]) == 2 * mode.bytes
            assert mapping[pos - 1:pos + 2 * mode.bytes + 1] == b"\xa5" + expected * 2 + b"\xa5"
            assert len(mapping) <= fixed.smem_len
        finally:
            framebuffer.close()

    fixed, var = modes()
    var.xres = 321
    rejects(lambda: fbdev.Mode(fixed, var), "320x170")
    fixed, var = modes()
    fixed.line_length -= 2
    rejects(lambda: fbdev.Mode(fixed, var), "stride")
    fixed, var = modes()
    fixed.smem_len = 4096
    rejects(lambda: fbdev.Mode(fixed, var), "memory")
    fixed, var = modes(32)
    var.green.offset = var.red.offset
    rejects(lambda: fbdev.Mode(fixed, var), "32-bit color")
    fixed, var = modes()
    var.red.msb_right = 1
    rejects(lambda: fbdev.Mode(fixed, var), "reversed")
    fixed, var = modes()
    fixed.visual = 3
    rejects(lambda: fbdev.Mode(fixed, var), "truecolor")


class FakeKernel:
    def __init__(self, tracked=1):
        self.active = tracked
        self.kd = fbdev.KD_TEXT
        self.vt = (fbdev.VT_AUTO, 0, 0, 0, 0)
        self.calls = []
        self.pending = False
        self.denied = None
        self.fixed, self.var = modes()

    def __call__(self, fd, request, arg):
        payload = bytes(arg) if isinstance(arg, (bytes, bytearray)) else arg
        self.calls.append((request, payload))
        if self.denied == (request, payload):
            raise PermissionError(errno.EPERM, "fixture ioctl denied")
        if request == fbdev.VT_GETSTATE:
            arg[:] = struct.pack("=HHH", self.active, 0, 3)
        elif request == fbdev.VT_GETMODE:
            arg[:] = struct.pack("=BBhhh", *self.vt)
        elif request == fbdev.KDGETMODE:
            arg[:] = struct.pack("=i", self.kd)
        elif request == fbdev.VT_SETMODE:
            self.vt = struct.unpack("=BBhhh", arg)
        elif request == fbdev.KDSETMODE:
            self.kd = arg
        elif request == fbdev.VT_RELDISP:
            if arg == 1 and not self.pending:
                raise OSError(errno.EINVAL, "fixture no release pending")
            self.pending = False
            self.active = 2 if arg == 1 else 1
        elif request == fbdev.FBIOGET_CON2FBMAP:
            arg[:] = struct.pack("=II", 1, 4)
        elif request == fbdev.FBIOGET_FSCREENINFO:
            arg[:] = bytes(self.fixed)
        elif request == fbdev.FBIOGET_VSCREENINFO:
            arg[:] = bytes(self.var)
        else:
            raise AssertionError((fd, request, arg))


def make_sysfs(folder):
    graphics = folder / "graphics"
    devices = folder / "sys-devices"
    graphics.mkdir()
    for number, compatible in (
        (0, b"vendor,hdmi-output\0"),
        (1, b"sitronix,st7789v\0"),
        (2, b"panel-mipi-dbi-m5stack\0"),
        (4, b"cardputerzero,st7789v_lcd\0panel-mipi-dbi-m5stack\0"),
    ):
        node = devices / f"controller{number}/spi0.0"
        (node / "of_node").mkdir(parents=True)
        (node / "of_node/compatible").write_bytes(compatible)
        drm = node / f"drm/card{number}"
        drm.mkdir(parents=True)
        entry = graphics / f"fb{number}"
        entry.mkdir()
        (entry / "device").symlink_to(drm)
        (entry / "dev").write_text(f"29:{number}\n")
    return graphics, devices


def test_access_rule(folder):
    graphics, devices = make_sysfs(folder)
    rule = ROOT / "extras/udev/72-cardputer-zero-lcd.rules"
    subprocess.run(["/usr/bin/udevadm", "verify", str(rule)], check=True)
    assert panel.find_panel(graphics, devices)[1:] == (4, os.makedev(29, 4))
    good = ("fb4", "29", "4")
    rejected = (
        ("fb0", "29", "0"), ("fb1", "29", "1"), ("fb2", "29", "2"),
        ("event4", "13", "4"), ("card4", "226", "4"),
        ("fb4", "226", "4"), ("fb4", "29", "0"), ("fb04", "29", "04"),
        ("fb4x", "29", "4x"), ("fb32", "29", "32"), ("fb9", "29", "9"),
    )
    for arguments in (good, *rejected):
        assert panel.matches_event(*arguments, graphics, devices) == (arguments == good)

    # Exercise the rule's actual command with disposable trusted-root fixtures.
    script = folder / "rule-probe.py"
    program = Path(panel.__file__).read_text()
    program = program.replace('Path("/sys/class/graphics")', f"Path({str(graphics)!r})")
    program = program.replace('Path("/sys/devices")', f"Path({str(devices)!r})")
    script.write_text(program, encoding="utf-8")
    command = ["/usr/bin/python3", "-IS", str(script)]
    for arguments in (good, *rejected):
        result = subprocess.run([*command, *arguments], capture_output=True, check=False)
        assert result.returncode == (0 if arguments == good else 1), result
        assert result.stdout == (b"cardputer-v5-lcd\n" if arguments == good else b""), result

    lcd = devices / "controller4/spi0.0/of_node/compatible"
    lcd.write_bytes(b"sitronix,st7789v\0")
    rejects(lambda: panel.find_panel(graphics, devices), "built-in Cardputer V5")
    assert not panel.matches_event(*good, graphics, devices)
    lcd.write_bytes(b"cardputerzero,st7789v_lcd,other\0")
    assert not panel.matches_event(*good, graphics, devices)
    lcd.write_bytes(b"cardputerzero,st7789v_lcd\0panel-mipi-dbi-m5stack\0")
    (graphics / "fb4/dev").write_text("29:5\n")
    assert not panel.matches_event(*good, graphics, devices)
    (graphics / "fb4/dev").write_text("29:4\n")
    outside = folder / "outside"
    (outside / "of_node").mkdir(parents=True)
    (outside / "of_node/compatible").write_bytes(lcd.read_bytes())
    link = graphics / "fb4/device"
    original = link.readlink()
    link.unlink()
    link.symlink_to(outside)
    assert not panel.matches_event(*good, graphics, devices)
    link.unlink()
    link.symlink_to(original)
    other = devices / "controller0/spi0.0/of_node/compatible"
    other.write_bytes(lcd.read_bytes())
    rejects(lambda: panel.find_panel(graphics, devices), "built-in Cardputer V5")
    assert not panel.matches_event(*good, graphics, devices)


def test_drm_rule(folder):
    graphics, devices = make_sysfs(folder)
    drm, module = folder / "drm", folder / "panel_mipi_dbi_m"
    drm.mkdir()
    module.mkdir()
    spi = devices / "controller4/spi0.0"
    paths = dict(drm=drm, devices=devices, spi=spi, module=module)
    for number in (0, 1, 2, 4):
        device = devices / f"controller{number}/spi0.0"
        card = device / f"drm/card{number}"
        (device / "driver").mkdir()
        (device / "driver/module").symlink_to(module)
        (card / "device").symlink_to(device)
        (card / "dev").write_text(f"226:{number}\n")
        (drm / card.name).symlink_to(card)
    card = drm / "card4"
    spi_connector = card / "card4-SPI-1"
    spi_connector.mkdir()
    connector = drm / spi_connector.name
    connector.symlink_to(spi_connector)
    (connector / "status").write_text("connected\n")
    assert panel.find_drm_panel(**paths) == (card, os.makedev(226, 4))
    assert panel.connected_drm_panel(card)
    rule = ROOT / "extras/udev/73-cardputer-zero-drm.rules"
    subprocess.run(["/usr/bin/udevadm", "verify", str(rule)], check=True)
    script = folder / "drm-rule-probe.py"
    program = Path(panel.__file__).read_text()
    for source, target in (("/sys/class/drm", drm), ("/sys/devices", devices),
                           ("/sys/bus/spi/devices/spi0.0", spi),
                           ("/sys/module/panel_mipi_dbi_m", module)):
        program = program.replace(f'Path("{source}")', f"Path({str(target)!r})")
    script.write_text(program, encoding="utf-8")
    command = ["/usr/bin/python3", "-IS", str(script), "drm"]
    good = ("card4", "226", "4")
    rejected = (("card0", "226", "0"), ("card2", "226", "2"), ("card4", "29", "4"),
                ("renderD128", "226", "128"), ("card04", "226", "04"))
    for args in (good, *rejected):
        result = subprocess.run([*command, *args], capture_output=True, check=False)
        assert result.returncode == (0 if args == good else 1), result
        assert result.stdout == (b"cardputer-v5-drm\n" if args == good else b""), result
    hdmi = drm / "card4-HDMI-A-1"
    hdmi.symlink_to(spi_connector)
    assert not panel.connected_drm_panel(card)
    hdmi.unlink()
    (connector / "status").write_text("disconnected\n")
    assert not panel.connected_drm_panel(card)
    (spi / "driver/module").unlink()
    (spi / "driver/module").symlink_to(graphics)
    assert not panel.matches_drm_event(*good, **paths)


def test_vt_and_probe(folder):
    sysfs, sys_devices = make_sysfs(folder)
    devices = folder / "devices"
    devices.mkdir()
    fake = FakeKernel()
    storage = devices / "fb4"
    storage.write_bytes(b"\0" * fake.fixed.smem_len)
    with (patch.object(fbdev, "SYS_GRAPHICS", sysfs),
          patch.object(fbdev, "SYS_DEVICES", sys_devices), patch.object(fbdev, "DEV_DIRECTORY", devices)):
        assert fbdev.panel_device()[1:] == (4, os.makedev(29, 4))
        with patch.object(fbdev, "ioctl", fake), patch.object(fbdev.os, "tcgetpgrp", lambda fd: os.getpgrp()):
            rejects(lambda: fbdev.Display.open(), "character device")
            with patch.object(fbdev, "verify_fd", lambda fd, identity: None):
                fake.active = 2
                rejects(lambda: fbdev.Display.open(), "not the active")
                fake.active = 1
                rejects(lambda: fbdev.surface_mode(0, 0), "not mapped")
                fake.denied = (fbdev.KDSETMODE, fbdev.KD_GRAPHICS)
                rejects(lambda: fbdev.Display.open(), "fixture ioctl denied")
                assert (fake.vt[0], fake.kd) == (fbdev.VT_AUTO, fbdev.KD_TEXT)
                fake.denied = None
                display = fbdev.Display.open()
                try:
                    assert display.active and fake.kd == fbdev.KD_GRAPHICS
                    assert display.draw(view(), NOW) == 108800
                    fake.pending = True
                    display.signal(fbdev.RELEASE)
                    assert (fake.active, fake.kd) == (2, fbdev.KD_TEXT)
                    assert display.draw(view(), NOW) == 0
                    display.signal(fbdev.ACQUIRE)
                    assert display.draw(view(), NOW) == 108800
                    fake.pending = True
                    display.signal(fbdev.RELEASE)
                    fake.var.xres = 319
                    rejects(lambda: display.signal(fbdev.ACQUIRE), "320x170")
                finally:
                    display.close()
                assert (fake.vt[0], fake.kd) == (fbdev.VT_AUTO, fbdev.KD_TEXT)

                fake.var.xres = 320
                display = fbdev.Display.open()
                fake.pending = True
                display.close()
                assert (fake.active, fake.vt[0], fake.kd) == (2, fbdev.VT_AUTO, fbdev.KD_TEXT)
                fake.active = 1
                display = fbdev.Display.open()
                fake.denied = (fbdev.KDSETMODE, fbdev.KD_TEXT)
                rejects(display.close, "could not restore")
                assert (fake.vt[0], fake.kd) == (fbdev.VT_PROCESS, fbdev.KD_GRAPHICS)

def report(text):
    print(text, flush=True)


class TestDisplay(fbdev.Display):
    def draw(self, interface, now):
        copied = super().draw(interface, now)
        if copied:
            report(f"{interface.screen}:{copied}")
        return copied

    def blank(self):
        copied = super().blank()
        if copied:
            report(f"blank:{copied}")
        return copied

    def signal(self, signo):
        if signo == fbdev.RELEASE:
            fbdev.ioctl.pending = True
        super().signal(signo)
        report("acquired" if self.active else "released")

    def close(self):
        super().close()
        report("restored")


def run_fixture(args):
    backend, path, idle, locked, signout = args
    interface = view(timeout=int(idle), lock_timeout=int(locked), signout=int(signout))
    interface = ui["Interface"](interface.config, True, [], managed=True)
    interface.status = ui["collect_status"](True)
    fake = FakeKernel()

    def open_display():
        fd = os.open(path, os.O_RDWR)
        mode = fbdev.surface_mode(fd, 4)
        framebuffer = fbdev.Framebuffer(fd, mode, mmap.mmap(fd, mode.end))
        vt = fbdev.VT(0)
        vt.enter()
        return TestDisplay(vt, framebuffer, 4)

    fbdev.ioctl = fake
    def broken_display():
        display = open_display()
        draw = display.draw

        def fail_on_move(interface, now):
            if interface.home == 1:
                raise OSError("fixture scanout failure")
            return draw(interface, now)

        display.draw = fail_on_move
        return display

    opener = {"pixel": open_display, "pixel-failure": broken_display}.get(backend)
    result = ui["run"](interface, open_display=opener)
    return result


class PixelSession:
    def __init__(self, folder, idle=0, locked=0, signout=0, backend="pixel", columns=63, lines=20):
        path = folder / "scheduler-fb"
        path.write_bytes(b"\0" * 108800)
        self.master, self.slave = pty.openpty()
        fcntl.ioctl(self.slave, termios.TIOCSWINSZ, struct.pack("HHHH", lines, columns, 0, 0))
        self.original = termios.tcgetattr(self.slave)
        self.pending = bytearray()
        env = dict(os.environ, TERM="linux")
        command = [sys.executable, "-S", __file__, "--fixture", backend, str(path),
                   str(idle), str(locked), str(signout)]
        self.proc = subprocess.Popen(command, env=env, stdin=self.slave, stdout=self.slave,
                                     stderr=self.slave, preexec_fn=self.control)

    @staticmethod
    def control():
        os.setsid()
        fcntl.ioctl(0, termios.TIOCSCTTY, 0)

    def __enter__(self):
        return self

    def __exit__(self, *_):
        if self.proc.poll() is None:
            self.proc.terminate()
            try:
                self.proc.wait(timeout=3)
            except subprocess.TimeoutExpired:
                self.proc.kill()
                self.proc.wait()
        os.close(self.master)
        os.close(self.slave)

    def read(self, timeout):
        if select.select([self.master], [], [], timeout)[0]:
            return os.read(self.master, 65536)
        return b""

    def expect(self, token):
        end = time.monotonic() + 3
        while token not in self.pending and time.monotonic() < end:
            self.pending.extend(self.read(max(0, end - time.monotonic())))
        assert token in self.pending, bytes(self.pending)
        seen = self.pending.index(token) + len(token)
        data = bytes(self.pending[:seen])
        del self.pending[:seen]
        return data

    def send(self, keys):
        os.write(self.master, keys)

    def restored(self, status=0):
        assert self.proc.wait(timeout=3) == status
        assert termios.tcgetattr(self.slave) == self.original


def test_scheduler(folder):
    with PixelSession(folder) as p:
        p.expect(b"home:108800\r\n")
        p.send(b"x")
        p.expect(b"home:24320\r\n")
        p.proc.send_signal(fbdev.RELEASE)
        p.expect(b"released\r\n")
        p.send(b"l")
        assert not p.read(0.12)
        p.proc.send_signal(fbdev.ACQUIRE)
        p.expect(b"acquired\r\n")
        p.expect(b"home:108800\r\n")
        p.send(b"l")
        p.expect(b"lock:108800\r\n")
        p.send(b"S\r")
        p.expect(b"lock:17696\r\n")
        p.send(b"\x1b")
        p.expect(b"lock:17696\r\n")
        p.send(b"\r")
        assert not p.read(0.12)
        p.send(b"\t")
        p.expect(b"lock:10112\r\n")
        p.send(b"\r")
        p.expect(b"home:108800\r\n")
        p.send(b"l")
        p.expect(b"lock:108800\r\n")
        p.send(b"S")
        p.expect(b"lock:17696\r\n")
        p.send(b"\r")
        p.expect(b"restored")
        p.restored(75)

    with PixelSession(folder, backend="pixel-failure", columns=64, lines=21) as p:
        p.expect(b"home:108800\r\n")
        p.send(b"x")
        p.expect(b"restored\r\n")
        p.expect(b"pixel renderer unavailable; using ANSI: fixture scanout failure")
        p.expect(b"Lock")
        p.proc.terminate()
        p.restored()

    with PixelSession(folder, idle=1, locked=1, signout=4, columns=64, lines=21) as p:
        p.expect(b"home:108800")
        p.expect(b"blank:108800\r\n")
        p.send(b"\t")
        p.expect(b"lock:108800\r\n")
        p.send(b"\r")
        p.expect(b"blank:108800\r\n")
        p.proc.send_signal(fbdev.RELEASE)
        p.expect(b"released\r\n")
        p.proc.send_signal(fbdev.ACQUIRE)
        p.expect(b"blank:108800\r\n")
        p.expect(b"restored")
        p.restored(75)


def test_retry_drm():
    kms = ui["load_pixel"]("cz_drm")
    fd, wake = os.pipe()
    seat = [False]
    opened = []

    @contextmanager
    def watch(_tty):
        def flush():
            os.read(fd, 1)
            seat[0] = True
        yield (lambda: seat[0], fd, flush)

    def open_drm():
        opened.append(time.monotonic())
        if len(opened) <= 2:
            code = errno.EACCES if len(opened) == 1 else errno.EBUSY
            raise OSError(code, "fixture permission/master settling")
        return "DRM capture"

    try:
        os.write(wake, b"+")
        with patch.object(kms, "seat_watch", watch), patch.object(kms.Scanout, "open", open_drm):
            assert kms.acquire_scanout(0) == "DRM capture"
        assert len(opened) == 3 and opened[-1] - opened[0] >= 0.06
        with patch.object(kms, "seat_watch", watch), patch.object(
                kms.Scanout, "open", side_effect=OSError(errno.ENODEV, "panel removed")) as missing:
            rejects(lambda: kms.acquire_scanout(0), "panel removed")
            assert missing.call_count == 1
        with patch.object(kms, "seat_watch", watch), patch.object(
                kms.Scanout, "open", side_effect=PermissionError(errno.EACCES, "denied")) as denied:
            start = time.monotonic()
            rejects(lambda: kms.acquire_scanout(0), "denied")
            assert 2.4 <= time.monotonic() - start < 3.5
            assert 4 < denied.call_count <= 12
    finally:
        os.close(wake)
        os.close(fd)


def test_backend_preference():
    stack = []
    drm_error = None

    def start_drm():
        stack.append("drm")
        if drm_error is not None:
            raise drm_error
        return "KMS"

    def start_fbdev():
        stack.append("fbdev")
        return "fbdev"

    backends = {
        "cz_drm": SimpleNamespace(Display=SimpleNamespace(open=start_drm),
                                  VTRestoreError=fbdev.VTRestoreError),
        "cz_fbdev": SimpleNamespace(Display=SimpleNamespace(open=start_fbdev),
                                    VTRestoreError=fbdev.VTRestoreError),
    }
    choose = ui["pixel_display"]
    with patch.dict(choose.__globals__, {"load_pixel": backends.__getitem__}), \
            patch.dict(os.environ, {"TERM": "linux"}), patch.object(os, "geteuid", return_value=1000):
        assert choose(True) == "KMS"
        assert stack == ["drm"]
        stack.clear()
        drm_error = PermissionError("no active-seat device ACL")
        assert choose(True) == "fbdev"
        assert stack == ["drm", "fbdev"]
        stack.clear()
        drm_error = fbdev.VTRestoreError("could not restore saved scanout")
        try:
            choose(True)
        except ui["RestoreError"]:
            assert stack == ["drm"]
        else:
            raise AssertionError("unsafe fallback after failed scanout restore")


def test_ansi_fallback():
    from test_pty import terminal

    with terminal(63, 20, "--renderer", "pixel") as p:
        p.expect("Apps", selected=True)
        assert b"pixel renderer unavailable; using ANSI" in p.output
        p.stop()


def proc_info(pid):
    stat = Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()
    status = Path(f"/proc/{pid}/status").read_text()
    rss = int(re.search(r"^VmRSS:\s+(\d+)", status, re.M)[1])
    return int(stat[11]) + int(stat[12]), rss


def benchmark(folder):
    for kind, prompt in (("ansi", b"Lock"), ("pixel", b"home:108800\r\n")):
        with PixelSession(folder, backend=kind) as p:
            p.expect(prompt)
            while p.read(0):
                pass
            before, rss = proc_info(p.proc.pid)
            idle = p.read(12)
            after, _ = proc_info(p.proc.pid)
            assert not idle
            samples, sizes = [], []
            for index in range(31):
                step = time.perf_counter_ns()
                p.send(b"x" if index % 2 == 0 else b"f")
                if kind == "pixel":
                    p.expect(b"home:24320\r\n")
                    changed = 24320
                else:
                    changed = len(p.read(2))
                    assert changed
                samples.append((time.perf_counter_ns() - step) / 1e6)
                sizes.append(changed)
            print(f"{kind}: {rss} KiB RSS, {after - before} CPU ticks at "
                  f"{os.sysconf('SC_CLK_TCK')} Hz in 12 s, 0 idle bytes, "
                  f"{sorted(sizes)[15]} {'framebuffer' if kind == 'pixel' else 'PTY'} bytes per Home move, "
                  f"{sorted(samples)[15]:.2f} ms median including PTY dispatch")
            p.proc.terminate()
            p.restored()

    for native in (False, True):
        raster = pixel.Renderer(native=native)
        interface = view()
        raster.draw(interface, NOW)
        samples = []
        for index in range(501):
            interface.move("down" if index % 2 == 0 else "up", 64)
            start = time.process_time_ns()
            raster.draw(interface, NOW)
            samples.append((time.process_time_ns() - start) / 1e6)
        print(f"native={raster.surface.native is not None}: "
              f"{sorted(samples)[250]:.3f} ms median raster CPU time")


if __name__ == "__main__":
    if sys.argv[1:2] == ["--fixture"]:
        sys.exit(run_fixture(sys.argv[2:]))
    with tempfile.TemporaryDirectory(dir=ROOT) as directory:
        folder = Path(directory)
        if sys.argv[1:] == ["--measure"]:
            benchmark(folder)
        else:
            test_raster()
            test_pixel_theme()
            test_home_network()
            test_snapshot(folder)
            test_files_pixel(folder)
            test_formats(folder)
            access = folder / "access"
            access.mkdir()
            test_access_rule(access)
            drm = folder / "drm"
            drm.mkdir()
            test_drm_rule(drm)
            test_vt_and_probe(folder)
            test_scheduler(folder)
            test_backend_preference()
            test_retry_drm()
            test_ansi_fallback()
            print("Pixel rendering, backend selection, fbdev, DRM allowlist and VT fixtures passed")
