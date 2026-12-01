#!/bin/sh
set -eu
repo=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
cd "$repo"
src=$repo/prototype/rust-home
build=$src/build
./extras/build.sh
export CZ_ASSETS=$build/assets.rs CZ_CASEFOLD=$build/casefold.rs
"${RUSTC:-rustc}" --edition=2024 --cfg cz_test -C opt-level=1 -C "linker=${CC:-cc}" \
    -C "link-arg=$build/raster.o" "$src/main.rs" -o "$build/candidate-fixture"
"${RUSTC:-rustc}" --edition=2024 --cfg cz_test -C "linker=${CC:-cc}" "$src/process.rs" -o "$build/process-fixture"
"${RUSTC:-rustc}" --edition=2024 --test -C "linker=${CC:-cc}" -C "link-arg=$build/raster.o" \
    "$src/main.rs" -o "$build/test-runtime"
"$build/test-runtime"
for utility in process panel_policy; do
    "${RUSTC:-rustc}" --edition=2024 --test -C "linker=${CC:-cc}" "$src/$utility.rs" -o "$build/test-$utility"
    "$build/test-$utility"
done
python3 -B tests/test_install.py
python3 -B tests/test_stop.py
python3 -B tests/test_getty.py
python3 -B tests/test_pty.py
PYTHONPATH=$repo/tests python3 -B - <<'PY'
import subprocess
import sys

from historical import ROOT, baseline

source = ROOT / "prototype/rust-home"
with baseline() as archived:
    subprocess.run([archived / "extras/build-pixel.sh"], check=True)
    subprocess.run([sys.executable, "-B", source / "verify.py", archived / "bin/cardputer-zero-ui",
                    source / "build/cardputer-zero-ui-rust", source / "build/candidate-fixture"], check=True)
PY
if command -v udevadm >/dev/null; then
    udevadm verify extras/udev/72-cardputer-zero-lcd.rules extras/udev/73-cardputer-zero-drm.rules
fi
