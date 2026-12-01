"""Exercise both actual Home entry points at native geometry and on a PTY."""
import fcntl
import os
from pathlib import Path
import select
import signal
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
    def __init__(self, argv, cwd, *, size=(64, 21), pixels=False):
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
                   XDG_CONFIG_HOME=str(cwd), XDG_STATE_HOME=str(cwd))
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


def verify(baseline, rust, work):
    original = work / "baseline.png"
    native = work / "prototype.ppm"
    config = work / "custom.ini"
    options = [
        [],
        ["--config", str(config)],
    ]
    config.write_text("[display]\nforeground=cyan\nclock=12h\nbright=off\n"
                      "[navigation]\ndefault_item=files\n[labels]\napps=Applications\n")
    for args in options:
        subprocess.run([baseline, "--demo", "home", *args, "--snapshot", original], check=True)
        subprocess.run([rust, "--demo", "home", *args, "--snapshot", native], check=True)
        header = b"P6\n320 170\n255\n"
        assert native.read_bytes() == header + png_rgb(original), "Home snapshot pixels differ"

    for size in ((64, 21), (63, 20), (40, 14)):
        frames = []
        for entry in (baseline, rust):
            with Pty([entry, "--demo", "home", "--renderer", "ansi"], work, size=size) as pty:
                original = pty.until(b"Lock") + pty.drain()
                assert b"Workshop WiFi" in original and b"78%" in original
                pty.send(b"x")
                moved = pty.until(b"Files") + pty.drain()
                pty.send(b"\x1b[A")
                returned = pty.until(b"Apps") + pty.drain()
                frames.append((original, moved, returned))
        assert frames[0] == frames[1], f"Home ANSI output differed at {size}"

    with Pty([rust, "--demo", "home", "--renderer", "pixel"], work) as pty:
        frame = pty.until(b"Lock")
        assert b"using ANSI" in frame and b"Apps" in frame
        pty.send(b"\r")
        pty.until(b"Outside the Home prototype")
        pty.drain()
        pty.send(b"z")
        assert pty.drain() == b""
        pty.send(b"\x1b")
        pty.until(b"Apps")
        pty.send(b"l")
        pty.until(b"[ LOCKED ]")
        pty.send(b"\r")
        assert pty.drain() == b""
        pty.send(b"\t\r")
        pty.until(b"Apps")

    config = work / "sleep.ini"
    config.write_text("[display]\ntimeout_seconds=1\nlock_timeout_seconds=10\n")
    with Pty([rust, "--config", config], work) as pty:
        pty.until(b"Apps")
        pty.until(b"\x1b[0;30;40m")
        pty.send(b"\t")
        screen = pty.until(b"Then Enter")
        assert b"[ LOCKED ]" in screen
        pty.send(b"\r")
        assert pty.drain() == b""
        pty.send(b"\t\r")
        pty.until(b"Apps")

    for entry in (baseline, rust):
        with Pty(memory_argv(entry, entry == rust, ["--demo", "home"]), work, pixels=True) as pty:
            assert_damage(pty, 108_800)
            pty.send(b"x")
            assert_damage(pty, 2 * 190 * 32 * 2)
            pty.send(b"\x1b[A")
            assert_damage(pty, 2 * 190 * 32 * 2)
            pty.send(b"?")
            assert pty.drain() == b""


if __name__ == "__main__":
    baseline, rust = (Path(arg).resolve() for arg in sys.argv[1:])
    with tempfile.TemporaryDirectory(dir=HERE) as scratch:
        verify(baseline, rust, Path(scratch))
    print("Identical Home pixels and ANSI frames, damage, ANSI fallback, lock and terminal restore passed")
