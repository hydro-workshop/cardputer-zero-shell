"""Test signed account installs and sealed execution with real release artifacts."""
import os
from pathlib import Path
import runpy
import subprocess
import sys
import tempfile
from types import SimpleNamespace
from unittest.mock import Mock, patch

ROOT = Path(__file__).resolve().parents[1]
helper = runpy.run_path(str(ROOT / "bin/cardputer-zero-user-update"))
shell = runpy.run_path(str(ROOT / "bin/cardputer-zero-ui-update"))
app = runpy.run_path(str(ROOT / "bin/cardputer-zero-ui-app"))


def assert_fails(call):
    try:
        call()
    except (ValueError, OSError, shell["UpdateError"], app["support"]["UpdateError"]):
        return
    raise AssertionError("invalid update accepted")


def prove_app_exec(fd):
    # The app launcher uses fexecve, not a user-owned path.
    read, write = os.pipe()
    pid = os.fork()
    if pid == 0:
        try:
            os.close(read)
            os.dup2(write, 1)
            os.close(write)
            os.execve(fd, ["cardputer-zero-store", "--version"], os.environ)
        finally:
            os._exit(127)
    os.close(write)
    with os.fdopen(read, "rb") as stream:
        assert stream.read().strip() == b"1.1-alpha"
    assert os.waitpid(pid, 0)[1] == 0


def prove_restart_fallback():
    launch = helper["launch_shell"]
    item = ("1.4-alpha", b"tested-bytes", b"digest")
    manager = SimpleNamespace(system=Path("/system/shell"), active=Mock(side_effect=[None, item, None]),
                              reject=Mock())
    answers = [76, 1, 0]
    with patch.dict(os.environ, CARDPUTER_UI_TTY1_SESSION="1", CARDPUTER_SYSTEM_SHELL="0"):
        with patch.dict(launch.__globals__, safe_program=lambda p: p, executable=lambda _: 23):
            with patch.object(os, "isatty", return_value=True), patch.object(os, "ttyname", return_value="/dev/tty1"):
                termios = launch.__globals__["termios"]
                with patch.object(termios, "tcgetattr", return_value=[]), patch.object(termios, "tcsetattr") as restored:
                    with patch.object(os, "close") as close, patch.object(subprocess, "run",
                            side_effect=[SimpleNamespace(returncode=code) for code in answers]) as run:
                        assert launch(manager) == 0
                        manager.reject.assert_called_once_with(item)
                        assert [x.args[0][0] for x in run.call_args_list] == [Path("/system/shell"),
                                                                              "/proc/self/fd/23", Path("/system/shell")]
                        assert restored.call_count == 3
                        close.assert_called_once_with(23)


def smoke(home, old, new):
    uid = os.getuid()
    u = helper["Updates"](home, uid, shell, app)
    stock_version = {"shell": "1.3-alpha", "store": "1.0-alpha"}
    with patch.object(u, "system_version", side_effect=lambda a=None: stock_version[a or "shell"]):
        cache = home / shell["CACHE"]
        cache.mkdir(parents=True, mode=0o700)
        packing = helper["pack"]
        shell_data = packing((new / "shell-release" / name).read_bytes() for name in shell["NAMES"])
        (cache / shell["BUNDLE"]).write_bytes(shell_data)
        assert u.install("1.4-alpha") == "1.4-alpha"
        v, payload, identity = u.active()
        assert v == "1.4-alpha" and payload == (new / "shell-release" / shell["PAYLOAD"]).read_bytes()
        assert_fails(lambda: u.install("1.4-alpha"))
        fd = helper["executable"](payload)
        try:
            assert subprocess.check_output([f"/proc/self/fd/{fd}", "--version"], pass_fds=(fd,)).strip() == b"cardputer-zero-ui 1.4-alpha"
            assert_fails(lambda: os.write(fd, b"corrupt"))
        finally:
            os.close(fd)
        u.use_stock()
        assert u.active() is None
        u.use_stock(use=False)
        assert u.active()[2] == identity
        u.reject(u.active())
        assert u.active() is None
        assert u.install("1.1-alpha", "store", new / "stock") == "1.1-alpha"
        v, payload, _ = u.active("store")
        assert v == "1.1-alpha"
        assert_fails(lambda: u.install("1.0-alpha", "store", old / "stock"))
        fd = helper["executable"](payload)
        try:
            prove_app_exec(fd)
        finally:
            os.close(fd)
        u.use_stock("store")
        assert u.active("store") is None
        u.use_stock("store", False)
        assert u.active("store")[0] == "1.1-alpha"
        stored = home / helper["DIRECTORY"] / "store.bundle"
        raw = stored.read_bytes()
        stored.write_bytes(raw[:-1] + bytes([raw[-1] ^ 1]))
        assert u.active("store") is None
        stored.unlink()
        stored.symlink_to(cache / shell["BUNDLE"])
        assert u.active("store") is None


if __name__ == "__main__":
    prove_restart_fallback()
    with tempfile.TemporaryDirectory(prefix="cz-user-test-") as directory:
        smoke(Path(directory), *(Path(x).resolve() for x in sys.argv[1:]))
    print("Signed user-only Shell/Store install, sealed launches, no downgrade, tamper/symlink rejection and recovery passed")
