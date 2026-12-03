#!/bin/sh
# Build unsigned assets from an exact local commit on a Fedora AArch64 builder.
set -eu
export LC_ALL=C TZ=UTC
umask 022
repo=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
[ "$#" = 2 ] || [ "$#" = 3 ] ||
    { echo "Usage: extras/release.sh COMMIT NEW_OUTPUT_DIRECTORY [SIGNED_STOCK_BUNDLE_DIRECTORY]" >&2; exit 2; }
stock=
if [ "$#" = 3 ]; then stock=$(realpath -e -- "$3"); fi
[ "$(uname -m)" = aarch64 ]
commit=$(git -C "$repo" rev-parse --verify "$1^{commit}")
epoch=$(git -C "$repo" show -s --format=%ct "$commit")
export SOURCE_DATE_EPOCH=$epoch
mkdir -- "$2"
out=$(realpath "$2")
scratch=$(mktemp -d)
trap 'rm -rf -- "$scratch"' EXIT
trap 'exit 1' HUP INT TERM
mkdir -- "$scratch/source"
git -C "$repo" archive --format=tar "$commit" > "$scratch/source.tar"
tar -xf "$scratch/source.tar" -C "$scratch/source"
cd "$scratch/source"
version=$(cat VERSION)
CZ_REPRODUCIBLE=1 ./extras/build.sh
build=prototype/rust-home/build
name=cardputer-zero-ui-$version-aarch64
package=$scratch/$name
mkdir -- "$package"
cp -- VERSION README.md UPDATES.md "$package"
install -D -m 755 integration/cardputer-console-keys "$package/integration/cardputer-console-keys"
install -D -m 644 docs/tab-countdown.md "$package/docs/tab-countdown.md"
install -D -m 644 prototype/rust-home/assets/Collage-font-LICENSE.txt "$package/docs/Collage-font-LICENSE.txt"
install -D -m 644 prototype/rust-home/assets/Kalam-OFL.txt "$package/docs/Kalam-OFL.txt"
install -m 755 integration/cardputer-console-keys "$out/cardputer-console-keys"
install -m 644 docs/tab-countdown.md "$out/tab-countdown.md"
if [ -f bin/cardputer-zero-ui-app ]; then
    install -D -m 755 bin/cardputer-zero-ui-app "$package/bin/cardputer-zero-ui-app"
    install -D -m 755 bin/cardputer-zero-user-update "$package/bin/cardputer-zero-user-update"
    install -D -m 755 bin/cardputer-zero-store "$package/bin/cardputer-zero-store"
    install -D -m 644 docs/apps.md "$package/docs/apps.md"
    install -D -m 644 docs/stock-migration.md "$package/docs/stock-migration.md"
fi
if [ -n "$stock" ]; then
    python3 -I -B - "$stock" "$package/stock-apps" <<'PYAPP'
import os
from pathlib import Path
import runpy
import sys

helper = runpy.run_path("bin/cardputer-zero-ui-app")
source, target = map(Path, sys.argv[1:])
target.mkdir()
owner = os.getuid()
for app in helper["IDS"]:
    name = f"cardputer-zero-{app}"
    payload = helper["verify"](app, source, owner)
    helper["put"](target / name, payload, 0o755)
    # The manifest is canonical and both sidecars are reverified inside staging.
    helper["put"](target / (name + ".manifest"), helper["manifest"](app, payload), 0o644)
    source_sig = helper["read_regular"](source / (name + ".manifest.sig"), 64, owner)
    helper["put"](target / (name + ".manifest.sig"), source_sig, 0o644)
    helper["verify"](app, target, owner)
license = helper["read_regular"](source / "libvterm-LICENSE", 8192, owner)
helper["put"](target / "libvterm-LICENSE", license, 0o644)
PYAPP
fi
for file in "$build/cardputer-zero-ui-rust" "$build/cardputer-zero-ui-process" "$build/cardputer-zero-ui-panel-policy"; do
    cp -- "$file" "$package"
done
for file in bin/cardputer-zero-ui-stop bin/cardputer-zero-ui-update extras/install.sh \
            extras/profile.d/cardputer-zero-ui.sh extras/udev/72-cardputer-zero-lcd.rules \
            extras/udev/73-cardputer-zero-drm.rules; do
    install -D -m "$(stat -c %a -- "$file")" -- "$file" "$package/$file"
done
{
    printf 'Commit %s\nHost %s %s\n' "$commit" "$(uname -s)" "$(uname -m)"
    "${RUSTC:-rustc}" -vV
    "${CC:-cc}" --version
    as --version
    if command -v rpm >/dev/null; then
        rpm -q rust gcc binutils glibc glibc-devel libgcc NetworkManager-libnm \
            NetworkManager-libnm-devel glib2 glib2-devel python3 tar gzip || :
    fi
} > "$out/BUILD-PROVENANCE.txt"
cp -- "$out/BUILD-PROVENANCE.txt" "$package"
tar --format=gnu --sort=name --mtime="@$epoch" --owner=0 --group=0 --numeric-owner \
    -C "$scratch" -cf "$scratch/package.tar" "$name"
gzip -n -c "$scratch/package.tar" > "$out/$name.tar.gz"
cp -- "$build/cardputer-zero-ui-rust" "$out/cardputer-zero-ui-update.bin"
python3 -I -B - "$out" "$version" <<'PY'
import runpy
import sys
from pathlib import Path
helper = runpy.run_path("bin/cardputer-zero-ui-update")
out, version = Path(sys.argv[1]), sys.argv[2]
payload = (out / helper["PAYLOAD"]).read_bytes()
assert len(payload) <= helper["MAX_UI"]
assert helper["inspect_elf"](payload, Path("/usr/lib64")) == version
(out / helper["MANIFEST"]).write_bytes(helper["manifest_bytes"](version, payload))
(out / "release-signing-public.pem").write_bytes(helper["PUBLIC_KEY"])
PY
cd "$out"
sha256sum -- "$name.tar.gz" cardputer-zero-ui-update.bin cardputer-zero-ui-update.manifest \
    release-signing-public.pem BUILD-PROVENANCE.txt cardputer-console-keys tab-countdown.md > SHA256SUMS
