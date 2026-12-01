"""Stage exact native artifacts into fresh and upgraded disposable target trees."""
import hashlib
import os
from pathlib import Path
import shutil
import stat
import subprocess
import sys
import tempfile

from historical import ROOT

RULES = ("72-cardputer-zero-lcd.rules", "73-cardputer-zero-drm.rules")
LEGACY = (
    "usr/local/bin/cardputer-zero-ui-python",
    "usr/local/libexec/cardputer-zero-ui/cardputer-zero-ui-rust",
    "etc/cardputer-zero-ui/rust-runtime",
    *(f"usr/local/libexec/cardputer-zero-ui/{name}"
      for name in ("cz_pixel.py", "cz_drm.py", "cz_fbdev.py", "cz_panel.py", "pixel-native.so",
                   "__pycache__/cz_pixel.cpython-315.pyc")),
)
KEEP = {
    "etc/systemd/system/getty@tty1.service.d/90-local-admin.conf": b"enroll first\n",
    "etc/pam.d/login": b"stock PAM\n",
    "etc/selinux/config": b"SELINUX=enforcing\nSELINUXTYPE=targeted\n",
    "home/demo/.config/cardputer-zero-ui/config.ini": b"[display]\nrenderer=pixel\n",
    "home/demo/.local/state/cardputer-zero-ui/theme": b"Ice\n",
    "usr/local/libexec/cardputer-zero-ui/__pycache__/other.cpython-315.pyc": b"unrelated\n",
}


def seed(root, rel, value):
    path = root / rel
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(value)
    return path


def hashfile(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def install(root, build, *options, success=True):
    result = subprocess.run([ROOT / "extras/install.sh", "--root", root, "--staging",
                             "--build-dir", build, *options], capture_output=True, text=True)
    assert (result.returncode == 0) == success, (result.stdout, result.stderr)
    return result


def verify(root, build):
    manifest = [
        (build / "cardputer-zero-ui-rust", "usr/local/bin/cardputer-zero-ui", 0o755),
        (build / "cardputer-zero-ui-process", "usr/local/libexec/cardputer-zero-ui/cardputer-zero-ui-process", 0o755),
        (build / "cardputer-zero-ui-panel-policy", "usr/local/libexec/cardputer-zero-ui/cardputer-zero-ui-panel-policy", 0o755),
        (ROOT / "bin/cardputer-zero-ui-update", "usr/local/bin/cardputer-zero-ui-update", 0o755),
        (ROOT / "bin/cardputer-zero-ui-app", "usr/local/bin/cardputer-zero-ui-app", 0o755),
        (ROOT / "bin/cardputer-zero-ui-stop", "usr/local/bin/cardputer-zero-ui-stop", 0o755),
        (ROOT / "extras/profile.d/cardputer-zero-ui.sh", "etc/profile.d/cardputer-zero-ui.sh", 0o644),
    ]
    for source, destination, bits in manifest:
        target = root / destination
        assert hashfile(source) == hashfile(target)
        attrs = target.stat()
        assert stat.S_IMODE(attrs.st_mode) == bits and attrs.st_uid == os.getuid()
    return manifest


def exercise(work, build):
    clean = work / "clean root"
    clean.mkdir()
    install(clean, build)
    manifest = verify(clean, build)
    # The installed executable prints its embedded version before reading
    # the default config or checking for an interactive terminal.
    config = seed(work, "version-config/cardputer-zero-ui/config.ini", b"invalid config\n")
    env = dict(os.environ, XDG_CONFIG_HOME=str(config.parent.parent), TERM="dumb")
    result = subprocess.run([clean / "usr/local/bin/cardputer-zero-ui", "--version"],
                            stdin=subprocess.DEVNULL, capture_output=True, text=True, env=env, timeout=5)
    version = (ROOT / "VERSION").read_text(encoding="ascii").strip()
    assert (result.returncode, result.stdout, result.stderr) == (0, f"cardputer-zero-ui {version}\n", ""), result
    assert not (clean / "etc/udev").exists()
    inodes = [(clean / path).stat().st_ino for _, path, _ in manifest]
    install(clean, build)
    assert inodes == [(clean / path).stat().st_ino for _, path, _ in manifest]
    subprocess.run([clean / "usr/local/bin/cardputer-zero-ui", "--demo", "home",
                    "--snapshot", work / "home.png"], check=True)
    assert (work / "home.png").read_bytes().startswith(b"\x89PNG")

    old = work / "upgrade"
    old.mkdir()
    for rel, value in KEEP.items():
        seed(old, rel, value)
    for rel in (*LEGACY, "usr/local/bin/cardputer-zero-ui"):
        seed(old, rel, b"retired\n")
    for name in RULES:
        replacement = (ROOT / "extras/udev" / name).read_bytes().replace(
            b"/usr/local/libexec/cardputer-zero-ui/cardputer-zero-ui-panel-policy",
            b"/usr/bin/python3 -IS /usr/local/libexec/cardputer-zero-ui/cz_panel.py")
        seed(old, "etc/udev/rules.d/" + name, replacement)
    install(old, build)
    verify(old, build)
    install(old, build)
    assert all(not (old / rel).exists() for rel in LEGACY)
    for rel, value in KEEP.items():
        assert (old / rel).read_bytes() == value
    for name in RULES:
        assert hashfile(old / "etc/udev/rules.d" / name) == hashfile(ROOT / "extras/udev" / name)

    custom = work / "custom"
    custom.mkdir()
    filename = "etc/udev/rules.d/" + RULES[1]
    rule = seed(custom, filename, b'PROGRAM=="/usr/local/libexec/cardputer-zero-ui/cz_panel.py"\n')
    failure = install(custom, build, success=False)
    assert "customized legacy rule" in failure.stderr and not (custom / "usr").exists()
    install(custom, build, "--with-drm-uaccess")
    assert hashfile(rule) == hashfile(ROOT / "extras/udev" / RULES[1])
    assert not (custom / "etc/udev/rules.d" / RULES[0]).exists()

    guarded = work / "guarded"
    outside = work / "outside"
    outside.mkdir()
    (guarded / "usr/local").mkdir(parents=True)
    (guarded / "usr/local/bin").symlink_to(outside)
    fail = install(guarded, build, success=False)
    assert "symbolic-link target directory" in fail.stderr and not list(outside.iterdir())

    broken = work / "broken-build"
    shutil.copytree(build, broken, ignore=shutil.ignore_patterns("*.o", "*.rs", "test-*", "*fixture*"))
    (broken / "cardputer-zero-ui-process").write_text("not an ELF\n")
    unopened = work / "unopened"
    unopened.mkdir()
    assert "ELF64" in install(unopened, broken, success=False).stderr
    assert not list(unopened.iterdir())


if __name__ == "__main__":
    build = Path(sys.argv[1]).resolve() if len(sys.argv) > 1 else ROOT / "prototype/rust-home/build"
    with tempfile.TemporaryDirectory(dir=ROOT) as folder:
        exercise(Path(folder), build)
    print("Rust installer clean and upgraded staging, idempotency, migration, and preflight passed")
