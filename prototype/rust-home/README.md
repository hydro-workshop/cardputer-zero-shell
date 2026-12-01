# Rust Home prototype

This branch evaluates the Rust runtime against Python at b4a1ac8. The prototype is
an independent executable, with no edits to the Python launcher, rasterizer,
getty/profile, access rules, backlight, kernel, or installed files. Enter on a
Home row opens a scope placeholder and Escape returns. The pocket lock supports
Tab then Enter and the Home and lock idle thresholds. Apps, Files, System,
editing preferences, the physical hold gesture and managed sign-out stay in
the Python application. The prototype reads relevant existing Home settings
and preferences. It writes no preferences.

## Build and run

On AArch64 Linux with Python 3, GNU binutils, Rust 1.85 or later, and a working
system C linker driver, run the following from the prototype worktree root.

~~~sh
prototype/rust-home/build.sh
prototype/rust-home/build/cardputer-zero-ui-rust --demo home --renderer ansi
prototype/rust-home/build/cardputer-zero-ui-rust --demo home --snapshot /tmp/rust-home.ppm
~~~

Use F/X or Up/Down to move, Enter to open a placeholder, and Esc to return.
Ctrl+C or SIGTERM restores the terminal and exits. A normal run uses local time
and live battery and Wi-Fi data at the same configured cadence as the baseline.
The default status tick is 30 seconds. The display makes no status wakeups while
blank. A bare Escape has the same short disambiguation timer as Python.

The pixel renderer uses the exact baseline AArch64 rectangle routine
(`libexec/cardputer-zero-ui/raster-aarch64.s`). Its generated tables come from
the baseline pixel glyphs and icons. Home uses the same RGB565 surface, damage
zone geometry, clipped copies, and DRM dirty rectangles. There is no new
animation or timer for the Home clock. The memory proxy and snapshots require
no graphical session or device privileges.

The experimental direct KMS path, selected by `--renderer pixel`, checks the
authenticated foreground tty1 context, local seat0 logind session, exact
Cardputer V5 SPI/DT binding, device number, and native 320×170 mode. It tries
RGB565 before XRGB8888. At a VT switch it restores the console CRTC and closes
the scanout before acknowledging release. On return it retries transient
activation, ACL and master failures on a bounded deadline, then redraws.
Ordinary incompatibilities fall back to ANSI. A failed console restore is
reported as an error. This prototype does not try fbdev. The existing Python
launch path is the production entry.

## Reproduce the comparison

Extract the baseline to a separate directory to keep its checkout pristine,
then build its native helper using the same assembler.

~~~sh
BASELINE=$(mktemp -d)
git archive b4a1ac8 | tar -x -C "$BASELINE"
"$BASELINE/extras/build-pixel.sh"
prototype/rust-home/build.sh
BASELINE_ENTRY="$BASELINE/bin/cardputer-zero-ui"
RUST_ENTRY="$PWD/prototype/rust-home/build/cardputer-zero-ui-rust"
python3 -B prototype/rust-home/verify.py "$BASELINE_ENTRY" "$RUST_ENTRY"
python3 -B prototype/rust-home/benchmark.py "$BASELINE_ENTRY" "$RUST_ENTRY"
~~~

For the KMS ABI and exact compatible tests, after the build run the following.

~~~sh
dir="$PWD/prototype/rust-home"
CZ_ASSETS="$dir/build/assets.rs" rustc --edition=2024 --test \
  -C "link-arg=$dir/build/raster.o" "$dir/main.rs" -o "$dir/build/unit-tests"
"$dir/build/unit-tests"
~~~

The benchmark alternates runtime order. Both runtimes use a 64×21 PTY,
identical status refresh (5 seconds for a short sampling window), live data,
Home timeout off, and the same alternating X/Up sequence. It records medians of
three runs per runtime and path, with 40 input events per run. Settled RSS/PSS
come from the child process’s `smaps_rollup`. CPU time comes from `schedstat`;
idle voluntary context switches and scheduled quanta are wakeup proxies.
The harness keeps the processes on the same Pi and does not change CPU governor,
task affinity, or host services.

The ANSI path runs the ordinary launchers and observes bytes at the PTY master.
The RGB565 path uses an in-process RAM target and notifies after a dirty copy.
Python invokes the actual launcher and its KMS buffer-copy code with a small
fixture wrapper replacing only scanout. That wrapper and its imports contribute
to the RAM path’s Python startup and memory and should be included when
interpreting the delta. The ANSI startup endpoint observes the first complete
footer. For navigation events the ANSI endpoint observes the first changed PTY
output; the pixel endpoint observes the completed RAM dirty copy. Both timings
include harness scheduling. No kernel KMS ioctl, SPI transfer, or panel response
is timed by either proxy.

## Pi4 results

Measured on AArch64 Pi4, Fedora kernel 7.3.4, Python 3.15.2 and a stripped
Rust 1.91.1 release build with fat LTO. The Rust executable was 464,096 bytes.
Both pixel paths used the shared native rasterizer. Each idle sample lasted
15.3 seconds. CPU times are summed per window, then compared as run medians.

| Metric | Python ANSI | Rust ANSI | Python RGB565 RAM | Rust RGB565 RAM |
|---|---:|---:|---:|---:|
| Settled RSS (KiB) | 19,288 | 2,228 | 22,388 | 2,416 |
| Settled PSS (KiB) | 13,571 | 636 | 16,630 | 805 |
| Launch → first software present (ms) | 189.477 | 5.879 | 343.883 | 7.155 |
| Idle CPU time (ms) | 6.704 | 2.997 | 8.485 | 4.187 |
| Idle voluntary context switches | 3 | 3 | 3 | 3 |
| Idle involuntary context switches | 0 | 0 | 0 | 3 |
| CPU time for 40 inputs (ms) | 61.351 | 7.547 | 103.252 | 11.646 |
| Input → software present p50 (ms) | 1.703 | 0.347 | 2.772 | 0.572 |
| Input → software present p95 (ms) | 2.106 | 0.565 | 4.408 | 1.670 |

Rust used about 95% less PSS, about 88–89% less CPU time for the input
sequence, and about 79–80% less software latency at p50. There were three
voluntary idle switches per 15.3-second window in all four cases, consistent
with the matching refresh schedule. The extra involuntary switches on the Rust
RAM path reflect scheduler preemption in these samples. Both pixel paths copied
108,800 bytes at initial paint and 24,320 bytes for each selection change.
A key without a UI effect produced no damage. There were no SPI or battery
readings in this comparison.

The tests exercised both Home entry points, byte-identical rendered RGB pixels,
ANSI Home parity at 64×21, 63×20 and 40×14, damage accounting, ANSI fallback,
lock flow, and restoration of PTY termios on SIGTERM. KMS checks covered the
ABI layouts, library symbols and exact Cardputer compatible matching. Pi4 did
not have system QEMU or the Cardputer DRM panel available. The KMS ioctl and
VT round-trip paths remain to be exercised on a suitable guest or the handheld.

## Physical A/B follow-up

On a separately authorized handheld test, use the same authenticated tty1 login
context and existing panel access for both binaries. Keep stock login and a
working recovery VT. Compare binaries sequentially with the same settings,
backlight, network state and input script. Confirm both really acquired the same
Cardputer DRM display and mode before recording. Include an idle interval,
selection moves, and a tty1 → tty2 → tty1 round trip. Check that text mode
returns after the stop signal. Use an external high-speed camera if LCD latency
is the metric.

The panel's SPI counter is optional. Validate that the DRM card resolves to the
real built-in device and driver before reading it. For example, with N replaced
by the already verified card number, resolve both paths and require them to
agree. Confirm the exact pair of compatibles and the panel module.

~~~sh
card=/sys/class/drm/cardN
panel=$(readlink -f /sys/bus/spi/devices/spi0.0)
test -n "$panel" && test "$(readlink -f "$card/device")" = "$panel" &&
  test "$(readlink -f "$panel/driver/module")" = /sys/module/panel_mipi_dbi_m &&
  tr '\000' '\n' < "$panel/of_node/compatible"
~~~

If that prints `cardputerzero,st7789v_lcd` and `panel-mipi-dbi-m5stack` and
`$panel/statistics/bytes_tx` is readable, record its value before and after
each matched workload and idle control. Skip the counter if unavailable.
Take the delta without resetting the counter. A 320×170 RGB565 frame is
108,800 payload bytes before overhead. The driver's combined damage and SPI
command traffic can make SPI traffic differ from RAM copy bytes. The counter
does not measure battery life or LCD latency.
