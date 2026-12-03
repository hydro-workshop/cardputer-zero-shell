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
BUILD = ROOT / "prototype/rust-home/build"
ENTRY = Path(os.environ.get("CZ_RUST_ENTRY", BUILD / "cardputer-zero-ui-rust")).resolve()
RUST_MANAGED_FIXTURE = Path(os.environ.get("CZ_RUST_MANAGED_FIXTURE", BUILD / "candidate-fixture")).resolve()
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
    def __init__(self, cols, lines, args, term, config_home, state_home, managed_fixture, gesture_fixture, profile_fixture, home):
        self.master, self.slave = pty.openpty()
        self.original = termios.tcgetattr(self.slave)
        self.profile_fixture = profile_fixture
        self.temporary_state = tempfile.TemporaryDirectory(dir=ROOT) if state_home is None else None
        if self.temporary_state is not None:
            state_home = self.temporary_state.name
        self.output = bytearray()
        self.resize(cols, lines, notify=False)
        env = dict(os.environ, TERM=term, HOME=str(home or ROOT),
                   XDG_CONFIG_HOME=str(config_home or ROOT / ".test-no-default-config"),
                   XDG_STATE_HOME=str(state_home))
        env["CARDPUTER_UI_TTY1_SESSION"] = "1"
        entry = ENTRY
        if managed_fixture is not None:
            entry = RUST_MANAGED_FIXTURE
            env["CZ_TEST_TTY"] = os.ttyname(self.slave)
            if gesture_fixture is not None:
                env["CZ_TEST_GESTURE"] = str(gesture_fixture)
        command = [str(entry), *args]
        if profile_fixture:
            profile = ROOT / "extras/profile.d/cardputer-zero-ui.sh"
            source = profile.read_text().replace("/dev/tty1", os.ttyname(self.slave))
            source = source.replace("/usr/local/bin/cardputer-zero-ui", str(entry))
            profile_fixture.write_text(source)
            env.pop("CARDPUTER_UI_TTY1_SESSION", None)
            env.pop("SSH_CONNECTION", None)
            env.pop("CARDPUTER_UI_SESSION_STARTED", None)
            command = ["/usr/bin/bash", "--noprofile", "--norc", "-lic",
                       '. "$1"; echo SHELL_RETURNED', "-bash", str(profile_fixture)]
        self.process = subprocess.Popen(command, stdin=self.slave, stdout=self.slave,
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

    def stop(self):
        self.process.terminate()
        assert self.process.wait(timeout=3) == 0
        self.check_restored()

    def exit_with(self, key, code=0):
        self.send(key)
        assert self.process.wait(timeout=3) == code
        self.check_restored()

    def check_restored(self):
        while self.read(0):
            pass
        assert termios.tcgetattr(self.slave) == self.original
        if self.profile_fixture:
            assert b"\x1b[?25h" in self.output
        else:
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
        if self.temporary_state is not None:
            self.temporary_state.cleanup()


@contextmanager
def terminal(cols, lines, *args, term="xterm", config_home=None, state_home=None,
             managed_fixture=None, gesture_fixture=None, profile_fixture=None, home=None):
    session = Session(cols, lines, args, term, config_home, state_home, managed_fixture, gesture_fixture, profile_fixture, home)
    try:
        yield session
    finally:
        session.close()


def test_home():
    for cols, lines, term in ((64, 21, "xterm"), (63, 20, "linux"), (40, 14, "xterm")):
        with terminal(cols, lines, "--demo", "home", term=term) as p:
            p.expect("Apps", selected=True)
            p.expect("78%")
            p.expect("Workshop" if cols == 40 else "Workshop WiFi")
            p.expect("-54 dBm")
            p.expect("02:15")
            assert "78% +" not in p.screen.text()
            p.expect("21 Jan 2025")
            assert "2h 14m" not in p.screen.text()
            assert "Enter Open" not in p.screen.text() and "l Lock" not in p.screen.text()
            assert p.screen.rows[0][-1][0] == "%"
            assert p.screen.rows[(lines // 4 - 1) // 2][0][1]
            assert p.screen.rows[lines - 2][0][0] != "-"
            assert p.screen.rows[lines - 1][0][0] == " "
            p.send(b"\x1b[B\r")
            p.expect("> Term")
            p.send(b"\x1d")
            p.expect("Term", selected=True)
            p.send(b"x\r")
            p.expect("Battery")
            p.expect("Connected")
            p.send(b"\x1b")
            p.expect("System", selected=True)
            p.send(b"x\r")
            p.expect("Wi-Fi", selected=True)
            p.expect("Esc Back")
            assert p.screen.rows[0][0][0] == ">"
            p.send(b"x\r")
            p.expect("Layout", selected=True)
            assert any(row[-3] == ("]", True) and not row[0][1] and not row[-1][1]
                       for row in p.screen.rows)
            p.send(b"xxxx\r")
            p.expect("Off")
            p.send(b"bb")
            p.expect("Settings", selected=True)
            assert "78%" not in p.screen.text()
            p.send(b"l")
            p.expect("Screen lock only")
            p.expect("2025")
            p.expect("Tab then Enter")
            assert "Tab then Enter" in p.screen.text().splitlines()[-1]
            p.send(b"q\x1b\r")
            p.expect("Tab then Enter")
            p.send(b"\t\r")
            p.expect("Settings", selected=True)
            p.stop()
            assert (b"\x1b[?1049h" in p.output) == (term != "linux")


def test_apps():
    with terminal(64, 21) as p:
        p.expect("Apps", selected=True)
        p.send(b"\r")
        p.expect("Files", selected=True)
        p.expect("[GRID]", selected=True)
        p.send(b"v")
        p.expect("[LIST]", selected=True)
        p.send(b"l")
        p.expect("Screen lock only")
        p.send(b"\t\r")
        p.expect("[LIST]", selected=True)
        p.stop()

    with terminal(63, 20, "--demo", "apps", "--fixture", str(ROOT / "tests/apps.txt")) as p:
        p.expect("Alpha", selected=True)
        p.send(b"c")
        p.expect("Bravo", selected=True)
        p.send(b"z")
        p.expect("Alpha", selected=True)
        p.send(b"\x1b[C")
        p.expect("Bravo", selected=True)
        p.send(b"xxxxxx")
        p.expect("Tango", selected=True)
        p.send(b"vf")
        p.expect("Sierra", selected=True)
        p.expect("[LIST]", selected=True)
        p.send(b"\x1b")
        p.expect("Apps", selected=True)
        p.resize(25, 9)
        p.expect("Need 40x14")
        p.resize(90, 30)
        p.expect("Apps", selected=True)
        p.exit_with(b"\x03", 130)


def test_files():
    with tempfile.TemporaryDirectory(dir=ROOT) as temp:
        home = Path(temp)
        folder = home / "Documents"
        folder.mkdir()
        (home / "Empty").mkdir()
        (folder / "note.txt").write_bytes(b"Start\x1b[2J\r\n" + b"\n".join(
            f"Line {i}".encode() for i in range(1, 24)))
        os.mkfifo(home / "pipe")
        (home / "raw.bin").write_bytes(b"\0hidden")
        (home / "symlink").symlink_to(folder / "note.txt")
        (home / "zero.txt").touch()
        for cols, lines, term, mode in ((63, 20, "linux", "[GRID]"), (64, 21, "xterm", "[LIST]")):
            with terminal(cols, lines, "--renderer", "pixel", term=term, home=home) as p:
                p.expect("Apps", selected=True)
                assert b"using ANSI" in p.output
                p.send(b"\r")
                p.expect("[GRID]", selected=True)
                if mode == "[LIST]":
                    p.send(b"v")
                    p.expect("[LIST]", selected=True)
                p.send(b"\r")
                p.expect("Documents", selected=True)
                p.send(b"c")
                p.expect("note.txt", selected=True)
                p.send(b"\r")
                p.expect("Start?[2J")
                p.send(b"x" * 15)
                p.expect("Line 23")
                p.send(b"l")
                p.expect("Tab then Enter")
                p.send(b"\t\r")
                p.expect("Line 23")
                p.send(b"z")
                p.expect("note.txt", selected=True)
                p.send(b"\x1b[D")
                p.expect("Documents", selected=True)
                p.send(b"x\r")
                p.expect("Empty directory")
                p.send(b"z")
                p.expect("Empty", selected=True)
                for name in ("pipe", "raw.bin", "symlink", "zero.txt"):
                    p.send(b"x")
                    p.expect(name, selected=True)
                    p.send(b"\r")
                    p.expect("Empty file" if name == "zero.txt" else "Unsupported file type")
                    p.send(b"z")
                    p.expect(name, selected=True)
                p.send(b"b")
                p.expect(mode, selected=True)
                p.stop()


def test_themes():
    with tempfile.TemporaryDirectory(dir=ROOT) as temporary:
        root = Path(temporary)
        config = root / "cardputer-zero-ui/config.ini"
        config.parent.mkdir()
        config.write_text("[navigation]\nstart_screen=settings\n")
        for columns, lines, term in ((63, 20, "linux"), (64, 21, "xterm")):
            with terminal(columns, lines, term=term, config_home=root, state_home=root) as p:
                p.expect("Appearance")
                p.send(b"x\r")
                p.expect("Retro accent")
                p.expect("Default")
                p.send(b"xxc")
                p.expect("Amber")
                assert b"\x1b[0;33;40;1m" in p.output
                p.stop()
            assert (root / "cardputer-zero-ui/theme").read_text() == "Amber\n"
            with terminal(columns, lines, term=term, config_home=root, state_home=root) as p:
                p.expect("Settings")
                p.send(b"x\r")
                p.expect("Amber")
                assert b"\x1b[0;33;40;1m" in p.output
                p.send(b"xxz")
                p.expect("Default")
                assert b"\x1b[0;32;40;1m" in p.output
                p.stop()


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
                          "[keys]\nup=k\ndown=j\nleft=a\nview=x\nquit=z\n"
                          "[labels]\napps=Library\n", encoding="ascii")
        with terminal(63, 20, "--config", str(config), "--demo", "home") as p:
            p.expect("Term", selected=True)
            p.expect("02:15 AM")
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

        config.write_text("[keys]\nup=x\n", encoding="ascii")
        result = subprocess.run([ENTRY, "--config", config], capture_output=True,
                                text=True, check=False)
        assert result.returncode == 1 and "distinct lowercase" in result.stderr


def wait_blank(p):
    sequence = b"\x1b[0;30;40m\x1b[2J\x1b[H"
    start = len(p.output)
    deadline = time.monotonic() + 3
    while sequence not in p.output[start:] and time.monotonic() < deadline:
        p.read(max(0, deadline - time.monotonic()))
    assert sequence in p.output[start:], p.output[-200:]
    assert not p.screen.text().strip(), p.screen.text()


def test_managed_restart():
    with tempfile.TemporaryDirectory(dir=ROOT) as temporary:
        root = Path(temporary)
        cfg = root / "cardputer-zero-ui/config.ini"
        cfg.parent.mkdir()
        original = "[display]\nrenderer=pixel\ntimeout_seconds=60\n[navigation]\nstart_screen=settings\n[labels]\nsettings=Fixture Setup\n"
        cfg.write_text(original)
        states = root / "state"
        options = dict(term="linux", config_home=root, state_home=states, managed_fixture=root / "real-ui",
                       profile_fixture=root / "profile.sh")
        with terminal(63, 20, **options) as p:
            p.expect("Fixture Setup")
            assert b"using ANSI" in p.output  # The PTY has no Cardputer DRM device.
            p.send(b"x\rxx" + b"cx" * 3 + b"c")
            p.expect("List")
            p.expect("Amber")
            p.send(b"bx\rc")
            p.expect("12h")
            p.send(b"bx\rcxcxc")
            for value in ("120 s", "15 s", "2 min"):
                p.expect(value)
            p.send(b"b")
            p.expect("Fixture Setup")
            p.send(b"l")
            p.expect("Shift+S Sign out")
            p.send(b"S\r")
            p.expect("Sign out of this session?")
            p.send(b"\x1b")
            p.expect("Tab then Enter")
            p.send(b"\t\r")
            p.expect("Fixture Setup")
            p.send(b"l")
            p.expect("Shift+S Sign out")
            p.send(b"S")
            p.expect("Sign out of this session?")
            p.exit_with(b"\r")
            assert b"SHELL_RETURNED" not in p.output
        with terminal(63, 20, **options) as p:
            p.expect("Fixture Setup")
            p.send(b"x\r")
            p.expect("List")
            p.expect("Amber")
            p.send(b"bx\r")
            p.expect("12h")
            p.send(b"bx\r")
            for value in ("120 s", "15 s", "2 min"):
                p.expect(value)
            assert b"\x1b[0;33;40;22m" in p.output
            p.send(b"q")
            p.read(.15)
            assert p.process.poll() is None
            p.send(b"l")
            p.expect("Shift+S Sign out")
            p.send(b"S")
            p.expect("Sign out of this session?")
            p.exit_with(b"\r")
        assert cfg.read_text() == original
        assert (states / "cardputer-zero-ui/status").read_text() == "off\n"
        assert (states / "cardputer-zero-ui/bright").read_text() == "off\n"


def test_timeout():
    for cols, lines, term in ((64, 21, "xterm"), (63, 20, "linux")):
        with tempfile.TemporaryDirectory(dir=ROOT) as temp:
            root = Path(temp)
            config = root / "cardputer-zero-ui" / "config.ini"
            config.parent.mkdir()
            state_home = root / "state"
            settings = dict(term=term, config_home=root, state_home=state_home)
            original = "[display]\ntimeout_seconds=1\nbackground=blue\n[status]\nrefresh_seconds=5\n"
            config.write_text(original, encoding="ascii")
            with terminal(cols, lines, **settings) as p:
                p.expect("Apps", selected=True)
                p.send(b"\rv")
                p.expect("[LIST]", selected=True)
                wait_blank(p)
                assert p.read(0.15) == 0
                p.process.send_signal(signal.SIGWINCH)
                assert p.read(0.15) == 0

                p.send(b"\t")
                p.expect("Tab then Enter")
                p.send(b"\r")
                assert p.read(0.1) == 0
                p.send(b"\t")
                p.expect("Enter to resume")
                p.send(b"x")
                p.expect("Tab then Enter")
                p.send(b"\r\t")
                p.expect("Enter to resume")
                p.send(b"\t")
                p.expect("Tab then Enter")

                p.send(b"\t\rq")
                p.expect("[LIST]", selected=True)
                p.send(b"bf\rxxx\r")
                p.expect("Screen timeout", selected=True)
                p.expect("1 s", selected=True)
                p.send(b"z")
                p.expect("Off", selected=True)
                assert p.read(1.2) == 0
                p.stop()
            assert config.read_text(encoding="ascii") == original
            state = state_home / "cardputer-zero-ui" / "screen-timeout"
            assert state.read_text(encoding="ascii") == "0\n"
            assert state.stat().st_mode & 0o777 == 0o600
            with terminal(cols, lines, **settings) as p:
                p.expect("Apps", selected=True)
                assert p.read(1.2) == 0
                p.send(b"f\rxxx\r")
                p.expect("Screen timeout", selected=True)
                p.expect("Off", selected=True)
                p.send(b"c")
                p.expect("15 s", selected=True)
                p.stop()
            assert state.read_text(encoding="ascii") == "15\n"

            with terminal(cols, lines, "--config", str(config), **settings) as p:
                p.expect("Apps", selected=True)
                p.send(b"f\rxxx\r")
                p.expect("1 s (config)", selected=True)
                p.send(b"c")
                wait_blank(p)
                p.process.terminate()
                assert p.process.wait(timeout=3) == 0
                p.check_restored()
            assert state.read_text(encoding="ascii") == "15\n"


def test_gestures():
    for cols, lines, term in ((64, 21, "xterm"), (63, 20, "linux")):
        with tempfile.TemporaryDirectory(dir=ROOT) as temp:
            root = Path(temp)
            cfg = root / "cardputer-zero-ui" / "config.ini"
            cfg.parent.mkdir()
            cfg.write_text("[display]\ntimeout_seconds=0\nlock_timeout_seconds=1\n"
                           "[navigation]\nstart_screen=apps\n")
            gesture = root / "gestures"
            marker = gesture / "tab-hold"
            options = dict(term=term, config_home=root, state_home=root / "state",
                           managed_fixture=root / "managed-ui", gesture_fixture=gesture)

            def publish(contents=None, mode=0o600):
                stage = gesture / ".incoming"
                stage.write_bytes(contents if contents is not None else f"{time.monotonic_ns()}\n".encode())
                stage.chmod(mode)
                stage.replace(marker)

            with terminal(cols, lines, **options) as p:
                p.expect("[GRID]", selected=True)
                gesture.mkdir()
                publish()
                assert p.read(0.12) == 0
                p.send(b"l")
                p.expect("Tab then Enter")
                p.send(b"\t\r")
                p.expect("[GRID]", selected=True)
                p.stop()

            with terminal(cols, lines, **options) as p:
                p.expect("[GRID]", selected=True)
                p.send(b"\t" * 32)
                assert p.read(0.12) == 0
                publish(b"bad\n")
                assert p.read(0.12) == 0
                publish(mode=0o666)
                assert p.read(0.12) == 0
                stage = gesture / ".symlink"
                stage.symlink_to(marker)
                stage.replace(marker)
                assert p.read(0.12) == 0
                publish(f"{time.monotonic_ns() + 60_000_000_000}\n".encode())
                assert p.read(0.12) == 0
                publish()
                p.expect("Tab then Enter")
                wait_blank(p)
                publish()
                assert p.read(0.15) == 0
                p.send(b"\t")
                p.expect("Tab then Enter")
                wait_blank(p)
                p.send(b"\r")
                p.expect("Tab then Enter")
                p.send(b"\t\r")
                p.expect("[GRID]", selected=True)
                p.send(b"bf\rxxx\rx")
                p.expect("Lock timeout", selected=True)
                p.expect("1 s", selected=True)
                p.send(b"z")
                p.expect("Off", selected=True)
                p.stop()

            lock_pref = root / "state/cardputer-zero-ui/lock-timeout"
            assert lock_pref.read_text() == "0\n"
            with terminal(cols, lines, **options) as p:
                p.expect("[GRID]", selected=True)
                p.send(b"l")
                p.expect("Tab then Enter")
                deadline = time.monotonic() + 1.2
                while time.monotonic() < deadline:
                    p.read(max(0, deadline - time.monotonic()))
                assert p.process.poll() is None
                p.expect("Tab then Enter")
                p.send(b"\t\r")
                p.expect("[GRID]", selected=True)
                p.stop()


def test_signout():
    for cols, lines, term in ((64, 21, "xterm"), (63, 20, "linux")):
        with tempfile.TemporaryDirectory(dir=ROOT) as temp:
            root = Path(temp)
            config = root / "cardputer-zero-ui" / "config.ini"
            config.parent.mkdir()
            state_home = root / "state"
            common = dict(term=term, config_home=root, state_home=state_home)
            managed = dict(common, managed_fixture=root / "managed-ui")

            config.write_text("[display]\ntimeout_seconds=0\n[navigation]\nstart_screen=settings\n")
            with terminal(cols, lines, **managed) as p:
                p.expect("Settings")
                p.send(b"xxx\rxx")
                p.expect("Sign-out timeout")
                p.expect("Off", selected=True)
                p.send(b"l")
                p.expect("Tab then Enter")
                p.send(b"\t\r")
                p.expect("Sign-out timeout", selected=True)
                p.send(b"c")
                p.expect("2 min", selected=True)
                p.stop()
            signout_path = state_home / "cardputer-zero-ui" / "signout-timeout"
            assert signout_path.read_text() == "120\n"
            with terminal(cols, lines, **managed) as p:
                p.expect("Settings")
                p.send(b"xxx\rxx")
                p.expect("Sign-out timeout")
                p.expect("2 min", selected=True)
                p.stop()

            config.write_text("[display]\ntimeout_seconds=0\n[session]\nsignout_seconds=1\n")
            with terminal(cols, lines, **common) as p:
                p.expect("Apps", selected=True)
                p.send(b"l")
                p.expect("Tab then Enter")
                deadline = time.monotonic() + 1.2
                while time.monotonic() < deadline:
                    p.read(max(0, deadline - time.monotonic()))
                assert p.process.poll() is None
                p.expect("Tab then Enter")
                p.send(b"\t\r")
                p.expect("Apps", selected=True)
                p.stop()

            config.write_text("[display]\ntimeout_seconds=1\n[session]\nsignout_seconds=3\n")
            with terminal(cols, lines, "--config", str(config), **managed) as p:
                p.expect("Apps", selected=True)
                wait_blank(p)
                assert p.process.wait(timeout=3) == 75
                p.check_restored()

            with terminal(cols, lines, "--config", str(config), **managed) as p:
                p.expect("Apps", selected=True)
                deadline = time.monotonic() + 3.65
                wait_blank(p)
                p.send(b"\t")
                p.expect("Tab then Enter")
                p.send(b"\t")
                p.expect("Enter to resume")
                p.send(b"\x03")
                p.expect("Tab then Enter")
                p.read(0.45)
                p.send(b"\rq")
                assert p.process.wait(timeout=max(0, deadline - time.monotonic())) == 75
                p.check_restored()

            config.write_text("[display]\ntimeout_seconds=0\n[session]\nsignout_seconds=3\n")
            with terminal(cols, lines, "--config", str(config), **managed) as p:
                p.expect("Apps", selected=True)
                p.send(b"\rl")
                p.expect("Tab then Enter")
                p.read(1.6)
                p.send(b"\t\r")
                p.expect("[GRID]", selected=True)
                p.send(b"v")
                p.expect("[LIST]", selected=True)
                assert p.read(1.5) == 0
                assert p.process.poll() is None
                p.stop()

            assert signout_path.read_text() == "120\n"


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
            p.stop()


if __name__ == "__main__":
    if sys.argv[1:] in (["--measure"], ["--measure-fast-refresh"]):
        measure(sys.argv[1] == "--measure-fast-refresh")
    else:
        test_home()
        test_apps()
        test_files()
        test_config()
        test_themes()
        test_managed_restart()
        test_timeout()
        test_gestures()
        test_signout()
        print("PTY tests passed")
