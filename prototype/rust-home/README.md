# Cardputer Zero Rust runtime candidate

This branch ports the Python runtime from b4a1ac8, starting from Rust Home at
f74ce4a. The Python launcher, stock Fedora login and enrollment, device access
rules, and rasterizer stay in place. Runtime drawing calls the same AArch64
rectangle routine. Build-time Python generates tables from the baseline glyphs,
icons, palette, and clock digits. The Rust runtime has no Cargo dependencies.
It uses the system C library and only loads libdrm and libsystemd for KMS.

## Build and exercise

Build on AArch64 Linux with Rust 1.85 or later, GNU binutils, Python 3, and a C
linker driver. Run from the branch worktree.

~~~sh
prototype/rust-home/build.sh
r="$PWD/prototype/rust-home"
"$r/build/cardputer-zero-ui-rust" --demo home --renderer ansi
"$r/build/cardputer-zero-ui-rust" --demo lock --snapshot /tmp/cardputer-lock.png
~~~

The candidate is the stripped binary in the build folder. All six demo screens,
apps fixture lists, custom INI configuration, and native 320×170 PNGs are
available. Snapshots have deterministic pixels and can use different PNG
compression from Python.

## Parity matrix

| Behavior | Verification |
|---|---|
| Home split, live status, glyphs, key mappings | RGB pixels compared in two configurations, ANSI at 64×21, 63×20 and 40×14, and the live Home cadence in the software A/B. |
| Apps grid and list | PTY navigation, view toggle and restart. Grid/list interaction compared in the pixel fixture. |
| Files | PTY navigation, controls, special entries, empty states and return to launcher. Pixel comparison for directories and preview. Regular files are pinned and checked before reading. |
| System | Battery, Wi-Fi and uptime layouts compared on ANSI and pixels. |
| Settings | Both renderers, theme switching, restart using existing XDG state files, and explicit-config overrides. |
| Lock and sleep | PTY blanking, wake-key consumption, Tab then Enter, wrong keys and restoring the previous page. Pixel comparison for visible lock and return. |
| Built-in Tab hold | Inotify with a trusted disposable marker in a managed fixture. The release uses the fixed root-owned directory. Physical keyboard service remains a handheld check. |
| Managed sign-out and login | Existing profile exercised in a disposable tty fixture including confirmation, timeout and status 75. Standalone sessions use the privacy lock. Production profile and getty are unchanged. Actual PAM and enrollment were not run. |
| Renderer fallback | Release entry falls back to ANSI on PTY. Native tests cover ABI, exact panel matching and framebuffer mode validation. Live DRM/fbdev handoff remains a handheld check. |
| CLI and recovery | Actual entry snapshots, fixture options, terminal restoration and no Quit hotkey. The optional selector preserves argv and status 75. |

The candidate uses the same eight preference files in the existing XDG state
directory, with file sync, atomic rename and directory sync. Python and Rust
can both read the preferences, so no data conversion is needed.

## Staging and rollback

These are packaging instructions for a separately approved deployment. Python
remains the default. Keep its libexec modules and the existing udev access
rules.

| Source | Installed path | Mode |
|---|---|---:|
| Unchanged Python entry, `bin/cardputer-zero-ui` | `/usr/local/bin/cardputer-zero-ui-python` | `0755` |
| `prototype/rust-home/build/cardputer-zero-ui-rust` | `/usr/local/libexec/cardputer-zero-ui/cardputer-zero-ui-rust` | `0755` |
| `extras/rust-runtime-launcher.sh` | `/usr/local/bin/cardputer-zero-ui` | `0755` |

Install all three as root:root. Verify the Rust binary in a development
terminal with `--demo home --renderer ansi`. A root-created regular marker at
`/etc/cardputer-zero-ui/rust-runtime` selects it on the next launch. Removing
that marker or omitting the executable selects Python on the next launch.
Keep a recovery VT during the handheld checkout. The selector uses exec,
preserves status 75 for the existing profile and avoids launching a second
process after runtime or terminal restore failure. For complete removal,
restore the original Python entry at `/usr/local/bin/cardputer-zero-ui`.
Stock getty and account enrollment require no changes.

The display order is verified SPI DRM, verified tty1-mapped fbdev, then ANSI.
Native rendering remains restricted to authenticated unprivileged tty1. DRM
also validates the logind session and retries transient active-seat, ACL and
master failures on a bounded deadline. Restoration failures are surfaced
before the UI can draw over an uncertain VT.

## Reproduce tests and software timings

~~~sh
r="$PWD/prototype/rust-home"
base=$(mktemp -d)
git archive b4a1ac8 | tar -x -C "$base"
"$base/extras/build-pixel.sh"
"$r/build.sh"
export CZ_ASSETS="$r/build/assets.rs" CZ_CASEFOLD="$r/build/casefold.rs"
rustc --edition=2024 --cfg cz_test -C opt-level=1 \
  -C "link-arg=$r/build/raster.o" "$r/main.rs" -o "$r/build/candidate-fixture"
rustc --edition=2024 --test -C "link-arg=$r/build/raster.o" "$r/main.rs" -o "$r/build/unit-tests"
"$r/build/unit-tests"
python3 -B "$r/verify.py" "$base/bin/cardputer-zero-ui" \
  "$r/build/cardputer-zero-ui-rust" "$r/build/candidate-fixture"
CZ_RUST_ENTRY="$r/build/cardputer-zero-ui-rust" \
CZ_RUST_MANAGED_FIXTURE="$r/build/candidate-fixture" python3 -B tests/test_pty.py
python3 -B tests/test_getty.py
python3 -B "$r/test_selector.py"
python3 -B "$r/benchmark.py" "$base/bin/cardputer-zero-ui" "$r/build/cardputer-zero-ui-rust"
python3 -B "$r/benchmark.py" "$base/bin/cardputer-zero-ui" "$r/build/cardputer-zero-ui-rust" --screen files
~~~

The fixture executable must stay out of the packaging manifest. Its explicit
test-only build flag enables a disposable terminal and gesture marker, and an
interactive RAM image export. Release builds compile out those substitutions.

The benchmark uses a 64×21 PTY, equivalent settings, identical inputs, and
alternating runtime order. Home samples live status with five-second refresh.
Files opens and closes the same text preview. RSS/PSS come from
`smaps_rollup`. CPU time comes from `schedstat` and voluntary switches are a
wakeup proxy. ANSI timing observes PTY output and pixel timing observes the
completed RGB565 RAM dirty copy. The Python pixel path uses its ordinary
renderer and buffer-copy code with a small fixture wrapper. That wrapper
contributes to startup and memory on the Python pixel path.

## Pi4 comparison

AArch64 Pi4, Fedora kernel 7.3.4, Python 3.15.2 and Rust 1.91.1.
The stripped Rust build was 660,704 bytes. Each row summarizes three runs
per runtime with a 5.3-second idle window and 40 navigation inputs. The table
reports Python → Rust. The files-opening benchmark used a clean temporary
home. The same native assembly handled both pixel paths.

| Workload | Path | PSS (KiB) | RSS (KiB) | Startup (ms) | CPU / 40 keys (ms) | Present p50 (ms) | Present p95 (ms) |
|---|---|---:|---:|---:|---:|---:|---:|
| Home | ANSI PTY | 14,336 → 820 | 20,012 → 2,396 | 184.464 → 6.311 | 62.270 → 7.812 | 1.697 → 0.353 | 2.039 → 0.586 |
| Home | RGB565 RAM | 15,498 → 2,982 | 21,180 → 4,564 | 244.863 → 7.277 | 90.541 → 7.696 | 2.462 → 0.330 | 2.718 → 0.419 |
| Files | ANSI PTY | 13,818 → 830 | 19,248 → 2,412 | 160.801 → 5.931 | 87.023 → 14.167 | 2.432 → 0.580 | 3.186 → 0.886 |
| Files | RGB565 RAM | 15,146 → 1,034 | 20,748 → 2,616 | 232.845 → 6.082 | 446.753 → 19.845 | 9.963 → 0.715 | 16.442 → 1.070 |

Home recorded one voluntary switch during each median idle window in both
runtimes and both paths. Files recorded zero. Home idle CPU was 2.394 → 0.974 ms
on ANSI and 2.080 → 0.907 ms on RGB565 RAM. Files idle CPU was 0 ms across the
reported medians. A Home selection move copied 24,320 RGB565 bytes. Opening
the test text preview copied 98,592 bytes in both runtimes. The interactive
fixture also compared rendered pixels and damage after the same key sequence.

These are software-path measurements on Pi4. The final candidate was tested
through its interactive launcher, managed PTY profile fixture, snapshots and
RAM presenter. The Rust KMS ABI and fbdev mode validators passed. Neither
system QEMU nor the Cardputer panel was available for this run, so physical VT
handoff, SPI traffic, LCD timing, and battery impact remain unmeasured.

## Handheld checks

In a separately approved handheld session, retain a recovery VT and check
tty1 → tty2 → tty1 with live DRM and, if exposed, verified fbdev. Confirm ANSI
fallback on capability failure and text restoration on signal and confirmed
sign-out. Test the built-in hold gesture and a subsequent stock Fedora login.
Use matched status conditions, brightness and inputs for the comparison.

For optional read-only SPI evidence, verify the DRM device resolves to
`/sys/bus/spi/devices/spi0.0`, its driver module is
`/sys/module/panel_mipi_dbi_m` and the DT compatibility starts with
`cardputerzero,st7789v_lcd` and `panel-mipi-dbi-m5stack`. Read
`statistics/bytes_tx` before and after the same workload if the identified
panel exposes that counter. A 320×170 RGB565 frame is 108,800 payload bytes
before overhead. LCD latency requires a separate physical timing measurement.
