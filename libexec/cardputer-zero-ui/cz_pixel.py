"""Bounded RGB565 renderer for the Cardputer's 320x170 display."""
from array import array
import os
import sys

WIDTH = 320
HEIGHT = 170
STRIDE = WIDTH * 2

# Hand-set column masks, least significant bit at the top. Lowercase labels
# use the matching uppercase artwork. All printable ASCII has a defined glyph.
FONT = {
    " ": "0000000000", "!": "00005f0000", '"': "0007000700", "#": "147f147f14",
    "$": "242a7f2a12", "%": "2313086462", "&": "3649562050", "'": "0005030000",
    "(": "001c224100", ")": "0041221c00", "*": "14083e0814", "+": "08083e0808",
    ",": "0050300000", "-": "0808080808", ".": "0060600000", "/": "2010080402",
    "0": "3e5149453e", "1": "00427f4000", "2": "4261514946", "3": "2141454b31",
    "4": "1814127f10", "5": "2745454539", "6": "3c4a494930", "7": "0171090503",
    "8": "3649494936", "9": "064949291e", ":": "0036360000", ";": "0056360000",
    "<": "0814224100", "=": "1414141414", ">": "0041221408", "?": "0201510906",
    "@": "324979413e", "A": "7e1111117e", "B": "7f49494936", "C": "3e41414122",
    "D": "7f4141221c", "E": "7f49494941", "F": "7f09090901", "G": "3e4149497a",
    "H": "7f0808087f", "I": "00417f4100", "J": "2040413f01", "K": "7f08142241",
    "L": "7f40404040", "M": "7f020c027f", "N": "7f0408107f", "O": "3e4141413e",
    "P": "7f09090906", "Q": "3e4151215e", "R": "7f09192946", "S": "2649494932",
    "T": "01017f0101", "U": "3f4040403f", "V": "1f2040201f", "W": "7f2018207f",
    "X": "6314081463", "Y": "0708700807", "Z": "6151494543", "[": "007f414100",
    "\\": "0204081020", "]": "0041417f00", "^": "0402010204", "_": "4040404040",
    "\x60": "0001020400", "{": "0008364100", "|": "00007f0000", "}": "0041360800",
    "~": "0804081008",
}
HOME_APPS_ICON = (
    "01111011110", "01111011110", "01111011110", "01111011110", "00000000000",
    "01111011110", "01111011110", "01111011110", "01111011110",
)
ICONS = (
    ("11111111111", "10000000001", "10100000001", "10010000001", "10001000001",
     "10010000001", "10100111001", "10000000001", "11111111111"),
    ("01110000000", "11011111110", "10000000001", "10000000001", "10000000001",
     "10000000001", "10000000001", "10000000001", "11111111111"),
    ("00000000000", "00111111100", "01000000010", "10000010001", "10011111001",
     "10100000101", "01000000010", "00111111100", "00000000000"),
    ("00000000000", "00100000000", "11111111111", "00100000000", "00000001000",
     "11111111111", "00000001000", "00010000000", "11111111111"),
)
PALETTE = {
    "black": (150, 158, 155), "red": (240, 105, 96), "green": (155, 244, 110),
    "yellow": (244, 220, 105), "blue": (124, 169, 255), "magenta": (237, 142, 242),
    "cyan": (102, 229, 224), "white": (226, 237, 229),
}


def spans(row):
    x = 0
    while x < len(row):
        if row[x] == "0":
            x += 1
            continue
        end = x + 1
        while end < len(row) and row[end] == "1":
            end += 1
        yield x, end - x
        x = end


GLYPHS = {}
for char, columns in FONT.items():
    bits = bytes.fromhex(columns)
    GLYPHS[char] = tuple(
        (x, y, count) for y in range(7)
        for x, count in spans("".join("1" if column & (1 << y) else "0" for column in bits))
    )


def rgb565(rgb):
    r, g, b = rgb
    return (r >> 3) << 11 | (g >> 2) << 5 | b >> 3


def rgb888(value):
    r, g, b = value >> 11, value >> 5 & 63, value & 31
    return (r << 3 | r >> 2, g << 2 | g >> 4, b << 3 | b >> 2)


class Surface:
    def __init__(self, native=True):
        self.data = bytearray(STRIDE * HEIGHT)
        self.clip = (0, 0, WIDTH, HEIGHT)
        self.native = None
        self.commands = array("H")
        if native and sys.byteorder == "little" and os.uname().machine in ("aarch64", "arm64"):
            path = os.path.join(os.path.dirname(__file__), "pixel-native.so")
            if os.path.isfile(path):
                self.load_native(path)

    def load_native(self, path):
        import ctypes as c

        try:
            method = c.CDLL(path).cz_rects
        except (OSError, AttributeError):
            return
        method.argtypes = (c.c_void_p, c.c_void_p, c.c_size_t)
        method.restype = None
        self.target = (c.c_ubyte * len(self.data)).from_buffer(self.data)
        self.native = method
        self.words = c.c_uint16

    def rect(self, x, y, width, height, color):
        left, top, right, bottom = self.clip
        x2, y2 = min(x + width, right, WIDTH), min(y + height, bottom, HEIGHT)
        x, y = max(0, x, left), max(0, y, top)
        if x >= x2 or y >= y2:
            return
        if self.native is not None:
            self.commands.extend((x, y, x2 - x, y2 - y, color))
        else:
            line = color.to_bytes(2, sys.byteorder) * (x2 - x)
            for row in range(y, y2):
                start = row * STRIDE + 2 * x
                self.data[start:start + len(line)] = line

    def finish(self):
        if self.commands:
            batch = (self.words * len(self.commands)).from_buffer(self.commands)
            self.native(self.target, batch, len(self.commands) // 5)
            del batch
            del self.commands[:]

    def text(self, x, y, text, color, scale=1):
        for char in text:
            for dx, dy, length in GLYPHS.get(char.upper(), GLYPHS["?"]):
                self.rect(x + dx * scale, y + dy * scale, length * scale, scale, color)
            x += 6 * scale

    @staticmethod
    def text_width(text, scale):
        return max(0, len(text) * 6 - 1) * scale

    def centered(self, y, text, color, scale=1):
        self.text((WIDTH - self.text_width(text, scale)) // 2, y, text, color, scale)

    def right(self, edge, y, text, color, scale=1):
        self.text(edge - self.text_width(text, scale), y, text, color, scale)

    def icon(self, x, y, bitmap, color):
        for dy, row in enumerate(bitmap):
            for dx, length in spans(row):
                self.rect(x + 2 * dx, y + 2 * dy, 2 * length, 2, color)


class Renderer:
    def __init__(self, native=True):
        self.surface = Surface(native)
        self.layout = None
        self.cache = {}
        self.damage = []

    def begin(self, layout, background):
        self.damage.clear()
        self.bg = background
        self.full = layout != self.layout
        if self.full:
            self.layout = layout
            self.cache.clear()
            self.surface.rect(0, 0, WIDTH, HEIGHT, background)
            self.damage.append((0, 0, WIDTH, HEIGHT))

    def zone(self, name, bounds, value, paint):
        if not self.full and self.cache.get(name) == value:
            return
        self.cache[name] = value
        x, y, w, h = bounds
        self.surface.clip = (x, y, x + w, y + h)
        if not self.full:
            self.surface.rect(x, y, w, h, self.bg)
            self.damage.append(bounds)
        paint()
        self.surface.clip = (0, 0, WIDTH, HEIGHT)

    def invalidate(self):
        self.layout = None

    def blank(self):
        self.begin(("blank",), 0)
        self.surface.finish()
        return self.damage

    def draw(self, ui, now):
        cfg = ui.config
        fg = PALETTE[cfg["fg"]]
        background = (4, 10, 5) if cfg["bg"] == "black" else tuple(c // 7 for c in PALETTE[cfg["bg"]])
        self.ink = rgb565(fg if cfg["bright"] else tuple(c * 4 // 5 for c in fg))
        self.quiet = rgb565(tuple(c * 3 // 5 for c in fg))
        self.accent = rgb565(fg)
        layout = (ui.screen, cfg["fg"], cfg["bg"], cfg["bright"])
        if ui.screen in ("home", "lock"):
            layout += (cfg["status"],)
        if ui.screen == "apps" and ui.apps:
            layout += (ui.view,)
        self.begin(layout, rgb565(background))
        getattr(self, ui.screen)(ui, now)
        self.surface.finish()
        return self.damage

    def footer(self, keys, notice=""):
        def paint():
            p = self.surface
            p.rect(2, 152, 316, 1, self.quiet)
            if notice:
                p.text(3, 158, notice, self.ink)
                return
            x = 3
            for key, meaning in keys:
                width = p.text_width(key, 1) + 4
                p.rect(x, 156, width, 11, self.accent)
                p.text(x + 2, 158, key, self.bg)
                p.text(x + width + 4, 158, meaning, self.ink)
                x += width + p.text_width(meaning, 1) + 13

        self.zone("footer", (2, 152, 316, 16), (keys, notice), paint)

    def header(self, title, mode=""):
        def paint():
            p = self.surface
            p.text(3, 3, title, self.ink, 2)
            if mode:
                width = p.text_width(mode, 1) + 8
                p.rect(318 - width, 4, width, 12, self.accent)
                p.right(314, 6, mode, self.bg)
            p.rect(2, 20, 316, 1, self.quiet)
        self.zone("header", (2, 2, 316, 19), (title, mode), paint)

    def battery(self, x, y, width, value, gauge=True):
        p = self.surface
        p.text(x, y, "Battery", self.quiet)
        p.text(x, y + 12, value, self.ink, 2)
        if not gauge or "%" not in value:
            return
        capacity = int(value.split("%", 1)[0])
        count = (capacity * 5 + 50) // 100
        if capacity > 0:
            count = max(1, count)
        segment = (width - 8) // 5
        p.rect(x, y + 32, 5 * segment + 2, 11, self.quiet)
        p.rect(x + 5 * segment + 2, y + 35, 3, 5, self.quiet)
        p.rect(x + 1, y + 33, 5 * segment, 9, self.bg)
        for index in range(count):
            p.rect(x + 2 + index * segment, y + 34, segment - 2, 7, self.accent)

    def home(self, ui, now):
        p = self.surface
        visible = ui.config["status"]
        menu = 190 if visible else 316
        for index, (name, label) in enumerate(ui.config["labels"].items()):
            y = 3 + 37 * index
            selected = ui.home == index

            def item():
                if selected:
                    p.rect(2, y, menu, 32, self.accent)
                color = self.bg if selected else self.ink
                p.icon(10, y + 7, HOME_APPS_ICON if name == "apps" else ICONS[index], color)
                scale = 1 if p.text_width(label, 2) > menu - 44 else 2
                p.text(41, y + (9 if scale == 2 else 12), label, color, scale)

            self.zone(name, (2, y, menu, 32), (label, selected), item)
        if visible:
            self.zone("split", (196, 3, 1, 144), True, lambda: p.rect(196, 3, 1, 144, self.quiet))
            battery = ui.status[0].removesuffix(" +")
            self.zone("battery", (205, 3, 113, 45), battery,
                      lambda: self.battery(205, 3, 113, battery, gauge=False))
            name, level = ui.home_wifi(19)

            def network():
                p.rect(205, 58, 113, 1, self.quiet)
                p.text(205, 65, "Wi-Fi", self.quiet)
                p.text(205, 78, name, self.ink, 2 if p.text_width(name, 2) <= 113 else 1)
                p.text(205, 94, level, self.quiet)

            self.zone("Wi-Fi", (205, 58, 113, 44), (name, level), network)
            clock, date = ui.home_time(now)

            def local_time():
                p.rect(205, 103, 113, 1, self.quiet)
                p.text(205, 115, clock, self.ink, 2)
                p.text(205, 137, date, self.quiet)

            self.zone("clock", (205, 103, 113, 45), (clock, date), local_time)
        keys = ui.config["keys"]
        self.footer(((keys["up"] + "/" + keys["down"], "Move"), ("Enter", "Open"),
                     (keys["lock"], "Lock")), ui.notice)

    def apps(self, ui, now):
        p = self.surface
        self.header(ui.config["labels"]["apps"], ui.view)
        if not ui.apps:
            def empty():
                p.icon(149, 62, ICONS[0], self.quiet)
                p.centered(91, "No apps installed", self.ink)
            self.zone("empty", (2, 24, 316, 123), True, empty)
        else:
            grid = ui.view == "grid"
            columns = ui.grid_columns(64) if grid else 1
            rows = 8 if grid else 16
            limit = columns * rows
            start = ui.app // limit * limit
            cell_width = 316 // columns
            cell_height = 8 if not grid else 15
            for index in range(limit):
                row, col = divmod(index, columns)
                x, y = 2 + col * cell_width, 23 + row * cell_height
                name = ui.apps[start + index] if start + index < len(ui.apps) else ""
                selected = start + index == ui.app

                def app():
                    if selected:
                        p.rect(x, y, cell_width - 2, cell_height - 1, self.accent)
                    p.text(x + 2, y + (4 if grid else 0), name[:(cell_width - 4) // 6],
                           self.bg if selected else self.ink)

                self.zone(("app", index), (x, y, cell_width, cell_height), (name, selected), app)
        controls = (("Enter", "Open"),) if ui.files_installed else ()
        self.footer((*controls, (ui.config["keys"]["view"], "View"), ("Esc", "Back")))

    def files(self, ui, now):
        p = self.surface
        files = ui.files
        self.header(ui.config["labels"]["files"], "Read" if files.preview is not None else "")
        location = files.location(52)
        self.zone("path", (2, 23, 316, 11), location,
                  lambda: p.text(3, 25, location, self.quiet))
        rows = files.body(52, 11)
        for i in range(11):
            label, picked = rows[i] if i < len(rows) else ("", False)
            y = 35 + i * 10

            def row():
                if picked:
                    p.rect(2, y, 316, 10, self.accent)
                p.text(3, y + 1, label, self.bg if picked else self.ink)

            self.zone(i, (2, y, 316, 10), (label, picked), row)
        status = files.status()
        self.zone("status", (2, 145, 316, 7), status,
                  lambda: p.text(3, 145, status, self.quiet))
        self.footer(ui.files_keys())

    def system(self, ui, now):
        p = self.surface
        self.header(ui.config["labels"]["system"])
        battery, wifi, uptime = ui.status[:3]
        self.zone("battery", (3, 30, 150, 45), battery, lambda: self.battery(3, 30, 150, battery))
        for y, name, value in ((85, "Wi-Fi", wifi), (116, "Uptime", uptime)):
            def status():
                p.rect(2, y, 316, 1, self.quiet)
                p.text(3, y + 7, name, self.quiet)
                p.right(317, y + 7, value, self.ink, 2)
            self.zone(name, (2, y, 316, 29), value, status)
        self.footer((("Esc", "Back"),))

    def settings(self, ui, now):
        p = self.surface
        self.header(ui.config["labels"]["settings"])
        values = ui.setting_values()
        height = 119 // len(values)
        for index, (label, value) in enumerate(values):
            y = 24 + index * height
            selected = ui.setting == index

            def item():
                if selected:
                    p.rect(2, y, 316, height - 2, self.accent)
                p.text(5, y + 4, label, self.bg if selected else self.quiet)
                p.right(314, y + 4, value, self.bg if selected else self.ink)

            self.zone(index, (2, y, 316, height), (label, value, selected), item)
        self.zone("notice", (2, 143, 316, 8), ui.notice,
                  lambda: p.text(3, 144, ui.notice, self.ink))
        keys = ui.config["keys"]
        self.footer(((keys["up"] + "/" + keys["down"], "Move"), ("Enter", "Change"), ("Esc", "Back")))

    def lock(self, ui, now):
        p = self.surface
        self.header("Locked")
        if ui.config["status"]:
            battery, wifi, _ = ui.status[:3]
            value = f"BAT {battery}  WI-FI {wifi}"
            self.zone("status", (128, 3, 190, 15), value,
                      lambda: p.right(317, 7, value, self.quiet))
        clock, date = ui.lock_time(now)
        self.zone("clock", (2, 37, 316, 60), clock, lambda: p.centered(39, clock, self.accent, 8))
        self.zone("date", (2, 106, 316, 17), date, lambda: p.centered(106, date, self.ink))
        caption = ui.lock_caption()
        self.zone("privacy", (2, 132, 316, 12), caption,
                  lambda: p.centered(132, caption, self.quiet))
        if ui.confirm_signout:
            keys = (("Enter", "Sign out"), ("Esc", "Cancel"))
        else:
            keys = (("Enter", "Resume"),) if ui.armed else (("Tab", "then Enter"),)
        self.footer(keys)


def write_png(path, surface):
    """Write a native-size RGB PNG through the standard library."""
    import stat
    import struct
    import zlib

    def chunk(stream, kind, data):
        stream.write(struct.pack(">I", len(data)))
        stream.write(kind)
        stream.write(data)
        stream.write(struct.pack(">I", zlib.crc32(data, zlib.crc32(kind))))

    comp = zlib.compressobj()
    parts = []
    colors = {}
    pixels = memoryview(surface.data).cast("H")
    for y in range(HEIGHT):
        line = bytearray(b"\0")
        for pixel in pixels[y * WIDTH:(y + 1) * WIDTH]:
            if pixel not in colors:
                colors[pixel] = bytes(rgb888(pixel))
            line.extend(colors[pixel])
        parts.append(comp.compress(line))
    parts.append(comp.flush())
    try:
        info = os.stat(path, follow_symlinks=False)
    except FileNotFoundError:
        pass
    else:
        if not stat.S_ISREG(info.st_mode):
            raise ValueError("snapshot output must be a regular file")
    fd = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_NOFOLLOW | os.O_NONBLOCK | os.O_CLOEXEC, 0o644)
    with os.fdopen(fd, "wb") as stream:
        if not stat.S_ISREG(os.fstat(fd).st_mode):
            raise ValueError("snapshot output must be a regular file")
        stream.truncate(0)
        stream.write(b"\x89PNG\r\n\x1a\n")
        chunk(stream, b"IHDR", struct.pack(">IIBBBBB", WIDTH, HEIGHT, 8, 2, 0, 0, 0))
        chunk(stream, b"IDAT", b"".join(parts))
        chunk(stream, b"IEND", b"")
