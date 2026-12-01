# Upgrade an existing Cardputer from Shell 1.1-alpha

Devices still on 1.0-alpha should first complete the
[1.1-alpha updater bootstrap](../UPDATES.md#one-time-offline-bootstrap-from-the-published-10-alpha).
Use a trusted redirect-fixed updater if GitHub downloads fail.

1. Stage the migration release **1.2-alpha** before moving to newer Shell
   versions. If Settings offers a newer version, sign in on tty2 as the same
   user and stage 1.2-alpha explicitly, without sudo.

       /usr/local/bin/cardputer-zero-ui-update stage 1.1-alpha 1.2-alpha

   Wait for **Ready to install** in Settings or `STAGED 1.2-alpha` on tty2.
2. Switch to tty2 and sign in as the same Fedora account. Run the existing
   installer and type `install` at the version prompt.
3. While still on tty2, run the stock migration and type `stock` when prompted.
   It installs missing Files, Terminal and Store apps, the app helper, and
   the Store command. The update contains all these bytes.
   This step works offline.

       sudo /usr/local/bin/cardputer-zero-ui-update install
       /usr/local/bin/cardputer-zero-ui --version
       sudo /usr/local/bin/cardputer-zero-ui --bootstrap-stock

4. Restart the Shell on tty1 using the existing login and stop workflow.
   Store uses the public catalogue pin and revision floor shipped in the update.
   It still needs a trustworthy clock and a fresh signed catalogue to offer
   installs. After migration, the apps update independently.

If stock migration is interrupted, rerun the same command on tty2. It installs
each missing member atomically and publishes the app helper last. It preserves
existing stock app executables, login and Shell settings. If a
pre-existing app helper or Store command differs, it stops before promotion.
The existing Shell rollback command restores the previous UI executable.
Stock app files stay on disk so reinstalling 1.2-alpha can use them.

## Prepare updater assets

Use a Shell commit that includes Store integration and this migration.
From that checkout, build the normal optimized AArch64 release. Collect the
three reviewed `1.0-alpha` release binaries and their two signed sidecars in
one private directory. These are the flat app-package members from the Store
catalogue contract. Keep Terminal's libvterm license with the distribution.

Use Store's official build with the reviewed catalogue public pin and initial
revision floor embedded. The catalogue key is separate from the app and Shell
release signing key.

       python3 -IB extras/pack-stock-update.py /path/to/optimized/cardputer-zero-ui-rust \
           /path/to/signed-app-members /new/path/to/update-assets

The assembler verifies each app using the existing Shell app release pin.
It takes the app helper and Store command from this checkout. It adds a
fixed-layout trailer to the Shell ELF and emits the usual
`cardputer-zero-ui-update.bin` and `cardputer-zero-ui-update.manifest`.
The installed 1.1 updater still sees its ordinary version marker, manifest
and unchanged 8 MiB limit. Sign the assembler's manifest with the normal
Shell release key and publish its three updater assets as the
`v1.2-alpha` GitHub prerelease. Use the digest of the assembled ELF for the
release checksums. The update asset produced by the regular release script
has no stock trailer and is not the migration asset.

No downloaded script is started as root. The administrator invokes the
bootstrap command embedded in the Shell ELF after the installed 1.1 helper
has authenticated its complete contents. The command uses that helper's
root-owned file checks and lock, plus fixed destinations and SELinux labels.
The default full package installer and detached app tarballs remain separate
from this existing-device update.
