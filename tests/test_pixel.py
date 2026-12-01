#!/usr/bin/env python3
"""Run historical Python pixel and kernel fixtures against their exact source."""
import os
from pathlib import Path
import subprocess
import sys

from historical import baseline


if __name__ == "__main__":
    with baseline() as source:
        if os.uname().machine in ("aarch64", "arm64"):
            subprocess.run([source / "extras/build-pixel.sh"], check=True)
        tests = source / "tests/test_pixel.py"
        subprocess.run([sys.executable, "-B", tests, *sys.argv[1:]], cwd=source, check=True)
