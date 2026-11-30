"""Fail-closed fbdev and VT handoff for the built-in ST7789V panel."""
from array import array
import ctypes as c
import errno
import fcntl
import mmap
import os
from pathlib import Path
import signal
import stat
import struct
import sys

from cz_pixel import HEIGHT, STRIDE, WIDTH, Renderer, rgb888

# Linux UAPI: include/uapi/linux/{fb,kd,vt}.h.
FBIOGET_VSCREENINFO = 0x4600
FBIOGET_FSCREENINFO = 0x4602
FBIOGET_CON2FBMAP = 0x460F
KDSETMODE, KDGETMODE = 0x4B3A, 0x4B3B
KD_TEXT, KD_GRAPHICS = 0, 1
VT_GETMODE, VT_SETMODE, VT_GETSTATE, VT_RELDISP = 0x5601, 0x5602, 0x5603, 0x5605
VT_AUTO, VT_PROCESS, VT_ACKACQ = 0, 1, 2
RELEASE, ACQUIRE = signal.SIGUSR1, signal.SIGUSR2
TTY_NUMBER = 1
PANEL_COMPATIBLE = b"sitronix,st7789v"
SYS_GRAPHICS = Path("/sys/class/graphics")
DEV_DIRECTORY = Path("/dev")
ioctl = fcntl.ioctl


class Fixed(c.Structure):
    _fields_ = [
        ("id", c.c_char * 16), ("smem_start", c.c_ulong), ("smem_len", c.c_uint32),
        ("type", c.c_uint32), ("type_aux", c.c_uint32), ("visual", c.c_uint32),
        ("xpanstep", c.c_uint16), ("ypanstep", c.c_uint16), ("ywrapstep", c.c_uint16),
        ("line_length", c.c_uint32), ("mmio_start", c.c_ulong), ("mmio_len", c.c_uint32),
        ("accel", c.c_uint32), ("capabilities", c.c_uint16), ("reserved", c.c_uint16 * 2),
    ]


class Bitfield(c.Structure):
    _fields_ = [(field, c.c_uint32) for field in ("offset", "length", "msb_right")]


class Variable(c.Structure):
    _fields_ = ([(field, c.c_uint32) for field in (
        "xres", "yres", "xres_virtual", "yres_virtual", "xoffset", "yoffset",
        "bits_per_pixel", "grayscale")]
        + [(field, Bitfield) for field in ("red", "green", "blue", "transp")]
        + [("nonstd", c.c_uint32), ("timing", c.c_uint32 * 12),
           ("vmode", c.c_uint32), ("rotate", c.c_uint32), ("colorspace", c.c_uint32),
           ("reserved", c.c_uint32 * 4)])


def ioread(fd, operation, fmt, *values):
    data = bytearray(struct.pack(fmt, *values)) if values else bytearray(struct.calcsize(fmt))
    ioctl(fd, operation, data)
    return struct.unpack(fmt, data)


def iostruct(fd, operation, definition):
    data = bytearray(c.sizeof(definition))
    ioctl(fd, operation, data)
    return definition.from_buffer_copy(data)


class Mode:
    def __init__(self, fixed, var):
        self.offsets = tuple(getattr(var, field).offset for field in ("red", "green", "blue", "transp"))
        components = (var.red, var.green, var.blue, var.transp)
        lengths = tuple(part.length for part in components)
        if (var.xres, var.yres) != (WIDTH, HEIGHT):
            raise OSError("panel mode must be 320x170")
        if fixed.type != 0 or fixed.visual != 2 or var.grayscale or var.nonstd or var.vmode & 256:
            raise OSError("panel must expose packed standard truecolor")
        if any(part.length and part.msb_right for part in components):
            raise OSError("reversed color bitfields are unsupported")
        bpp = var.bits_per_pixel
        if bpp == 16:
            if lengths != (5, 6, 5, 0) or self.offsets[:3] not in ((11, 5, 0), (0, 5, 11)):
                raise OSError("unsupported 16-bit color bitfields")
        elif bpp == 32:
            offsets = self.offsets if var.transp.length else self.offsets[:3]
            if (lengths[:3] != (8, 8, 8) or lengths[3] not in (0, 8)
                    or len(set(offsets)) != len(offsets)
                    or any(offset not in (0, 8, 16, 24) for offset in offsets)):
                raise OSError("unsupported 32-bit color bitfields")
        else:
            raise OSError("panel must expose 16-bit or 32-bit pixels")
        self.bytes = bpp // 8
        self.stride = fixed.line_length
        self.start = var.yoffset * self.stride + var.xoffset * self.bytes
        self.end = self.start + (HEIGHT - 1) * self.stride + WIDTH * self.bytes
        if (var.xoffset + WIDTH > var.xres_virtual or var.yoffset + HEIGHT > var.yres_virtual
                or (var.xoffset + WIDTH) * self.bytes > self.stride
                or self.stride % self.bytes or self.end > min(fixed.smem_len, 4 * 1024 * 1024)):
            raise OSError("inconsistent framebuffer stride, offset or memory size")
        self.direct = bpp == 16 and self.offsets[:3] == (11, 5, 0)
        self.alpha = 255 << self.offsets[3] if lengths[3] else 0
        self.signature = (self.bytes, self.stride, self.start, self.end, self.offsets,
                          lengths, var.xres_virtual, var.yres_virtual, fixed.smem_len)
        self.colors = {}

    def convert(self, value):
        if value not in self.colors:
            red, green, blue, _ = self.offsets
            if self.bytes == 2:
                packed = (value >> 11) | (value & 0x7e0) | (value & 31) << 11
            else:
                r, g, b = rgb888(value)
                packed = (r << red) | (g << green) | (b << blue) | self.alpha
            self.colors[value] = packed
        return self.colors[value]


def panel_identity(directory):
    try:
        with (directory / "device/of_node/compatible").open("rb") as stream:
            compatible = stream.read(4097)
        if len(compatible) <= 4096 and PANEL_COMPATIBLE in compatible.split(b"\0"):
            major, minor = (int(number) for number in (directory / "dev").read_text().split(":"))
            return os.makedev(major, minor)
    except (OSError, ValueError, OverflowError):
        pass
    return None


def panel_device():
    candidates = []
    for entry in SYS_GRAPHICS.glob("fb*"):
        number = entry.name[2:]
        if number.isascii() and number.isdecimal() and 0 <= int(number) < 32:
            identity = panel_identity(entry)
            if identity is not None:
                candidates.append((entry, int(number), identity))
    if len(candidates) != 1:
        raise OSError("expected one ST7789V fbdev with a verified device-tree compatible")
    return candidates[0]


def verify_fd(fd, identity):
    info = os.fstat(fd)
    if not stat.S_ISCHR(info.st_mode) or info.st_rdev != identity:
        raise OSError("framebuffer character device does not match sysfs")


def surface_mode(fd, number):
    console, mapped = ioread(fd, FBIOGET_CON2FBMAP, "=II", TTY_NUMBER, 0)
    if (console, mapped) != (TTY_NUMBER, number):
        raise OSError("tty1 is not mapped to the verified panel")
    return Mode(iostruct(fd, FBIOGET_FSCREENINFO, Fixed),
                iostruct(fd, FBIOGET_VSCREENINFO, Variable))


class Framebuffer:
    def __init__(self, fd, mode, mapping):
        self.fd = fd
        self.mode = mode
        self.mapping = mapping

    @classmethod
    def open(cls, entry, number, identity):
        fd = os.open(DEV_DIRECTORY / entry.name, os.O_RDWR | os.O_CLOEXEC | os.O_NOFOLLOW)
        try:
            verify_fd(fd, identity)
            if panel_identity(entry) != identity:
                raise OSError("panel identity changed during open")
            mode = surface_mode(fd, number)
            return cls(fd, mode, mmap.mmap(fd, mode.end, access=mmap.ACCESS_WRITE))
        except BaseException:
            os.close(fd)
            raise

    def present(self, surface, damage):
        if not damage:
            return 0
        mode = self.mode
        source = memoryview(surface.data)
        pixels = source.cast("H") if not mode.direct else None
        copied = 0
        for x, y, width, height in damage:
            if mode.direct and x == 0 and width == WIDTH and mode.stride == STRIDE:
                start = y * STRIDE
                length = height * STRIDE
                target = mode.start + start
                self.mapping[target:target + length] = source[start:start + length]
                copied += length
                continue
            for row in range(y, y + height):
                start = row * WIDTH + x
                target = mode.start + row * mode.stride + x * mode.bytes
                length = width * mode.bytes
                if mode.direct:
                    self.mapping[target:target + length] = source[2 * start:2 * (start + width)]
                else:
                    line = array("H" if mode.bytes == 2 else "I",
                                 map(mode.convert, pixels[start:start + width]))
                    self.mapping[target:target + length] = line
                copied += length
        return copied

    def close(self):
        try:
            self.mapping.close()
        finally:
            os.close(self.fd)


class VTRestoreError(OSError):
    pass


class VT:
    def __init__(self, tty):
        self.tty = tty
        self.saved = None
        self.graphics = False
        self.active = False

    def foreground(self):
        if ioread(self.tty, VT_GETSTATE, "=HHH")[0] != TTY_NUMBER:
            raise OSError("tty1 is not the active VT")
        if os.tcgetpgrp(self.tty) != os.getpgrp():
            raise OSError("UI is not the tty1 foreground process group")

    def enter(self):
        self.foreground()
        mode = ioread(self.tty, VT_GETMODE, "=BBhhh")
        if mode[0] != VT_AUTO or ioread(self.tty, KDGETMODE, "=i")[0] != KD_TEXT:
            raise OSError("tty1 is already owned or in graphics mode")
        ioctl(self.tty, VT_SETMODE, struct.pack("=BBhhh", VT_PROCESS, 0, RELEASE, ACQUIRE, 0))
        self.saved = mode
        self.take_graphics()

    def take_graphics(self):
        self.foreground()
        ioctl(self.tty, KDSETMODE, KD_GRAPHICS)
        self.graphics = self.active = True

    def text(self):
        self.active = False
        if self.graphics:
            ioctl(self.tty, KDSETMODE, KD_TEXT)
            self.graphics = False

    def release(self):
        self.text()
        ioctl(self.tty, VT_RELDISP, 1)

    def acknowledge(self):
        ioctl(self.tty, VT_RELDISP, VT_ACKACQ)
        self.foreground()

    def close(self):
        try:
            # If KD_TEXT fails, keep VT_PROCESS. On the next switch Linux
            # can recover a dead owner; VT_AUTO + KD_GRAPHICS blocks it.
            self.text()
            if self.saved is not None:
                try:
                    # Honor a release queued just before normal shutdown.
                    ioctl(self.tty, VT_RELDISP, 1)
                except OSError as exc:
                    if exc.errno != errno.EINVAL:
                        raise
                finally:
                    ioctl(self.tty, VT_SETMODE, struct.pack("=BBhhh", *self.saved))
                    self.saved = None
        except OSError as exc:
            raise VTRestoreError(f"could not restore the tty1 text VT: {exc}") from exc


class Display:
    size = os.terminal_size((64, 21))

    def __init__(self, vt, framebuffer, number):
        self.vt, self.framebuffer, self.number = vt, framebuffer, number
        self.renderer = Renderer()

    @classmethod
    def open(cls, tty=0):
        if sys.byteorder != "little":
            raise OSError("fbdev requires a little-endian host")
        vt = VT(tty)
        vt.foreground()
        entry, number, identity = panel_device()
        framebuffer = Framebuffer.open(entry, number, identity)
        try:
            display = cls(vt, framebuffer, number)
            vt.enter()
            return display
        except BaseException:
            try:
                vt.close()
            finally:
                framebuffer.close()
            raise

    @property
    def active(self):
        return self.vt.active

    def signal(self, signo):
        if signo == RELEASE:
            self.vt.release()
        elif signo == ACQUIRE:
            self.vt.acknowledge()
            mode = surface_mode(self.framebuffer.fd, self.number)
            if mode.signature != self.framebuffer.mode.signature:
                raise OSError("panel mode changed while the VT was released")
            self.vt.take_graphics()
            self.renderer.invalidate()

    def draw(self, ui, now):
        if self.active:
            return self.framebuffer.present(self.renderer.surface, self.renderer.draw(ui, now))
        return 0

    def blank(self):
        if self.active:
            return self.framebuffer.present(self.renderer.surface, self.renderer.blank())
        return 0

    def close(self):
        try:
            self.vt.close()
        finally:
            self.framebuffer.close()
