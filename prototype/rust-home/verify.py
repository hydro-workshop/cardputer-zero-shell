"""Exercise both actual Home entry points at native geometry and on a PTY."""
import fcntl
import os
from pathlib import Path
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
    def __init__(self, argv, cwd, *, size=(64, 21), pixels=False, env_extra=None):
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
        if env_extra:
            env.update(env_extra)
        self.start = time.monotonic_ns()
        try:
            self.process = subprocess.Popen(argv, cwd=cwd, env=env, stdin=self.slave,
                stdout=self.slave, stderr=self.slave, pass_fds=() if write is None else (write,))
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
                assert result == 0, result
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
                assert b"Wi-Fi" in ui.until(b"Change")
                ui.send(b"f\r")
                initial = ui.until(b"Back")
                assert b"Guest: Loft" in initial and b"Workshop" in initial
                assert b"Saved network" in initial and b"Other" in initial
                ui.send(b"x\r")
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
                ui.until(b"Guest: Loft")
                ui.send(b"\r")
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
                ui.until(b"Guest: Loft")
                ui.send(b"f\r")
                ui.until(b"Travel Wi-Fi")
                ui.send(b"xx\rf\r")
                confirmation = ui.until(b"Forget saved profile?")
                assert b"Travel Wi-Fi" in confirmation + ui.drain()
                ui.send(b"\x1b")
                ui.until(b"Connect (away)")
                ui.send(b"\r\r")
                ui.until(b"Forgot saved profile")
                ui.send(b"\x1b")
                ui.until(b"Guest: Loft")
                ui.send(b"\x1b")
                ui.until(b"Networks")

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
                ui.send(b"f\r")
                assert_damage(ui, 108_800)
                assert png_rgb(frame) == initial
                ui.send(b"x\r")
                ui.receive()
                empty = png_rgb(frame)
                ui.send(secret)
                ui.receive()
                masked = png_rgb(frame)
                assert masked != empty
                masked_frames.append(masked)
                ui.send(b"\x1b")
                ui.receive()
                assert png_rgb(frame) != masked
        assert masked_frames[0] == masked_frames[1]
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
        ui.send(b"f\r")
        output = ui.until(b"NetworkManager unavailable")
        ui.send(b"\x1b")
        output += ui.until(b"Networks")
    assert not library_trace.exists() and b"GDBus-debug" not in output


def verify(baseline, rust, fixture_binary, work):
    original = work / "baseline.png"
    native = work / "candidate.png"
    config = work / "custom.ini"
    config.write_text("[display]\nforeground=cyan\nclock=12h\nbright=off\n"
                      "[navigation]\ndefault_item=files\n[labels]\napps=Applications\n")
    rg = ["home", "apps", "system", "lock", "files"]
    home = work / "fixture-home"
    home.mkdir()
    (home / "docs").mkdir()
    (home / "docs" / "hello.txt").write_text("Preview\nSecond line\twith a tab\n")
    (home / "empty").touch()
    for screen in rg:
        for args in ([], ["--config", str(config)]):
            env = dict(os.environ, HOME=str(home), LC_ALL="C", TZ="UTC",
                       XDG_CONFIG_HOME=str(work), XDG_STATE_HOME=str(work))
            subprocess.run([baseline, "--demo", screen, *args, "--snapshot", original], check=True, env=env)
            subprocess.run([rust, "--demo", screen, *args, "--snapshot", native], check=True, env=env)
            assert png_rgb(native) == png_rgb(original), (screen, args)

    fixture = HERE.parents[1] / "tests/apps.txt"
    for size in ((64, 21), (63, 20), (40, 14)):
        for args in (["--demo", "home"], ["--demo", "apps", "--fixture", str(fixture)],
                     ["--demo", "files"], ["--demo", "system"], ["--demo", "lock"]):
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
        frame = pty.until(b"Lock")
        assert b"using ANSI" in frame and b"Apps" in frame

    for entry in (baseline, rust):
        with Pty(memory_argv(entry, entry == rust, ["--demo", "home"]), work, pixels=True) as pty:
            assert_damage(pty, 108_800)
            pty.send(b"x")
            assert_damage(pty, 24_320)
            pty.send(b"\x1b[A")
            assert_damage(pty, 24_320)
            pty.send(b"?")
            assert pty.drain() == b""

    # Compare unchanged screens against the historical baseline. The new
    # Settings layout still has to render changes to selection and theme.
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
    before = transitions(baseline, False, unchanged)
    after = transitions(fixture_binary, True, unchanged + settings)
    for index, (left, right) in enumerate(zip(before, after[:len(unchanged)], strict=True)):
        assert left == right, f"pixel or damage mismatch after transition {index}"
    for i in range(len(unchanged), len(after)):
        assert after[i - 1][1] != after[i][1], f"Settings failed to redraw after transition {i}"


    # Round-trip saved settings through both real entry points in the same XDG state.
    config.write_text("[navigation]\nstart_screen=settings\n")
    args = ["--config", str(config)]
    with Pty([rust, *args], work) as pty:
        pty.until(b"Default")
        pty.send(b"xxxxc")
        pty.until(b"Amber")
    assert (work / "cardputer-zero-ui/theme").read_bytes() == b"Amber\n"
    with Pty([baseline, *args], work) as pty:
        pty.until(b"Amber")
        pty.send(b"xxxxc")
        pty.until(b"Ice")
    assert (work / "cardputer-zero-ui/theme").read_bytes() == b"Ice\n"
    with Pty([rust, *args], work) as pty:
        pty.until(b"Ice")


    # Change the inode after enumeration; a file preview must not open a FIFO.
    race = work / "race"
    race.mkdir()
    target = race / "a.txt"
    target.write_text("Original")
    with Pty([rust, "--demo", "files"], work, env_extra={"HOME": str(race)}) as pty:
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
    with tempfile.TemporaryDirectory(dir=HERE) as scratch:
        work = Path(scratch)
        wifi_work = work / "wifi"
        wifi_work.mkdir()
        verify_wifi(rust, fixture_binary, wifi_work)
        verify(baseline, rust, fixture_binary, work)
    print("Wi-Fi fixtures and isolation, pixel and ANSI parity on unchanged screens, fallback and preference round-trip passed")
