"""Exercise the 1.1 updater and the embedded stock migration in disposable roots."""
import base64
import hashlib
import json
import os
from pathlib import Path
import runpy
import shutil
import stat
import subprocess
import sys
import tempfile
from types import SimpleNamespace
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]
B = runpy.run_path(str(ROOT / "prototype/rust-home/stock_bootstrap.py"))
ASSEMBLER = runpy.run_path(str(ROOT / "extras/pack-stock-update.py"))


def rejects(action, needle):
    try:
        action()
    except Exception as error:
        assert needle in str(error), str(error)
    else:
        raise AssertionError(f"Expected rejection: {needle}")


def test(work, legacy_helper, old_shell, new_shell, app_helper, wrapper, assets, openssl):
    owner = os.geteuid()
    root = work / "root"
    binpath = root / B["BINDIR"]
    binpath.mkdir(parents=True)
    (root / B["APPDIR"].parent).mkdir(parents=True)
    config = root / "etc/cardputer-zero-ui"
    config.mkdir(parents=True)
    (config / "settings").write_bytes(b"preserve settings and accounts")
    login = root / "etc/profile.d/cardputer-zero-ui.sh"
    login.parent.mkdir()
    login.write_bytes(b"login profile")
    shutil.copyfile(legacy_helper, root / B["UPDATE"])
    (root / B["UPDATE"]).chmod(0o755)
    host = root / B["HOST"]
    shutil.copyfile(old_shell, host)
    host.chmod(0o755)
    legacy = runpy.run_path(str(root / B["UPDATE"]))
    legacy_globals = legacy["tx"].__globals__
    unchanged_run = subprocess.run

    def use_test_openssl(args, *a, **kw):
        if args[0] == "/usr/bin/openssl":
            args = [openssl, *args[1:]]
        return unchanged_run(args, *a, **kw)

    home = root / "home" / "cardputer"
    home.mkdir(parents=True)
    # Simulate the ownership of Fedora's fixed loader files. The actual ELF
    # structural, dependency-name, marker and size checks still run unchanged.
    system_files = set()
    for parent, names in ((root / "usr/lib", (legacy["LOADER"],)),
                          (root / "usr/lib64", legacy["LIBRARIES"])):
        parent.mkdir()
        for name in names:
            path = parent / name
            path.touch()
            system_files.add(path)
    normal_stat = Path.stat

    def fixture_stat(path, *args, **kwargs):
        info = normal_stat(path, *args, **kwargs)
        if path in system_files:
            return SimpleNamespace(st_mode=info.st_mode, st_uid=0)
        return info

    key = work / "fixture.key"
    public = subprocess.check_output([openssl, "genpkey", "-algorithm", "ED25519", "-out", key])
    assert not public
    public = subprocess.check_output([openssl, "pkey", "-in", key, "-pubout"])
    der = base64.b64decode(public.splitlines()[1])
    fingerprint = hashlib.sha256(der).hexdigest()

    def sign(path, signature):
        subprocess.run([openssl, "pkeyutl", "-sign", "-rawin", "-inkey", key,
                        "-in", path, "-out", signature], check=True)

    source = work / "source"
    source.mkdir()
    helper_script = app_helper.read_bytes()
    helper = work / app_helper.name
    helper.write_bytes(helper_script)
    helper.chmod(0o755)
    original = legacy["PUBLIC_KEY"]
    (work / "cardputer-zero-ui-update").write_bytes(legacy_helper.read_bytes().replace(
        original, public).replace(legacy["FINGERPRINT"].encode(), fingerprint.encode()))
    manifest = runpy.run_path(str(helper))["manifest"]
    for identity in B["APP_IDS"]:
        name = f"cardputer-zero-{identity}"
        executable = source / name
        shutil.copyfile(assets / name, executable)
        manifest_file = source / (name + ".manifest")
        manifest_file.write_bytes(manifest(identity, executable.read_bytes()))
        sign(manifest_file, source / (name + ".manifest.sig"))
    out = work / "new-assets"

    store_sig = source / "cardputer-zero-store.manifest.sig"
    raw = store_sig.read_bytes()
    store_sig.write_bytes(bytes(64))
    rejects(lambda: ASSEMBLER["prepare"](new_shell, source, out, helper, wrapper, openssl=openssl),
            "Bad application signature")
    assert not out.exists()
    store_sig.write_bytes(raw)
    ASSEMBLER["prepare"](new_shell, source, out, helper, wrapper, openssl=openssl)
    sign(out / legacy["MANIFEST"], out / legacy["SIGNATURE"])
    uploaded = {name: (out / name).read_bytes() for name in legacy["NAMES"]}
    release = [{"draft": False, "prerelease": True, "tag_name": "v1.2-alpha", "assets": [
        {"name": name, "state": "uploaded", "size": len(payload)} for name, payload in uploaded.items()]}]

    def request(server, path, limit, *, api=False):
        if api:
            assert server == "api.github.com" and path == legacy["RELEASES"]
            return 200, (), json.dumps(release).encode()
        assert server == "github.com" and path.startswith(f"/{legacy['REPO']}/releases/download/v1.2-alpha/")
        body = uploaded[path.rsplit("/", 1)[1]]
        assert len(body) <= limit
        return 200, (), body

    marker = old_shell.read_bytes()
    no_confirm = lambda *_: (_ for _ in ()).throw(AssertionError("unexpected confirmation"))
    moves = []
    with patch.dict(legacy_globals, PUBLIC_KEY=public, FINGERPRINT=fingerprint,
                    request=request, label_of=lambda _: None), patch.object(Path, "stat", fixture_stat), \
            patch.object(subprocess, "run", use_test_openssl):
        assert legacy["inspect_elf"](marker, root / "usr/lib64") == "1.1-alpha"
        assert legacy["fetch_check"]("1.1-alpha") == "AVAILABLE 1.2-alpha"
        assert legacy["fetch_check"]("1.2-alpha") == "CURRENT"
        assert legacy["stage"]("1.1-alpha", "1.2-alpha", home, root / "usr/lib64") == "STAGED 1.2-alpha"
        bundle = home / legacy["CACHE"] / legacy["BUNDLE"]
        staged = bundle.read_bytes()
        bundle.write_bytes(staged[:-1] + bytes([staged[-1] ^ 1]))
        rejects(lambda: legacy["tx"]("install", root, owner, home, owner, no_confirm), "digest mismatch")
        assert host.read_bytes() == marker
        bundle.write_bytes(staged)
        confirm = lambda action, old, new: moves.append((action, old, new))
        legacy["tx"]("install", root, owner, home, owner, confirm)
        assert moves == [("install", "1.1-alpha", "1.2-alpha")]
        assert not (root / B["APPDIR"]).exists()
        assert host.read_bytes() == uploaded[legacy["PAYLOAD"]]
        result = subprocess.check_output([host, "--version"], text=True).strip()
        assert result == "cardputer-zero-ui 1.2-alpha"
        denied = subprocess.run([host, "--bootstrap-stock"], capture_output=True, text=True)
        assert denied.returncode and "Run with sudo from local tty2" in denied.stderr

        migrate = lambda ask: B["migrate"](root, owner, legacy, ask, lambda _: None)
        rejects(lambda: migrate(lambda _: (_ for _ in ()).throw(ValueError("declined"))), "declined")
        assert not (root / B["APPDIR"]).exists()
        # Seed an independently installed app and check it is preserved.
        appdir = root / B["APPDIR"]
        appdir.mkdir(mode=0o755)
        kept = appdir / "cardputer-zero-files"
        retained = (source / kept.name).read_bytes().replace(b"1.0-alpha\n", b"1.1-alpha\n")
        kept.write_bytes(retained)
        kept.chmod(0o755)
        terminal = appdir / "cardputer-zero-terminal"
        terminal.symlink_to(config / "settings")
        rejects(lambda: migrate(no_confirm), "Too many levels")
        terminal.unlink()
        link = os.link

        def fail_store(src, dst, **kwargs):
            if Path(dst).name == "cardputer-zero-store":
                raise OSError("interrupted")
            return link(src, dst, **kwargs)

        with patch.object(os, "link", fail_store):
            rejects(lambda: migrate(lambda _: None), "interrupted")
        assert not (root / B["HELPER"]).exists()
        assert terminal.read_bytes() == (source / terminal.name).read_bytes()
        assert migrate(lambda _: None).startswith("Stock apps are installed")
        assert migrate(no_confirm) == "Stock apps are already installed."
        assert kept.read_bytes() == retained
        assert (root / B["HELPER"]).read_bytes() == helper_script
        assert (root / B["WRAPPER"]).read_bytes() == wrapper.read_bytes()
        for app in ("terminal", "store"):
            assert (appdir / f"cardputer-zero-{app}").read_bytes() == (source / f"cardputer-zero-{app}").read_bytes()
        assert (config / "settings").read_bytes() == b"preserve settings and accounts"
        assert login.read_bytes() == b"login profile"
        assert (root / B["UPDATE"]).read_bytes() == legacy_helper.read_bytes()
        legacy["tx"]("rollback", root, owner, home, owner, confirm)
        assert host.read_bytes() == marker
        assert moves[-1] == ("rollback", "1.2-alpha", "1.1-alpha")
        rejects(lambda: migrate(no_confirm), "no stock migration")
        assert (appdir / "cardputer-zero-files").read_bytes() == retained


if __name__ == "__main__":
    assert len(sys.argv) == 8, ("Usage: test_stock_bootstrap.py OLD_HELPER OLD_SHELL NEW_SHELL "
                                "STORE_CAPABLE_HELPER STORE_WRAPPER APP_BINARIES OPENSSL")
    with tempfile.TemporaryDirectory(prefix="cz-stock-bootstrap-test-") as directory:
        test(Path(directory), *map(Path, sys.argv[1:]))
    print("Exact 1.1 helper check/stage/install/rollback and signed stock migration fixtures passed")
