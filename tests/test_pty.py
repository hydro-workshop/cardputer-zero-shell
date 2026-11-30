#!/usr/bin/env python3
"""PTY tests and a pi4 idle measurement for the installed entry point."""
from contextlib import contextmanager
import fcntl
import os
from pathlib import Path
import pty
import re
import select
import signal
import struct
import subprocess
import sys
import tempfile
import termios
import time

ROOT = Path(__file__).resolve().parents[1]
ENTRY = ROOT / "bin/cardputer-zero-ui"
CSI = re.compile(rb"\x1b\[([0-?]*)([ -/]*)([@-~])")


class Screen:
    def __init__(self, columns, lines):
        self.width, self.height = columns, lines
        self.clear()
        self.buffer = b""
        self.inverse = False

    def clear(self):
        self.rows = [[(" ", False)] * self.width for _ in range(self.height)]
        self.x = self.y = 0

    def feed(self, data):
        self.buffer += data
        cursor = 0
        while cursor < len(self.buffer):
            char = self.buffer[cursor]
            if char == 27:
                match = CSI.match(self.buffer, cursor)
                if not match:
                    break
                params, _, command = match.groups()
                if command == b"H":
                    row, col = map(int, params.split(b";") if params else (1, 1))
                    self.x, self.y = col - 1, row - 1
                elif command == b"J":
                    self.clear()
                elif command == b"m":
                    self.inverse = (b"102" in params.split(b";") or
                                    b"42" in params.split(b";") or b"103" in params.split(b";"))
                cursor = match.end()
            else:
                if 32 <= char < 127 and 0 <= self.y < self.height and 0 <= self.x < self.width:
                    self.rows[self.y][self.x] = (chr(char), self.inverse)
                    self.x += 1
                cursor += 1
        self.buffer = self.buffer[cursor:]

    def text(self):
        return "\n".join("".join(ch for ch, _ in row) for row in self.rows)

    def selected(self, value):
        return any(value in "".join(ch if inverse else " " for ch, inverse in row)
                   for row in self.rows)


class Session:
    def __init__(self, cols, lines, args, term):
        self.master, self.slave = pty.openpty()
        self.original = termios.tcgetattr(self.slave)
        self.output = bytearray()
        self.resize(cols, lines, notify=False)
        env = dict(os.environ, TERM=term, XDG_CONFIG_HOME=str(ROOT / ".test-no-default-config"))
        self.process = subprocess.Popen([str(ENTRY), *args], stdin=self.slave, stdout=self.slave,
                                        stderr=self.slave, env=env, preexec_fn=self.controlling_tty)

    @staticmethod
    def controlling_tty():
        os.setsid()
        fcntl.ioctl(0, termios.TIOCSCTTY, 0)

    def resize(self, cols, lines, notify=True):
        fcntl.ioctl(self.slave, termios.TIOCSWINSZ, struct.pack("HHHH", lines, cols, 0, 0))
        self.screen = Screen(cols, lines)
        if notify:
            self.process.send_signal(signal.SIGWINCH)

    def read(self, seconds):
        if select.select([self.master], [], [], seconds)[0]:
            data = os.read(self.master, 65536)
            self.output.extend(data)
            self.screen.feed(data)
            return len(data)
        return 0

    def expect(self, value, *, selected=False):
        deadline = time.monotonic() + 3
        while time.monotonic() < deadline:
            if self.screen.selected(value) if selected else value in self.screen.text():
                return
            self.read(max(0, deadline - time.monotonic()))
        raise AssertionError(f"Missing {value!r} (selected={selected})\n{self.screen.text()}")

    def send(self, value):
        os.write(self.master, value)

    def exit_with(self, key, code=0):
        self.send(key)
        assert self.process.wait(timeout=3) == code
        self.check_restored()

    def check_restored(self):
        while self.read(0):
            pass
        assert termios.tcgetattr(self.slave) == self.original
        assert self.output.endswith(b"\x1b[?25h"), self.output[-80:]

    def close(self):
        if self.process.poll() is None:
            self.process.terminate()
            try:
                self.process.wait(timeout=3)
            except subprocess.TimeoutExpired:
                self.process.kill()
                self.process.wait()
        os.close(self.slave)
        os.close(self.master)


@contextmanager
def terminal(cols, lines, *args, term="xterm"):
    session = Session(cols, lines, args, term)
    try:
        yield session
    finally:
        session.close()


def test_home():
    for cols, lines, term in ((64, 21, "xterm"), (63, 20, "linux"), (40, 14, "xterm")):
        with terminal(cols, lines, "--demo", "home", term=term) as p:
            p.expect("Apps", selected=True)
            p.expect("78%")
            p.expect("2h 14m")
            p.send(b"\x1b[B\r")
            p.expect("Files unavailable")
            p.send(b"s\r")
            p.expect("Battery")
            p.expect("Connected")
            p.send(b"\x1b")
            p.expect("System", selected=True)
            p.send(b"s\r")
            p.expect("Home / lock status")
            p.send(b"ss\r")
            p.expect("Off")
            p.send(b"b")
            p.expect("Settings", selected=True)
            assert "78%" not in p.screen.text()
            p.send(b"l")
            p.expect("Screen lock only")
            p.expect("2025")
            p.send(b"q\x1b\r")
            p.expect("Settings", selected=True)
            p.exit_with(b"q")
            assert (b"\x1b[?1049h" in p.output) == (term != "linux")


def test_apps():
    with terminal(64, 21) as p:
        p.expect("Apps", selected=True)
        p.send(b"\r")
        p.expect("No apps installed")
        p.expect("[GRID]", selected=True)
        p.send(b"v")
        p.expect("[LIST]", selected=True)
        p.send(b"l")
        p.expect("Screen lock only")
        p.send(b"\r")
        p.expect("[LIST]", selected=True)
        p.exit_with(b"q")

    with terminal(63, 20, "--demo", "apps", "--fixture", str(ROOT / "tests/apps.txt")) as p:
        p.expect("Alpha", selected=True)
        p.send(b"\x1b[C")
        p.expect("Bravo", selected=True)
        p.send(b"ssssss")
        p.expect("Tango", selected=True)
        p.send(b"vw")
        p.expect("Sierra", selected=True)
        p.expect("[LIST]", selected=True)
        p.send(b"\x1b")
        p.expect("Apps", selected=True)
        p.resize(25, 9)
        p.expect("Need 40x14")
        p.resize(90, 30)
        p.expect("Apps", selected=True)
        p.exit_with(b"\x03", 130)


def test_config():
    for args, expected in [
        (["--config", "/dev/null/missing"], "cardputer-zero-ui:"),
        (["--fixture", str(ROOT / "tests/apps.txt")], "--fixture requires --demo"),
        ([], "interactive ANSI terminal is required"),
    ]:
        env = dict(os.environ, XDG_CONFIG_HOME=str(ROOT / ".test-no-default-config"))
        result = subprocess.run([ENTRY, *args], capture_output=True, text=True, env=env, check=False)
        assert result.returncode == 1 and expected in result.stderr, result

    with tempfile.TemporaryDirectory(dir=ROOT) as temp:
        config = Path(temp) / "config.ini"
        config.write_text("[display]\nforeground=yellow\nclock=12h\n"
                          "[navigation]\napps_view=list\ndefault_item=files\n"
                          "[keys]\nup=k\ndown=j\nview=x\nquit=z\n"
                          "[labels]\napps=Library\n", encoding="ascii")
        with terminal(63, 20, "--config", str(config), "--demo", "home") as p:
            p.expect("Files", selected=True)
            p.send(b"k\r")
            p.expect("Library")
            p.expect("[LIST]", selected=True)
            p.send(b"x")
            p.expect("[GRID]", selected=True)
            p.send(b"l")
            p.expect("AM")
            p.process.terminate()
            assert p.process.wait(timeout=3) == 0
            p.check_restored()

        config.write_text("[keys]\nup=s\n", encoding="ascii")
        result = subprocess.run([ENTRY, "--config", config], capture_output=True,
                                text=True, check=False)
        assert result.returncode == 1 and "distinct lowercase" in result.stderr


def proc_usage(pid):
    stat = Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()
    status = Path(f"/proc/{pid}/status").read_text().splitlines()
    rss = next(line for line in status if line.startswith("VmRSS:")).split()[1]
    return int(stat[11]) + int(stat[12]), int(rss)


def measure(configured):
    with tempfile.TemporaryDirectory(dir=ROOT) as temp:
        config = Path(temp) / "config.ini"
        config.write_text("[status]\nrefresh_seconds=5\n", encoding="ascii")
        args = ("--config", str(config)) if configured else ()
        with terminal(63, 20, *args, term="linux") as p:
            p.expect("Apps", selected=True)
            p.expect("q Exit")
            while p.read(0):
                pass
            first_ticks, first_rss = proc_usage(p.process.pid)
            start = time.monotonic()
            writes = count = 0
            while time.monotonic() - start < 12:
                size = p.read(max(0, 12 - (time.monotonic() - start)))
                if size:
                    writes += 1
                    count += size
            final_ticks, final_rss = proc_usage(p.process.pid)
            elapsed = time.monotonic() - start
            print(f"Launcher source size: {ENTRY.stat().st_size} bytes")
            variant = "5 s refresh" if configured else "default 30 s refresh"
            print(f"Idle home ({variant}): {elapsed:.2f} s; CPU {final_ticks - first_ticks} ticks "
                  f"at {os.sysconf('SC_CLK_TCK')} Hz; RSS {first_rss} -> {final_rss} KiB; "
                  f"{writes} PTY reads carrying {count} display bytes")
            p.exit_with(b"q")


if __name__ == "__main__":
    if sys.argv[1:] in (["--measure"], ["--measure-fast-refresh"]):
        measure(sys.argv[1] == "--measure-fast-refresh")
    else:
        test_home()
        test_apps()
        test_config()
        print("PTY tests passed")
