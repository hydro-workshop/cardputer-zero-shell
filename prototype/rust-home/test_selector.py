"""Exercise the optional runtime selector in a disposable directory."""
from pathlib import Path
import shlex
import subprocess
import tempfile

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]


def test():
    with tempfile.TemporaryDirectory(dir=HERE) as scratch:
        root = Path(scratch)
        python = root / "python entry"
        rust = root / "rust entry"
        marker = root / "opt-in"
        selector = root / "selector"
        for path, name, code in ((python, "python", 0), (rust, "rust", 75)):
            path.write_text(f'#!/bin/sh\nprintf "%s\\n" {name} "$@"\nexit {code}\n')
            path.chmod(0o700)
        source = (ROOT / "extras/rust-runtime-launcher.sh").read_text()
        for key, path in (("python", python), ("rust", rust), ("marker", marker)):
            start = source.index(f"{key}=")
            end = source.index("\n", start)
            source = source[:start] + f"{key}={shlex.quote(str(path))}" + source[end:]
        selector.write_text(source)
        selector.chmod(0o700)
        args = [selector, "--config", "a b.ini"]
        default = subprocess.run(args, capture_output=True)
        assert default.returncode == 0 and default.stdout == b"python\n--config\na b.ini\n"
        marker.touch()
        opt_in = subprocess.run(args, capture_output=True)
        assert opt_in.returncode == 75 and opt_in.stdout == b"rust\n--config\na b.ini\n"
        rust.unlink()
        absent = subprocess.run(args, capture_output=True)
        assert absent.returncode == 0 and absent.stdout == default.stdout


if __name__ == "__main__":
    test()
    print("Runtime selector default, opt-in, sign-out exit and missing-candidate fallback passed")
