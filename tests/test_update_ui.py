"""Drive Settings → Updates through the actual ANSI and pixel entry points."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
import struct
import zlib

ROOT = Path(__file__).resolve().parents[1]
SOURCE = ROOT / "prototype/rust-home"
sys.path.insert(0, str(SOURCE))
from verify import Pty, memory_argv, paper_matches, png_rgb, reader_letters

BUILD = Path(os.environ.get("CZ_TEST_UPDATE_BUILD", SOURCE / "build"))
CURRENT = (ROOT / "VERSION").read_text().strip()
MAJOR, MINOR = CURRENT.removesuffix("-alpha").split(".")
NEWER = f"{MAJOR}.{int(MINOR) + 1}-alpha"
UP_TO_DATE = "You're already on the latest version."
BITMAP = json.loads((SOURCE / "assets/bitmap.json").read_text())


def run(work, pixels, user_updates=False):
    helper = work / "updater-fixture"
    helper.write_text(f"""#!/bin/sh
echo "$*" >> helper-arguments
/usr/bin/sleep 0.15
case "$1" in
    check)
        if [ ! -e current ]; then
            : > current
            echo "CURRENT"
            exit 0
        fi
        if [ ! -e retry ]; then
            : > retry
            echo "GitHub HTTPS request failed"
            exit 1
        fi
        echo "AVAILABLE {NEWER}"
        ;;
    stage) echo "STAGED {NEWER}" ;;
    *) exit 99 ;;
esac
""")
    helper.chmod(0o755)
    installer = work / "user-installer-fixture"
    installer.write_text("""#!/bin/sh
echo "$*" >> install-arguments
echo "INSTALLED $2"
""")
    installer.chmod(0o755)
    config = work / "settings.ini"
    config.write_text("[navigation]\nstart_screen=settings\n")
    image = work / "current.png"
    env = {"CZ_TEST_UPDATE_HELPER": str(helper), "CZ_TEST_MEMORY_IMAGE": str(image)}
    if user_updates: env["CZ_TEST_USER_UPDATE_HELPER"] = str(installer)
    argv = [str(BUILD / "candidate-fixture"), "--config", str(config)]
    argv = memory_argv(argv[0], True, argv[1:]) if pixels else argv + ["--renderer", "ansi"]
    with Pty(argv, work, size=(40, 14), pixels=pixels, env_extra=env) as ui:
        def display(text, row=None, face="CARD_LABELS"):
            if not pixels:
                return ui.until(text.encode())
            end = time.monotonic() + 3
            while time.monotonic() < end:
                if image.exists():
                    try:
                        frame = png_rgb(image)
                        if (reader_letters(frame, text, 22, row, BITMAP) if face == "mono" else paper_matches(frame, text, 22, row, face)):
                            return frame
                    except (OSError, AssertionError, struct.error, zlib.error):
                        # The fixture rewrites whole frames; retry a partial read.
                        pass
                ui.receive(max(0, end - time.monotonic()))
            raise AssertionError(text)

        if pixels:
            ui.receive()
        else:
            display("Settings")
        ui.send(b"f\r")
        idle = display(f"Installed {CURRENT}", 47, "STATUS_LETTERS")
        assert not (work / "helper-arguments").exists()
        if pixels:
            assert not paper_matches(idle, "Alpha release channel", 22, 67)
        else:
            assert b"Alpha release channel" not in idle

        ui.send(b"\r")
        display(UP_TO_DATE, 67)

        ui.send(b"\r")
        failed = display("GitHub HTTPS request failed", 67)
        if pixels:
            assert not paper_matches(failed, UP_TO_DATE, 22, 67)
        else:
            assert UP_TO_DATE.encode() not in failed

        ui.send(b"\r")
        display(f"Available {NEWER}", 67)
        ui.send(b"\r")
        staged = display(f"Ready to install {NEWER}", 67)
        if user_updates:
            if pixels:
                display("Install for your account.", 88)
            else:
                assert b"Install for your account." in staged
            ui.send(b"\r")
            ui.expected_exit = 76
            assert ui.process.wait(timeout=5) == 76
            assert (work / "install-arguments").read_text().splitlines() == [f"install-shell {NEWER}"]
        else:
            if pixels:
                display("sudo ./cardputer-zero-ui-update install", 130, "mono")
            ui.send(b"\x1b")
            if pixels:
                ui.receive()
            else:
                display("Settings")
    assert (work / "helper-arguments").read_text().splitlines() == [
        f"check {CURRENT}", f"check {CURRENT}", f"check {CURRENT}", f"stage {CURRENT} {NEWER}",
    ]


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as scratch:
        for kind in ("ansi", "pixel"):
            work = Path(scratch) / kind
            work.mkdir()
            run(work, kind == "pixel")
            target = Path(scratch) / (kind + "-user")
            target.mkdir()
            run(target, kind == "pixel", user_updates=True)
        subprocess.run([BUILD / "cardputer-zero-ui-rust", "--version"], check=True)
    print("Settings up-to-date message, network failure and download passed through ANSI and pixel")
