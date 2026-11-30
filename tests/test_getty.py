#!/usr/bin/env python3
"""Validate getty argv and stock username handoff without invoking login/PAM."""
import os
from pathlib import Path
import pty
import select
import shlex
import shutil
import subprocess
import tempfile
import termios
import time

from test_pty import ROOT, Session

DROP_IN = ROOT / "extras/systemd/getty@tty1.service.d/95-cardputer-welcome.conf"
INSTALLED_ISSUE = "/usr/local/share/cardputer-zero-ui/tty1.issue"
ISSUE = ROOT / "extras/tty1.issue"
PROFILE = ROOT / "extras/profile.d/cardputer-zero-ui.sh"
ENROLL_PATH = "/usr/local/libexec/cardputer-enroll-user"


def commands(path, directive):
    values = []
    key = directive + "="
    for line in path.read_text().splitlines():
        if not line.startswith(key):
            continue
        value = line[len(key):].removeprefix("-")
        values = [*values, shlex.split(value)] if value else []
    return values


def verify_unit(folder, vendor, stock, branded):
    unit = folder / "getty@tty1.service"
    shutil.copyfile(vendor, unit)
    target = folder / unit.with_suffix(".service.d").name
    target.mkdir()
    enrollment = target / "90-local-admin.conf"
    enrollment.write_text(f"[Service]\nExecStartPre=\nExecStartPre={ENROLL_PATH}\n")
    shutil.copyfile(DROP_IN, target / DROP_IN.name)
    assert sorted(path.name for path in target.iterdir()) == [enrollment.name, DROP_IN.name]
    assert commands(enrollment, "ExecStartPre") == [[ENROLL_PATH]]
    assert not any(line.startswith("ExecStartPre=") for line in DROP_IN.read_text().splitlines())
    assert branded == [*stock[:-2], "--issue-file", INSTALLED_ISSUE, *stock[-2:]], (stock, branded)

    # The source has the installed path. Only the temporary unit gets a fixture.
    enrollment.write_text(enrollment.read_text().replace(ENROLL_PATH, str(folder / "enroll")))
    env = dict(os.environ, SYSTEMD_UNIT_PATH=f"{folder}:")
    subprocess.run(["/usr/bin/systemd-analyze", "verify", "--man=no",
                    "--recursive-errors=no", str(unit)], env=env, check=True)


def read_until(fd, needle):
    data = bytearray()
    deadline = time.monotonic() + 3
    while needle not in data and time.monotonic() < deadline:
        if select.select([fd], [], [], max(0, deadline - time.monotonic()))[0]:
            data.extend(os.read(fd, 4096))
    assert needle in data, bytes(data)
    return bytes(data)


def exercise_getty(argv, fake, branded, enrollment=None, response=None):
    # Override only the test login executable. agetty still prompts for the username.
    cmd = [argv[0], "--login-program", str(fake), *argv[1:]]
    cmd = ["linux" if arg == "$" + "{TERM}" else arg for arg in cmd]
    master, slave = pty.openpty()
    env = {"TERM": "linux", "LANG": "C", "PATH": "/usr/sbin:/usr/bin"}
    if enrollment:
        env["FIXTURE_READY"] = str(enrollment.parent / "ready")
        cmd = ["/usr/bin/sh", "-c", '"$1" && shift && exec "$@"',
               "getty-fixture", str(enrollment), *cmd]
    try:
        with subprocess.Popen(cmd, env=env, stdin=slave, stdout=slave, stderr=slave,
                              preexec_fn=Session.controlling_tty) as proc:
            try:
                if response is not None:
                    output = read_until(master, b"Fixture enrollment: ")
                    assert b"CARDPUTER ZERO" not in output and b" login: " not in output
                    os.write(master, response)
                    if response != b"finish\n":
                        assert proc.wait(timeout=3) == 5
                        assert not select.select([master], [], [], 0)[0] or b"login: " not in os.read(master, 4096)
                        return
                output = read_until(master, b" login: ")
                assert b"Fixture enrollment: " not in output
                assert (b"CARDPUTER ZERO" in output) == branded, output
                if branded:
                    assert b"\x1b[2J" in output and b"\x1b[0m" in output, output
                os.write(master, b"fixture-only\r")
                output = read_until(master, b"captured=['--', 'fixture-only']; canonical=True; echo=True")
                assert b"Password:" not in output, output
                assert proc.wait(timeout=3) == 0
                assert termios.tcgetattr(slave)[3] & (termios.ICANON | termios.ECHO)
            finally:
                if proc.poll() is None:
                    proc.kill()
    finally:
        os.close(slave)
        os.close(master)


def test_profile(folder):
    launcher = folder / "profile-launch"
    launcher.write_text("""#!/usr/bin/sh
printf 'PROFILE_UI_STARTED=%s\\n' "${CARDPUTER_UI_TTY1_SESSION-}"
exit "$FIXTURE_UI_EXIT"
""", encoding="ascii")
    launcher.chmod(0o700)
    profile = folder / "profile.sh"
    master, slave = pty.openpty()
    try:
        source = PROFILE.read_text().replace("/usr/local/bin/cardputer-zero-ui", str(launcher))
        tty = os.ttyname(slave)
        cases = (
            # Target tty, Bash flags, argv0, SSH flag, UI status, expected marker, shell returns.
            (tty, "-lic", "-bash", "", "0", b"PROFILE_UI_STARTED=1", True),
            (tty, "-lic", "-bash", "", "75", b"PROFILE_UI_STARTED=1", False),
            (tty, "-ic", "fixture", "", "75", b"PROFILE_UI_STARTED=\r\n", True),
            (tty, "-lic", "fixture", "", "75", b"PROFILE_UI_STARTED=\r\n", True),
            ("/dev/tty1", "-lic", "-bash", "", "75", None, True),
            (tty, "-lc", "-bash", "", "75", None, True),
            (tty, "-lic", "-bash", "fixture SSH", "75", None, True),
        )
        for terminal, flags, argv0, ssh, status, marker, returns in cases:
            profile.write_text(source.replace("/dev/tty1", terminal), encoding="ascii")
            env = {"TERM": "linux", "SSH_CONNECTION": ssh, "PATH": "/usr/bin",
                   "FIXTURE_UI_EXIT": status}
            cmd = ["/usr/bin/bash", "--noprofile", "--norc", flags,
                   '. "$1"; . "$1"; printf "SHELL_RETURNED\\n"', argv0, str(profile)]
            with subprocess.Popen(cmd, env=env, stdin=slave, stdout=slave, stderr=slave,
                                  preexec_fn=Session.controlling_tty) as proc:
                output = read_until(master, b"SHELL_RETURNED" if returns else marker)
                assert proc.wait(timeout=3) == 0
                while select.select([master], [], [], 0)[0]:
                    output += os.read(master, 4096)
                assert output.count(b"PROFILE_UI_STARTED") == (1 if marker else 0), (terminal, flags, argv0, status, output)
                assert marker is None or marker in output, output
                assert (b"SHELL_RETURNED" in output) == returns, output
    finally:
        os.close(slave)
        os.close(master)


def main():
    if os.geteuid() == 0:
        raise SystemExit("Run this test as an unprivileged account.")
    vendor = Path("/usr/lib/systemd/system/getty@.service")
    stock, = commands(vendor, "ExecStart")
    branded, = commands(DROP_IN, "ExecStart")
    with tempfile.TemporaryDirectory(dir=ROOT) as temp:
        folder = Path(temp)
        enrollment = folder / "enroll"
        enrollment.write_text("""#!/usr/bin/sh
[ ! -e "$FIXTURE_READY" ] || exit 0
printf 'Fixture enrollment: '
IFS= read -r response
[ "$response" = finish ] || exit 5
: > "$FIXTURE_READY"
""", encoding="ascii")
        enrollment.chmod(0o700)
        verify_unit(folder, vendor, stock, branded)
        fake = folder / "fake-login"
        fake.write_text("""#!/usr/bin/python3 -IS
import sys
import termios

flags = termios.tcgetattr(0)[3]
canonical = bool(flags & termios.ICANON)
echo = bool(flags & termios.ECHO)
print(f"captured={sys.argv[1:]!r}; canonical={canonical}; echo={echo}", flush=True)
""", encoding="ascii")
        fake.chmod(0o700)
        fixture = [str(ISSUE) if arg == INSTALLED_ISSUE else arg for arg in branded]
        exercise_getty(fixture, fake, True, enrollment, b"cancel\n")
        assert not (folder / "ready").exists()
        exercise_getty(fixture, fake, True, enrollment, b"finish\n")
        assert (folder / "ready").exists()
        exercise_getty(fixture, fake, True, enrollment)
        exercise_getty(stock, fake, branded=False)
        missing = [str(folder / "missing.issue") if arg == INSTALLED_ISSUE else arg for arg in branded]
        exercise_getty(missing, fake, branded=False)
        test_profile(folder)
    print("Getty composition, unprivileged PTY handoff, and login profile passed")


if __name__ == "__main__":
    main()
