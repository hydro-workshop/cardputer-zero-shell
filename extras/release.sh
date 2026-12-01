#!/bin/sh
# Build unsigned assets from an exact local commit on a Fedora AArch64 builder.
set -eu
export LC_ALL=C TZ=UTC
umask 022
repo=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
[ "$#" = 2 ] || { echo "Usage: extras/release.sh COMMIT NEW_OUTPUT_DIRECTORY" >&2; exit 2; }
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
    release-signing-public.pem BUILD-PROVENANCE.txt > SHA256SUMS
