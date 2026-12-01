#!/usr/bin/env python3
"""Reproduce the checked-in terminal preview from its historical renderer."""
from pathlib import Path
import shutil
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tests"))
from historical import baseline


if __name__ == "__main__":
    with baseline() as source:
        subprocess.run([sys.executable, "-B", source / "extras/render-preview.py"], check=True)
        shutil.copyfile(source / "extras/preview.png", ROOT / "extras/preview.png")
