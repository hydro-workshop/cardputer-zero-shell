# Cardputer Zero UI

A local terminal UI for Fedora Ground Zero on the Cardputer Zero. It uses the existing Linux console, Spleentt 5x8 font and keyboard layers. The viewport fits the 64×21 and 63×20 console variants and centers itself on larger terminals. A 40×14 terminal is the minimum.

![Home, lock, settings and apps, rendered from the demo](extras/preview.png)

The preview renders the UI's character cells at 2× using a substitute monospace font and simulated console colours. It includes both 63×20 and 64×21. The layout uses the outer console cells for selection, status and key hints.

## Run

Build on AArch64 Linux with Rust 1.85 or later, GNU binutils, a C linker
driver, and Python 3 for asset generation. The installed UI and its two
native helpers run without Python or a Rust toolchain. The UI uses Fedora's
NetworkManager client library (libnm) and its GLib dependencies.

~~~sh
./extras/build.sh
ui=./prototype/rust-home/build/cardputer-zero-ui-rust
"$ui" --config config.example.ini
"$ui" --demo lock
"$ui" --demo apps --fixture tests/apps.txt
~~~

| Key | Action |
| --- | --- |
| Arrow keys or **F Z X C** | Move. Left and right also change a setting. |
| **Enter** | Open a screen or change a setting. On the lock screen, press it after Tab. |
| **Tab**, then **Enter** | Resume the current view from the screen lock. |
| **Esc** or **B** | Go back in the Shell. Inside apps, a tap of Esc never exits the app. |
| **V** | Toggle the apps screen between grid and list. |
| **L** | Lock the current view immediately. |
| **Hold Tab for 3 seconds** | Lock from the built-in keyboard when the optional hardware service is running. |
| **Shift+S**, then **Enter** | From the lock screen, confirm sign-out of the managed tty1 session. **Esc** cancels. |
| **Switch to tty2** | Use the stock console. |

Use lowercase **f** for ↑, **z** for ←, **x** for ↓, and **c** for →. These mirror the matching positions in the stock V5 Fn layer. Fn plus those keys also works through the arrow sequences, as do external arrow keys. Login and shell typing use the system keymap. The letter shortcuts keep navigation usable without switching layers. Term opens from Home; Files, Term and Store are available in either Apps layout. System displays status read from Linux. The demo Apps fixture is display-only.

**Settings → Appearance** has separate **Layout** (Collage or Retro) and
**Palette** (Dark or Light) options. The default is dark Retro. Both Home
layouts offer the same four shortcuts, with either arrow axis (or F/Z/X/C)
and Enter. The selected layout applies to all pixel screens, stock app
views, and hold-to-lock and hold-to-exit overlays. Choices apply immediately
without restarting or closing apps and are saved for next time. The status option hides Wi-Fi and battery from the shared
Collage strip without hiding the clock. The ANSI fallback remains a
text interface. Term keeps its full 52×15 terminal pane.

By default the unlocked UI blanks after 60 seconds of inactivity. Press any key that the terminal delivers to wake to the clock and lock screen. The lock screen defaults to a separate 10-second visible period after a manual lock or wake. The wake key is discarded. Press Tab followed by Enter to resume where you left off. An intervening or reversed key press cannot unlock it. Press **L** to open the same lock screen immediately.

This is a password-free privacy screen inside an already authenticated session. To require account credentials again, press **L**, then **Shift+S** from the lock screen, and confirm with a separate **Enter**. This restores the display and ends the managed tty1 login shell. Stock agetty and Fedora PAM handle signing in again. While blanked, the app displays black, hides the cursor, and stops refreshing status and the clock. The console driver controls the physical backlight. Backlight behavior and battery savings require hardware measurement.

## Versioning

Run `cardputer-zero-ui --version` to print the installed version and exit.
See [UI updates](UPDATES.md) for Settings, tty2 rollback, and the one-time offline bootstrap.
The build embeds the value from [VERSION](VERSION). Update that file when
bumping the UI version.

Versions use `MAJOR.MINOR`. Bump `MINOR` for smaller changes, such as
`1.0` to `1.1`. For larger changes, bump `MAJOR` and reset `MINOR` to
zero, such as `1.1` to `2.0`. The `-alpha` suffix marks an early
prerelease.

## Browse and read files

Open **Files** from the Apps grid or list. Home has a **Term** shortcut to the terminal. Browsing starts in your home directory. Use **F/X** or Up/Down to select, **C** or Enter to open, and **Z** or Left to go up a directory. In a text preview, **F/X** scrolls and **Z** or **Esc** returns to the listing. From the listing, use the Shell’s hold-to-close shortcut to return to the launcher.

Files uses your existing permissions. It lists up to 512 entries per directory and previews the first 16 KiB of UTF-8 text. Long lines wrap. The UI displays only printable ASCII and replaces unsupported characters with question marks. Symlinks, devices, pipes, and binary files are listed with an unavailable preview. Files never edits or executes anything.

## Configure

To change the defaults, copy [config.example.ini](config.example.ini) to **$XDG_CONFIG_HOME/cardputer-zero-ui/config.ini**, using **~/.config** when the environment variable is unset, or supply an explicit path with **--config**. Without a configuration file, the example's values are the defaults. Invalid values and unknown options print a diagnostic and exit before changing the terminal.

Set the ANSI palette and brightness, clock format, status visibility and sampling interval, home selection, startup screen, apps view, labels and letter bindings. Colour names are the eight standard ANSI colours. Labels support up to 14 printable ASCII characters. Bindings use distinct lowercase ASCII letters, alongside the fixed arrows, Enter and Esc.

**Settings → Appearance → Retro accent** cycles Default, Amber, Ice and High contrast. Left and Right or Enter apply the selection immediately in both renderers and save it to **$XDG_STATE_HOME/cardputer-zero-ui/theme**. Default uses the foreground and background in the configuration. Pixel text advances by six pixels per glyph at unit scale. ANSI uses single-width terminal cells. Remove old navigation overrides from **[keys]** to adopt the new defaults, or set **up=f**, **left=z**, **down=x** and **right=c** there.

**Settings → Screen timeout** controls the unlocked UI and offers Off, 15 s, 30 s, 60 s, 120 s and 300 s. **Lock timeout** controls how long the lock screen stays visible and offers Off, 5 s, 10 s, 15 s, 30 s, 60 s and 120 s. Use Left or Right to cycle, or Enter for the next value. The UI saves these values separately in **$XDG_STATE_HOME/cardputer-zero-ui/screen-timeout** and **lock-timeout**, with **~/.local/state** as the default. It replaces the changed state file atomically and leaves the INI intact. The app saves clock format, Apps view, status visibility and text brightness in the same state directory. User choices apply on the next login. The app accepts a legacy **[keys] quit** entry as inert so older config files still load.

Optional **[display] timeout_seconds** and **lock_timeout_seconds** values in the default INI, each from 0 to 3600, seed the settings before a user choice exists. Zero disables the corresponding blanking timer. Values in an explicit **--config** take precedence and the corresponding row is marked **(config)**. In that launch, edit the INI to change the fixed value. Explicit files without a timeout still use the normal per-user preference. Demo mode keeps settings in memory.

Console brightness and device power are controlled outside the UI. System always shows the available diagnostics. Battery percentage and charging come from Linux power-supply data, Wi-Fi comes from detected wireless interfaces with carrier, and uptime comes from Linux. Missing status values appear as **--**. Wi-Fi carrier indicates a link to an access point.

## Connect and manage Wi-Fi

Open **Settings → Wi-Fi**. Use **F/X** or the arrow keys to move, **Enter**
to select, **Tab** to scan again and **Esc** to go back. The list shows the
active network, signal strength, and whether a compatible profile is saved.
With several adapters, the UI prefers the one already connected to Wi-Fi.

New visible open and WPA-Personal networks are supported, including WPA3-SAE.
For a new protected network, type the password using printable ASCII. Use
**Backspace** to edit it and **Enter** to connect. While typing, letter shortcuts enter text and
**Esc** cancels. After a failed connection, **Enter** retries and **Esc**
returns to the list. Once submitted, activation runs in the background and
can take about a minute. For a failed saved profile, update any missing or
outdated credentials using Fedora's NetworkManager tools. An existing
compatible profile can also connect to a network that needs more advanced
configuration.

To disconnect, select the connected network marked **On**, press **Enter**,
then choose **Disconnect**. NetworkManager holds the adapter disconnected
until a manual connection. The saved profile keeps its auto-join setting.

**Saved Networks** is the first row when you open Wi-Fi. Press **Enter**
to open it, even during a scan or when Wi-Fi is off. Press **Down** to
select the first nearby network. Inside Saved Networks, **Enter** opens a
profile and **Tab** refreshes the list. When Connect is unavailable, the
profile opens with **Auto-join** selected and **Forget** remains available.

- **Connect** joins through the selected profile when a compatible access
  point is nearby. Use this screen to choose between profiles for the same
  network.
- **Auto-join** toggles NetworkManager's saved preference for that profile.
- **Forget** shows the selected profile name and its UUID. Press **Enter**
  to delete it or **Esc** to cancel. The confirmation warns if forgetting
  an in-use profile may disconnect Wi-Fi.

NetworkManager applies the signed-in user's existing polkit permissions.
The UI masks the password and passes it to NetworkManager without putting
it in process arguments or writing it to disk. NetworkManager saves new
per-user profiles after successful activation when permitted. If saving fails, the
screen reports a session-only connection. `--demo wifi` and Wi-Fi reached
from Settings in any demo use simulated networks.

## Switch between running apps

Press **Alt+Tab** to cycle through Home and any open apps. There is no
separate switcher screen. If you are in Settings or another Shell screen,
the first press takes you Home. Opening an already running app from Home
or Apps resumes the same session.

Files keeps its current folder or preview. Term keeps commands running
without drawing the terminal in the background. A regular Tab, Escape and
Ctrl+Space still go to Term; the Shell intercepts only the switch chord.
Hold the built-in **Esc** for three seconds to close the active app when the
keyboard companion is installed. App sessions do not survive signing out,
restarting the Shell, or rebooting.

## Timezone

Open **Settings → Date & time → Timezone** to see the system's current timezone. Choose a
region with **F/X** (or **Up/Down**) and open it with **Enter**. Press **/** to
search all regions and type a city, region, or both, for example
`new york america`. Search ignores case and treats spaces like underscores.
Use **Fn+F/Fn+X** or an external keyboard's **Up/Down** in the search results so
the unmodified letters can be used for typing. **Esc** leaves search or backs
out one level.

Pick a timezone and press **Enter** again to apply it, or **Esc** to cancel.
On tty1, Fedora's console authorization prompt opens if the existing polkit
policy requires authentication. In pixel mode the Shell gives the display back
to the text console for this step and resumes its own display afterward.
Use **Ctrl+C** to cancel the authorization prompt. Fedora may ask for an
administrator account. The Shell shows whether the change succeeded and
updates the Home and lock clocks immediately on success.

This uses Fedora's existing `systemd-timedated`, `busctl`, `timedatectl`, and
`pkttyagent`. The only write requested is timedated's
`org.freedesktop.timedate1.set-timezone` action. The Shell runs as the signed-in
user. Fedora handles the authorization policy and credential entry. Demo
sessions, including `--demo timezone`, use a simulated list and selection.
See [Timezone verification](docs/timezone-verification.md) for the private-bus
test and the remaining handheld checks.

## Built-in keyboard hold gestures

The UI on tty1 listens for the optional hardware-key service. That service validates a continuous three-second Tab hold on updated Ground Zero builds on the built-in keyboard and atomically replaces **/run/cardputer-gestures/tab-hold**. The root-owned directory and regular file must be readable to the UI account and writable only by their owner. Typical modes are 0755 for the directory and 0644 for the marker. The file holds one unsigned decimal CLOCK_MONOTONIC timestamp in nanoseconds followed by a newline.

The countdown appears after 300 ms of a continuous hold. The lock still
happens after three seconds total. For the countdown, the service atomically publishes
`tab-progress` with its monotonic start and deadline, or `0` to cancel.
[The one-time keyboard helper update](docs/tab-countdown.md) adds these events
to an existing installation. If that helper is not installed, the Shell still
honors the old completion signal without showing the countdown.

On older images, update Ground Zero's cardputer-console-keys helper to the three-second threshold. The UI uses the same marker regardless of that helper's configured duration.

Hold the built-in **Esc** key for three seconds to exit Files, Store, or
Term. The countdown starts after 300 ms and cancels if you let go.
A tap still backs out of a Files preview or Store details, or reaches the
program running in Terminal. The newer keyboard helper is needed to detect
a physical Esc hold. With the older helper, use **B** from a Files or Store
listing, or **Ctrl-]** in Terminal, to exit. These legacy shortcuts are not
needed once the new helper is installed.

The UI watches for fresh replacements with inotify. If the directory is absent at launch, holds are unavailable until the next launch. L and Tab→Enter still work. Terminal Tab input and repeats by themselves never trigger a hold. A marker received while blanked or already locked leaves the screen and its timers alone.

## Optional sign-out timeout

**Settings → Sign-out timeout** is available when Fedora's interactive non-root Bash login on tty1 starts the UI through the installed system-wide profile. The default is **Off**. Choose 2, 5, 10, 15, or 30 minutes to have the profile end that login after inactivity. The tty1 getty then returns to the Fedora sign-in prompt.

A recognized action in the unlocked UI restarts the sign-out interval. Blanking, waking, lock input, and Tab→Enter by itself leave that deadline in place. The screen timeout and Tab→Enter still provide the fast privacy lock before sign-out. Manual sign-out is available even when the timer is Off. Use tty2 for a stock console. System signals still tear down the UI and restore text mode.

The user preference is stored in **$XDG_STATE_HOME/cardputer-zero-ui/signout-timeout**, with **~/.local/state** as the default. An optional **[session] signout_seconds** value from 0 to 3600 seeds the preference. Use 0 for Off. An explicit **--config** containing that value fixes it for the launch. Standalone, development, recovery, and personal-launcher sessions cannot trigger tty1 sign-out.

## Opt-in pixel display

ANSI remains the default. The pixel renderer uses a 320×170 RGB565 surface, hand-set bitmap glyphs and icons, and the same keyboard, settings, lock and sign-out state as ANSI. It tracks changed regions and leaves the display buffer untouched on a visually unchanged update. The bright-text setting changes the foreground intensity. The renderer does not alter the backlight level.

Create a native preview with the same executable.

~~~sh
./prototype/rust-home/build/cardputer-zero-ui-rust --demo home --snapshot ./home.png
~~~

Use lock, settings, wifi, apps, files or system for a different screen. The
[pixel preview](extras/pixel-preview.png) shows the existing layout. The
AArch64 rasterizer is linked into the UI. There are no desktop, SDL, or browser
dependencies.

Set **renderer = pixel** under **[display]** in the existing per-user INI
to use pixel mode when the authenticated tty1 session qualifies. Set
**renderer = ansi** or remove the setting to use text mode.
**--renderer pixel** and **--renderer ansi** override the setting for one launch.

### Display eligibility and recovery

Pixel output requires the authenticated, unprivileged tty1 login profile and its active foreground VT. The app first tries direct DRM/KMS, then the existing fbdev backend, then ANSI. Fedora 45's stock 7.3.6-300.fc45 kernel can run the framebuffer console with DRM fbdev emulation and without the fbdev userspace device nodes.

The DRM backend needs the runtime libraries **libdrm.so.2** and **libsystemd.so.0**, an active local logind session on seat0, and read/write access to the V5 DRM primary node. It checks the exact **spi0.0** device, the bound **panel_mipi_dbi_m** module, and both V5 device-tree compatibles in order. It opens only the primary node that matches that device's major and minor and requires the single connected **SPI-1** connector, one CRTC and an existing 320×170 console scanout. The app submits pixel damage only while it owns the VT.

Fedora supplies a seat ACL for DRM primary devices through its existing udev rules. For distributions without that rule, the optional **73-cardputer-zero-drm.rules** tags only the verified V5 primary node with **uaccess**. The optional **72-cardputer-zero-lcd.rules** tags the verified V5 framebuffer on kernels that expose one. Both leave device modes, groups, and SELinux policy alone. Verify any rule you use with **udevadm verify** and let the target's normal login establish the ACL. When installing in an SELinux-enabled target, make sure the new root-owned files receive their default labels through that target's normal labeling tools.

For fbdev, the kernel must map tty1 to the unique framebuffer identified by the **cardputerzero,st7789v_lcd** device-tree compatible. The backend checks native dimensions, offsets, stride, memory bounds, and supported packed truecolor. It supports RGB565, BGR565, and 32-bit layouts with eight bits per colour channel and optional eight-bit alpha.

On release the DRM backend restores the saved console scanout and closes its device descriptor before acknowledging the switch. When tty1 returns it waits briefly for logind activation and transient device access or DRM master errors. It watches logind events and retries access with backoff for at most 2.5 seconds. It then redraws, or restores black if asleep. Permanent acquisition errors and exhausted retries fall back to ANSI after restoring text mode. The app returns the VT to text mode on normal exit or handled signals. A failed restore ends the UI with an error. Keep the plain recovery VT available. Check the on-panel colour and partial updates, the logind ACL under an enforcing target, a round trip through tty2, and manual sign-out to the stock Fedora prompt during handheld validation. Sign back in with the normal Fedora username and password to confirm the saved settings and autostart.

See the [Linux framebuffer API](https://docs.kernel.org/fb/api.html) for the fbdev format contract.

## Install and autostart

[extras/install.sh](extras/install.sh) installs the locally built Rust UI,
the stop command, and the existing authenticated tty1 profile. Ground Zero's
existing **90-local-admin.conf** runs **/usr/local/libexec/cardputer-enroll-user**
as **ExecStartPre**. Account setup must succeed before the stock agetty prompt.
Fedora PAM authenticates the user, then the profile opens the UI. The installer
leaves those getty and PAM files, enablement, SELinux policy and user settings
in place. Keep tty2 available for recovery.

Build as an ordinary user. Run the install command as root with an explicit
target, after stopping any previous UI session. Pass **--root /** explicitly
for a live AArch64 machine, or provide a verified mounted target root for an
offline install.

~~~sh
./extras/build.sh
./extras/install.sh --root /path/to/verified/target-root --stock-bundles /path/to/signed/stock-apps
~~~

There are no downloads, package changes, daemon reloads, service starts or
device triggers. Installation uses atomic file replacement and leaves identical
files in place. Live labeling uses **restorecon** when available. A labeled
offline target uses **setfiles** with its own policy's file contexts. An
explicit **--staging** builds a non-live package tree under caller ownership
without labeling. This is useful for reviewing the exact output and testing
an upgrade before a root-owned install. Do not boot an unlabeled staging tree.

For reproducible builds across checkout directories, use the same Rust and
system toolchain with **CZ_REPRODUCIBLE=1 ./extras/build.sh**. This normalizes
the source paths used by Rust diagnostics. The release hashes below are for
the Pi4 build at its original path using Rust 1.91.1 and Fedora AArch64
system libraries.

### Runtime manifest

All actual installed files are owned by root:root. The two optional rules
tag only their existing Cardputer V5 nodes. Use **--with-drm-uaccess** or
**--with-fbdev-uaccess** when the corresponding rule is needed. The installer
migrates an existing, unchanged legacy rule without enabling the other one.
It flags a customized legacy rule that still invokes the retired Python
helper, so an administrator can review it before replacement.

| Source under this checkout | Installed path | Mode |
|---|---|---:|
| **prototype/rust-home/build/cardputer-zero-ui-rust** | **/usr/local/bin/cardputer-zero-ui** | 0755 |
| **bin/cardputer-zero-ui-update** | **/usr/local/bin/cardputer-zero-ui-update** | 0755 |
| **bin/cardputer-zero-ui-stop** | **/usr/local/bin/cardputer-zero-ui-stop** | 0755 |
| **prototype/rust-home/build/cardputer-zero-ui-process** | **/usr/local/libexec/cardputer-zero-ui/cardputer-zero-ui-process** | 0755 |
| **prototype/rust-home/build/cardputer-zero-ui-panel-policy** | **/usr/local/libexec/cardputer-zero-ui/cardputer-zero-ui-panel-policy** | 0755 |
| **extras/profile.d/cardputer-zero-ui.sh** | **/etc/profile.d/cardputer-zero-ui.sh** | 0644 |
| **extras/udev/72-cardputer-zero-lcd.rules**, optional | **/etc/udev/rules.d/72-cardputer-zero-lcd.rules** | 0644 |
| **extras/udev/73-cardputer-zero-drm.rules**, optional | **/etc/udev/rules.d/73-cardputer-zero-drm.rules** | 0644 |

| Earlier Pi4 prototype artifact | SHA-256 |
|---|---|
| UI executable | **b6c92804285ebfb1c84fa9aa182914fc4332f7fcc4941b81e14f7062d0ebb7ac** |
| Process helper | **e55c7ecfdc61a344470a69d52e81cca5dfe9cb17c1a2fc0fcf3feeb1df615289** |
| Panel policy helper | **bb0fc4893647cf8d7bbd439f82bcb30ba2c353b8d9f332f3d12d33c1be986542** |
| Stop shell entry | **c3b0252d87a71cbf9771abd8a847c7a76b6e12c2b535e1df9334194250bcb429** |
| Autostart profile | **a554c494f9ef67cb0269a7849e36dda49e8c771a3b80e235ff62fad9670d39c8** |

The installed Rust runtime is the ELF executable at **/usr/local/bin/cardputer-zero-ui**.
The installer replaces the old Python entry or selector there and removes
these retired project files if present.

- **/usr/local/bin/cardputer-zero-ui-python**
- **/etc/cardputer-zero-ui/rust-runtime**
- **/usr/local/libexec/cardputer-zero-ui/cardputer-zero-ui-rust**
- **/usr/local/libexec/cardputer-zero-ui/cz_pixel.py**
- **/usr/local/libexec/cardputer-zero-ui/cz_drm.py**
- **/usr/local/libexec/cardputer-zero-ui/cz_fbdev.py**
- **/usr/local/libexec/cardputer-zero-ui/cz_panel.py**
- **/usr/local/libexec/cardputer-zero-ui/pixel-native.so**

It also removes only those four modules' cached CPython bytecode. The new
optional rules use the native policy helper, with the same device checks and
uaccess tags. Fedora's Python remains installed. To turn off autostart,
remove **/etc/profile.d/cardputer-zero-ui.sh** from the target. For the much
older branded-login migration, the two legacy files are
**/etc/systemd/system/getty@tty1.service.d/95-cardputer-welcome.conf** and
**/usr/local/share/cardputer-zero-ui/tty1.issue**. The installer leaves getty
alone, including the enrollment drop-in.

### Stop the UI from another local VT

Switch to tty2 or another numbered local VT, log in as the same non-root user,
and run the following at its shell.

~~~sh
/usr/local/bin/cardputer-zero-ui-stop
~~~

The helper matches the exact canonical executable and command on tty1, checks
the effective UID, and sends only SIGTERM through a kernel process descriptor.
It rejects SSH, pseudo-terminals, root, tty1 callers, and ambiguous matches.
Return to tty1 for the existing authenticated shell after the UI restores text
mode. Use Shift+S and Enter inside the UI for sign-out to Fedora login.

## Personal post-login launcher

To opt in to launching the UI after authentication, review [extras/console-login.sh](extras/console-login.sh), adjust the executable path and console device, then source it from your account's interactive login profile. For Bash, add the following to the startup file Bash already reads for your login shell.

~~~sh
. "$HOME/Projects/cardputer-zero-ui/extras/console-login.sh"
~~~

The script defaults to tty1. Keep a second VT available for standard login and recovery. The regular shell appears after the UI exits or fails. From the recovery VT, remove the profile line to turn off future launches.

For a systemd-managed launch, set **CARDPUTER_UI_USER_SERVICE=1** in that profile before sourcing the example. The launcher creates an opt-in transient user service with the current terminal attached and waits until it exits. This mode requires a running systemd user manager and uses systemd's PTY relay. If the service fails to start, the script returns to the shell. Remove that variable to use the direct launch. The direct launch is the smaller runtime path. Both options leave getty, authentication and the second VT in place.

## Verify

~~~sh
./extras/verify.sh
python3 tests/test_pixel.py   # historical Python pixel and kernel fixtures
~~~

The Shell uses maintained bitmap assets. The Files project owns filename case-fold data.
Parity tests extract the historical Python baseline at **b4a1ac8** from Git.
The kernel QEMU probe in **tests/kms-vt-qemu-probe.py** also uses that baseline
and a disposable Fedora ARM64 simpledrm guest. The probe does not boot the
Rust runtime. The verification script runs the Rust ABI and policy fixtures,
compares native images and ANSI frames, checks offline staging and upgrades,
and exercises both graceful stop and managed sign-out through a disposable
stock profile. Getty tests use a fake login program and no real account.
The updater tests use OpenSSL with local fixture keys and exercise both renderers.

See the [Rust runtime results and reproduction notes](prototype/rust-home/README.md)
for Pi4 software timings. Verify the normal stock login, actual DRM or fbdev
VT round trip, and stop from tty2 on the handheld after a separate deployment.

Stock applications have independent builds and signed bundles. See [Stock apps](docs/apps.md) for Files and Terminal packaging, controls, and rollback.
