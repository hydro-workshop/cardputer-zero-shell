"""Direct KMS scanout for the single built-in SPI panel."""
from array import array
from contextlib import contextmanager
import ctypes as c
import errno
import mmap
import os
from pathlib import Path
import select
import sys
import time

from cz_fbdev import ACQUIRE, RELEASE, VT, VTRestoreError, ioread, verify_fd
from cz_panel import connected_drm_panel, find_drm_panel
from cz_pixel import HEIGHT, WIDTH, Renderer, rgb888

# Linux DRM UAPI and xf86drmMode.h. Values are for supported 64-bit Linux ABIs.
CREATE_DUMB, MAP_DUMB, DESTROY_DUMB = 0xC02064B2, 0xC01064B3, 0xC00464B4
RGB565 = int.from_bytes(b"RG16", "little")
XRGB8888 = int.from_bytes(b"XR24", "little")
CONNECTED, SPI = 1, 19
U32 = c.c_uint32
P32 = c.POINTER(U32)


class Mode(c.Structure):
    _fields_ = ([("clock", U32)] + [(name, c.c_uint16) for name in (
        "hdisplay", "hsync_start", "hsync_end", "htotal", "hskew",
        "vdisplay", "vsync_start", "vsync_end", "vtotal", "vscan")]
        + [("vrefresh", U32), ("flags", U32), ("type", U32), ("name", c.c_char * 32)])


class Resources(c.Structure):
    _fields_ = [("count_fbs", c.c_int), ("fbs", P32),
                ("count_crtcs", c.c_int), ("crtcs", P32),
                ("count_connectors", c.c_int), ("connectors", P32)]


class Connector(c.Structure):
    _fields_ = [("connector_id", U32), ("encoder_id", U32),
                ("connector_type", U32), ("connector_type_id", U32),
                ("connection", c.c_int), ("mm_width", U32), ("mm_height", U32),
                ("subpixel", c.c_int), ("count_modes", c.c_int), ("modes", c.POINTER(Mode))]


class Encoder(c.Structure):
    _fields_ = [("encoder_id", U32), ("encoder_type", U32), ("crtc_id", U32)]


class Crtc(c.Structure):
    _fields_ = ([(name, U32) for name in ("crtc_id", "buffer_id", "x", "y", "width", "height")]
                + [("mode_valid", c.c_int), ("mode", Mode)])


class Clip(c.Structure):
    _fields_ = [(name, c.c_uint16) for name in ("x1", "y1", "x2", "y2")]


def bind(library, name, result, *arguments):
    try:
        function = getattr(library, name)
    except AttributeError as exc:
        raise OSError(f"missing display library function {name}") from exc
    function.restype, function.argtypes = result, arguments
    return function


def checked(result, operation):
    if result < 0:
        code = (c.get_errno() or errno.EIO) if result == -1 else -result
        raise OSError(code, f"{operation}: {os.strerror(code)}")
    return result


@contextmanager
def seat_watch(tty):
    """Validate the actual process session before watching activation."""
    if (os.getuid() == 0 or os.geteuid() != os.getuid()
            or os.ttyname(tty) != "/dev/tty1" or os.ttyname(1) != "/dev/tty1"):
        raise OSError("DRM requires an unprivileged tty1 login")
    library = c.CDLL("libsystemd.so.0")
    libc = c.CDLL("libc.so.6")
    free = bind(libc, "free", None, c.c_void_p)

    def string(name, argument_type, argument):
        value = c.c_char_p()
        checked(bind(library, name, c.c_int, argument_type, c.POINTER(c.c_char_p))(
            argument, c.byref(value)), name)
        try:
            return value.value
        finally:
            free(value)

    session = string("sd_pid_get_session", c.c_int, 0)
    seat = string("sd_session_get_seat", c.c_char_p, session)
    uid, vt = U32(), U32()
    for name, target in (("sd_session_get_uid", uid), ("sd_session_get_vt", vt)):
        checked(bind(library, name, c.c_int, c.c_char_p, P32)(session, c.byref(target)), name)
    remote = bind(library, "sd_session_is_remote", c.c_int, c.c_char_p)(session)
    if seat != b"seat0" or uid.value != os.getuid() or vt.value != 1 or remote != 0:
        raise OSError("DRM requires a local seat0 session owned by the tty1 user")

    is_active = bind(library, "sd_session_is_active", c.c_int, c.c_char_p)
    monitor = c.c_void_p()
    checked(bind(library, "sd_login_monitor_new", c.c_int, c.c_char_p, c.POINTER(c.c_void_p))(
        None, c.byref(monitor)), "watch local session and seat")
    try:
        fd = checked(bind(library, "sd_login_monitor_get_fd", c.c_int, c.c_void_p)(monitor),
                     "get active-seat event fd")
        flush = bind(library, "sd_login_monitor_flush", c.c_int, c.c_void_p)
        yield (lambda: checked(is_active(session), "check active login session"),
               fd, lambda: checked(flush(monitor), "read active-seat event"))
    finally:
        bind(library, "sd_login_monitor_unref", c.c_void_p, c.c_void_p)(monitor)


def acquire_scanout(tty):
    """Allow bounded activation, ACL and DRM-master settling at a VT handoff."""
    deadline = time.monotonic() + 2.5
    backoff = 0.025
    transient = {errno.EACCES, errno.EPERM, errno.EAGAIN, errno.EBUSY}
    with seat_watch(tty) as (active, fd, flush):
        while True:
            failure = None
            if active():
                try:
                    return Scanout.open()
                except OSError as exc:
                    if exc.errno not in transient:
                        raise
                    failure = exc
            remaining = deadline - time.monotonic()
            if remaining <= 0:
                if failure is not None:
                    raise failure
                raise OSError("DRM requires the active local login session")
            # logind wakes us for activation; ACL and master changes may not
            # publish a seat event, so also schedule a short, backed-off retry.
            wait = min(remaining, backoff) if failure is not None else remaining
            if select.select((fd,), (), (), wait)[0]:
                flush()
            if failure is not None:
                backoff = min(backoff * 2, 0.4)


class DRM:
    def __init__(self):
        lib = c.CDLL("libdrm.so.2", use_errno=True)
        number = c.c_int
        void = c.c_void_p
        self.get_res = bind(lib, "drmModeGetResources", c.POINTER(Resources), number)
        self.free_res = bind(lib, "drmModeFreeResources", None, void)
        self.get_connector = bind(lib, "drmModeGetConnectorCurrent", c.POINTER(Connector), number, U32)
        self.free_connector = bind(lib, "drmModeFreeConnector", None, void)
        self.get_encoder = bind(lib, "drmModeGetEncoder", c.POINTER(Encoder), number, U32)
        self.free_encoder = bind(lib, "drmModeFreeEncoder", None, void)
        self.get_crtc = bind(lib, "drmModeGetCrtc", c.POINTER(Crtc), number, U32)
        self.free_crtc = bind(lib, "drmModeFreeCrtc", None, void)
        self.set_crtc = bind(lib, "drmModeSetCrtc", number,
                            number, U32, U32, U32, U32, P32, number, c.POINTER(Mode))
        self.add_fb = bind(lib, "drmModeAddFB2", number,
                          number, U32, U32, U32, P32, P32, P32, P32, U32)
        self.remove_fb = bind(lib, "drmModeRmFB", number, number, U32)
        self.dirty = bind(lib, "drmModeDirtyFB", number, number, U32, c.POINTER(Clip), U32)
        self.set_master = bind(lib, "drmSetMaster", number, number)


@contextmanager
def owned(pointer, free, description):
    if not pointer:
        raise OSError(f"could not read DRM {description}")
    try:
        yield pointer.contents
    finally:
        free(pointer)


def display_mode(api, fd):
    with owned(api.get_res(fd), api.free_res, "resources") as res:
        if res.count_connectors != 1 or res.count_crtcs != 1:
            raise OSError("SPI DRM card must have one connector and one CRTC")
        connector, crtc = res.connectors[0], res.crtcs[0]
    with owned(api.get_connector(fd, connector), api.free_connector, "connector") as panel:
        if panel.connector_type != SPI or panel.connection != CONNECTED:
            raise OSError("DRM connector is not the connected SPI panel")
        if not panel.encoder_id or not 0 < panel.count_modes <= 32:
            raise OSError("SPI panel has no console mode")
        encoder = panel.encoder_id
        modes = [Mode.from_buffer_copy(mode) for mode in panel.modes[:panel.count_modes]
                 if (mode.hdisplay, mode.vdisplay) == (WIDTH, HEIGHT)]
        if len(modes) != 1:
            raise OSError("SPI panel must offer one native 320x170 mode")
    with owned(api.get_encoder(fd, encoder), api.free_encoder, "encoder") as route:
        if route.crtc_id != crtc:
            raise OSError("SPI connector is not routed to its console CRTC")
    with owned(api.get_crtc(fd, crtc), api.free_crtc, "CRTC") as screen:
        if (not screen.mode_valid or not screen.buffer_id
                or (screen.mode.hdisplay, screen.mode.vdisplay) != (WIDTH, HEIGHT)):
            raise OSError("SPI panel has no native console scanout to restore")
        return connector, modes[0], Crtc.from_buffer_copy(screen)


class Buffer:
    def __init__(self, api, fd, bpp):
        self.api, self.fd, self.bytes = api, fd, bpp // 8
        self.fb, self.mapping = U32(), None
        _, _, _, _, self.handle, self.pitch, size = ioread(
            fd, CREATE_DUMB, "=IIIIIIQ", HEIGHT, WIDTH, bpp, 0, 0, 0, 0)
        try:
            if not self.handle or not WIDTH * self.bytes <= self.pitch <= size // HEIGHT:
                raise OSError("invalid KMS buffer pitch")
            if self.pitch % self.bytes or size > 4 * 1024 * 1024:
                raise OSError("invalid KMS buffer allocation")
            fmt = RGB565 if bpp == 16 else XRGB8888
            checked(api.add_fb(fd, WIDTH, HEIGHT, fmt, (U32 * 4)(self.handle),
                               (U32 * 4)(self.pitch), (U32 * 4)(), c.byref(self.fb), 0),
                    "create KMS framebuffer")
            _, _, offset = ioread(fd, MAP_DUMB, "=IIQ", self.handle, 0, 0)
            self.mapping = mmap.mmap(fd, size, access=mmap.ACCESS_WRITE, offset=offset)
        except BaseException:
            self.close()
            raise

    def present(self, surface, damage):
        if not damage:
            return 0
        source = memoryview(surface.data)
        pixels = source.cast("H")
        copied = 0
        for x, y, width, height in damage:
            for row in range(y, y + height):
                start = row * WIDTH + x
                target = row * self.pitch + x * self.bytes
                if self.bytes == 2:
                    line = source[2 * start:2 * (start + width)]
                else:
                    line = array("I", ((r << 16) | (g << 8) | b
                                       for r, g, b in map(rgb888, pixels[start:start + width])))
                count = width * self.bytes
                self.mapping[target:target + count] = line
                copied += count
        clips = (Clip * len(damage))(*(Clip(x, y, x + w, y + h) for x, y, w, h in damage))
        checked(self.api.dirty(self.fd, self.fb.value, clips, len(clips)), "flush SPI framebuffer damage")
        return copied

    def close(self):
        try:
            if self.mapping is not None:
                self.mapping.close()
        finally:
            try:
                if self.fb.value:
                    checked(self.api.remove_fb(self.fd, self.fb.value), "remove KMS framebuffer")
            finally:
                if self.handle:
                    ioread(self.fd, DESTROY_DUMB, "=I", self.handle)


class Scanout:
    def __init__(self, api, fd, connector, mode, original, buffer):
        self.api, self.fd, self.mode, self.original, self.buffer = api, fd, mode, original, buffer
        self.connector = U32(connector)
        self.changed = False

    @classmethod
    def open(cls):
        api = DRM()
        entry, identity = find_drm_panel()
        if not connected_drm_panel(entry):
            raise OSError("expected only the connected SPI panel on the verified DRM card")
        fd = os.open(Path("/dev/dri") / entry.name, os.O_RDWR | os.O_CLOEXEC | os.O_NOFOLLOW)
        try:
            verify_fd(fd, identity)
            if find_drm_panel() != (entry, identity) or not connected_drm_panel(entry):
                raise OSError("SPI DRM device changed during open")
            checked(api.set_master(fd), "acquire SPI DRM master")
            connector, mode, original = display_mode(api, fd)
            try:
                buffer = Buffer(api, fd, 16)
            except OSError:
                buffer = Buffer(api, fd, 32)
            return cls(api, fd, connector, mode, original, buffer)
        except BaseException:
            os.close(fd)
            raise

    def start(self):
        checked(self.api.set_crtc(self.fd, self.original.crtc_id, self.buffer.fb.value,
                                  0, 0, c.byref(self.connector), 1, c.byref(self.mode)),
                "set native SPI scanout")
        self.changed = True

    def close(self):
        restore_error = None
        try:
            if self.changed:
                # A second open fd can prevent the kernel last-close restore.
                saved = self.original
                checked(self.api.set_crtc(self.fd, saved.crtc_id, saved.buffer_id, saved.x, saved.y,
                                          c.byref(self.connector), 1, c.byref(saved.mode)),
                        "restore SPI console scanout")
        except OSError as exc:
            restore_error = exc
        finally:
            try:
                try:
                    self.buffer.close()
                finally:
                    os.close(self.fd)  # Drop DRM master before acknowledging any VT switch.
            finally:
                if restore_error is not None:
                    raise VTRestoreError(str(restore_error)) from restore_error


class Display:
    size = os.terminal_size((64, 21))
    restore_error = VTRestoreError

    def __init__(self, vt):
        self.vt = vt
        self.scanout = None
        self.renderer = Renderer()

    @classmethod
    def open(cls, tty=0):
        if sys.byteorder != "little" or c.sizeof(c.c_void_p) != 8:
            raise OSError("DRM requires a 64-bit little-endian Linux host")
        display = cls(VT(tty))
        display.vt.foreground()
        try:
            display.scanout = acquire_scanout(tty)
            display.vt.enter()
            display.scanout.start()
            return display
        except BaseException:
            display.close()
            raise

    @property
    def active(self):
        return self.vt.active

    def signal(self, signo):
        if signo == RELEASE:
            try:
                self.release_scanout()
            finally:
                try:
                    self.vt.release()
                except OSError as exc:
                    raise VTRestoreError(f"could not release the tty1 graphics VT: {exc}") from exc
        elif signo == ACQUIRE:
            self.vt.acknowledge()
            self.scanout = acquire_scanout(self.vt.tty)
            self.vt.take_graphics()
            self.scanout.start()
            self.renderer.invalidate()

    def release_scanout(self):
        if self.scanout is not None:
            scanout, self.scanout = self.scanout, None
            scanout.close()

    def draw(self, ui, now):
        if self.active:
            return self.scanout.buffer.present(self.renderer.surface, self.renderer.draw(ui, now))
        return 0

    def blank(self):
        if self.active:
            return self.scanout.buffer.present(self.renderer.surface, self.renderer.blank())
        return 0

    def close(self):
        try:
            self.release_scanout()
        finally:
            self.vt.close()
