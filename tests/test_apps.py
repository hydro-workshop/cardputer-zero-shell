"""External app lifecycle, rendering, PTY input and update transaction tests."""
import base64
import fcntl
import hashlib
import json
import os
from pathlib import Path
import runpy
import shutil
import signal
import struct
import subprocess
import sys
import tempfile
import termios
import time
import zlib
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "prototype/rust-home"))
from test_pty import Screen
from verify import Pty, memory_argv, png_rgb, verify_files

SHELL = Path(sys.argv[1]).resolve()
APPS = Path(os.environ["CZ_TEST_APPS_DIR"]).resolve()
BUILD = Path(sys.argv[2]).resolve() if len(sys.argv) >= 3 else None
HELPER = runpy.run_path(str(ROOT / "bin/cardputer-zero-ui-app"))
ERROR = HELPER["support"]["UpdateError"]


def rejected(call, reason):
    try:
        call()
    except ERROR as error:
        assert reason in str(error), str(error)
    else:
        raise AssertionError(f"Expected failure: {reason}")


def test_lifecycle(work):
    work.mkdir()
    path = work / "cardputer-zero-files"
    env = {"CZ_TEST_APPS_DIR": str(work)}
    for data, expected in (
        (None, b"App is not installed"),
        ("import os; os.write(1, b'CZAPP 2 files 1.0-alpha'); os.read(0, 256)", b"Incompatible app protocol"),
        ("import os; os.read(0, 256); raise SystemExit(1)", b"App closed unexpectedly"),
    ):
        if data is not None:
            path.write_text("#!/usr/bin/python3 -I\n" + data + "\n")
            path.chmod(0o755)
        with Pty([SHELL, "--demo", "home", "--renderer", "ansi"], work, env_extra=env) as ui:
            ui.until(b"Files")
            ui.send(b"x\r")
            ui.until(expected)
            assert ui.process.poll() is None
            ui.send(b"\x1b")
            ui.until(b"Settings")


def test_terminal(work):
    work.mkdir()
    command = [str(SHELL), "--demo", "apps", "--renderer", "ansi"]
    with Pty(command, work, size=(64, 21)) as ui:
        screen = Screen(64, 21)

        def expect(text):
            end = time.monotonic() + 3
            while text not in screen.text():
                data = ui.receive(max(0.01, end - time.monotonic()))
                assert b"\x1b]52;" not in data
                screen.feed(data)

        expect("Terminal")
        ui.send(b"c\r")
        expect("Ctrl-]")
        ui.send(b"stty size; printf '%s:%s\\n' \"$TERM\" \"$(test -t 0 && echo tty)\"\r")
        expect("16 64")
        expect("xterm:tty")
        ui.send(b"printf '\\033]52;c;Zml4dHVyZQ==\\007SAFE_SCREEN\\n'\r")
        expect("SAFE_SCREEN")
        ui.send(b"sleep 20\r")
        time.sleep(.12)
        ui.send(b"\x03")
        time.sleep(.08)
        ui.send(b"printf '%s-%s\\n' CTRL C_OK\r")
        expect("CTRL-C_OK")
        ui.send(b"python3 -c 'import curses; value=curses.wrapper(lambda s: (s.addstr(2, 2, \"CURSES_OK\"), s.refresh(), s.getch()))[-1]; print(\"ESC-%d\" % value)'\r")
        expect("CURSES_OK")
        ui.send(b"\x1b")
        expect("ESC-27")
        ui.send(b"printf 'INPUT-%s\\n' fzxc\r")
        expect("INPUT-fzxc")
        ui.send(b"seq 1 50 | sed 's/^/LINE /'\r")
        expect("LINE 50")
        ui.send(b"\x1f")
        expect("[HISTORY]")
        expect("LINE 28")
        ui.send(b"\x1c")
        expect("LINE 50")
        screen = Screen(42, 14)
        fcntl.ioctl(ui.slave, termios.TIOCSWINSZ, struct.pack("HHHH", 14, 42, 0, 0))
        ui.process.send_signal(signal.SIGWINCH)
        ui.send(b"stty size\r")
        expect("10 42")
        ui.send(b"\x1e")
        expect("Tab then Enter")
        # The lock-screen reset discards queued bytes before the PTY resumes.
        ui.send(b"\t\rx")
        expect("Ctrl-]")
        ui.send(b"\x04")
        expect("[GRID]")
        ui.send(b"\r")
        expect("Ctrl-]")
        ui.send(b"echo $$ > shell.pid; sleep 30 & echo $! > job.pid; wait\r")
        end = time.monotonic() + 2
        while not (work / "job.pid").exists() and time.monotonic() < end:
            time.sleep(.01)
        pids = [int((work / name).read_text()) for name in ("shell.pid", "job.pid")]
        ui.send(b"\x1d")
        expect("[GRID]")
        end = time.monotonic() + 2
        while time.monotonic() < end:
            running = []
            for pid in pids:
                try:
                    state = Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()[0]
                    if state != "Z":
                        running.append(pid)
                except FileNotFoundError:
                    pass
            if not running:
                break
            time.sleep(.03)
        assert not running, f"Terminal left running tasks: {running}"

    frame = work / "terminal.png"
    assets = json.loads((ROOT / "prototype/rust-home/assets/bitmap.json").read_text())
    font = assets["font"] | assets["terminal_lowercase"]
    text = "Aa gypZz"
    assert all(font[ch] != font[ch.upper()] for ch in text if ch.islower())

    def renders(pixels):
        for index, ch in enumerate(text):
            x = 3 + index * 6
            for y in range(8):
                left = ((25 + y) * 320 + x) * 3
                background = pixels[left + 15:left + 18]
                for column, mask in enumerate(bytes.fromhex(font[ch])):
                    cell = pixels[left + column * 3:left + column * 3 + 3]
                    if (cell != background) != bool(mask & (1 << y)):
                        return False
        return True

    with Pty(memory_argv(SHELL, True, ["--demo", "apps"]), work, pixels=True,
             env_extra={"CZ_TEST_MEMORY_IMAGE": str(frame)}) as ui:
        ui.receive()
        ui.send(b"c\r")
        ui.receive()
        ui.send(b"printf '\\033[2J\\033[H%s' 'Aa gypZz'\r")
        found = False
        end = time.monotonic() + 3
        while not found and time.monotonic() < end:
            ui.receive(max(0.01, end - time.monotonic()))
            try:
                pixels = png_rgb(frame)
            except (AssertionError, struct.error, zlib.error):
                # The UI can start writing the next frame before this read.
                continue
            found = renders(pixels)
        assert found, "Terminal did not paint distinct lowercase glyphs"


def test_terminal_ctrl_d(work):
    work.mkdir()
    config = work / "apps.ini"
    config.write_text("[navigation]\nstart_screen=apps\n")
    prompt = b"cz-prompt>"
    (work / ".bashrc").write_text("PS1='cz-prompt> '\nset +o ignoreeof\n")
    (work / "reader.py").write_text("""import os
import sys
import termios
import tty

mode = sys.argv[1]
original = termios.tcgetattr(0)
try:
    if mode == "raw":
        tty.setraw(0)
    else:
        assert original[3] & termios.ICANON
        assert original[6][termios.VEOF] == b"\\x04"
    print("ready:" + mode, flush=True)
    received = os.read(0, 1)
finally:
    termios.tcsetattr(0, termios.TCSANOW, original)
print("read:" + (received.hex() or "eof"), flush=True)
""")
    command = [str(SHELL), "--config", str(config), "--renderer", "ansi"]
    for managed in (False, True):
        with Pty(command, work, managed=managed,
                 env_extra={"TERM": "linux" if managed else "xterm"}) as ui:
            ui.until(b"Terminal")
            ui.send(b"c\r")
            shown = ui.until(b"Ctrl-]")
            if prompt not in shown:
                ui.until(prompt)
            for mode, output in (("raw", b"read:04"), ("canonical", b"read:eof")):
                ui.send(f"python3 reader.py {mode}\r".encode())
                ui.until(f"ready:{mode}".encode())
                ui.send(b"\x04")
                shown = ui.until(output)
                if prompt not in shown[shown.index(output):]:
                    ui.until(prompt)
            ui.send(b"\x04")
            ui.until(b"[GRID]")
            # Ctrl-D outside Terminal leaves the Shell running.
            ui.send(b"\x04\x1b")
            ui.until(b"Settings")


def test_terminal_launch_input(work):
    work.mkdir()
    executable = work / "cardputer-zero-terminal"
    executable.write_text("""#!/usr/bin/python3 -I
from pathlib import Path
import socket

link = socket.socket(fileno=0)
link.sendall(b"CZAPP 1 terminal 1.0-alpha")
assert link.recv(256).startswith(b"V ")
link.sendall(b"T -1 -1 0\\n \\n")
record = Path(__file__).with_name("receiving")
record.write_bytes(link.recv(256))
record.rename(record.with_name("received"))
link.recv(256)
""")
    executable.chmod(0o755)
    with Pty([SHELL, "--demo", "apps", "--renderer", "ansi"], work,
             env_extra={"CZ_TEST_APPS_DIR": str(work)}) as ui:
        ui.until(b"Terminal")
        # A single write deliberately queues the launch key and PTY bytes together.
        ui.send(b"c\r\x04\x1b[AaA")
        received = work / "received"
        deadline = time.monotonic() + 3
        while not received.is_file() and time.monotonic() < deadline:
            time.sleep(.01)
        assert received.exists(), "Shell dropped the input after the Terminal launch key"
        assert received.read_bytes() == b"I\x04\x1b[AaA"


def test_terminal_idle(work):
    work.mkdir()
    config = work / "idle.ini"
    config.write_text("[display]\ntimeout_seconds=1\nlock_timeout_seconds=0\n")
    command = [SHELL, "--demo", "apps", "--renderer", "ansi", "--config", config]
    with Pty(command, work) as ui:
        ui.until(b"Terminal")
        ui.send(b"c\r")
        ui.until(b"Ctrl-]")
        ui.send(b"printf '%s-%s\\n' BEFORE IDLE\r")
        ui.until(b"BEFORE-IDLE")
        ui.until(b"\x1b[0;30;40m\x1b[2J")
        ui.send(b"q")
        ui.until(b"[ LOCKED ]")
        ui.send(b"\t\r")
        output = ui.until(b"Ctrl-]")
        assert b"BEFORE-IDLE" in output
        ui.send(b"printf '%s-%s\\n' AFTER IDLE\r")
        ui.until(b"AFTER-IDLE")


def test_updates(work):
    work.mkdir()
    openssl = os.environ.get("CZ_TEST_OPENSSL") or shutil.which("openssl")
    assert openssl, "OpenSSL required for app update verification"
    private, public = work / "fixture.key", work / "fixture.pem"
    subprocess.run([openssl, "genpkey", "-algorithm", "ED25519", "-out", private], check=True)
    subprocess.run([openssl, "pkey", "-in", private, "-pubout", "-out", public], check=True)
    key = public.read_bytes()
    fingerprint = hashlib.sha256(base64.b64decode(key.splitlines()[1])).hexdigest()
    bundle = work / "bundle"
    bundle.mkdir()
    dest = work / "installed"
    dest.mkdir()
    app = "files"
    name = "cardputer-zero-files"
    binary = bundle / name
    signature = bundle / (name + ".manifest.sig")
    uid = os.geteuid()
    old = (APPS / name).read_bytes()
    new = old[:-len(b"1.0-alpha\n")] + b"1.1-alpha\n"

    def signed(payload, identity=app):
        elf = bundle / f"cardputer-zero-{identity}"
        manifest = elf.with_name(elf.name + ".manifest")
        elf.write_bytes(payload)
        manifest.write_bytes(HELPER["manifest"](identity, payload))
        subprocess.run([openssl, "pkeyutl", "-sign", "-rawin", "-inkey", private,
                        "-in", manifest, "-out", manifest.with_name(manifest.name + ".sig")],
                       check=True)

    def verified():
        return HELPER["verify"](app, bundle, uid, key, fingerprint, openssl)

    def promote(action, payload=None, confirm=lambda *_: True):
        return HELPER["promote"](action, app, payload, dest, work, uid, confirm, lambda _: None)

    terminal = (APPS / "cardputer-zero-terminal").read_bytes()
    signed(terminal, "terminal")
    terminal_payload = HELPER["verify"]("terminal", bundle, uid, key, fingerprint, openssl)
    assert HELPER["promote"]("install", "terminal", terminal_payload, dest, work, uid,
                             lambda *_: True, lambda _: None) == "1.0-alpha"
    signed(old)
    signed((APPS / "cardputer-zero-store").read_bytes(), "store")
    if BUILD is not None:
        test_stock_install(work, bundle, key, fingerprint, openssl)
    assert promote("install", verified()) == "1.0-alpha"
    assert (dest / name).read_bytes() == old
    signed(new)
    assert promote("install", verified(), lambda *_: False) is None
    assert (dest / name).read_bytes() == old
    real_replace = os.replace

    def before(source, target):
        if Path(target) == dest / name:
            raise InterruptedError("before executable rename")
        return real_replace(source, target)

    with patch.object(os, "replace", before):
        try:
            promote("install", verified())
        except InterruptedError:
            pass
        else:
            raise AssertionError("Expected interruption")
    assert (dest / name).read_bytes() == old
    assert promote("install", verified()) == "1.1-alpha"
    assert (dest / name).read_bytes() == new
    rejected(lambda: promote("install", old), "must be newer")
    assert promote("rollback") == "1.0-alpha"
    assert (dest / name).read_bytes() == old
    assert (dest / f".{name}.previous").read_bytes() == new
    # Simulate power loss after the active rename, with the previous inode pending.
    os.link(dest / name, dest / f".{name}.pending")
    replacement = dest / "replacement"
    replacement.write_bytes(new)
    replacement.chmod(0o755)
    real_replace(replacement, dest / name)
    assert promote("rollback") == "1.0-alpha"
    assert (dest / name).read_bytes() == old
    signature.write_bytes(b"\x00" * 64)
    rejected(verified, "Bad application signature")
    signed(new)
    binary.write_bytes(old)
    rejected(verified, "does not match")
    rejected(lambda: HELPER["binary_version"]("terminal", old), "Wrong application")
    rejected(lambda: HELPER["binary_version"](app, b"not an ELF"), "Invalid AArch64")
    assert (dest / "cardputer-zero-terminal").read_bytes() == terminal


def test_stock_install(work, bundle, key, fingerprint, openssl):
    # Exercise the real installer in a package-shaped tree with an ephemeral pin.
    package = work / "packaged-shell"
    target = work / "target"
    package.mkdir()
    target.mkdir()
    shutil.copytree(ROOT / "bin", package / "bin")
    shutil.copytree(ROOT / "extras", package / "extras")
    for name in ("cardputer-zero-ui-rust", "cardputer-zero-ui-process", "cardputer-zero-ui-panel-policy"):
        shutil.copy2(BUILD / name, package)
    keyfile = package / "bin/cardputer-zero-ui-update"
    pin = HELPER["support"]
    keyfile.write_bytes(keyfile.read_bytes().replace(pin["PUBLIC_KEY"], key)
                        .replace(pin["FINGERPRINT"].encode(), fingerprint.encode()))
    verifier = package / "bin/cardputer-zero-ui-app"
    verifier.write_text(verifier.read_text().replace('"/usr/bin/openssl"', repr(openssl)))
    stock = package / "stock-apps"
    shutil.copytree(bundle, stock)
    install = [package / "extras/install.sh", "--root", target, "--staging"]
    sidecar = stock / "cardputer-zero-terminal.manifest.sig"
    signature = sidecar.read_bytes()
    sidecar.write_bytes(b"\0" * 64)
    rejected = subprocess.run(install, capture_output=True, text=True)
    assert rejected.returncode != 0 and "Bad application signature" in rejected.stderr, rejected
    assert not (target / "usr").exists()
    sidecar.write_bytes(signature)
    subprocess.run(install, check=True, stdout=subprocess.DEVNULL)
    installed = target / HELPER["APPS"]
    for app in HELPER["IDS"]:
        name = f"cardputer-zero-{app}"
        assert (installed / name).read_bytes() == (APPS / name).read_bytes()
        assert (installed / name).stat().st_mode & 0o777 == 0o755
    first = installed / "cardputer-zero-files"
    inode = first.stat().st_ino
    subprocess.run(install, check=True, stdout=subprocess.DEVNULL)
    assert first.stat().st_ino == inode


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="cz-app-tests-") as temp:
        work = Path(temp)
        for app in ("files", "terminal"):
            path = APPS / f"cardputer-zero-{app}"
            expected = (ROOT.parent / f"cardputer-zero-{app}" / "VERSION").read_text().strip()
            assert expected == "1.0-alpha"
            assert subprocess.check_output([path, "--version"], text=True) == f"cardputer-zero-{app} {expected}\n"
            assert HELPER["binary_version"](app, path.read_bytes()) == expected
        test_lifecycle(work / "lifecycle")
        files = work / "files"
        files.mkdir()
        verify_files(SHELL, SHELL, files)
        test_terminal(work / "terminal")
        test_terminal_ctrl_d(work / "ctrl-d")
        test_terminal_launch_input(work / "launch-input")
        test_terminal_idle(work / "idle")
        test_updates(work / "updates")
    print("App process isolation, Files renderers, Terminal PTY and signed app transactions passed")
