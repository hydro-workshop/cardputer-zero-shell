"""Exercise both actual Home entry points at native geometry and on a PTY."""
import fcntl
import json
import os
from pathlib import Path
import re
import select
import signal
import socket
import struct
import subprocess
import sys
import tempfile
import termios
import time
import zlib

HERE = Path(__file__).resolve().parent


def png_rgb(path):
    data = path.read_bytes()
    assert data[:8] == b"\x89PNG\r\n\x1a\n"
    pos = 8
    image = bytearray()
    while pos < len(data):
        length, kind = struct.unpack_from(">I4s", data, pos)
        payload = data[pos + 8:pos + 8 + length]
        if kind == b"IHDR":
            assert struct.unpack(">IIBBBBB", payload) == (320, 170, 8, 2, 0, 0, 0)
        if kind == b"IDAT":
            image.extend(payload)
        pos += 12 + length
    raw = zlib.decompress(image)
    rows = [raw[row:row + 961] for row in range(0, len(raw), 961)]
    assert len(rows) == 170 and all(row[0] == 0 for row in rows)
    return b"".join(row[1:] for row in rows)


class Pty:
    def __init__(self, argv, cwd, *, size=(64, 21), pixels=False, managed=False, env_extra=None, controlling=False):
        self.master, self.slave = os.openpty()
        cols, rows = size
        fcntl.ioctl(self.slave, termios.TIOCSWINSZ, struct.pack("HHHH", rows, cols, 0, 0))
        self.original = termios.tcgetattr(self.slave)
        self.read = self.master
        write = None
        if pixels:
            self.read, write = os.pipe()
            argv = [argument.replace("{fd}", str(write)) for argument in argv]
        env = dict(os.environ, TERM="xterm", LC_ALL="C", TZ="UTC", PYTHONDONTWRITEBYTECODE="1",
                   XDG_CONFIG_HOME=str(cwd), XDG_STATE_HOME=str(cwd), HOME=str(cwd))
        if managed:
            env.update(CZ_TEST_TTY=os.ttyname(self.slave), CZ_TEST_GESTURE=str(cwd / "unused-gesture"),
                       CARDPUTER_UI_TTY1_SESSION="1")
        if env_extra:
            env.update(env_extra)
        def controlling_tty():
            os.setsid()
            fcntl.ioctl(0, termios.TIOCSCTTY, 0)

        self.start = time.monotonic_ns()
        try:
            self.process = subprocess.Popen(argv, cwd=cwd, env=env, stdin=self.slave,
                stdout=self.slave, stderr=self.slave, pass_fds=() if write is None else (write,),
                preexec_fn=controlling_tty if controlling else None)
        finally:
            if write is not None:
                os.close(write)

    def send(self, data):
        os.write(self.master, data)

    def receive(self, timeout=2):
        if not select.select([self.read], [], [], timeout)[0]:
            raise TimeoutError("no output from UI")
        first = os.read(self.read, 65_536)
        if not first:
            raise RuntimeError(f"UI exited: {self.process.poll()}")
        return first

    def until(self, text):
        message = bytearray()
        deadline = time.monotonic() + 2
        while text not in message:
            message.extend(self.receive(max(0, deadline - time.monotonic())))
        return bytes(message)

    def drain(self, quiet=0.015):
        result = bytearray()
        while select.select([self.read], [], [], quiet)[0]:
            data = os.read(self.read, 65_536)
            if not data:
                break
            result.extend(data)
        return bytes(result)

    def __enter__(self):
        return self

    def __exit__(self, kind, *_):
        try:
            if self.process.poll() is None:
                self.process.send_signal(signal.SIGTERM)
            try:
                result = self.process.wait(timeout=3)
            except subprocess.TimeoutExpired:
                self.process.kill()
                self.process.wait()
                raise
            if kind is None:
                assert result == getattr(self, "expected_exit", 0), result
                assert termios.tcgetattr(self.slave) == self.original, "terminal attributes leaked"
        finally:
            if self.read != self.master:
                os.close(self.read)
            os.close(self.master)
            os.close(self.slave)


def memory_argv(entry, rust, args):
    return ([str(entry), *args, "--memory-fd", "{fd}"] if rust else
            [sys.executable, "-S", str(HERE / "baseline_memory.py"), str(entry), "{fd}", *args])


def assert_damage(pty, count):
    data = pty.receive()
    assert len(data) == 8 and struct.unpack("<Q", data)[0] == count, data


def bitmap_matches(frame, text, x, y, font, scale=1):
    def pixel(xx, yy):
        at = (320 * yy + xx) * 3
        return frame[at:at + 3]

    for char in text.upper():
        bg = pixel(x + 5 * scale, y)
        for column, bits in enumerate(bytes.fromhex(font[char])):
            for row in range(7):
                if (pixel(x + column * scale, y + row * scale) != bg) != bool(bits & (1 << row)):
                    return False
        x += 6 * scale
    return True


def sample(frame, x, y):
    at = (320 * y + x) * 3
    return frame[at:at + 3]


def collage_font(face="CARD_LABELS"):
    from ast import literal_eval
    glyphs = literal_eval(re.search(rf"const {face}: [^=]*= &(\[.*?\]);",
                                  (HERE / "assets/collage-type.rs").read_text(), re.S)[1])
    masks = (HERE / "assets/collage-type.bin").read_bytes()
    return glyphs, masks


def files_name_y(label, slot):
    glyphs, masks = collage_font()
    rows = set()
    for char in label:
        start, w, h = glyphs[ord(char) - 32]
        rows.update(row for row in range(h) if any(masks[start + row*w:start + (row+1)*w]))
    top = 67 + slot * 21
    return top + (19 - (max(rows) - min(rows) + 1)) // 2 - min(rows)


def collage_letters(frame, label, x, y, face="CARD_LABELS", light_ink=False, *, quiet=False):
    glyphs, masks = collage_font(face)
    cutoff = 150 if face == "STATUS_LETTERS" or quiet else 74
    for char in label:
        start, w, h = glyphs[ord(char) - 32]
        for row in range(h):
            for col in range(w):
                if masks[start + row*w + col] >= 235 and ((max(sample(frame, x+col, y+row)) >= cutoff) != light_ink):
                    return False
        x += w
    return True


def reader_letters(frame, label, x, y, bitmap):
    for ch in label:
        lower = 'a' <= ch <= 'z'
        glyphs = bitmap["terminal_lowercase"] if lower else bitmap["font"]
        bits = bytes.fromhex(glyphs[ch])
        for col, column in enumerate(bits):
            for row in range(8 if lower else 7):
                if (max(sample(frame, x+col, y+row)) < 74) != bool(column & (1 << row)):
                    return False
        x += 6
    return True


def check_highlight(frame, top, height, edge_rail=False, accent=None):
    if accent is None: accent = sample(frame, 3, 156)
    background = sample(frame, 0, top)
    right = 315 if edge_rail else 317
    assert accent != background
    for y in (top, top + height - 1):
        assert sample(frame, 2, y) == sample(frame, right, y) == accent, (top, height, y)
        for x in ((0, 1) if edge_rail else (0, 1, 318, 319)):
            assert sample(frame, x, y) == background, (top, height, x, y)
    assert sample(frame, right, top - 1) == sample(frame, right, top + height) == background


def collage_selection(frame):
    def teal(x, y):
        r,g,b = sample(frame, x, y)
        return g > r + 24 and b > r + 14
    return [sum(teal(x, y) for x in range(left, left + width) for y in range(112,164)) > 800
            for left, width in ((15, 74), (90, 73), (164, 73), (237, 75))]


def use_collage(work):
    """Opt visual checks into the layout whose geometry they assert."""
    settings = work / "cardputer-zero-ui"
    settings.mkdir(exist_ok=True)
    (settings / "config.ini").write_text("[display]\nlayout=collage\n")


def verify_home_menu(rust, work):
    config = work / "home-options.ini"
    image = work / "home.png"
    env = dict(os.environ, HOME=str(work), XDG_CONFIG_HOME=str(work), XDG_STATE_HOME=str(work))
    def render(options=""):
        image.unlink(missing_ok=True)
        command = [rust, "--demo", "home", "--snapshot", image, "--config", config]
        if options.startswith("[display]\n"):
            options = options.removeprefix("[display]\n")
        config.write_text("[display]\nlayout=collage\n"+options)
        subprocess.run(command, env=env, check=True)
        return png_rgb(image)
    dark = render()
    assert collage_selection(dark) == [True,False,False,False]
    light = render("[display]\nhome_theme=light\n")
    assert sum(sample(dark, 2, 2)) < 110
    assert sum(sample(light, 2, 2)) > 600
    assert collage_selection(light) == [True,False,False,False]
    assert sum(sum(sample(dark, x, y)) > 450 for x in range(110,210) for y in range(37,77)) > 1500, "torn-paper title is missing"
    hidden = render("[status]\nvisible=no\n")
    assert dark[22*960:] == hidden[22*960:], "Only system status should hide"
    assert dark[:22*960] != hidden[:22*960]
    settings = render("[navigation]\ndefault_item=settings\n")
    assert collage_selection(settings) == [False,False,False,True]
    assert dark[:94*960] == settings[:94*960], "focus must not change the title"


def verify_layouts(fixture, work):
    work.mkdir()
    config = work / "appearance.ini"
    png = work / "frame.png"
    config.write_text("[navigation]\nstart_screen=home\ndefault_item=settings\n")
    env = {"CZ_TEST_MEMORY_IMAGE": str(png),
           "DBUS_SYSTEM_BUS_ADDRESS": f"unix:path={work / 'no-system-bus'}"}
    args = ["--config", str(config)]
    def capture(ui, key=None):
        if key is not None:
            ui.send(key)
        assert len(ui.receive()) == 8
        return png_rgb(png)
    def is_retro(frame, light):
        bar = sample(frame, 8, 160)
        bg = sample(frame, 2, 2)
        assert (sum(bg) > 600) == light
        assert (bar[1] > bar[0] + 24) and sum(bar) != sum(bg)
    def is_collage(frame, light):
        assert (sum(sample(frame, 2, 2)) > 600) == light
        assert collage_selection(frame) == [False, False, False, True]
    with Pty(memory_argv(fixture, True, args), work, pixels=True, env_extra=env) as ui:
        first = capture(ui)
        is_retro(first, False)
        capture(ui, b"\r")
        retro_appearance = capture(ui, b"x\r")
        collage_appearance = capture(ui, b"c")
        assert retro_appearance != collage_appearance
        assert sum(sample(retro_appearance, 20, 10)) > 80, "Retro header is visible"
        assert sample(retro_appearance, 2, 24) != sample(retro_appearance, 0, 24), "Retro selected row"
        assert sample(collage_appearance, 2, 24) != sample(collage_appearance, 17, 48), "Collage paper"
        capture(ui, b"x")
        capture(ui, b"c")
        capture(ui, b"b")
        is_collage(capture(ui, b"b"), True)
        assert ui.process.poll() is None
        assert (work / "cardputer-zero-ui/layout").read_text() == "collage\n"
        assert (work / "cardputer-zero-ui/palette").read_text() == "light\n"
    with Pty(memory_argv(fixture, True, args), work, pixels=True, env_extra=env) as ui:
        is_collage(capture(ui), True)
        capture(ui, b"\r")
        capture(ui, b"x\r")
        capture(ui, b"c")
        capture(ui, b"b")
        is_retro(capture(ui, b"b"), True)
        assert (work / "cardputer-zero-ui/palette").read_text() == "light\n"

def verify_apps(rust, fixture_binary, work):
    use_collage(work)
    fixture = work / "apps.txt"
    long_label = "abcdefghijklmnopqrstuvwxyz123456"
    names = ["Files", "Terminal", "Notes", "Clock", "Monitor", long_label]
    names += [f"App {n:02}" for n in range(7, 21)]
    fixture.write_text("\n".join(names) + "\n")
    config = work / "apps.ini"
    config.write_text("[display]\nlayout=collage\n[navigation]\nstart_screen=apps\n")
    list_config = work / "list.ini"
    list_config.write_text("[display]\nlayout=collage\n[navigation]\napps_view=list\n")
    args = ["--demo", "apps", "--fixture", str(fixture)]
    png = work / "apps-live.png"
    snapshots = {}
    isolated = dict(os.environ, HOME=str(work), XDG_CONFIG_HOME=str(work), XDG_STATE_HOME=str(work))
    for name, options in (("grid", []), ("list", ["--config", str(list_config)])):
        path = work / f"apps-{name}.png"
        subprocess.run([rust, *args, *options, "--snapshot", path], env=isolated, check=True)
        snapshots[name] = png_rgb(path)

    def capture(ui, keys=None):
        if keys is not None:
            ui.send(keys)
        assert len(ui.receive()) == 8
        return png_rgb(png)

    from ast import literal_eval
    glyphs = literal_eval(re.search(r"const CARD_LABELS: [^=]*= &(\[.*?\]);",
                                   (HERE / "assets/collage-type.rs").read_text(), re.S)[1])
    masks = (HERE / "assets/collage-type.bin").read_bytes()

    def letter(c):
        return glyphs[ord(c) - 32]

    def measure(label):
        return sum(letter(c)[1] for c in label)

    def fit(label, room):
        if measure(label) <= room:
            return label
        end = 0
        while measure(label[:end+1] + "...") <= room:
            end += 1
        return label[:end] + "..."

    def label_at(frame, label, x, y):
        ink = 0
        for c in label:
            at, w, h = letter(c)
            for row in range(h):
                for col in range(w):
                    if masks[at+row*w+col] >= 235:
                        assert max(sample(frame, x+col, y+row)) < 74, (label, x, y, col, row)
                        ink += 1
            x += w
        assert ink

    def teal(frame, x, y):
        r,g,b = sample(frame, x, y)
        return g > r + 22 and b > r + 11

    def list_highlight(frame, slot):
        y = 65 + slot * 26
        assert all(teal(frame, x, y) for x in (18, 160, 302)), "highlight must span the paper row"

    grid_source = (HERE / "collage-apps.rs").read_text()

    def metric(name):
        return int(re.search(rf"const {name}: [^=]*= (\d+);", grid_source)[1])

    grid_x, grid_y, grid_w, grid_h = map(metric, ("GRID_LEFT", "BODY_TOP", "GRID_W", "GRID_H"))
    cy = metric("STICKER_Y")
    columns = int(re.search(r"const PIXEL_APP_COLUMNS: usize = (\d+);",
                            (HERE / "state.rs").read_text())[1])
    assert columns == 5
    assert grid_x <= 14 and 300 <= grid_x + grid_w*columns <= 307, "grid should use the paper width"
    assert grid_w <= 80 and grid_h <= 50, "grid spacing should remain compact"

    def grid_origin(slot):
        return grid_x + (slot % columns)*grid_w, grid_y + (slot // columns)*grid_h

    def grid_label(frame, slot, value):
        left, top = grid_origin(slot)
        label = fit(value, metric("STICKER_LABEL_W"))
        x = left + grid_w//2 - (measure(label) + 1) // 2
        label_at(frame, label, x, top + cy + 1)

    def grid_highlight(frame, slot):
        left, top = grid_origin(slot)
        # Full-strength teal marks the cutout's face. Use the pixel count
        # rather than a fixed point: the sticker follows app-specific ink.
        rows = [[x for x in range(grid_w) if teal(frame, left+x, top+y)] for y in range(grid_h)]
        count = sum(map(len, rows))
        if count > 100:
            assert all(not row or (min(row) >= 3 and max(row) <= grid_w-4) for row in rows)
            assert not rows[0] and not rows[-1]
            assert max(map(len, rows[:cy-3])) <= 26, "the icon must not have a tile-width backing"
            assert max(map(len, rows[cy:])) > 20, "the backing should grow to fit the name"
        return count > 100

    with Pty(memory_argv(fixture_binary, True, args), work, pixels=True,
             env_extra={"CZ_TEST_MEMORY_IMAGE": str(png)}) as ui:
        top = capture(ui)
        assert top == snapshots["grid"]
        for slot, name in enumerate(names[:2*columns]):
            grid_label(top, slot, name)
        assert grid_highlight(top, 0)
        right = capture(ui, b"c")
        assert grid_highlight(right, 1) and not grid_highlight(right, 0)
        row_two = (grid_y + grid_h)*960
        assert top[row_two:] == right[row_two:], "focus must not disturb the other sticker row"
        assert top[:55*960] == right[:55*960], "navigation must leave the status and header untouched"
        fifth = capture(ui, b"ccc")
        grid_label(fifth, 4, "Monitor")
        assert grid_highlight(fifth, 4)
        tenth = capture(ui, b"x")
        grid_label(tenth, 9, "App 10")
        assert grid_highlight(tenth, 9)
        assert capture(ui, b"f") == fifth
        assert capture(ui, b"zzz") == right
        bottom = capture(ui, b"x")
        grid_label(bottom, 6, "App 07")
        assert grid_highlight(bottom, 6)
        scrolled = capture(ui, b"x")
        grid_label(scrolled, 6, "App 12")
        assert grid_highlight(scrolled, 6)
        assert sample(scrolled, 308, 57) != sample(top, 308, 57)
        listing = capture(ui, b"v")
        label_at(listing, "App 10", 43, 60)
        label_at(listing, "App 12", 43, 112)
        list_highlight(listing, 2)
        assert sample(listing, 308, 85) != sample(listing, 318, 85)
        moved = capture(ui, b"f")
        list_highlight(moved, 2)
        assert capture(ui, b"x") == listing
        last = capture(ui, b"x" * 20)
        label_at(last, "App 20", 43, 138)
        list_highlight(last, 3)
        assert sample(last, 308, 154) != sample(listing, 308, 154)
        ui.send(b"\r")
        assert ui.drain() == b"", "Apps demo fixture must remain display-only"

    with Pty(memory_argv(fixture_binary, True, [*args, "--config", str(list_config)]), work, pixels=True,
             env_extra={"CZ_TEST_MEMORY_IMAGE": str(png)}) as ui:
        assert capture(ui) == snapshots["list"]

    with Pty([rust, *args, "--renderer", "ansi"], work, size=(40, 14)) as ui:
        ui.until(b"Files")
        ui.send(b"cxx")
        ui.until(b"abcdefghij...")
        ui.send(b"v")
        ui.until(long_label.encode())

    cursor = re.compile(rb"\x1b\[(\d+);(\d+)H")
    sgr = re.compile(rb"\x1b\[[0-9;]*m")
    base = b"\x1b[0;32;40;1m"
    selected = b"\x1b[0;30;102m"
    for cols, lines in ((40, 14), (64, 21)):
        with Pty([rust, *args, "--config", list_config, "--renderer", "ansi"], work,
                 size=(cols, lines)) as ui:
            rows = {}

            def read_rows(output):
                parts = cursor.split(output)
                for row, column, contents in zip(parts[1::3], parts[2::3], parts[3::3]):
                    assert int(column) == 1
                    assert len(sgr.sub(b"", contents)) == cols, (cols, row, contents)
                    rows[int(row)] = contents

            def check_selection(row, label):
                entry = b" > " + label
                assert rows[row] == (base + b" " + selected + entry.ljust(cols - 2) + base + b" ")

            read_rows(ui.until(b"Switch") + ui.drain())
            assert len(rows) == lines
            assert rows[1].endswith(selected + b"[LIST]")
            check_selection(4, b"Files")
            assert sgr.sub(b"", rows[lines - 2]).endswith(b"v")
            if cols == 64:
                assert long_label.encode() in rows[14]
            ui.send(b"x" * 19)
            read_rows(ui.until(b" > App 20") + ui.drain())
            check_selection(4 + 2 * ((lines - 4) // 2 - 1), b"App 20")
            assert sgr.sub(b"", rows[4]).endswith(b"^")
            assert sgr.sub(b"", rows[lines - 2]).endswith(b" ")

    # Exercise the installed Files entry and persisted view through both presenters.
    (work / "Documents").mkdir()
    real = ["--config", str(config)]
    with Pty([rust, *real, "--renderer", "ansi"], work) as ui:
        ui.until(b"[GRID]")
        ui.send(b"\r")
        ui.until(b"Documents")
        ui.send(b"b")
        ui.until(b"[GRID]")
        ui.send(b"v")
        ui.until(b"[LIST]")
        ui.send(b"\r")
        ui.until(b"Documents")
        ui.send(b"b")
        ui.until(b"[LIST]")
        ui.send(b"\x1b")
        ui.until(b"BAT")
    assert (work / "cardputer-zero-ui/view").read_bytes() == b"list\n"
    config.write_text("[display]\nlayout=collage\n[navigation]\nstart_screen=apps\n[status]\nvisible=no\n")
    with Pty(memory_argv(fixture_binary, True, real), work, pixels=True,
             env_extra={"CZ_TEST_MEMORY_IMAGE": str(png)}) as ui:
        listed = capture(ui)
        label_at(listed, "Files", 43, 60)
        list_highlight(listed, 0)
        assert not teal(listed, 308, 57)
        next_row = capture(ui, b"x")
        list_highlight(next_row, 1)
        assert not teal(next_row, 18, 65)
        assert capture(ui, b"f") == listed
        for app_screen in (listed, None):
            if app_screen is None:
                app_screen = capture(ui, b"v")
                grid_label(app_screen, 0, "Files")
            opened = capture(ui, b"\r")
            assert any(collage_letters(opened, "Documents", 43, files_name_y("Documents", row)) for row in range(4))
            assert capture(ui, b"b") == app_screen
        assert capture(ui, b"\x1b") != app_screen
    assert (work / "cardputer-zero-ui/view").read_bytes() == b"grid\n"


def verify_files(rust, fixture_binary, work):
    use_collage(work)
    home = work / "field-kit"
    home.mkdir()
    for name in ("Archive", "Documents", "Downloads", "Manuals", "Projects", "Reference"):
        (home / name).mkdir()
    for n in range(6):
        (home / f"report-{n}.txt").touch()
    filename = "A-very-long-field-notes-with-initial-observations-and-calibration-log.txt"
    (home / "Projects" / filename).write_text("".join(f"Survey line {n:02}\n" for n in range(1, 22)))
    env = dict(os.environ, HOME=str(home), XDG_CONFIG_HOME=str(work), XDG_STATE_HOME=str(work))
    snapshot = work / "files.png"
    subprocess.run([rust, "--demo", "files", "--snapshot", snapshot], env=env, check=True)
    expected = png_rgb(snapshot)
    frame = work / "files-live.png"
    bitmap = json.loads((HERE / "assets/bitmap.json").read_text())

    def clipped(width):
        tail = (width - 3) // 2
        return filename[:width - 3 - tail] + "..." + filename[-tail:]

    def capture(ui, keys=None):
        if keys:
            ui.send(keys)
        assert len(ui.receive()) == 8
        return png_rgb(frame)

    with Pty(memory_argv(fixture_binary, True, ["--demo", "home"]), work, pixels=True,
             env_extra={"HOME": str(home), "CZ_TEST_MEMORY_IMAGE": str(frame)}) as ui:
        capture(ui)
        launcher = capture(ui, b"\r")
        top = capture(ui, b"\r")
        assert top == expected
        def teal(x, y, pixels):
            r, g, b = sample(pixels, x, y)
            return g > r + 22 and b > r + 11

        assert collage_letters(top, "Files", 33, 30)
        assert collage_letters(top, "Archive", 43, files_name_y("Archive", 0))
        assert all(teal(x, 74, top) for x in (18, 160, 302))
        assert not teal(302, 95, top)

        def check_padding(pixels, slot):
            top_edge = 67 + slot * 21
            bottom_edge = top_edge + 18
            ink = [y for y in range(top_edge - 1, bottom_edge + 2)
                   if any(max(sample(pixels, x, y)) < 110 for x in range(43, 300))]
            above, below = min(ink) - top_edge, bottom_edge - max(ink)
            assert min(above, below) >= 2 and abs(above - below) <= 1, (above, below)

        check_padding(top, 0)
        assert len(ui.drain()) == 0, "unchanged Files frame should stay idle"
        parent = capture(ui, b"xxxx")
        assert collage_letters(parent, "Projects", 43, files_name_y("Projects", 2))
        assert all(teal(x, 116, parent) for x in (18,160,302))
        check_padding(parent, 2)
        assert sample(top, 308, 67) != sample(parent, 308, 67)
        child = capture(ui, b"c")
        assert collage_letters(child, filename[:9], 43, files_name_y(filename, 0))
        assert any(collage_letters(child, ".txt", x, files_name_y(filename, 0)) for x in range(180, 280))
        opened = capture(ui, b"\r")
        assert reader_letters(opened, "Survey line 01", 17, 66, bitmap)
        assert reader_letters(opened, "Survey line 11", 17, 146, bitmap)
        scrolled = capture(ui, b"xxxxx")
        assert reader_letters(scrolled, "Survey line 06", 17, 66, bitmap)
        assert capture(ui, b"\x1b") == child
        assert capture(ui, b"z") == parent
        assert capture(ui, b"b") == launcher

    with Pty([rust, "--demo", "home", "--renderer", "ansi"], work, size=(40, 14),
             env_extra={"HOME": str(home)}) as ui:
        ui.until(b"BAT")
        ui.send(b"\r\r")
        ui.until(b"Archive")
        ui.send(b"xxxx")
        ui.until(b"Projects")
        ui.send(b"c")
        ui.until(clipped(34).encode())
        ui.send(b"\r")
        ui.until(b"Survey line 01")
        ui.send(b"x" * 10)
        ui.until(b"Survey line 17")
        ui.send(b"\x1b")
        ui.until(clipped(34).encode())
        ui.send(b"z")
        ui.until(b"Projects")
        ui.send(b"\r")
        ui.until(clipped(34).encode())
        ui.send(b"b")
        ui.until(b"[GRID]")


def paper_matches(frame, label, x, top, face="CARD_LABELS", *, quiet=False):
    return any(collage_letters(frame, label, x, y, face, quiet=quiet) for y in range(top - 7, top + 8))


def paper_highlight(frame, top, height):
    y = top + height // 2
    def teal(x):
        r, g, b = sample(frame, x, y)
        return g > r + 22 and b > r + 11
    assert teal(17) and teal(302) and sum(map(teal, range(17, 303))) >= 195, y


def lock_clock_matches(frame, clock, suffix=""):
    from ast import literal_eval
    glyphs = literal_eval(re.search(r"const DIGITS: [^=]*= &(\[.*?\]);",
                                  (HERE / "assets/collage-clock.rs").read_text(), re.S)[1])
    bits = (HERE / "assets/collage-clock.bin").read_bytes()
    shapes = [glyphs["0123456789:".index(ch)] for ch in clock]
    letters, _ = collage_font()
    extra = 7 + sum(letters[ord(ch)-32][1] for ch in suffix) if suffix else 0
    x = (320 - sum(w for _, w, _ in shapes) - extra) // 2
    for at, width, height in shapes:
        y = 49 + (54 - height)//2
        for row in range(height):
            for col in range(width):
                if bits[at + row*width + col] >= 235 and max(sample(frame,x+col,y+row)) >= 74:
                    return False
        x += width
    return not suffix or collage_letters(frame, suffix, x+7, 79, quiet=True)


def verify_lock(fixture_binary, work):
    use_collage(work)
    image = work / "lock-live.png"
    config = work / "lock.ini"
    env = {"CZ_TEST_MEMORY_IMAGE": str(image)}

    def start(demo=True):
        args = ["--config", str(config)]
        if demo: args += ["--demo", "home"]
        return Pty(memory_argv(fixture_binary, True, args),
                   work, pixels=True, managed=not demo, env_extra=env)

    def shots(ui, keys=None):
        if keys is not None: ui.send(keys)
        report = ui.receive()
        assert len(report) == 8
        return png_rgb(image), int.from_bytes(report, "little")

    def label(frame, value, y, face="CARD_LABELS", *, quiet=False):
        glyphs, _ = collage_font(face)
        x = (320 - sum(glyphs[ord(ch)-32][1] for ch in value))//2
        assert paper_matches(frame, value, x, y, face, quiet=quiet), value

    for theme, clock in (("dark", "24h"), ("light", "12h")):
        config.write_text(f"[display]\nlayout=collage\nhome_theme={theme}\nclock={clock}\nlock_timeout_seconds=0\n")
        with start() as ui:
            home, _ = shots(ui)
            locked, _ = shots(ui, b"l")
            assert paper_matches(locked, "Locked", 34, 33)
            assert lock_clock_matches(locked, "02:15", "AM" if clock == "12h" else "")
            label(locked, "Tue  21 Jan 2025", 103, quiet=True)
            assert sample(locked, 160, 123)[1] > sample(locked, 160, 123)[0] + 25
            label(locked, "Tab  then  Enter", 126)
            (work / f"{theme}-lock.png").write_bytes(image.read_bytes())
            ui.send(b"\r")
            assert not ui.drain()
            armed, damage = shots(ui, b"\t")
            assert damage == 228*24*2
            label(armed, "Enter  to unlock", 126)
            assert locked[:120*960] == armed[:120*960]
            (work / f"{theme}-armed.png").write_bytes(image.read_bytes())
            assert shots(ui, b"\r")[0] == home

    config.write_text("[display]\nlayout=collage\nlock_timeout_seconds=0\n[status]\nvisible=no\n")
    with start(demo=False) as ui:
        shots(ui)
        locked, _ = shots(ui, b"l")
        label(locked, "Shift+S  Sign out", 147, "STATUS_LETTERS")
        confirm, _ = shots(ui, b"S")
        label(confirm, "Sign out of this session?", 147, "STATUS_LETTERS")
        label(confirm, "Enter  Sign out   /   Esc  Cancel", 126)
        (work / "managed-signout.png").write_bytes(image.read_bytes())
        assert shots(ui, b"\x1b")[0] == locked
        shots(ui, b"S")
        ui.send(b"\r")
        ui.expected_exit = 75
        assert ui.process.wait(timeout=3) == 75

    config.write_text("[display]\nlayout=collage\nlock_timeout_seconds=1\n[status]\nvisible=no\n")
    with start() as ui:
        home, _ = shots(ui)
        locked, _ = shots(ui, b"l")
        assert len(set(locked[:21*960][::3])) == 1, "status off must hide Lock status"
        blank, _ = shots(ui)
        assert not any(blank)
        assert shots(ui, b"\t")[0] == locked, "wake must consume the Tab key"
        ui.send(b"\r")
        assert not ui.drain()
        shots(ui, b"\t")
        assert shots(ui, b"\r")[0] == home


def verify_settings(rust, fixture_binary, work):
    use_collage(work)
    isolated = dict(os.environ, HOME=str(work), XDG_CONFIG_HOME=str(work), XDG_STATE_HOME=str(work))
    snapshots = {}
    for name in ("home", "settings", "wifi", "timezone", "updates"):
        path = work / f"{name}.png"
        subprocess.run([rust, "--demo", name, "--snapshot", path], env=isolated, check=True)
        snapshots[name] = png_rgb(path)

    path = work / "settings-live.png"
    env = {"CZ_TEST_MEMORY_IMAGE": str(path)}

    def capture(ui, keys=None):
        if keys is not None:
            ui.send(keys)
        assert len(ui.receive()) == 8
        return png_rgb(path)

    def check(frame, title, labels, focus):
        assert paper_matches(frame, title, 33, 27)
        for row, label in enumerate(labels):
            y = 47 + row * 19
            assert paper_matches(frame, label, 22, y), label
            if row == focus:
                paper_highlight(frame, y, 19)
            else:
                r, g, _ = sample(frame, 17, y+9)
                assert r > g
        return frame

    root = ("Wi-Fi", "Appearance", "Date & time", "Lock & sleep", "Updates")
    prefs = ("Layout", "Palette", "Retro accent", "Bright text", "Home / lock status", "Apps view")
    with Pty(memory_argv(fixture_binary, True, ["--demo", "settings"]), work, pixels=True,
             env_extra=env) as ui:
        assert check(capture(ui), "Settings", root, 0)[22*320*3:] == snapshots["settings"][22*320*3:]
        assert capture(ui, b"\r")[22*320*3:] == snapshots["wifi"][22*320*3:]
        assert capture(ui, b"\x1b")[22*320*3:] == snapshots["settings"][22*320*3:]
        check(capture(ui, b"x\r"), "Appearance", prefs[:5], 0)
        check(capture(ui, b"x"), "Appearance", prefs[:5], 1)
        check(capture(ui, b"xxxx"), "Appearance", prefs[1:], 4)
        check(capture(ui, b"\x1b"), "Settings", root, 1)
        check(capture(ui, b"x\r"), "Date & time", ("Clock format", "Timezone"), 0)
        assert capture(ui, b"x\r")[22*320*3:] == snapshots["timezone"][22*320*3:]
        check(capture(ui, b"\x1b"), "Date & time", ("Clock format", "Timezone"), 1)
        check(capture(ui, b"\x1b"), "Settings", root, 2)
        check(capture(ui, b"x\r"), "Lock & sleep", ("Screen timeout", "Lock timeout"), 0)
        check(capture(ui, b"\x1b"), "Settings", root, 3)
        assert capture(ui, b"x\r")[22*320*3:] == snapshots["updates"][22*320*3:]
        check(capture(ui, b"\x1b"), "Settings", root, 4)
        assert capture(ui, b"\x1b")[22*320*3:] == snapshots["home"][22*320*3:]

    config = work / "settings.ini"
    config.write_text("[display]\nlayout=collage\n[navigation]\nstart_screen=settings\n[status]\nvisible=no\n[session]\nsignout_seconds=3599\n")
    with Pty(memory_argv(fixture_binary, True, ["--config", str(config)]), work,
             pixels=True, managed=True, env_extra=env) as ui:
        capture(ui)
        fixed = capture(ui, b"xxx\rxx")
        check(fixed, "Lock & sleep", ("Screen timeout", "Lock timeout", "Sign-out timeout"), 2)
        value = "3599 s (config)"
        glyphs, _ = collage_font("STATUS_LETTERS")
        x = 296 - sum(glyphs[ord(c) - 32][1] for c in value)
        assert paper_matches(fixed, value, x, 85, "STATUS_LETTERS")
        assert len(ui.drain()) == 0
        ui.send(b"c")
        assert len(ui.drain()) == 0, "a config-managed preference must not change"


def verify_wifi(rust, fixture_binary, work):
    # Any attempt by demo or snapshot to reach the system bus would hit this
    # listener instead of the host's real NetworkManager.
    with socket.socket(socket.AF_UNIX) as bus:
        path = work / "wifi-test-bus"
        bus.bind(str(path))
        bus.listen()
        env = {"DBUS_SYSTEM_BUS_ADDRESS": f"unix:path={path}"}
        for geometry in ((64, 21), (63, 20), (40, 14)):
            with Pty([rust, "--demo", "settings", "--renderer", "ansi"],
                     work, size=geometry, env_extra=env) as ui:
                assert b"Wi-Fi" in ui.until(b"Open")
                ui.send(b"\r")
                initial = ui.until(b"Back")
                assert b"Saved Networks" in initial and b"Guest: Loft" in initial and b"Workshop" in initial
                assert b"Saved network" in initial and b"Other" in initial
                ui.send(b"xx\r")
                ui.until(b"Wi-Fi password")
                ui.send(b"a")
                ui.until(b"*")
                ui.send(b"\r")
                ui.until(b"Use 8-63 characters")
                ui.send(b"\x1b")
                ui.until(b"Workshop")
                secret = b"fxzcblvS:pw"
                ui.send(b"\r" + secret + b"\x7f")
                masked = ui.until(b"*" * (len(secret) - 1))
                assert secret not in masked
                ui.send(b"\r")
                assert secret not in ui.until(b"Connection failed")
                ui.send(b"\r" + secret + b"\r")
                assert secret not in ui.until(b"Connected")
                ui.send(b"\t")
                ui.until(b"Saved Networks")
                ui.send(b"x\r")
                ui.until(b"Connected")
                ui.send(b"xxx")
                ui.until(b"Saved network")
                ui.send(b"\r")
                ui.until(b"Connected")
                ui.send(b"\r")
                ui.until(b"Disconnect from")
                ui.send(b"\r")
                ui.until(b"Disconnected")
                ui.send(b"\t")
                ui.until(b"Saved Networks")
                ui.send(b"\r")
                ui.until(b"Travel Wi-Fi")
                ui.send(b"xx\rx\r")
                confirmation = ui.until(b"Forget saved profile?")
                assert b"Travel Wi-Fi" in confirmation + ui.drain()
                ui.send(b"\x1b")
                ui.until(b"Connect unavailable")
                ui.send(b"\r\r")
                ui.until(b"Forgot saved profile")
                ui.send(b"\x1b")
                ui.until(b"Guest: Loft")
                ui.send(b"\x1b")
                ui.until(b"Settings")

        snapshot = work / "wifi.png"
        subprocess.run([rust, "--demo", "wifi", "--snapshot", snapshot], check=True,
                       env=dict(os.environ, **env))
        initial = png_rgb(snapshot)
        frame = work / "wifi-live.png"
        masked_frames = []
        for secret in (b"fxzcblvS:pw", b"another-key"):
            with Pty(memory_argv(fixture_binary, True, ["--demo", "settings"]), work,
                     pixels=True, env_extra=dict(env, CZ_TEST_MEMORY_IMAGE=str(frame))) as ui:
                assert_damage(ui, 108_800)
                ui.send(b"\r")
                assert_damage(ui, 108_800)
                assert png_rgb(frame)[22*320*3:] == initial[22*320*3:]
                paper_highlight(initial, 47, 24)
                ui.send(b"xx\r")
                ui.receive()
                empty = png_rgb(frame)
                paper_highlight(empty, 79, 16)
                ui.send(secret)
                ui.receive()
                masked = png_rgb(frame)
                assert masked != empty
                masked_frames.append(masked)
                ui.send(b"\x1b")
                ui.receive()
                assert png_rgb(frame) != masked
        assert masked_frames[0] == masked_frames[1]

        with Pty(memory_argv(fixture_binary, True, ["--demo", "wifi"]), work, pixels=True,
                 env_extra=dict(env, CZ_TEST_MEMORY_IMAGE=str(frame))) as ui:
            assert_damage(ui, 108_800)
            ui.send(b"\r")
            assert_damage(ui, 108_800)
            paper_highlight(png_rgb(frame), 47, 24)  # Saved profile list.
            ui.send(b"\r")
            assert_damage(ui, 108_800)
            paper_highlight(png_rgb(frame), 65, 19)  # Manage profile actions.
            ui.send(b"x")
            ui.receive()
            actions = png_rgb(frame)
            paper_highlight(actions, 84, 19)
            assert sample(actions, 317, 59) == sample(actions, 318, 59)
        assert not select.select([bus], [], [], 0)[0], "demo or snapshot attempted NetworkManager access"

    prefs = work / "cardputer-zero-ui"
    assert not prefs.exists()
    # Exercise the real worker's unavailable-service path without access to the
    # host bus. The PTY remains usable and Back returns from the Wi-Fi screen.
    config = work / "start-settings.ini"
    config.write_text("[navigation]\nstart_screen=settings\n")
    library_trace = work / "client.trace"
    env = {"DBUS_SYSTEM_BUS_ADDRESS": f"unix:path={work / 'missing-bus'}",
           "LIBNM_CLIENT_DEBUG": "TRACE", "LIBNM_CLIENT_DEBUG_FILE": str(library_trace),
           "G_DBUS_DEBUG": "all"}
    with Pty([rust, "--config", str(config), "--renderer", "ansi"], work, env_extra=env) as ui:
        ui.until(b"Networks")
        ui.send(b"\r")
        output = ui.until(b"NetworkManager unavailable")
        ui.send(b"\x1b")
        output += ui.until(b"Networks")
    assert not library_trace.exists() and b"GDBus-debug" not in output


def popup_matches(frame, title):
    glyphs, _ = collage_font()
    x = 160 - sum(glyphs[ord(ch)-32][1] for ch in title)//2
    return sample(frame, 82, 70) == bytes((255, 239, 189)) and paper_matches(frame, title, x, 70)


def verify_system(rust, work):
    work.mkdir()
    for palette in ("dark", "light"):
        image = work / f"{palette}-system.png"
        config = work / "system.ini"
        config.write_text(f"[display]\nlayout=collage\nhome_theme={palette}\n")
        subprocess.run([rust,"--demo","system","--config",config,"--snapshot",image],check=True)
        frame = png_rgb(image)
        assert (sum(sample(frame,2,2)) > 600) == (palette == "light")
        for text,x,y in (("System",33,27),("Battery",24,53),("Wi-Fi",24,85),("Uptime",24,118)):
            assert paper_matches(frame,text,x,y), text
        yellow=sample(frame,17,60)
        assert yellow[0] > yellow[1]+12 and yellow[1] > yellow[2]+35
        assert max(sample(frame,84,97)) < 74 and max(sample(frame,96,97)) > 74, "3/4 signal bars"
        for text,y in (("78%",53),("Workshop WiFi",85),("2h 14m",118)):
            glyphs,_ = collage_font()
            x = 289-sum(glyphs[ord(ch)-32][1] for ch in text)
            assert paper_matches(frame,text,x,y), text


def verify_store(fixture_binary, work):
    # Exercise both protocol shapes with a long catalogue title, a details
    # command, and a short second item. The app, not the renderer, owns focus.
    work.mkdir()
    app = work / "cardputer-zero-store"
    app.write_text("""#!/usr/bin/python3 -IB
import os
import socket
link = socket.socket(fileno=0)
link.sendall(b"CZAPP 1 store 1.0-alpha")
focus = 0
legacy = True
name = "W" * 32
for packet in iter(lambda: link.recv(256), b""):
    if packet == b"K d":
        focus = 1
    if packet == b"K r":
        legacy = False
    if packet == b"K u":
        focus = 0
    if packet == b"K e" and not legacy:
        rows = ["A 1", name, "Available 1.0-alpha", "Installed --",
                "Description line", "", "", "", "", "Awaiting action", "sudo example"]
    elif packet.startswith(b"V ") or packet.startswith(b"K "):
        if legacy:
            rows = ["S 0 2", "Test catalogue", "App description", "",
                    f"{int(focus == 0)}Files 1.0-alpha|Available",
                    f"{int(focus == 1)}Store 1.0-alpha|Installed"]
        else:
            rows = ["L 0 2", "Test catalogue", f"{int(focus == 0)}{name}", f"{int(focus == 1)}Short title"]
    else:
        continue
    link.sendall("\\n".join(rows).encode())
""")
    app.chmod(0o755)
    bitmap = json.loads((HERE / "assets/bitmap.json").read_text())
    image = work / "store.png"
    env = {"CZ_TEST_APPS_DIR": str(work), "CZ_TEST_MEMORY_IMAGE": str(image)}
    for palette in ("dark", "light"):
        config = work / "store.ini"
        config.write_text(f"[display]\nlayout=collage\nhome_theme={palette}\n")
        with Pty(memory_argv(fixture_binary, True, ["--demo", "apps", "--config", str(config)]), work,
                 pixels=True, env_extra=env) as ui:
            def expect(test, key=None):
                if key: ui.send(key)
                deadline = time.monotonic()+3
                while True:
                    ui.receive(max(.01,deadline-time.monotonic()))
                    try:
                        frame=png_rgb(image)
                        if test(frame): return frame
                    except (AssertionError,struct.error,zlib.error):
                        if time.monotonic() >= deadline: raise
                    if time.monotonic() >= deadline: raise AssertionError("Store render did not arrive")
            assert_damage(ui, 108_800)
            is_ink = lambda f,x,y: max(sample(f,x,y)) < 74
            legacy = expect(lambda f: paper_matches(f,"Files 1.0-alpha",22,63),b"cc\r")
            assert (sum(sample(legacy,2,2)) > 600) == (palette == "light")
            paper_highlight(legacy,61,17)
            moved = expect(lambda f: sample(f,17,90)[1] > sample(f,17,90)[0]+25,b"x")
            paper_highlight(moved,82,17)
            expect(lambda f: paper_matches(f,"Short title",20,84),b"r")
            marquee = expect(lambda f: is_ink(f,21,68) or is_ink(f,23,67),b"f")
            animated = expect(lambda f: f[61*960:82*960] != marquee[61*960:82*960])
            assert animated[:61*960] == marquee[:61*960] and animated[82*960:] == marquee[82*960:]
            (work / f"{palette}-store-list.png").write_bytes(image.read_bytes())
            detail = expect(lambda f: reader_letters(f,"sudo example",12,141,bitmap),b"\r")
            assert paper_matches(detail,"Store",33,27)
            assert reader_letters(detail,"Description line",12,88,bitmap)
            (work / f"{palette}-store-details.png").write_bytes(image.read_bytes())
            returned = expect(lambda f: sample(f,17,71)[1] > sample(f,17,71)[0]+25,b"\x1b")
            # The long ink run can cover most of the center row; sample the lower paper edge.
            for x in (17,160,302):
                r,g,b = sample(returned,x,79)
                assert g > r+22 and b > r+11


    config.write_text("[display]\nlayout=retro\n")
    with Pty(memory_argv(fixture_binary, True, ["--demo", "apps", "--config", str(config)]),
             work, pixels=True, env_extra=env) as ui:
        font = bitmap["font"]

        def expect(check, key=None):
            if key: ui.send(key)
            deadline = time.monotonic() + 3
            while True:
                ui.receive(max(.01, deadline-time.monotonic()))
                try:
                    pixels = png_rgb(image)
                    if check(pixels): return pixels
                except (AssertionError, struct.error, zlib.error):
                    if time.monotonic() >= deadline: raise
                if time.monotonic() >= deadline: raise AssertionError("Retro Store frame did not arrive")

        assert_damage(ui, 108_800)
        expect(lambda f: bitmap_matches(f, "Files 1.0-alpha", 20, 37, font, 2), b"cc\r")
        start = expect(lambda f: bitmap_matches(f, "WWWW", 20, 37, font, 2), b"r")
        moved = expect(lambda f: f[37*960:51*960] != start[37*960:51*960])
        assert moved[:37*960] == start[:37*960] and moved[51*960:] == start[51*960:]
        detail = expect(lambda f: bitmap_matches(f, "Description line", 20, 79, font), b"\r")
        assert bitmap_matches(detail, "Store", 3, 3, font, 2)
        assert bitmap_matches(detail, "sudo example", 20, 141, font)
        expect(lambda f: not bitmap_matches(f, "Description line", 20, 79, font), b"\x1b")


def verify(baseline, rust, fixture_binary, work):
    config = work / "custom.ini"
    config.write_text("[display]\nforeground=cyan\nclock=12h\nbright=off\n"
                      "[navigation]\ndefault_item=files\n[labels]\napps=Applications\n")
    home = work / "fixture-home"
    home.mkdir()
    (home / "docs").mkdir()
    (home / "docs" / "hello.txt").write_text("Preview\nSecond line\twith a tab\n")
    (home / "empty").touch()

    for size in ((64, 21), (63, 20), (40, 14)):
        for args in (["--demo", "system"], ["--demo", "lock"]):
            frames = []
            for entry in (baseline, rust):
                with Pty([entry, *args, "--renderer", "ansi"], work, size=size,
                         env_extra={"HOME": str(home)}) as pty:
                    frames.append(pty.receive() + pty.drain())
            if frames[0] != frames[1]:
                offset = next((i for i, (a, b) in enumerate(zip(*frames)) if a != b),
                              min(map(len, frames)))
                excerpts = [frame[max(0, offset - 30):offset + 40] for frame in frames]
                raise AssertionError((size, args, offset, excerpts))

    with Pty([rust, "--demo", "home", "--renderer", "pixel"], work) as pty:
        frame = pty.until(b"Apps") + pty.drain()
        assert b"using ANSI" in frame and b"Enter Open" not in frame and b"l Lock" not in frame

    for entry in (baseline, rust):
        with Pty(memory_argv(entry, entry == rust, ["--demo", "home"]), work, pixels=True) as pty:
            assert_damage(pty, 108_800)
            pty.send(b"x")
            def focus_damage():
                assert_damage(pty, 2 * 2 * 190 * 37 if entry == rust else 24_320)
            focus_damage()
            pty.send(b"\x1b[A")
            focus_damage()
            pty.send(b"?")
            assert pty.drain() == b""

    # Verify the Settings entry after unlocking back into Apps and returning Home.
    unchanged = (None, b"\r", b"v", b"\r", b"c", b"c", b"l", b"\t", b"\r", b"z", b"z", b"b", b"b", b"f")
    settings = (b"\r", b"xxxx", b"c")

    def transitions(entry, is_rust, keys):
        frame = work / "live.png"
        images = []
        with Pty(memory_argv(entry, is_rust, ["--demo", "home"]), work, pixels=True,
                 env_extra={"HOME": str(home), "CZ_TEST_MEMORY_IMAGE": str(frame)}) as pty:
            for key in keys:
                if key is not None:
                    pty.send(key)
                report = pty.receive()
                assert len(report) == 8, report
                images.append((report, png_rgb(frame)))
        return images
    after = transitions(fixture_binary, True, unchanged + settings)
    for i in range(len(unchanged), len(after)):
        assert after[i - 1][1] != after[i][1], f"Settings failed to redraw after transition {i}"


    # Round-trip saved settings through both real entry points in the same XDG state.
    config.write_text("[navigation]\nstart_screen=settings\n")
    args = ["--config", str(config)]
    with Pty([rust, *args], work) as pty:
        pty.until(b"Settings")
        pty.send(b"x\rxxc")
        pty.until(b"Amber")
    assert (work / "cardputer-zero-ui/theme").read_bytes() == b"Amber\n"
    with Pty([baseline, *args], work) as pty:
        pty.until(b"Amber")
        pty.send(b"xxxxc")
        pty.until(b"Ice")
    assert (work / "cardputer-zero-ui/theme").read_bytes() == b"Ice\n"
    with Pty([rust, *args], work) as pty:
        pty.until(b"Settings")
        pty.send(b"x\r")
        pty.until(b"Ice")


    # Change the inode after enumeration; a file preview must not open a FIFO.
    race = work / "race"
    race.mkdir()
    target = race / "a.txt"
    target.write_text("Original")
    with Pty([fixture_binary, "--demo", "files"], work, env_extra={"HOME": str(race)}) as pty:
        pty.until(b"a.txt")
        target.unlink()
        os.mkfifo(target)
        pty.send(b"\r")
        pty.until(b"Unsupported file type")
        pty.send(b"z")
        pty.until(b"a.txt")
        target.unlink()
        target.write_bytes(b"start\n" + b"x" * 16384 + b"unreachable")
        pty.send(b"\r")
        output = pty.until(b"Showing first 16 KiB")
        assert b"unreachable" not in output

    symlink = work / "snapshot-link"
    symlink.symlink_to(target)
    before = target.read_bytes()
    result = subprocess.run([rust, "--demo", "home", "--snapshot", symlink], capture_output=True)
    assert result.returncode == 1 and target.read_bytes() == before


if __name__ == "__main__":
    baseline, rust, fixture_binary = (Path(arg).resolve() for arg in sys.argv[1:])
    with tempfile.TemporaryDirectory(prefix="cz-native-ui-") as scratch:
        work = Path(scratch)
        apps_work = work / "apps"
        apps_work.mkdir()
        verify_apps(fixture_binary, fixture_binary, apps_work)
        home_work = work / "home"
        home_work.mkdir()
        verify_home_menu(rust, home_work)
        verify_layouts(fixture_binary, work / "layouts")
        verify_store(fixture_binary, work / "store")
        verify_system(rust, work / "system")
        files_work = work / "files"
        files_work.mkdir()
        verify_files(fixture_binary, fixture_binary, files_work)
        settings_work = work / "settings"
        settings_work.mkdir()
        verify_settings(rust, fixture_binary, settings_work)
        lock_work = work / "lock"
        lock_work.mkdir()
        verify_lock(fixture_binary, lock_work)
        wifi_work = work / "wifi"
        wifi_work.mkdir()
        verify_wifi(rust, fixture_binary, wifi_work)
        verify(baseline, rust, fixture_binary, work)
    print("Apps and Files navigation, grouped Settings, Lock gestures, Wi-Fi fixtures and isolation, pixel and ANSI parity on unchanged screens, fallback and preference round-trip passed")
