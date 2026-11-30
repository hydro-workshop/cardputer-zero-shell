# Cardputer Zero UI

A local terminal UI for Fedora Ground Zero on the Cardputer Zero. It uses the existing Linux console, Spleentt 5x8 font and keyboard layers. The viewport fits the 64×21 and 63×20 console variants and centers itself on larger terminals. A 40×14 terminal is the minimum.

![Home, lock, settings and empty apps grid, rendered from the demo](extras/preview.png)

The preview is generated from the demo's character cells with a substitute monospace font. It shows the layout at 2× scale.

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
| **Enter** | Open a screen, change a setting, or resume from the screen lock. |
| **Esc** or **B** | Return home. |
| **V** | Toggle the apps screen between grid and list. |
| **L** | Open the screen lock. |
| **Q** | Exit to the shell from an unlocked UI screen. |
| **Ctrl+C** | Exit and restore terminal settings. |

Letter shortcuts use lowercase. Arrow and Escape sequences work when the existing keyboard layer emits them. The letter shortcuts keep navigation usable without switching layers. Files shows its availability in Home. System displays status read from Linux. Apps ships empty in both views. The test fixture is display-only and available through demo mode.

The screen lock hides the current view and shows a large clock and date. Enter resumes the current view. It is a visual privacy screen inside an already authenticated session. To secure the console, exit the UI and log out of the shell so Linux requires the account credentials again.

## Configure

To change the defaults, copy [config.example.ini](config.example.ini) to **$XDG_CONFIG_HOME/cardputer-zero-ui/config.ini**, using **~/.config** when the environment variable is unset, or supply an explicit path with **--config**. Without a configuration file, the example's values are the defaults. Invalid values and unknown options print a diagnostic and exit before changing the terminal.

Set the ANSI palette and brightness, clock format, status visibility and sampling interval, home selection, startup screen, apps view, labels and letter bindings. Colour names are the eight standard ANSI colours. Labels support up to 14 printable ASCII characters. Bindings use distinct lowercase ASCII letters, alongside the fixed arrows, Enter and Esc.

Changes made from Settings last for the current process. The settings affect the interface. Linux Wi-Fi, console brightness and device power are controlled outside the UI. System always shows the available diagnostics. Battery percentage and charging come from Linux power-supply data, Wi-Fi comes from detected wireless interfaces with carrier, and uptime comes from Linux. Missing status values appear as **--**. Wi-Fi carrier indicates a link to an access point.

## Start after console login

Use the normal Linux getty/login/PAM flow on boot. To opt in to launching the UI after authentication, review [extras/console-login.sh](extras/console-login.sh), adjust the executable path and console device, then source it from your account's interactive login profile. For Bash, add the following to the startup file Bash already reads for your login shell.

~~~sh
. "$HOME/Projects/cardputer-zero-ui/extras/console-login.sh"
~~~

The script defaults to tty1. Keep a second VT available for standard login and recovery. The regular shell appears after the UI exits or fails. From the recovery VT, remove the profile line to turn off future launches.

For a systemd-managed launch, set **CARDPUTER_UI_USER_SERVICE=1** in that profile before sourcing the example. The launcher creates an opt-in transient user service with the current terminal attached and waits until it exits. This mode requires a running systemd user manager and uses systemd's PTY relay. If the service fails to start, the script returns to the shell. Remove that variable to use the direct launch. The direct launch is the smaller runtime path. Both options leave getty, authentication and the second VT in place.

## Verify

~~~sh
python3 tests/test_pty.py
python3 tests/test_pty.py --measure
python3 tests/test_pty.py --measure-fast-refresh
python3 extras/render-preview.py  # optional, requires ImageMagick and Noto Sans Mono
~~~

The PTY tests exercise the executable at both target sizes, 40×14, and a larger terminal. They cover navigation, empty apps and fixture paging, colour and key configuration, lock/resume, resize and terminal restoration. Test the final font and brightness in reflective light on the Cardputer, the physical keyboard layers, battery and Wi-Fi reporting, and the login/recovery VT flow before enabling launch there.

The runtime blocks on the terminal. Apps and Settings have no periodic refresh. Home and System sample status at the configured interval when visible. Lock also wakes at the next minute boundary. The renderer batches changes and only emits changed rows during normal operation.

### Pi4 measurements

On aarch64 pi4 with Python 3.15.2, the launcher was about 23.4 kB of source. Two 12-second samples started after the initial Home frame in a 63×20 PTY, using the live Linux status path.

| Status interval | CPU ticks at 100 Hz | RSS, start → end | Display bytes after initial frame |
| --- | ---: | ---: | ---: |
| Default, 30 s | 0 | 13,204 → 13,204 KiB | 0 |
| Configured, 5 s | 1 | 16,100 → 16,132 KiB | 81 |

The default window ended before a timed status refresh. The 5-second run covered two scheduled samples. These measurements describe the pi4 process only. Device power draw and battery life require physical measurements.
