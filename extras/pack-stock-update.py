#!/usr/bin/python3 -IB
"""Assemble the 1.2-alpha update assets before the official signing step."""
import argparse
import os
from pathlib import Path
import runpy
import sys

ROOT = Path(__file__).resolve().parents[1]


def prepare(image, stock, output, helper_path, wrapper_path, *, openssl="/usr/bin/openssl"):
    bootstrap = runpy.run_path(str(ROOT / "prototype/rust-home/stock_bootstrap.py"))
    helper = runpy.run_path(str(helper_path))
    update = helper["support"]
    owner = os.geteuid()
    apps = []
    for app in bootstrap["APP_IDS"]:
        payload = helper["verify"](app, stock, owner, openssl=openssl)
        bootstrap["require"](helper["binary_version"](app, payload) == "1.0-alpha",
                             f"Initial {app} version must be 1.0-alpha")
        apps.append(payload)
    limits = dict(zip(bootstrap["FILES"], bootstrap["LIMITS"]))
    wrapper = update["read_regular"](wrapper_path, limits[bootstrap["WRAPPER"]], owner)
    source = update["read_regular"](helper_path, limits[bootstrap["HELPER"]], owner)
    shell = update["read_regular"](image, update["MAX_UI"], owner)
    payload = bootstrap["assemble"](shell, (*apps, wrapper, source))
    output.mkdir(mode=0o700)
    update["put"](output / update["PAYLOAD"], payload, 0o755)
    update["put"](output / update["MANIFEST"], update["manifest_bytes"](bootstrap["VERSION"], payload), 0o644)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("shell_binary", "signed_stock_directory", "new_output_directory"):
        parser.add_argument(name, type=Path)
    args = parser.parse_args()
    try:
        prepare(args.shell_binary, args.signed_stock_directory, args.new_output_directory,
                ROOT / "bin/cardputer-zero-ui-app", ROOT / "bin/cardputer-zero-store")
    except Exception as error:
        sys.exit(f"pack-stock-update: {error}")


if __name__ == "__main__":
    main()
