# Cardputer Zero UI

A local terminal UI for Fedora Ground Zero on the Cardputer Zero. It uses the existing Linux console, Spleentt 5x8 font and keyboard layers. The viewport fits the 64×21 and 63×20 console variants and centers itself on larger terminals. A 40×14 terminal is the minimum.

![Home, lock, settings and empty apps grid, rendered from the demo](extras/preview.png)

The preview renders the UI's character cells at 2× using a substitute monospace font and simulated console colours. It includes both 63×20 and 64×21. The layout uses the outer console cells for selection, status and key hints.

## Run

Use Linux with Python 3.9 or later, GNU env and an interactive ANSI terminal. No packages beyond the standard Python runtime are needed.

~~~sh
./bin/cardputer-zero-ui
./bin/cardputer-zero-ui --config config.example.ini
./bin/cardputer-zero-ui --demo lock
./bin/cardputer-zero-ui --demo apps --fixture tests/apps.txt
~~~

| Key | Action |
| --- | --- |
| Arrow keys or **W A S D** | Move. Left and right also change a setting. |
| **Enter** | Open a screen or change a setting. On the lock screen, press it after Tab. |
| **Tab**, then **Enter** | Resume the current view from the screen lock. |
| **Esc** or **B** | Return home. |
| **V** | Toggle the apps screen between grid and list. |
| **L** | Lock the current view immediately. |
| **Hold Tab for 5 seconds** | Lock from the built-in keyboard when the optional hardware service is running. |
| **Q** | Exit to the shell from an unlocked UI screen. |
| **Ctrl+C** | Exit and restore terminal settings. |

Letter shortcuts use lowercase. Arrow and Escape sequences work when the existing keyboard layer emits them. The letter shortcuts keep navigation usable without switching layers. Files shows its availability in Home. System displays status read from Linux. Apps ships empty in both views. The test fixture is display-only and available through demo mode.

By default the unlocked UI blanks after 60 seconds of inactivity. Press any key that the terminal delivers to wake to the clock and lock screen. The lock screen defaults to a separate 10-second visible period after a manual lock or wake. The wake key is discarded. Press Tab followed by Enter to resume where you left off. An intervening or reversed key press cannot unlock it. Press **L** to open the same lock screen immediately.

This is a password-free privacy screen inside an already authenticated session. To secure the console, exit the UI and log out of the shell so Linux requires account credentials again. Ctrl+C still exits to the shell when sign-out is Off. While blanked, the app displays black, hides the cursor, and stops refreshing status and the clock. The console driver controls the physical backlight. Backlight behavior and battery savings require hardware measurement.

## Configure

To change the defaults, copy [config.example.ini](config.example.ini) to **$XDG_CONFIG_HOME/cardputer-zero-ui/config.ini**, using **~/.config** when the environment variable is unset, or supply an explicit path with **--config**. Without a configuration file, the example's values are the defaults. Invalid values and unknown options print a diagnostic and exit before changing the terminal.

Set the ANSI palette and brightness, clock format, status visibility and sampling interval, home selection, startup screen, apps view, labels and letter bindings. Colour names are the eight standard ANSI colours. Labels support up to 14 printable ASCII characters. Bindings use distinct lowercase ASCII letters, alongside the fixed arrows, Enter and Esc.

**Settings → Screen timeout** controls the unlocked UI and offers Off, 15 s, 30 s, 60 s, 120 s and 300 s. **Lock timeout** controls how long the lock screen stays visible and offers Off, 5 s, 10 s, 15 s, 30 s, 60 s and 120 s. Use Left or Right to cycle, or Enter for the next value. The UI saves these values separately in **$XDG_STATE_HOME/cardputer-zero-ui/screen-timeout** and **lock-timeout**, with **~/.local/state** as the default. It replaces the changed state file atomically and leaves the INI intact. Other in-app changes last for the current process.

Optional **[display] timeout_seconds** and **lock_timeout_seconds** values in the default INI, each from 0 to 3600, seed the settings before a user choice exists. Zero disables the corresponding blanking timer. Values in an explicit **--config** take precedence and the corresponding row is marked **(config)**. In that launch, edit the INI to change the fixed value. Explicit files without a timeout still use the normal per-user preference. Demo mode keeps settings in memory.

The settings affect the interface. Linux Wi-Fi, console brightness and device power are controlled outside the UI. System always shows the available diagnostics. Battery percentage and charging come from Linux power-supply data, Wi-Fi comes from detected wireless interfaces with carrier, and uptime comes from Linux. Missing status values appear as **--**. Wi-Fi carrier indicates a link to an access point.

## Built-in keyboard hold-to-lock

The UI on tty1 listens for the optional hardware-key service. That service validates a continuous five-second Tab hold on the built-in keyboard and atomically replaces **/run/cardputer-gestures/tab-hold**. The root-owned directory and regular file must be readable to the UI account and writable only by their owner. Typical modes are 0755 for the directory and 0644 for the marker. The file holds one unsigned decimal CLOCK_MONOTONIC timestamp in nanoseconds followed by a newline.

The UI watches for fresh replacements with inotify. If the directory is absent at launch, holds are unavailable until the next launch. L and Tab→Enter still work. Terminal Tab input and repeats by themselves never trigger a hold. A marker received while blanked or already locked leaves the screen and its timers alone.

## Optional sign-out timeout

**Settings → Sign-out timeout** is available when Fedora's interactive non-root Bash login on tty1 starts the UI through the installed system-wide profile. The default is **Off**. Choose 2, 5, 10, 15, or 30 minutes to have the profile end that login after inactivity. The tty1 getty then returns to the Fedora sign-in prompt.

A recognized action in the unlocked UI restarts the sign-out interval. Blanking, waking, lock input, and Tab→Enter by itself leave that deadline in place. The screen timeout and Tab→Enter still provide the fast privacy lock before sign-out. With sign-out enabled, Ctrl+C from the locked or blanked UI is treated as lock input. Q and Ctrl+C from the unlocked UI still return to the current shell, ending the UI's timer. Use the shell's logout to end the session when already at the shell.

The user preference is stored in **$XDG_STATE_HOME/cardputer-zero-ui/signout-timeout**, with **~/.local/state** as the default. An optional **[session] signout_seconds** value from 0 to 3600 seeds the preference. Use 0 for Off. An explicit **--config** containing that value fixes it for the launch. Standalone, development, recovery, and personal-launcher sessions cannot trigger tty1 sign-out.

## Opt-in pixel display

ANSI remains the default. The pixel renderer uses a 320×170 RGB565 surface, hand-set bitmap glyphs and icons, and the same keyboard, settings, lock and sign-out state as ANSI. It tracks changed regions and leaves the framebuffer untouched on a visually unchanged update. The bright-text setting changes the foreground intensity. The renderer does not alter the backlight level.

Run this from the checkout for a quick test on any Linux host:

~~~sh
./bin/cardputer-zero-ui --demo home --snapshot ./home.png
~~~

Use **lock**, **settings**, **apps** or **system** for a different screen. The [pixel preview](extras/pixel-preview.png) is made from four such snapshots at native resolution. The snapshot needs Python only. An optional AArch64 native raster helper uses the same commands and output. Build it with GNU assembler and linker, without installing it on the build host:

~~~sh
./extras/build-pixel.sh
~~~

The helper is loaded when present. The portable rasterizer handles a missing or incompatible helper. There are no desktop, SDL, or browser dependencies.

### Install on an offline target

Use the verified target root and the same admin maintenance shell described in [Boot flow and offline install](#boot-flow-and-offline-install). For a newly flashed image, install the four existing boot files in that section as well. The existing tty1 enrollment hook and PAM sign-in run before the pixel renderer is eligible. Install the new files **in addition to** the existing tty1 banner, getty drop-in and login profile. All installed files are root-owned.

| Repository source | Installed path | Mode |
| --- | --- | --- |
| **bin/cardputer-zero-ui** | **/usr/local/bin/cardputer-zero-ui** | 0755 |
| **libexec/cardputer-zero-ui/cz_pixel.py** | **/usr/local/libexec/cardputer-zero-ui/cz_pixel.py** | 0644 |
| **libexec/cardputer-zero-ui/cz_fbdev.py** | **/usr/local/libexec/cardputer-zero-ui/cz_fbdev.py** | 0644 |
| **libexec/cardputer-zero-ui/cz_panel.py** | **/usr/local/libexec/cardputer-zero-ui/cz_panel.py** | 0644 |
| **extras/udev/72-cardputer-zero-lcd.rules**, optional active-seat access | **/etc/udev/rules.d/72-cardputer-zero-lcd.rules** | 0644 |
| **libexec/cardputer-zero-ui/pixel-native.so**, optional build output | **/usr/local/libexec/cardputer-zero-ui/pixel-native.so** | 0644 |

~~~sh
install -D -o 0 -g 0 -m 0755 bin/cardputer-zero-ui "$TARGET/usr/local/bin/cardputer-zero-ui"
install -D -o 0 -g 0 -m 0644 libexec/cardputer-zero-ui/cz_pixel.py "$TARGET/usr/local/libexec/cardputer-zero-ui/cz_pixel.py"
install -D -o 0 -g 0 -m 0644 libexec/cardputer-zero-ui/cz_fbdev.py "$TARGET/usr/local/libexec/cardputer-zero-ui/cz_fbdev.py"
install -D -o 0 -g 0 -m 0644 libexec/cardputer-zero-ui/cz_panel.py "$TARGET/usr/local/libexec/cardputer-zero-ui/cz_panel.py"
# Optional for logind active-seat access to the verified V5 panel:
install -D -o 0 -g 0 -m 0644 extras/udev/72-cardputer-zero-lcd.rules "$TARGET/etc/udev/rules.d/72-cardputer-zero-lcd.rules"
# If the AArch64 helper was built:
install -D -o 0 -g 0 -m 0644 libexec/cardputer-zero-ui/pixel-native.so "$TARGET/usr/local/libexec/cardputer-zero-ui/pixel-native.so"
~~~

On the Cardputer, complete enrollment and sign in on tty1. Press **Q** for the shell and set **renderer = pixel** in the existing **[display]** section of the per-user config. By default the config path is **~/.config/cardputer-zero-ui/config.ini**. Create it with the following contents if it is absent. Log out and sign in again on tty1 to run through the installed profile.

~~~ini
[display]
renderer = pixel
~~~

**--renderer pixel** or **--renderer ansi** overrides the INI when supplied to the executable. For normal use with the stock profile, edit the INI. Use **renderer = ansi** or remove the renderer line to return to ANSI. Recovery tty stays available. While testing pixel mode, verify a round trip to the recovery VT and a normal **Q** return to the shell before relying on it.

### Framebuffer eligibility and recovery

Pixel output starts only as a non-root user through the authenticated tty1 profile, in the foreground process group on the active Linux VT. The backend needs a single framebuffer with **cardputerzero,st7789v_lcd** on its resolved sysfs device or an ancestor. The V5 overlay lists **panel-mipi-dbi-m5stack** as its second compatible. The generic strings alone are outside the allowlist. The character device must match sysfs and the kernel must map tty1 to that framebuffer. It checks 320×170 geometry, virtual offsets, memory bounds, scanline stride, and standard packed truecolor bitfields. RGB565 and BGR565 are supported, as are 32-bit layouts with eight bits per colour channel and optional eight-bit alpha.

The optional **72-cardputer-zero-lcd.rules** rule gives logind a **uaccess** tag on an add or change event for the unique, verified V5 framebuffer. It requires the graphics subsystem, a canonical framebuffer name and matching major/minor numbers, and the Cardputer device-tree ancestor. The rule leaves groups and device modes unchanged and has no input, DRM card, or generic framebuffer match. It runs before the distribution's seat-late uaccess action. Linux applies the ACL for the active seat through the existing login session.

If the rule is omitted, the physical topology differs, logind does not grant access, or the panel or mode probe fails, the executable falls back to ANSI. The headless snapshot is independent of these permissions. Validate the rule offline with **udevadm verify extras/udev/72-cardputer-zero-lcd.rules**. On the target, inspect the verified framebuffer's udev properties and its active-user ACL before relying on pixel mode. To disable the optional access, remove **/etc/udev/rules.d/72-cardputer-zero-lcd.rules** from the target and reboot. No service restart or udev event trigger is needed during offline installation.

The app starts with the VT in text mode, stops writing on release, and restores text mode before acknowledging the switch. On acquire it checks the framebuffer mode again and refreshes the visible screen or restores black when asleep. Normal exit and handled signals release the framebuffer and restore the prior VT mode and terminal attributes. A failed restore ends the UI with an error. Use the plain recovery VT for a failed restore or forced termination. Real-panel permission, colour order, scanout, VT switches, and backlight and power behaviour require a test on the Cardputer.

See the [Linux framebuffer API](https://docs.kernel.org/fb/api.html) for the kernel format contract.

## Boot flow and offline install

On an unconfigured Ground Zero image, tty1 runs the existing first-boot account setup first. Its **90-local-admin.conf** drop-in runs **/usr/local/libexec/cardputer-enroll-user** as **ExecStartPre**. The UI drop-in **95-cardputer-welcome.conf** changes only **ExecStart**. After setup succeeds, the same tty1 getty displays the welcome panel and sign-in prompt on that boot. If setup fails or is interrupted, the welcome prompt waits until the existing setup succeeds. On later boots, Ground Zero skips completed setup and goes straight to sign-in.

Stock **agetty** displays the green welcome panel and reads the username there. Stock **login** and Fedora PAM handle the console password prompt, authentication, and session setup. After successful sign-in, the optional profile hook opens Home in the user's shell. The username prompt below the banner is the sign-in step, so there is one login after enrollment. Ground Zero may still say “Sign in at the text login prompt” when setup finishes. That refers to the prompt under **Sign In**. The enrollment file and any existing account remain unchanged.

From an administrator's maintenance shell, with the intended target root already available and verified, set **TARGET** to its absolute path. For an offline spare, this is the spare's target root. Keep **90-local-admin.conf**, the enrollment helper, and the existing tty1 getty enablement in place. Confirm the underlying getty command is the target's stock **-/usr/sbin/agetty --noreset --noclear - ${TERM}** apart from the enrollment hook. Leave any different local **ExecStart** in place until it can be reviewed.

~~~sh
TARGET=/path/to/verified/target-root
install -D -o 0 -g 0 -m 0755 bin/cardputer-zero-ui "$TARGET/usr/local/bin/cardputer-zero-ui"
install -D -o 0 -g 0 -m 0644 extras/tty1.issue "$TARGET/usr/local/share/cardputer-zero-ui/tty1.issue"
install -D -o 0 -g 0 -m 0644 extras/systemd/getty@tty1.service.d/95-cardputer-welcome.conf "$TARGET/etc/systemd/system/getty@tty1.service.d/95-cardputer-welcome.conf"
install -D -o 0 -g 0 -m 0644 extras/profile.d/cardputer-zero-ui.sh "$TARGET/etc/profile.d/cardputer-zero-ui.sh"
~~~

The installed profile runs for an interactive, non-root tty1 login shell with terminal input and output. It leaves SSH, noninteractive shells, and other VTs alone. It launches the UI once per login and returns to the shell when the UI exits or fails. This works for existing and newly enrolled accounts using Fedora's standard shell profile. The files become active on the target's next boot or login as applicable. Offline installation needs neither a running systemd manager nor new unit enablement. If the banner file is missing, agetty still displays a username prompt. Keep another VT, typically tty2, usable for standard login and recovery.

To roll back offline, remove only the two new integration files below. The next boot uses the original getty and login profile. Keep **90-local-admin.conf** in place. The installed executable and banner can be left for manual use or removed too. This does not remove the user's timeout preference.

~~~sh
rm -- "$TARGET/etc/systemd/system/getty@tty1.service.d/95-cardputer-welcome.conf" \
      "$TARGET/etc/profile.d/cardputer-zero-ui.sh"
~~~

For rollback on a running target, remove the same integration files from the target root, then run **systemctl daemon-reload** on that target. Reboot or restart **getty@tty1.service** from the recovery VT. A restart ends any active tty1 session. If you previously opted in via a personal profile as described below, remove that source line too to disable that separate launcher.

## Personal post-login launcher

To opt in to launching the UI after authentication, review [extras/console-login.sh](extras/console-login.sh), adjust the executable path and console device, then source it from your account's interactive login profile. For Bash, add the following to the startup file Bash already reads for your login shell.

~~~sh
. "$HOME/Projects/cardputer-zero-ui/extras/console-login.sh"
~~~

The script defaults to tty1. Keep a second VT available for standard login and recovery. The regular shell appears after the UI exits or fails. From the recovery VT, remove the profile line to turn off future launches.

For a systemd-managed launch, set **CARDPUTER_UI_USER_SERVICE=1** in that profile before sourcing the example. The launcher creates an opt-in transient user service with the current terminal attached and waits until it exits. This mode requires a running systemd user manager and uses systemd's PTY relay. If the service fails to start, the script returns to the shell. Remove that variable to use the direct launch. The direct launch is the smaller runtime path. Both options leave getty, authentication and the second VT in place.

## Verify

~~~sh
python3 tests/test_pty.py
python3 tests/test_getty.py
python3 tests/test_pixel.py
python3 tests/test_pixel.py --measure
python3 tests/test_pty.py --measure
python3 tests/test_pty.py --measure-fast-refresh
python3 extras/render-preview.py  # optional, requires ImageMagick and Noto Sans Mono
~~~

The PTY tests exercise the executable at both target sizes, 40×14, and a larger terminal. They cover navigation, empty apps and fixture paging, configuration, independent screen and lock timeouts, trusted gesture events, wake and lock key order, sign-out while blanked or receiving lock input, persisted preferences, resize and terminal restoration.

On systemd-based Fedora, run the getty test as an unprivileged user. It verifies a temporary copy of the unit and its drop-in, then runs the installed **agetty** in PTYs with a fake login executable. It covers initial enrollment ordering, success and cancellation, another boot with enrollment complete, the plain recovery and missing-banner paths, and the username argv and terminal mode at handoff. It also checks that the profile launches once on the chosen interactive login terminal and leaves other or noninteractive sessions alone. It exercises no real account or PAM login. On physical hardware, verify the font and brightness in reflective light, the Tab and Enter keyboard layers, battery and Wi-Fi reporting, pre-login boot and account enrollment, password and session startup, and recovery or rollback through the plain VT.

The runtime waits on terminal input and only the next applicable deadline. Home and System sample status at the configured interval when visible. Lock also wakes at the next minute boundary. A blanked display has no periodic refresh deadlines. Managed tty1 can still wake once for the configured sign-out deadline. The renderer batches changes and only emits changed rows during normal operation.

### Pi4 measurements

The following launch measurements are from milestone 1 on aarch64 pi4 with Python 3.15.2. Two 12-second samples started after the initial Home frame in a 63×20 PTY, using the live Linux status path.

| Status interval | CPU ticks at 100 Hz | RSS, start → end | Display bytes after initial frame |
| --- | ---: | ---: | ---: |
| Default, 30 s | 0 | 13,204 → 13,204 KiB | 0 |
| Configured, 5 s | 1 | 16,100 → 16,132 KiB | 81 |

The default window ended before a timed status refresh. The 5-second run covered two scheduled samples. These measurements describe the pi4 process only. Device power draw and battery life require physical measurements.

After the layout and timer updates, the same default 12-second Home sample recorded zero CPU ticks, zero display bytes, and 15,556 KiB RSS on pi4.

### Pixel measurement on pi4

The AArch64 helper built to 66,184 bytes with 116 bytes of machine code and no dynamic library dependencies. The working surface is 108,800 bytes (106.25 KiB). The 32-bit backend converts one scanline at a time.

The same unprivileged PTY harness ran each renderer with a frozen demo clock. It includes test Python modules in both RSS figures and uses a disposable mmap file in place of a panel.

| Renderer | RSS | CPU ticks at 100 Hz over 12 s idle | Idle display bytes | Median Home move, 31 inputs |
| --- | ---: | ---: | ---: | --- |
| ANSI | 30,192 KiB | 0 | 0 | 1.12 ms and 778 PTY bytes |
| Pixel with native helper | 31,988 KiB | 0 | 0 | 2.30 ms and 24,320 framebuffer bytes |

A Home move repainted about 22% of the RGB565 surface. Rendering the movement alone took a median 0.477 ms of process CPU time with the native helper versus 0.776 ms with the portable helper over 501 moves. The harness timings include PTY dispatch. Framebuffer bytes describe memory damage and may differ from SPI transfer size and physical latency.
