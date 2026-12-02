#!/bin/sh
set -eu
repo=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
cd "$repo"
src=$repo/prototype/rust-home
build=$src/build
./extras/build.sh
export CZ_ASSETS=$build/assets.rs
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
if [ -z "${CZ_TEST_APPS_DIR:-}" ]; then
    CZ_TEST_APPS_DIR=$build/stock-apps
    "$repo/../cardputer-zero-files/build.sh" "$CZ_TEST_APPS_DIR"
    "$repo/../cardputer-zero-terminal/build.sh" "$CZ_TEST_APPS_DIR"
fi
export CZ_TEST_APPS_DIR
CZ_RUST_ENTRY=$build/candidate-fixture python3 -B tests/test_pty.py
python3 -B tests/test_apps.py "$build/candidate-fixture" "$build"
python3 -B tests/test_tab_popup.py "$build/candidate-fixture"
python3 -B tests/test_esc_hold.py "$build/candidate-fixture"
python3 -B tests/test_app_switch.py "$build/candidate-fixture"
python3 -B tests/test_fieldnotes_home.py "$build/candidate-fixture"
python3 -B tests/test_updates.py
python3 -B tests/test_update_ui.py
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
if command -v dbus-daemon >/dev/null && python3 -B -c 'from gi.repository import Gio, GLib' >/dev/null 2>&1; then
    python3 -B "$src/test_wifi_bus.py" "$build/cardputer-zero-ui-rust" "$build/candidate-fixture"
else
    printf '%s\n' 'Private Wi-Fi bus test skipped. It needs dbus-daemon and Python GObject introspection.'
fi
if [ "$(id -u)" -ne 0 ] && command -v dbus-daemon >/dev/null &&
    command -v pkttyagent >/dev/null && command -v timedatectl >/dev/null &&
    command -v busctl >/dev/null && python3 -B -c 'from gi.repository import Gio, GLib' >/dev/null 2>&1; then
    python3 -B tests/test_timezone.py "$build/cardputer-zero-ui-rust" "$build/candidate-fixture"
else
    printf '%s\n' 'Private timezone bus test skipped. It needs a regular user, Fedora systemd and polkit tools, dbus-daemon and Python GObject introspection.'
fi
if command -v udevadm >/dev/null; then
    udevadm verify extras/udev/72-cardputer-zero-lcd.rules extras/udev/73-cardputer-zero-drm.rules
fi
