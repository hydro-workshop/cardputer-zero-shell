# Cardputer Zero Rust runtime candidate

The Rust runtime at **307eb9d** was tested by the owner on the handheld.
The production cutover keeps its screen, input and display source unchanged.
The installed runtime uses no Python. The build's glyphs and fixed case-fold
table are in [assets/](assets/README.md), with the existing linked AArch64
rasterizer. Use [the installer and verification workflow](../../README.md)
from a fresh checkout. The measurements below compare the Rust release
with archived Python at **b4a1ac8**.

## Parity matrix

| Behavior | Verification |
|---|---|
| Home split, live status, glyphs, key mappings | RGB pixels compared in two configurations, ANSI at 64×21, 63×20 and 40×14, and the live Home cadence in the software A/B. |
| Apps grid and list | PTY navigation, view toggle and restart. Grid/list interaction compared in the pixel fixture. |
| Files | PTY navigation, controls, special entries, empty states and return to launcher. Pixel comparison for directories and preview. Regular files are pinned and checked before reading. |
| System | Battery percentage, Wi-Fi strength and name, and uptime checked in both Collage palettes; ANSI compared to the baseline. |
| Settings | Both renderers, theme switching, restart using existing XDG state files, and explicit-config overrides. |
| Wi-Fi | ANSI and pixel entry-point fixtures cover joining, disconnecting and managing saved profiles. Private D-Bus coverage checks profile identity and stale selections. |
| Lock and sleep | PTY blanking, wake-key consumption, Tab then Enter, wrong keys and restoring the previous page. Pixel comparison for visible lock and return. |
| Tab/Esc holds | The Collage overlays and ANSI fallback are exercised with trusted disposable markers. The release still uses the root-owned keyboard helper. |
| Managed sign-out and login | Existing profile exercised in a disposable tty fixture including confirmation, timeout and status 75. Standalone sessions use the privacy lock. Production profile and getty are unchanged. Actual PAM and enrollment were not run. |
| Renderer fallback | Release entry falls back to ANSI on PTY. Native tests cover ABI, exact panel matching and framebuffer mode validation. Live DRM/fbdev handoff remains a handheld check. |
| CLI and recovery | Actual entry snapshots, fixture options, terminal restoration and no Quit hotkey. The unchanged stock profile preserves status 75. |

Settings → Appearance separates **Layout** (Collage or Retro) from
**Palette** (Dark or Light). Home has a layout for both themes. Other pixel
screens use Collage when Retro has no equivalent. Both layouts keep the same
shortcuts and selection order. The ANSI rescue interface stays text-based;
its accent preference is also used by Retro Home.

Existing preferences stay in the same XDG state directory. The new `layout`
and `palette` files are written atomically alongside them. For unsaved
preferences the defaults are Collage and Dark; `[display] layout` and the
existing `home_theme` key set the initial choices. Configured timeouts
still take precedence. Collage covers every visible pixel screen, including
System, the Store catalogue and details, general notices and keyboard hold
popups. Term uses matching chrome around a dedicated monospace 52×15 pane;
the ANSI rescue renderer, stock login and fully blank sleep are unchanged.

## Reproduce tests and software timings

~~~sh
./extras/verify.sh
r="$PWD/prototype/rust-home"
base=$(mktemp -d)
git archive b4a1ac8 | tar -x -C "$base"
"$base/extras/build-pixel.sh"
python3 -B "$r/benchmark.py" "$base/bin/cardputer-zero-ui" "$r/build/cardputer-zero-ui-rust"
python3 -B "$r/benchmark.py" "$base/bin/cardputer-zero-ui" "$r/build/cardputer-zero-ui-rust" --screen files
~~~

The fixture executable must stay out of the packaging manifest. Its explicit
test-only build flag enables a disposable terminal and gesture marker, and an
interactive RAM image export. Release builds compile out those substitutions.
When Python GObject introspection and `dbus-daemon` are available, verification
also exercises the real Wi-Fi worker over a private D-Bus with the ANSI
entry point and the pixel RAM presenter.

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
Under a signed-in account, test scanning, joining open and WPA-Personal
networks, retrying an incorrect password, and reconnecting with a saved
profile in both renderers. Confirm NetworkManager saves a new per-user
profile and the same account can use it after restarting the UI. Disconnect
an active profile with auto-join enabled and confirm Wi-Fi stays disconnected
until you explicitly reconnect. Check auto-join changes after reopening the
UI and exercise Forget and Cancel on a disposable saved profile.

For optional read-only SPI evidence, verify the DRM device resolves to
`/sys/bus/spi/devices/spi0.0`, its driver module is
`/sys/module/panel_mipi_dbi_m` and the DT compatibility starts with
`cardputerzero,st7789v_lcd` and `panel-mipi-dbi-m5stack`. Read
`statistics/bytes_tx` before and after the same workload if the identified
panel exposes that counter. A 320×170 RGB565 frame is 108,800 payload bytes
before overhead. LCD latency requires a separate physical timing measurement.
