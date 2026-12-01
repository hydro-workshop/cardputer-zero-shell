"""Exercise the installed shell helper and pidfd signal with disposable PTYs."""
from contextlib import contextmanager
import fcntl
import os
from pathlib import Path
import pty
import select
import shlex
import shutil
import subprocess
import sys
import tempfile
import termios
import time

from historical import ROOT
from test_pty import Session

PROFILE = ROOT / "extras/profile.d/cardputer-zero-ui.sh"


@contextmanager
def terminal():
    master, slave = pty.openpty()
    try:
        yield master, slave, os.ttyname(slave)
    finally:
        os.close(master)
        os.close(slave)


def read_until(master, marker, seconds=3):
    deadline = time.monotonic() + seconds
    output = bytearray()
    while marker not in output:
        if not select.select([master], [], [], max(0, deadline - time.monotonic()))[0]:
            raise AssertionError(bytes(output))
        output.extend(os.read(master, 65536))
    return bytes(output)


def dimensions(slave):
    import struct
    fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 21, 64, 0, 0))


def command(executable, argv, slave, env):
    return subprocess.Popen([str(executable), *argv], stdin=slave, stdout=slave, stderr=slave,
                            env=env, preexec_fn=Session.controlling_tty)


def run_helper(helper, env, *, tty1, ui, expect, status, args=(), set_ssh=None, force_same=False):
    with terminal() as (master, slave, caller):
        fixtures = dict(env, CZ_TEST_STOP_TTY=caller if force_same else tty1, CZ_TEST_STOP_EXE=str(ui),
                        CZ_TEST_STOP_CALLER=caller)
        if set_ssh is not None:
            fixtures["SSH_CONNECTION"] = set_ssh
        with command(helper, args, slave, fixtures) as proc:
            result = read_until(master, expect)
            assert proc.wait(timeout=3) == status, result


def exercise(work, build):
    assert os.geteuid() != 0
    ui = work / "cardputer-zero-ui"
    shutil.copy2(build / "candidate-fixture", ui)
    helper = work / "cardputer-zero-ui-stop"
    code = (ROOT / "bin/cardputer-zero-ui-stop").read_text()
    support = "/usr/local/libexec/cardputer-zero-ui/cardputer-zero-ui-process"
    helper.write_text(code.replace(support, shlex.quote(str(build / "process-fixture"))))
    helper.chmod(0o755)
    real = work / "release-stop"
    real.write_text(code.replace(support, shlex.quote(str(build / "cardputer-zero-ui-process"))))
    real.chmod(0o755)
    env = dict(os.environ, TERM="linux", HOME=str(work), XDG_CONFIG_HOME=str(work / "config"),
               XDG_STATE_HOME=str(work / "state"))
    for key in ("CARDPUTER_UI_SESSION_STARTED", "SSH_CONNECTION"):
        env.pop(key, None)

    with terminal() as (target_master, target_slave, tty1), terminal() as (decoy_master, decoy_slave, _):
        dimensions(target_slave)
        dimensions(decoy_slave)
        initial = termios.tcgetattr(target_slave)
        profile = work / "profile.sh"
        profile.write_text(PROFILE.read_text().replace("/dev/tty1", tty1)
                           .replace("/usr/local/bin/cardputer-zero-ui", str(ui)))
        args = ("--noprofile", "--norc", "-lic", '. "$1"; printf "SHELL_RETURNED\\n"', "-bash", str(profile))
        target = command("/usr/bin/bash", args, target_slave, dict(env, CZ_TEST_TTY=tty1))
        decoy = command(ui, ("--demo", "home"), decoy_slave, env)
        try:
            read_until(target_master, b"Apps")
            read_until(decoy_master, b"Apps")
            run_helper(real, env, tty1=tty1, ui=ui, expect=b"interactive local VT", status=2)
            run_helper(helper, env, tty1=tty1, ui=ui, expect=b"interactive local VT", status=2, force_same=True)
            run_helper(helper, env, tty1=tty1, ui=ui, expect=b"interactive local VT", status=2, set_ssh="test")
            run_helper(helper, env, tty1=tty1, ui=ui, expect=b"Usage:", status=2, args=("--force",))
            assert target.poll() is None and decoy.poll() is None
            run_helper(helper, env, tty1=tty1, ui=ui, expect=b"Requested graceful UI stop", status=0)
            output = read_until(target_master, b"SHELL_RETURNED")
            assert b"\x1b[?25h" in output
            assert target.wait(timeout=3) == 0 and decoy.poll() is None
            assert termios.tcgetattr(target_slave) == initial
            run_helper(helper, env, tty1=tty1, ui=ui, expect=b"No matching Cardputer UI", status=1)
        finally:
            for process in (target, decoy):
                if process.poll() is None:
                    process.terminate()
                process.wait(timeout=3)


if __name__ == "__main__":
    build = Path(sys.argv[1]).resolve() if len(sys.argv) > 1 else ROOT / "prototype/rust-home/build"
    with tempfile.TemporaryDirectory(dir=ROOT) as folder:
        exercise(Path(folder), build)
    print("Graceful pidfd stop, same-user scope, tty guards, no match and return to tty1 shell passed")
