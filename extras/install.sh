#!/bin/sh
# Install locally built Cardputer UI artifacts to a verified live or offline root.
set -eu
PATH=/usr/sbin:/usr/bin:/sbin:/bin
export PATH

die() { printf '%s\n' "cardputer-zero-ui install: $*" >&2; exit 1; }
usage() {
    cat <<'HELP'
Usage: extras/install.sh --root PATH [--build-dir PATH] [--staging]
                         [--with-drm-uaccess] [--with-fbdev-uaccess] [--stock-bundles DIR]
       extras/install.sh --root PATH --build-dir PATH --update-bootstrap
Root is required. Pass / explicitly for the live machine.
--staging assembles a non-live package tree with the caller's ownership.
--stock-bundles adds all three separately signed official app bundles.
--update-bootstrap installs only the updater and UI on a mounted 1.0-alpha root.
Optional access rules are off by default. An existing stock Cardputer rule
is migrated when it still calls the retired Python panel helper.
HELP
}

repo=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
build="$repo/prototype/rust-home/build"
if [ -x "$repo/cardputer-zero-ui-rust" ]; then build=$repo; fi
root_arg=
staging=0
bootstrap=0
stock=
drm=0
fbdev=0
while [ "$#" -gt 0 ]; do
    case $1 in
        --root|--build-dir|--stock-bundles)
            [ "$#" -ge 2 ] || die "missing path after $1"
            [ -n "$2" ] || die "empty path after $1"
            case $1 in
                --root) root_arg=$2 ;;
                --build-dir) build=$2 ;;
                --stock-bundles) stock=$2 ;;
            esac
            shift
            ;;
        --with-drm-uaccess) drm=1 ;;
        --with-fbdev-uaccess) fbdev=1 ;;
        --staging) staging=1 ;;
        --update-bootstrap) bootstrap=1 ;;
        --help|-h) usage; exit 0 ;;
        *) die "unknown option $1" ;;
    esac
    shift
done

if [ "$bootstrap" = 0 ] && [ -z "$stock" ] && [ -d "$repo/stock-apps" ]; then
    stock=$repo/stock-apps
fi
[ -n "$root_arg" ] || die "specify --root PATH"
target=$(realpath -e -- "$root_arg") || die "target root does not exist"
[ -d "$target" ] || die "target root must be a directory"
[ "$target" != / ] || [ "$root_arg" = / ] || die "use --root / explicitly for a live install"
root=$target
if [ "$bootstrap" = 1 ]; then
    [ "$root" != / ] && [ "$staging$drm$fbdev" = 000 ] && [ -z "$stock" ] ||
        die "update bootstrap requires an offline root and no other install flags"
    set -- cardputer-zero-ui-rust
else
    set -- cardputer-zero-ui-rust cardputer-zero-ui-process cardputer-zero-ui-panel-policy
fi
if [ "$target" = / ]; then
    [ "$staging" = 0 ] || die "staging requires a non-live root"
    [ "$(uname -m)" = aarch64 ] || die "the live target must be AArch64"
    root=
fi
if [ "$staging" = 0 ]; then
    [ "$(id -u)" -eq 0 ] || die "install as root, or use --staging for an unprivileged package tree"
    owner=0:0
else
    owner="$(id -u):$(id -g)"
fi

for name do
    elf=$build/$name
    [ -f "$elf" ] && [ ! -L "$elf" ] && [ -x "$elf" ] || die "missing executable $elf; run the repository build"
    magic=$(od -An -v -tx1 -N7 -- "$elf" | tr -d '[:space:]')
    machine=$(od -An -v -tx1 -j16 -N4 -- "$elf" | tr -d '[:space:]')
    [ "$magic" = 7f454c46020101 ] || die "$elf is not a little-endian ELF64 binary"
    case $machine in 0200b700|0300b700) ;; *) die "$elf is not an AArch64 executable" ;; esac
done

# Fixed destination paths, with each existing directory checked before writing.
inspect_dirs() {
    local dir rest part
    dir=$root
    rest=$1
    while [ -n "$rest" ]; do
        part=${rest%%/*}
        if [ "$rest" = "$part" ]; then rest=; else rest=${rest#*/}; fi
        dir=$dir/$part
        [ ! -L "$dir" ] || die "symbolic-link target directory $dir"
        if [ -e "$dir" ]; then
            [ -d "$dir" ] || die "expected target directory $dir"
        elif [ "${2:-}" = create ]; then
            if [ "$staging" = 1 ]; then install -d -m 0755 -- "$dir"
            else install -d -o 0 -g 0 -m 0755 -- "$dir"; fi
        fi
    done
}
want_rule() {
    name=$1
    requested=$2
    dest="$root/etc/udev/rules.d/$name"
    [ ! -L "$dest" ] || die "symbolic-link udev rule $dest"
    [ ! -e "$dest" ] || [ -f "$dest" ] || die "expected regular udev rule $dest"
    if [ "$requested" = 1 ]; then printf 1; return; fi
    if [ -f "$dest" ] && grep -Fq -- "$old_policy" "$dest"; then
        original=$(sed "s|$new_policy|/usr/bin/python3 -IS $old_policy|" "$repo/extras/udev/$name")
        [ "$(cat -- "$dest")" = "$original" ] ||
            die "review customized legacy rule $dest, then opt in to its replacement if appropriate"
        printf 1
    else
        printf 0
    fi
}

if [ "$bootstrap" = 0 ]; then
    for dir in usr/local/bin usr/local/libexec/cardputer-zero-ui etc/profile.d \
               etc/cardputer-zero-ui etc/udev/rules.d usr/local/libexec/cardputer-zero-ui/__pycache__; do
        inspect_dirs "$dir"
    done

    for file in usr/local/bin/cardputer-zero-ui usr/local/bin/cardputer-zero-ui-update usr/local/bin/cardputer-zero-ui-stop \
                usr/local/libexec/cardputer-zero-ui/cardputer-zero-ui-process \
                usr/local/libexec/cardputer-zero-ui/cardputer-zero-ui-panel-policy \
                etc/profile.d/cardputer-zero-ui.sh; do
        [ -L "$root/$file" ] || [ ! -d "$root/$file" ] || die "expected a file at $root/$file"
    done

    old_policy=/usr/local/libexec/cardputer-zero-ui/cz_panel.py
    new_policy=/usr/local/libexec/cardputer-zero-ui/cardputer-zero-ui-panel-policy

    drm=$(want_rule 73-cardputer-zero-drm.rules "$drm")
    fbdev=$(want_rule 72-cardputer-zero-lcd.rules "$fbdev")
fi

labels=none
contexts=
if [ "$staging" = 0 ]; then
    if [ "$target" = / ]; then
        if command -v restorecon >/dev/null; then labels=live
        elif [ -e /sys/fs/selinux/enforce ]; then die "restorecon is required for the live SELinux target"
        fi
    elif [ -f "$root/etc/selinux/config" ]; then
        type=$(sed -n 's/^[[:space:]]*SELINUXTYPE[[:space:]]*=[[:space:]]*\([A-Za-z0-9_-]*\)[[:space:]]*$/\1/p' \
            "$root/etc/selinux/config")
        [ -n "$type" ] || type=targeted
        case $type in *[!A-Za-z0-9_-]*) die "invalid SELINUXTYPE in the target" ;; esac
        contexts="$root/etc/selinux/$type/contexts/files/file_contexts"
        if [ -f "$contexts" ]; then
            command -v setfiles >/dev/null || die "setfiles is required for the offline SELinux target"
            labels=offline
        elif grep -Eq '^[[:space:]]*SELINUX[[:space:]]*=[[:space:]]*(enforcing|permissive)[[:space:]]*$' \
            "$root/etc/selinux/config"; then
            die "missing file contexts for the offline SELinux target"
        fi
    fi
fi

temp=
appstage=
cleanup() {
    if [ -n "$temp" ]; then rm -f -- "$temp"; fi
    if [ -n "$appstage" ]; then
        rm -f -- "$appstage/cardputer-zero-files" "$appstage/cardputer-zero-terminal" "$appstage/cardputer-zero-store"
        rmdir -- "$appstage"
    fi
}
trap cleanup EXIT
trap 'exit 1' HUP INT TERM

put() {
    local source=$1 path=$2 mode=$3 dest dir
    dest=$root/$path
    dir=${path%/*}
    inspect_dirs "$dir" create
    if [ -L "$dest" ] || [ ! -f "$dest" ] || ! cmp -s -- "$source" "$dest" ||
        [ "$(stat -c '%a:%u:%g' -- "$dest")" != "$mode:$owner" ]; then
        temp=$(mktemp -- "$root/$dir/.cz-install.XXXXXX")
        if [ "$staging" = 1 ]; then install -m "$mode" -- "$source" "$temp"
        else install -o 0 -g 0 -m "$mode" -- "$source" "$temp"; fi
        mv -fT -- "$temp" "$dest"
        temp=
    fi
    case $labels in
        live) restorecon -F "$dest" ;;
        offline) setfiles -F -r "$root" "$contexts" "$dest" ;;
    esac
}

if [ "$bootstrap" = 1 ]; then
    inspect_dirs usr/local/bin
    dir=$root/usr/local/bin
    for path in "$root" "$root/usr" "$root/usr/local" "$dir"; do
        [ "$(stat -c %u -- "$path")" = 0 ] || die "expected root ownership at $path"
        mode=$(stat -c %a -- "$path")
        [ "$((0$mode & 022))" = 0 ] || die "unsafe directory permissions at $path"
    done
    dest=$dir/cardputer-zero-ui
    previous=$dir/.cardputer-zero-ui.previous
    old=60301b4aa29ee1b68df7dc14a36884770e5cbecf172dc3ccef4c9359f4888c81
    known_old() {
        [ ! -L "$1" ] && [ -f "$1" ] &&
            [ "$(stat -c '%a:%u:%g' -- "$1")" = 755:0:0 ] &&
            [ "$(sha256sum < "$1" | cut -d ' ' -f 1)" = "$old" ]
    }
    [ ! -L "$dest" ] && [ -f "$dest" ] &&
        [ "$(stat -c '%a:%u:%g' -- "$dest")" = 755:0:0 ] ||
        die "expected the root-owned AArch64 UI"
    if cmp -s -- "$build/cardputer-zero-ui-rust" "$dest"; then
        known_old "$previous" || die "verified 1.0-alpha rollback binary is missing"
    else
        known_old "$dest" || die "offline bootstrap requires the published 1.0-alpha UI"
        if [ -e "$previous" ] || [ -L "$previous" ]; then
            known_old "$previous" || die "unexpected existing rollback binary"
        else
            ln -T -- "$dest" "$previous"
            sync -f -- "$dir"
        fi
    fi
    put "$repo/bin/cardputer-zero-ui-update" usr/local/bin/cardputer-zero-ui-update 755
    if ! cmp -s -- "$build/cardputer-zero-ui-rust" "$dest"; then
        temp=$(mktemp -- "$dir/.cz-bootstrap.XXXXXX")
        install -o 0 -g 0 -m 0755 -- "$build/cardputer-zero-ui-rust" "$temp"
        if [ "$labels" = offline ]; then chcon --reference="$dest" -- "$temp"; fi
        sync -- "$temp"
        mv -fT -- "$temp" "$dest"
        temp=
        sync -f -- "$dir"
    fi
    printf '%s\n' "Installed the offline UI bootstrap at $target."
    exit 0
fi

appdir=usr/local/libexec/cardputer-zero-ui/apps
inspect_dirs "$appdir"
if [ -n "$stock" ]; then
    # Copy only verified bytes to caller-controlled staging before installing anything.
    scratch=/tmp
    if [ "$staging" = 1 ] && [ "$(id -u)" != 0 ]; then
        scratch=${TMPDIR:-/tmp}
    fi
    appstage=$(mktemp -d -- "$scratch/cz-stock-apps.XXXXXX")
    /usr/bin/python3 -I - "$repo/bin/cardputer-zero-ui-app" "$stock" "$appstage" "${SUDO_UID:-$(id -u)}" <<'PYVERIFY'
import os
from pathlib import Path
import runpy
import sys

helper = runpy.run_path(sys.argv[1])
try:
    for app in helper["IDS"]:
        payload = helper["verify"](app, Path(sys.argv[2]), int(sys.argv[4]))
        helper["put"](Path(sys.argv[3]) / f"cardputer-zero-{app}", payload, 0o755)
except (helper["support"]["UpdateError"], OSError, ValueError) as error:
    sys.exit(f"Stock apps: {error}")
PYVERIFY
fi
inspect_dirs "$appdir" create
if [ -n "$appstage" ]; then
    for app in cardputer-zero-files cardputer-zero-terminal cardputer-zero-store; do
        # Preserve independently installed versions. The app helper owns updates.
        [ ! -L "$root/$appdir/$app" ] || die "symbolic-link stock app $app"
        [ ! -e "$root/$appdir/$app" ] || [ -f "$root/$appdir/$app" ] || die "invalid stock app $app"
        if [ ! -e "$root/$appdir/$app" ]; then
            put "$appstage/$app" "$appdir/$app" 755
        fi
    done
fi
put "$repo/bin/cardputer-zero-ui-app" usr/local/bin/cardputer-zero-ui-app 755
put "$repo/bin/cardputer-zero-user-update" usr/local/bin/cardputer-zero-user-update 755
put "$repo/bin/cardputer-zero-store" usr/local/bin/cardputer-zero-store 755
put "$build/cardputer-zero-ui-process" usr/local/libexec/cardputer-zero-ui/cardputer-zero-ui-process 755
put "$build/cardputer-zero-ui-panel-policy" usr/local/libexec/cardputer-zero-ui/cardputer-zero-ui-panel-policy 755
put "$repo/bin/cardputer-zero-ui-stop" usr/local/bin/cardputer-zero-ui-stop 755
put "$repo/bin/cardputer-zero-ui-update" usr/local/bin/cardputer-zero-ui-update 755
if [ "$fbdev" = 1 ]; then
    put "$repo/extras/udev/72-cardputer-zero-lcd.rules" etc/udev/rules.d/72-cardputer-zero-lcd.rules 644
fi
if [ "$drm" = 1 ]; then
    put "$repo/extras/udev/73-cardputer-zero-drm.rules" etc/udev/rules.d/73-cardputer-zero-drm.rules 644
fi
put "$build/cardputer-zero-ui-rust" usr/local/bin/cardputer-zero-ui 755
put "$repo/extras/profile.d/cardputer-zero-ui.sh" etc/profile.d/cardputer-zero-ui.sh 644

# Exact retired project-owned files. The account, getty and all other rules stay intact.
lib="$root/usr/local/libexec/cardputer-zero-ui"
rm -f -- "$root/usr/local/bin/cardputer-zero-ui-python" "$root/etc/cardputer-zero-ui/rust-runtime" \
    "$lib/cardputer-zero-ui-rust" "$lib/cz_pixel.py" "$lib/cz_drm.py" "$lib/cz_fbdev.py" \
    "$lib/cz_panel.py" "$lib/pixel-native.so"
for module in cz_pixel cz_drm cz_fbdev cz_panel; do
    # Clear only the four retired modules' bytecode, leaving unrelated entries alone.
    for cached in "$lib/__pycache__/$module".cpython-*.pyc; do
        [ ! -f "$cached" ] && [ ! -L "$cached" ] || rm -f -- "$cached"
    done
done

if [ "$staging" = 1 ]; then
    printf '%s\n' "Staged Cardputer Rust UI, local stop helper and tty1 profile at $target (caller ownership)."
else
    printf '%s\n' "Installed Cardputer Rust UI, local stop helper and tty1 profile at $target."
fi
