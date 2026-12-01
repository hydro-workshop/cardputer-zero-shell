#!/bin/sh
set -eu
here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
root=$(CDPATH= cd -- "$here/../.." && pwd)
out=${1:-"$here/build"}
mkdir -p "$out"
test "$(uname -m)" = aarch64 || { echo 'The shared native rasterizer requires AArch64.' >&2; exit 1; }
as -o "$out/raster.o" "$root/libexec/cardputer-zero-ui/raster-aarch64.s"
python3 -B "$here/assets.py" "$out/assets.rs"
cp -- "$here/assets/casefold.rs" "$out/casefold.rs"
if [ "${CZ_REPRODUCIBLE:-0}" = 1 ]; then
    set -- "--remap-path-prefix=$root=/usr/src/cardputer-zero-ui" \
           "--remap-path-prefix=$(realpath "$out")=/usr/src/cardputer-zero-ui-build"
else
    set --
fi
CZ_CASEFOLD=$(realpath "$out/casefold.rs") CZ_ASSETS=$(realpath "$out/assets.rs") "${RUSTC:-rustc}" --edition=2024 -C opt-level=3 \
    -C lto=fat -C codegen-units=1 -C strip=symbols \
    -C "linker=${CC:-cc}" -C "link-arg=$(realpath "$out/raster.o")" \
    "$@" "$here/main.rs" -o "$out/cardputer-zero-ui-rust"

printf '\nCARDPUTER-ZERO-UI-VERSION=%s\n' "$(cat "$root/VERSION")" >> "$out/cardputer-zero-ui-rust"

for utility in process panel-policy; do
    source=$(printf '%s' "$utility" | tr '-' '_')
    "${RUSTC:-rustc}" --edition=2024 -C opt-level=s -C lto=fat -C codegen-units=1 -C strip=symbols \
        -C "linker=${CC:-cc}" "$@" "$here/$source.rs" -o "$out/cardputer-zero-ui-$utility"
done
