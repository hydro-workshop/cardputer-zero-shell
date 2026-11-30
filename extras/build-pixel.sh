#!/bin/sh
set -eu
root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
out=$root/libexec/cardputer-zero-ui
case "$(uname -m)" in
    aarch64|arm64) ;;
    *) printf '%s\n' 'Native helper requires AArch64; use the portable rasterizer.' >&2; exit 1 ;;
esac
stage=$(mktemp -d "$out/.pixel-build.XXXXXX")
trap 'rm -f -- "$stage/spans.o" "$stage/pixel-native.so"; rmdir -- "$stage"' EXIT HUP INT TERM
as -o "$stage/spans.o" "$out/raster-aarch64.s"
ld -shared -s -z noexecstack -o "$stage/pixel-native.so" "$stage/spans.o"
mv -- "$stage/pixel-native.so" "$out/pixel-native.so"
