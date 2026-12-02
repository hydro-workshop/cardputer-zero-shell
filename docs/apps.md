# Stock applications

The Shell owns the LCD, ANSI canvas, theme, launcher, and keyboard focus.
Files, Terminal and Store run in separate processes with the signed-in user's
permissions. They can access that user's data. Process separation isolates
the Shell from app exits and invalid frames. It provides no filesystem sandbox.
The launcher only resolves its three fixed official IDs in
`/usr/local/libexec/cardputer-zero-ui/apps`, with root-owned executables and
directories. Store presents the official signed catalogue and stages packages for explicit administrator approval.

## Build and package

1. Build the Shell with `extras/build.sh` on Fedora AArch64.
2. Build each sibling project with `./build.sh /absolute/path/to/bundles`.
   Files needs rustc and the system linker. Terminal needs a C compiler and
   libc headers. Its build checks and links libvterm 0.3.3 and emits an
   upstream license file. The handheld uses the resulting ELF files. Store embeds its Python application in an AArch64 ELF and uses the system Python, curl and OpenSSL runtimes.
3. For each app, generate its canonical manifest and have the authorized
   offline signer sign those exact bytes with the official Ed25519 release
   key. The Shell updater and app helper share the public pin and use
   distinct manifest formats. A Shell artifact cannot authorize an app.

       app=files                              # repeat with terminal and store
       name=cardputer-zero-$app
       bin/cardputer-zero-ui-app manifest "$app" "bundles/$name" >"bundles/$name.manifest"
       openssl pkeyutl -sign -rawin -inkey /path/to/authorized.key \
           -in "bundles/$name.manifest" -out "bundles/$name.manifest.sig"
       bin/cardputer-zero-ui-app verify "$app" bundles

   Each signing input binds app ID, protocol 1, independent version, Fedora
   AArch64 target and SHA-256 of the complete executable. Each project owns
   its `VERSION` in `MAJOR.MINOR-alpha` format. Increment it when releasing
   a new binary. Include the libvterm license with Terminal distribution.
4. Use the full Shell installer with `--stock-bundles /absolute/bundles` to
   ship all three official apps, including when bootstrapping an existing card.
   Compile everything and assemble a disposable package tree first with
   `extras/install.sh --root /path/to/staging --staging --stock-bundles /absolute/bundles`.
   OpenSSL is needed to verify all three bundles. A Shell-only update preserves
   previously installed apps. The first app-capable Shell needs a full
   installation with stock bundles to populate Files, Terminal and Store.
   Pass the signed bundle directory as the third argument to
   `extras/release.sh COMMIT OUTPUT STOCK_BUNDLE_DIRECTORY` to prebundle
   all three apps. The full package installer picks up this directory automatically.

## Update one app

Obtain the three files for that app from the official release and keep them
in a local directory owned by your account and writable only by you. Verify
as your normal user. Promote from tty2 with the usual administrator
authentication. The helper verifies again before promotion and asks for
explicit confirmation.

    cardputer-zero-ui-app verify files /absolute/bundle-directory
    sudo cardputer-zero-ui-app install files /absolute/bundle-directory
    sudo cardputer-zero-ui-app rollback files

Substitute `terminal` to update or recover Terminal. The fixed destination
gets a verified, atomic replacement. Only explicit rollback may select an
older version. The helper keeps one previous executable per app. Open app
processes continue using their current binary until closed. No network runs
through the administrator helper.

Store downloads and verifies in the normal user session. After it displays a
verified download, open tty2 as the same user and run
`cardputer-zero-store --install <app-id>`. That command rechecks current
catalogue metadata and the package, then calls the fixed system installer with
the usual sudo authentication and typed confirmation. The installer checks the
approval window before replacing the application. Store catalogue trust is
provisioned separately through the trusted system image or authorized setup.

## Term controls

Open Term from Home or Apps. Holding the built-in Esc for three seconds closes
the session and returns to the screen you launched it from. Without the matching keyboard helper, Ctrl-] is the fallback. Ctrl-^ locks the Shell while
retaining the session. Ctrl-underscore and Ctrl-backslash page through
history in opposite directions. Escape, letter keys, Ctrl-C and Ctrl-D reach
the PTY. Ctrl-D produces EOF on empty canonical input. Raw programs receive
byte 0x04. Terminal uses a case-sensitive monospace bitmap in pixel mode.
Unsupported Unicode glyphs appear as question marks. ANSI terminals need at least 40×14.

## Local protocol 1

The Shell starts one app per focused pane and connects its stdin and stdout
to the same Unix sequence-packet socket. The app first sends
`CZAPP 1 <id> <MAJOR.MINOR-alpha>`. A clean exit is `X`. Host messages are
up to 256 bytes and app replies are up to 4096 bytes. App display replies
contain printable ASCII and line feeds only. Unknown identities, protocol
versions and malformed display frames close that pane's connection.

- Files receives `V <browser-width> <browser-rows> <path-width> <reader-width> <reader-rows>`
  and `K <u|d|l|r|e|b>`. Directory frames start with `D <first> <total>`,
  then path, status, and rows prefixed by selection `0|1` and type `+|f|!`.
  Preview frames start with `P`, then path, status and text lines.
- Terminal receives `V <columns> <rows>`, `I` followed by raw input bytes,
  and `S+|S-` to page scrollback. Frames have header
  `T <cursor-row> <cursor-column> <history-offset>`, then a rectangular
  character grid. Coordinates are zero-based or both `-1` for no cursor.

- Store receives `V <width> <rows>` for 15–64 columns and 1–14 rows and
  `K <u|d|e|r|b>` for movement, activation, refresh and back. Legacy
  frames start with `S <first> <total>`, then a status line, two detail
  lines and rows in the form `<0|1><label>|<status>`. Split legacy rows
  at the final pipe. Store can send frames asynchronously when I/O finishes.
- A Shell that supports Store details sends `C store-details` before its
  first viewport. Older Store builds ignore this message and keep sending
  legacy frames. An upgraded Store keeps sending legacy frames unless
  it receives the capability. Its enhanced list uses `L <first> <total>`,
  a heading, and rows in the form `<0|1><name>`. The details frame uses
  `A <0|1>` to indicate whether staging is available, followed by the name,
  two version lines, five description lines, a notice and the optional
  tty2 command. Names are printable ASCII with a 32-character limit.
  Enhanced `K e` opens details or stages an eligible package in details,
  `K o` only opens details, and `K b` returns to the list or closes Store.
  The Shell clips and animates the active name in its pixel renderer.

New incompatible messages need a new protocol number. App version changes
within protocol 1 should preserve these wire formats.
