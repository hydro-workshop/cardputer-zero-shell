# Cardputer Zero UI updates

## Password-free updates for one account

On a system with the account update launcher installed, **Settings → Updates**
offers **Check → Download → Install** for signed Shell builds.
Install activates it for the signed-in account and restarts Shell on tty1,
without a reboot or administrator prompt. The root-owned system Shell stays
in place. The account launcher rechecks the stored signature and executes the
verified bytes from a sealed file descriptor. An invalid account copy or one
that fails to start falls back to the system Shell.

With the matching Store build, open an app's details, choose **Stage**, then
**Install**. This rechecks the current catalogue and the package and activates
it for the same account. Close and reopen Store after updating Store itself.

The first migration for an existing 1.4-alpha installation needs a trusted
one-time installation of the new account launcher, supported tty1 profile,
and the first feature-capable Shell and Store. The older binary-only updater
cannot install the launcher/profile by itself. A fresh full installation
includes the launcher and profile. Keep system baselines as independent
recovery copies; this feature does not offer to modify them. Older installations
without the launcher still show the existing tty2 flow.

If you need the system fallback explicitly, sign in as yourself, not as root:

```sh
cardputer-zero-user-update use-system shell
cardputer-zero-user-update use-system store
```

These flags apply at next launch; replace `use-system` with `use-account`
to try the account copy again. A verified Shell copy that failed to start
stays rejected until a different signed copy is installed. System files,
other accounts, and the system-level signature verifiers are never modified
by these account commands.

For a device without the account launcher, see the [legacy tty2 update
and recovery instructions](#legacy-tty2-updates-and-recovery), the
[stock app migration](docs/stock-migration.md), or the
[offline bootstrap for 1.0-alpha](#one-time-offline-bootstrap-from-the-published-10-alpha).

## Legacy tty2 updates and recovery

Shell 1.3-alpha fixes lowercase rendering and preserves input queued as
Terminal opens. It updates the Shell only. On a provisioned 1.2-alpha device
with the GitHub redirect fix, use the normal Settings update below. The
stock Files, Terminal and Store packages remain at 1.0-alpha.

On an older device, complete the [1.2-alpha stock migration](docs/stock-migration.md)
before installing 1.3-alpha. Restore the trusted redirect-fixed updater first
if your installed copy cannot follow GitHub's current asset redirects. The
upgrade guide explains how to stage 1.2-alpha explicitly when Settings offers
a newer version. Fresh devices can use the full 1.3-alpha installer tarball,
which carries all three signed stock apps.

**Settings → Updates** shows the installed version. Press **Enter / Check**
to look for an update. If you're up to date, the screen says **You're
already on the latest version.** If an update is available, press
**Enter / Download** to stage the signed release. Once the screen says
**Ready to install**, switch to tty2 and sign in as the same user. Run the
installer with your normal Fedora sudo authorization and type `install`
at the version prompt.

```sh
sudo /usr/local/bin/cardputer-zero-ui-update install
/usr/local/bin/cardputer-zero-ui --version
```

Restart the tty1 UI to load the new executable. From a separate tty, the
installed `/usr/local/bin/cardputer-zero-ui-stop` command stops your UI. Sign
back in on tty1 to launch it through the normal login profile when needed.
If you need the prior UI, sign in on tty2 and type `rollback` at the prompt
from the following command. Each successful replacement, including a
rollback, keeps the binary it replaced as the previous UI.

```sh
sudo /usr/local/bin/cardputer-zero-ui-update rollback
```

Checks query the first 30 public releases by GitHub's release-list ordering.
The highest numeric `vMAJOR.MINOR-alpha` prerelease with all three updater
assets is eligible. Checks use fixed repository paths and up to one
validated GitHub release CDN redirect per asset. They require internet
access, Fedora's CA trust, and a correct device clock. A download stages one
bundle under the login account's `~/.cache/cardputer-zero-ui/`. The helper
uses the account's registered home directory. All installs revalidate the
bundle, signature, version, payload digest, ELF and expected library files
from locally copied bytes. The helper keeps its rollback binary and
transaction files in the root-owned `/usr/local/bin` directory.

## Build and sign the 1.3-alpha release

Build on Fedora AArch64 with Rust, GCC, GNU binutils, Python 3, Git, GNU
tar/gzip, `NetworkManager-libnm-devel` and `glib2-devel`. Record the generated
`BUILD-PROVENANCE.txt` and use the same versions and committed inputs when
reproducing the package. The script builds from a Git archive and writes
the release assets into a new directory.

```sh
commit=$(git rev-parse HEAD)
./extras/release.sh "$commit" /absolute/path/to/release-1.3-alpha /absolute/path/to/signed-stock
cd /absolute/path/to/release-1.3-alpha
sha256sum -c SHA256SUMS
```

On the signer machine, set `signing_key` to the production Ed25519 private
PEM path and run both detached signatures. Keep the private key on that
machine. The signatures are raw 64-byte Ed25519 files.

```sh
openssl pkeyutl -sign -inkey "$signing_key" -rawin \
  -in cardputer-zero-ui-update.manifest -out cardputer-zero-ui-update.manifest.sig
openssl pkeyutl -sign -inkey "$signing_key" -rawin \
  -in SHA256SUMS -out SHA256SUMS.sig
openssl pkeyutl -verify -pubin -inkey release-signing-public.pem -rawin \
  -in cardputer-zero-ui-update.manifest -sigfile cardputer-zero-ui-update.manifest.sig
openssl pkeyutl -verify -pubin -inkey release-signing-public.pem -rawin \
  -in SHA256SUMS -sigfile SHA256SUMS.sig
```

Publish from the maintainer's authenticated GitHub session after review.
From the repository checkout, publish the exact commit first. Set
`release_dir` to the signed asset directory before running these commands.

```sh
commit=$(sed -n '1s/^Commit //p' "$release_dir/BUILD-PROVENANCE.txt")
git push https://github.com/hydro-workshop/cardputer-zero-shell.git "$commit:refs/heads/main"
cd "$release_dir"
```

The device uses the three exact updater asset names.

```sh
commit=$(sed -n '1s/^Commit //p' BUILD-PROVENANCE.txt)
gh release create v1.3-alpha \
  --repo hydro-workshop/cardputer-zero-shell --target "$commit" --prerelease \
  --title 'Cardputer Zero Shell 1.3-alpha' \
  --notes 'Fixes Terminal lowercase rendering and queued input at launch. Complete the 1.2-alpha stock migration before upgrading an older installation.' \
  cardputer-zero-ui-1.3-alpha-aarch64.tar.gz \
  cardputer-zero-ui-update.bin cardputer-zero-ui-update.manifest \
  cardputer-zero-ui-update.manifest.sig release-signing-public.pem \
  BUILD-PROVENANCE.txt SHA256SUMS SHA256SUMS.sig
```

## One-time offline bootstrap from the published 1.0-alpha

On the trusted host, confirm the Fedora AArch64 target's root mount by
device identity independently of this installer. Set `target_root` to that
mounted root. Take the device offline before mounting it for this operation.
Use a trusted working directory and obtain the five files listed in
`SHA256SUMS`, the checksum file itself, and `SHA256SUMS.sig`. Independently compare the SPKI DER
fingerprint with the pinned value below and verify the signed checksums
before extracting the archive.

```sh
openssl pkey -pubin -in release-signing-public.pem -outform DER > release-key.der
printf '%s  %s\n' 7f8c61989566515ccb62889753b4dae443d9a2b91f2b13e203b95bad3d64d083 release-key.der | sha256sum -c -
openssl pkeyutl -verify -pubin -inkey release-signing-public.pem -rawin \
  -in SHA256SUMS -sigfile SHA256SUMS.sig
sha256sum -c SHA256SUMS
tar -xzf cardputer-zero-ui-1.1-alpha-aarch64.tar.gz
cd cardputer-zero-ui-1.1-alpha-aarch64
sudo ./extras/install.sh --root "$target_root" --build-dir "$PWD" --update-bootstrap
```

The target needs Fedora's `python3`, `openssl`, `ca-certificates`, and `sudo`
plus the UI's existing `NetworkManager-libnm`, `glib2`, `libgcc` and `glibc`.
Check from the running target with `rpm -q python3 openssl ca-certificates
sudo NetworkManager-libnm glib2 libgcc glibc`. If needed, install missing
RPMs and their dependencies through the trusted Fedora package workflow
before using Updates. To install missing RPMs offline, transfer the
Fedora AArch64 RPMs and their dependencies from a trusted same-release
Fedora repository. On the device, run
`sudo dnf --disablerepo='*' install /path/to/verified-rpms/*.rpm` from tty2.
The host needs GNU coreutils and diffutils, and the target's SELinux file contexts with `setfiles` and `chcon` for the offline labels.

Bootstrap requires the published 1.0-alpha executable at
`/usr/local/bin/cardputer-zero-ui`. It installs the 1.1-alpha executable
at that path, keeps the original under
`/usr/local/bin/.cardputer-zero-ui.previous`, and installs the new
`/usr/local/bin/cardputer-zero-ui-update` helper. All three are root:root
mode 0755. It applies the target's default label to the helper and copies
the existing UI label to the replacement. Check with
`ls -lZ "$target_root/usr/local/bin/"{cardputer-zero-ui,cardputer-zero-ui-update,.cardputer-zero-ui.previous}`
from Bash on the host before unmounting. The updater's trust anchor is
embedded in the helper. The bootstrap requires no new configuration.
For a fresh deployment, use the regular installation documented in
[README.md](README.md).

After boot, verify the installed version and open Updates under the normal
tty1 login. If 1.1-alpha is the newest supported release, a successful
check should report that the installed version is up to date. Use tty2 for
an on-device smoke test of the normal sudo and SELinux behavior. A rollback
to 1.0-alpha removes access to the Updates screen, so return to 1.1-alpha
using the tty2 rollback command again.

### GitHub organization move

Install Shell 1.20-alpha before the move. Its signed executable carries the read-only update checker and downloader, which resolve the allowlisted release path from the permanent GitHub repository ID. The existing account installer still verifies the staged signed bundle and applies it. This does not require replacing the system updater to migrate from the current account-managed release. Install Store 1.4-alpha separately from Store to keep its catalogue reachable.
