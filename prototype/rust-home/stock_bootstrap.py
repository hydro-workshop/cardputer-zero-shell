"""One-time stock installation from the already authenticated Shell ELF."""
import fcntl
import os
from pathlib import Path
import runpy
import shutil
import stat
import struct
import subprocess
import sys
import tempfile

VERSION = "1.2-alpha"
APP_IDS = ("files", "terminal", "store")
BINDIR = Path("usr/local/bin")
APPDIR = Path("usr/local/libexec/cardputer-zero-ui/apps")
HOST = BINDIR / "cardputer-zero-ui"
HELPER = BINDIR / "cardputer-zero-ui-app"
UPDATE = BINDIR / "cardputer-zero-ui-update"
WRAPPER = BINDIR / "cardputer-zero-store"
FILES = (*(APPDIR / f"cardputer-zero-{app}" for app in APP_IDS), WRAPPER, HELPER)
LIMITS = (*(8 * 1024 * 1024 for _ in APP_IDS), 8192, 64 * 1024)
MAGIC = b"CZ-STOCK-01\n"
HEADER = struct.Struct(">5I")
VERSION_LINE = b"\nCARDPUTER-ZERO-UI-VERSION=1.2-alpha\n"
MAX_UI = 8 * 1024 * 1024


def require(test, message):
    if not test:
        raise ValueError(message)


def assemble(image, members):
    require(image.endswith(VERSION_LINE), "Expected the Shell 1.2-alpha executable")
    require(not image[:-len(VERSION_LINE)].endswith(MAGIC), "Shell already contains stock apps")
    require(len(members) == len(FILES) and all(0 < len(data) <= limit
            for data, limit in zip(members, LIMITS)), "Invalid stock member size")
    result = (image[:-len(VERSION_LINE)] + b"".join(members)
              + HEADER.pack(*(len(data) for data in members)) + MAGIC + VERSION_LINE)
    require(len(result) <= MAX_UI, "Stock Shell exceeds the installed updater's 8 MiB limit")
    return result


def unpack(image):
    trailer = MAGIC + VERSION_LINE
    require(len(image) <= MAX_UI and image.endswith(trailer), "This Shell has no stock migration")
    offset = len(image) - len(trailer) - HEADER.size
    require(offset >= 64, "Invalid stock trailer")
    lengths = HEADER.unpack_from(image, offset)
    first = offset - sum(lengths)
    require(first >= 64 and all(0 < size <= limit for size, limit in zip(lengths, LIMITS)),
            "Invalid stock member size")
    parts = {}
    for path, length in zip(FILES, lengths):
        parts[path] = image[first:first + length]
        first += length
    return parts


def migrate(root, owner, support, confirm, label):
    bindir = root / BINDIR
    support["trusted_dir"](bindir, root, owner)
    fd = os.open(bindir / support["LOCK"], os.O_RDWR | os.O_CREAT | support["SAFE_OPEN"], 0o600)
    try:
        info = os.fstat(fd)
        require(stat.S_ISREG(info.st_mode) and info.st_uid == owner and info.st_nlink == 1
                and not info.st_mode & 0o077, "Unsafe update lock")
        fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
        # The legacy updater owns this lock and authenticated these installed bytes.
        image = support["read_regular"](root / HOST, MAX_UI, owner)
        parts = unpack(image)
        directory = root / APPDIR
        support["trusted_dir"](directory.parent, root, owner)
        if os.path.lexists(directory):
            support["trusted_dir"](directory, root, owner)
        pending = {}
        limits = dict(zip(FILES, LIMITS))
        for path, payload in parts.items():
            dest = root / path
            if os.path.lexists(dest):
                existing = support["read_regular"](dest, limits[path], owner)
                require(stat.S_IMODE(dest.lstat().st_mode) == 0o755, f"Unsafe stock file {path.name}")
                if path in (HELPER, WRAPPER):
                    require(existing == payload, f"Existing {path.name} differs; leaving it in place")
            else:
                pending[path] = payload
        if not pending:
            return "Stock apps are already installed."
        confirm(tuple(path.name for path in pending))
        if not directory.exists():
            with tempfile.TemporaryDirectory(prefix=".cz-stock-", dir=directory.parent) as temp:
                staged = Path(temp) / "directory"
                staged.mkdir(mode=0o755)
                staged.chmod(0o755)
                context = label(directory)
                if context is not None:
                    os.setxattr(staged, "security.selinux", context)
                support["sync_dir"](staged)
                os.rename(staged, directory)
                support["sync_dir"](directory.parent)
        # Every member becomes visible only after its complete contents and
        # target label are durable. The app helper is published last.
        for path, payload in pending.items():
            dest = root / path
            with tempfile.TemporaryDirectory(prefix=".cz-stock-", dir=dest.parent) as temp:
                staged = Path(temp) / "member"
                support["put"](staged, payload, 0o755, label(dest))
                os.link(staged, dest, follow_symlinks=False)
                support["sync_dir"](dest.parent)
        return "Stock apps are installed. Restart the Shell on tty1."
    finally:
        os.close(fd)


def cli():
    require(len(sys.argv) == 1 and os.geteuid() == 0 and os.uname().machine == "aarch64"
            and os.environ.get("SUDO_TTY") == "/dev/tty2"
            and all(os.isatty(fd) for fd in (0, 1)), "Run with sudo from local tty2")
    user = os.environ.get("SUDO_UID", "")
    require(user.isascii() and user.isdecimal() and int(user) > 0, "Use your normal sudo login")
    root = Path("/")
    for path in (root, root / "usr", root / "usr/local", root / BINDIR, root / UPDATE):
        info = path.lstat()
        ok_type = stat.S_ISREG(info.st_mode) if path == root / UPDATE else stat.S_ISDIR(info.st_mode)
        require(ok_type and info.st_uid == 0 and not info.st_mode & 0o022,
                "Unsafe installed update helper")
    support = runpy.run_path(str(root / UPDATE))
    env = support["ENV"]
    selinux = Path("/sys/fs/selinux/enforce").exists()

    def tool(name, *args):
        binary = shutil.which(name, path=env["PATH"])
        require(binary is not None, f"Missing SELinux tool {name}")
        return subprocess.check_output([binary, *args], env=env, text=True, timeout=5).strip()

    def label(path):
        return tool("matchpathcon", "-n", path).encode() + b"\0" if selinux else None

    def confirm(files):
        print("Install missing stock files:", ", ".join(files))
        print("Type stock to continue: ", end="", flush=True)
        require(sys.stdin.readline(32).strip() == "stock", "Stock installation cancelled")

    try:
        print(migrate(root, 0, support, confirm, label))
    except support["UpdateError"] as error:
        raise ValueError(str(error)) from error


if __name__ == "__main__":
    try:
        cli()
    except (OSError, ValueError, subprocess.SubprocessError) as error:
        sys.exit(f"cardputer-zero-ui: {error}")
