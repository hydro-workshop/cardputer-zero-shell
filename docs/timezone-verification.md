# Timezone verification

Run from the Shell checkout on the AArch64 Pi4 as a regular user. The
timezone test exported a fresh D-Bus socket per scenario and used in-memory
timedated and polkit services. The stock `timedatectl` and `pkttyagent` ran on
a controlling PTY. The fixture accepted or refused the request, or started
the real agent's identity chooser and cancelled it with Ctrl+C before PAM
credential entry.

The offline compiler run used the existing Fedora 45 image. The initial
`extras/verify.sh` invocation passed the Rust, installer, stop and getty
checks, then stopped at the Terminal app's libvterm download with curl
exit 6. The commands below reused the locally built Files binary from that
run and a cached Terminal 1.0-alpha binary, which matches the Terminal
checkout's `VERSION`. The broader regression run selected behavioral
tests that do not generate signatures.

```sh
tmp="$PWD/prototype/rust-home/build/timezone-tmp"
mkdir -p "$tmp/stock-apps"
cp /home/hydro/.cache/cardputer-zero-user-updates/tab-release/stock/cardputer-zero-terminal "$tmp/stock-apps/"
cp prototype/rust-home/build/stock-apps/cardputer-zero-files "$tmp/stock-apps/"

podman run --rm --pull=never --network=none --userns=keep-id --security-opt label=disable \
    -v /home/hydro/Projects:/projects -w /projects/cardputer-zero-ui \
    -e TMPDIR=/projects/cardputer-zero-ui/prototype/rust-home/build/timezone-tmp \
    localhost/cz-updater-test-tools:45 sh -ec '
src="$PWD/prototype/rust-home"
build="$src/build"
./extras/build.sh
export CZ_ASSETS="$build/assets.rs"
rustc --edition=2024 --cfg cz_test -C opt-level=1 -C "link-arg=$build/raster.o" \
    "$src/main.rs" -o "$build/candidate-fixture"
rustc --edition=2024 --cfg cz_test "$src/process.rs" -o "$build/process-fixture"
rustc --edition=2024 --test -C "link-arg=$build/raster.o" "$src/main.rs" -o "$build/test-runtime"
"$build/test-runtime"
for utility in process panel_policy; do
    rustc --edition=2024 --test "$src/$utility.rs" -o "$build/test-$utility"
    "$build/test-$utility"
done
'
```

The historical renderer suite includes a release-binary Files check. The
container initially had no Files app in the production path. The rerun
installed Files into the disposable container image's writable layer and
dropped to the regular user before starting the checks.

```sh
podman run --rm --pull=never --network=none --userns=keep-id --user 0 --security-opt label=disable \
    -v /home/hydro/Projects:/projects -w /projects/cardputer-zero-ui \
    -e TEST_UID="$(id -u)" -e TEST_GID="$(id -g)" \
    -e TMPDIR=/projects/cardputer-zero-ui/prototype/rust-home/build/timezone-tmp \
    localhost/cz-updater-test-tools:45 sh -ec '
install -d -m 0755 /usr/local/libexec/cardputer-zero-ui/apps
install -m 0755 prototype/rust-home/build/timezone-tmp/stock-apps/cardputer-zero-files \
    /usr/local/libexec/cardputer-zero-ui/apps/cardputer-zero-files
export PYTHONPATH="$PWD/tests"
export HOME="$TMPDIR" XDG_CONFIG_HOME="$TMPDIR" XDG_STATE_HOME="$TMPDIR"
setpriv --reuid="$TEST_UID" --regid="$TEST_GID" --clear-groups python3 -B - <<'"'"'PY'"'"'
import os
import subprocess
import sys
from historical import ROOT, baseline
source = ROOT / "prototype/rust-home"
env = dict(os.environ, CZ_TEST_APPS_DIR=str(source / "build/timezone-tmp/stock-apps"))
with baseline() as archived:
    subprocess.run([archived / "extras/build-pixel.sh"], check=True)
    subprocess.run([sys.executable, "-B", source / "verify.py", archived / "bin/cardputer-zero-ui",
                    source / "build/cardputer-zero-ui-rust", source / "build/candidate-fixture"], check=True, env=env)
PY
'
```

The remaining checks used the Pi4's Fedora 45 systemd 262.1 and polkit 127.
The fallback D-Bus address pointed at an absent socket. The two private bus
tests gave the Shell their own socket addresses.

```sh
export TMPDIR="$PWD/prototype/rust-home/build/timezone-tmp"
export DBUS_SYSTEM_BUS_ADDRESS="unix:path=$TMPDIR/no-host-bus"
export CZ_TEST_APPS_DIR="$TMPDIR/stock-apps"
src="$PWD/prototype/rust-home"
build="$src/build"

"$build/cardputer-zero-ui-rust" --version
python3 -B tests/test_install.py
python3 -B tests/test_stop.py
python3 -B tests/test_getty.py
python3 -B tests/test_timezone.py "$build/cardputer-zero-ui-rust" "$build/candidate-fixture"
python3 -B "$src/test_wifi_bus.py" "$build/cardputer-zero-ui-rust" "$build/candidate-fixture"
CZ_RUST_ENTRY="$build/candidate-fixture" python3 -B tests/test_pty.py
python3 -B tests/test_tab_popup.py "$build/candidate-fixture"
python3 -B tests/test_update_ui.py

PYTHONPATH="$PWD/tests" python3 -B - "$build/candidate-fixture" "$build" <<'PY'
from pathlib import Path
from tempfile import TemporaryDirectory
from test_apps import (SHELL, test_lifecycle, test_terminal, test_terminal_ctrl_d,
                       test_terminal_launch_input, test_terminal_idle, verify_files)

with TemporaryDirectory(prefix="cz-app-behavior-") as folder:
    work = Path(folder)
    files = work / "files"
    files.mkdir()
    test_lifecycle(work / "lifecycle")
    verify_files(SHELL, SHELL, files)
    test_terminal(work / "terminal")
    test_terminal_ctrl_d(work / "ctrl-d")
    test_terminal_launch_input(work / "launch-input")
    test_terminal_idle(work / "idle")
print("App lifecycle, Files renderers, and Terminal PTY behavior passed")
PY
```

## Results

| Check | Result |
| --- | --- |
| Initial feature branch | `cardputer-zero-ui 1.8-alpha` (released with the combined 1.9-alpha update) |
| Rust runtime, process helper, panel policy | 7 passed |
| Private timezone bus | Passed in 40×14 ANSI and 320×170 pixel. Region and arrow navigation, mixed-case search, current and selected rows, Escape before applying, successful apply, policy denial, service and catalog errors, real tty agent registration and Ctrl+C, and both clocks were checked. |
| Private NetworkManager bus | Passed in ANSI and pixel, including scrolling and unreachable profiles. |
| Installer, pidfd stop and getty | Passed staging, migration, scope, login-profile handoff and tty restoration. |
| PTY, Tab popup and Settings Updates | Passed in the existing fixture suite. |
| Historical renderer and navigation suite | Passed ANSI and pixel parity on unchanged screens, Settings scrolling, Apps and Files navigation, Wi-Fi isolation, fallback and preference round-trip. |
| Stock app behavior | Passed app lifecycle, Files renderers and Terminal PTY checks. |

## On-device coverage

The fixture uses a PTY and the Shell's 320×170 memory presenter. Verify the
physical tty1 framebuffer handoff and return, the Fn-layer navigation keys,
and a complete Fedora PAM authorization on the handheld during release
validation. Fedora's stock `pkttyagent` is supplied by the `polkit` RPM.
