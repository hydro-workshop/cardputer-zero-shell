"""Exercise the actual updater against temporary roots, HTTPS fixtures and throwaway keys."""
import base64
import hashlib
import json
import os
from pathlib import Path
import runpy
import struct
import subprocess
import tempfile
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]
HELPER = ROOT / "bin/cardputer-zero-ui-update"
M = runpy.run_path(str(HELPER))
G = M["run"].__globals__
ERROR = M["UpdateError"]
BUILD = ROOT / "prototype/rust-home/build/cardputer-zero-ui-rust"


class Updates(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.build = BUILD.read_bytes()
        with tempfile.TemporaryDirectory(prefix="cz-test-key-") as temp:
            private = Path(temp) / "fixture-key.pem"
            subprocess.run(["openssl", "genpkey", "-algorithm", "Ed25519", "-out", private], check=True)
            cls.private = private.read_bytes()
            cls.public = subprocess.check_output(["openssl", "pkey", "-in", private, "-pubout"])
        cls.fingerprint = hashlib.sha256(base64.b64decode(cls.public.splitlines()[1])).hexdigest()

    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(prefix="cz-updater-test-")
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name) / "root"
        self.dest = self.root / "usr/local/bin" / M["DEST"]
        self.dest.parent.mkdir(parents=True)
        self.prev = self.dest.with_name(M["PREVIOUS"])
        self.lib = self.root / "usr/lib64"
        self.lib.mkdir()
        for name in M["LIBRARIES"]:
            (self.lib / name).symlink_to(Path("/usr/lib64") / name)
        loader = self.lib.with_name("lib")
        loader.mkdir()
        (loader / M["LOADER"]).symlink_to(Path("/usr/lib") / M["LOADER"])
        self.home = Path(self.temp.name) / "home"
        self.cache = self.home / M["CACHE"]
        self.cache.mkdir(mode=0o700, parents=True)
        self.bundle = self.cache / M["BUNDLE"]
        self.dest.write_bytes(self.payload("1.1-alpha"))
        self.dest.chmod(0o755)
        self.prev.write_bytes(self.payload("1.0-alpha"))
        self.prev.chmod(0o755)
        # Rootless fixture files cannot be relabeled. Use a user xattr for
        # the label-preservation test and disable labels in the other tests.
        fixture_key = patch.dict(G, PUBLIC_KEY=self.public, FINGERPRINT=self.fingerprint,
                                 label_of=lambda _: None)
        self.addCleanup(fixture_key.stop)
        fixture_key.start()

    def payload(self, version):
        return self.build.rsplit(M["MARKER"], 1)[0] + M["MARKER"] + version.encode() + b"\n"

    def sign(self, data):
        scratch = Path(self.temp.name)
        key, manifest = scratch / "fixture-key.pem", scratch / "manifest"
        key.write_bytes(self.private)
        key.chmod(0o600)
        manifest.write_bytes(data)
        return subprocess.check_output(["openssl", "pkeyutl", "-sign", "-inkey", key, "-rawin", "-in", manifest])

    def assets(self, version="1.2-alpha", payload=None, manifest=None, signature=None):
        if payload is None:
            payload = self.payload(version)
        if manifest is None:
            manifest = M["manifest_bytes"](version, payload)
        if signature is None:
            signature = self.sign(manifest)
        return dict(zip(M["NAMES"], (manifest, signature, payload)))

    @staticmethod
    def pack(assets):
        return b"".join(len(part).to_bytes(4, "big") + part for part in assets.values())

    def put(self, assets):
        self.bundle.write_bytes(self.pack(assets))
        self.bundle.chmod(0o600)

    def tx(self, action="install", confirm=lambda *_: None):
        return M["tx"](action, self.root, os.geteuid(), self.home, os.getuid(), confirm)

    def assert_versions(self, current, previous):
        self.assertEqual(self.dest.read_bytes(), self.payload(current))
        self.assertEqual(self.prev.read_bytes(), self.payload(previous))

    def test_install_uses_protected_bytes_and_rollback(self):
        self.put(self.assets())
        def replace_inbox(action, old, new):
            self.assertEqual((action, old, new), ("install", "1.1-alpha", "1.2-alpha"))
            self.bundle.unlink()
            self.bundle.symlink_to(self.prev)
        self.assertEqual(self.tx(confirm=replace_inbox), "Installed UI 1.2-alpha")
        self.assert_versions("1.2-alpha", "1.1-alpha")
        self.assertEqual(self.dest.stat().st_mode & 0o777, 0o755)
        self.assertEqual(self.tx("rollback"), "Installed UI 1.1-alpha")
        self.assert_versions("1.1-alpha", "1.2-alpha")

    def test_preserves_selinux_label_before_replacement(self):
        self.put(self.assets())
        label = b"system_u:object_r:bin_t:s0"
        setxattr = os.setxattr

        def fixture_label(fd, name, value):
            self.assertEqual((name, value), ("security.selinux", label))
            setxattr(fd, "user.cz-test-label", value)

        with patch.dict(G, label_of=lambda _: label), patch.object(os, "setxattr", fixture_label):
            self.assertEqual(self.tx(), "Installed UI 1.2-alpha")
        self.assertEqual(os.getxattr(self.dest, "user.cz-test-label"), label)

    def test_fifo_and_oversized_bundle_rejected(self):
        os.mkfifo(self.bundle, 0o600)
        with self.assertRaisesRegex(ERROR, "Unsafe or oversized"):
            self.tx()
        self.bundle.unlink()
        self.bundle.touch(mode=0o600)
        os.truncate(self.bundle, sum(M["LIMITS"]) + 13)
        with self.assertRaisesRegex(ERROR, "Unsafe or oversized"):
            self.tx()
        self.assert_versions("1.1-alpha", "1.0-alpha")

    def test_rejects_replaced_paths(self):
        self.bundle.symlink_to(self.prev)
        with self.assertRaises(OSError):
            self.tx()
        self.bundle.unlink()
        self.put(self.assets())
        alternate = self.cache.with_name("alternate")
        self.cache.rename(alternate)
        self.cache.symlink_to(alternate, target_is_directory=True)
        with self.assertRaises(OSError):
            self.tx()
        self.assert_versions("1.1-alpha", "1.0-alpha")

    def test_rejects_invalid_signatures_payloads_and_downgrades(self):
        new = self.payload("1.2-alpha")
        wrong_arch = bytearray(new)
        wrong_arch[18:20] = struct.pack("<H", 62)
        parts = self.assets()
        altered = dict(parts)
        altered[M["PAYLOAD"]] = new[:-1] + b"x"
        for assets, error in (
            (self.assets(signature=b"0" * 64), "Bad update signature"),
            (altered, "digest"),
            (self.assets(payload=bytes(wrong_arch)), "Invalid AArch64"),
            (self.assets(payload=self.payload("1.3-alpha")), "Binary and manifest"),
            (self.assets(payload=b"#!/bin/sh\nexit 0\n"), "Invalid AArch64"),
            (self.assets(manifest=parts[M["MANIFEST"]].replace(b"aarch64-linux-gnu", b"x86_64-linux-gnu")), "target"),
            (self.assets(manifest=parts[M["MANIFEST"]] + b"\n"), "manifest"),
            (self.assets("1.0-alpha"), "not newer"),
            (self.assets("1.1-alpha"), "not newer"),
        ):
            with self.subTest(error=error):
                self.put(assets)
                with self.assertRaisesRegex(ERROR, error):
                    self.tx()
                self.assert_versions("1.1-alpha", "1.0-alpha")

    def test_fail_closed_on_fixture_signed_release_in_production(self):
        self.put(self.assets())
        with patch.dict(G, PUBLIC_KEY=M["PUBLIC_KEY"], FINGERPRINT=M["FINGERPRINT"]):
            with self.assertRaisesRegex(ERROR, "Bad update signature"):
                self.tx()
        self.assert_versions("1.1-alpha", "1.0-alpha")

    def test_missing_dependency_and_new_dependency_are_rejected(self):
        new = self.payload("1.2-alpha")
        old_name = b"libnm.so.0\0"
        self.assertIn(old_name, new)
        self.put(self.assets(payload=new.replace(old_name, b"nonesuch.0\0")))
        with self.assertRaisesRegex(ERROR, "Unsupported UI dependencies"):
            self.tx()
        self.put(self.assets())
        (self.lib / "libnm.so.0").unlink()
        with self.assertRaisesRegex(ERROR, "Missing libnm.so.0"):
            self.tx()
        self.assert_versions("1.1-alpha", "1.0-alpha")

    def test_declined_or_precommit_failure_keeps_previous(self):
        self.put(self.assets())
        def reject(*_):
            raise ERROR("Cancelled")
        with self.assertRaisesRegex(ERROR, "Cancelled"):
            self.tx(confirm=reject)
        self.assert_versions("1.1-alpha", "1.0-alpha")
        with patch.object(os, "replace", side_effect=OSError("Fixture failed rename")):
            with self.assertRaisesRegex(OSError, "Fixture failed rename"):
                self.tx()
        self.assert_versions("1.1-alpha", "1.0-alpha")
        pending = self.dest.with_name(M["PENDING"])
        self.assertTrue(pending.samefile(self.dest))
        with self.assertRaisesRegex(ERROR, "Cancelled"):
            self.tx(confirm=reject)
        self.assertFalse(pending.exists())
        self.assert_versions("1.1-alpha", "1.0-alpha")

    def test_interrupted_after_atomic_replace_recovers_rollback(self):
        self.put(self.assets())
        rename = os.replace
        def interrupt(src, dst, **kwargs):
            if Path(dst) == self.prev:
                raise OSError("Fixture interrupted before finalizing")
            return rename(src, dst, **kwargs)
        with patch.object(os, "replace", side_effect=interrupt):
            with self.assertRaisesRegex(OSError, "Fixture interrupted"):
                self.tx()
        self.assert_versions("1.2-alpha", "1.0-alpha")
        self.assertEqual(self.tx("rollback"), "Installed UI 1.1-alpha")
        self.assert_versions("1.1-alpha", "1.2-alpha")

    @staticmethod
    def release(tag, *, prerelease=True, draft=False, names=None):
        return dict(tag_name=tag, prerelease=prerelease, draft=draft,
                    assets=[dict(name=name, state="uploaded", size=64, browser_download_url="https://invalid.example")
                            for name in (names if names is not None else M["NAMES"])])

    def test_check_and_stage_allowlisted_requests(self):
        releases = [
            self.release("v1.9-alpha"), self.release("v1.10-alpha"),
            self.release("v1.11-alpha", names=M["NAMES"][:2]),
            self.release("v2.0-alpha", prerelease=False),
            self.release("v3.0-alpha", draft=True), self.release("v4.0"), self.release("v5.0-beta"),
        ]
        assets = self.assets("1.10-alpha")
        approved = "release-assets.githubusercontent.com"
        cdn = "/github-production-release-asset-fixture/123/"
        requests = []
        def request(host, path, limit, *, api=False):
            requests.append((host, path, limit))
            if api:
                self.assertEqual((host, path), ("api.github.com", M["RELEASES"]))
                return 200, [], json.dumps(releases).encode()
            name = path.rsplit("/", 1)[-1]
            if host == "github.com":
                self.assertEqual(path, f'/{M["REPO_NAMES"][0]}/releases/download/v1.10-alpha/{name}')
                return 302, [f"https://{approved}{cdn}{name}"], b""
            self.assertEqual((host, path), (approved, cdn + name))
            return 200, [], assets[name]
        with patch.dict(G, release_repo=lambda: M["REPO_NAMES"][0], request=request):
            self.assertEqual(M["fetch_check"]("1.1-alpha"), "AVAILABLE 1.10-alpha")
            self.assertEqual(len(requests), 5)
            self.assertFalse(any(M["PAYLOAD"] in item[1] for item in requests))
            self.assertEqual(M["fetch_check"]("1.10-alpha"), "CURRENT")
            self.assertEqual(M["stage"]("1.1-alpha", "1.10-alpha", self.home, self.lib), "STAGED 1.10-alpha")
        self.assertEqual(self.bundle.read_bytes(), self.pack(assets))
        self.assertEqual(self.tx(), "Installed UI 1.10-alpha")

    def test_repository_follow_uses_pinned_id_and_only_approved_names(self):
        release_repo = M["release_repo"]
        release_repo.cache_clear()
        try:
            for identity, owner, valid in (
                (M["REPO_ID"], M["REPO_NAMES"][0], True),
                (M["REPO_ID"], M["REPO_NAMES"][1], True),
                (M["REPO_ID"] + 1, M["REPO_NAMES"][1], False),
                (M["REPO_ID"], "unknown/cardputer-zero-shell", False),
            ):
                release_repo.cache_clear()
                with self.subTest(owner=owner, identity=identity), patch.dict(
                        G, request=unittest.mock.Mock(return_value=(200, [], json.dumps(
                        {"id": identity, "full_name": owner}).encode()))):
                    if valid:
                        self.assertEqual(release_repo(), owner)
                    else:
                        with self.assertRaisesRegex(ERROR, "Unexpected GitHub release repository"):
                            release_repo()
                    G["request"].assert_called_once_with(
                        "api.github.com", M["REPO_PATH"], 256 * 1024, api=True)
        finally:
            release_repo.cache_clear()

    def test_release_asset_redirect_paths(self):
        host = "release-assets.githubusercontent.com"
        for path in ("/github-production-release-asset-123/asset",
                     "/github-production-release-asset/123/asset",
                     "/future/cdn/layout/asset"):
            target = path + "?name=cardputer%2Dzero&token=A%2FB"
            responses = [(302, [f"https://{host}{target}"], b""), (200, [], b"asset")]
            with self.subTest(path=path), patch.dict(G, release_repo=lambda: M["REPO_NAMES"][0], request=unittest.mock.Mock(side_effect=responses)):
                self.assertEqual(M["fetch"]("1.2-alpha", M["MANIFEST"], 256), b"asset")
                self.assertEqual(G["request"].call_count, 2)
                G["request"].assert_called_with(host, target, 256)

    def test_rejects_hostile_or_malformed_redirects(self):
        host = "release-assets.githubusercontent.com"
        for url in (
            "", "/asset", f"//{host}/asset", f"https://{host}", f"https://{host}?token=123",
            f"https://{host}:443/asset", f"https://user@{host}/asset", f"https://{host}.example/asset",
            f"https://{host}/asset#fragment", f"https://{host}/asset#",
            f"https://{host}/asset\n", f"https://{host}/asset\x7f", f"https://{host}/asset with space",
            f"https://{host}/asset\\more", f"https://{host}/invalid%2X", f"https://{host}/invalid[]",
            f"https://{host}/" + "x" * 8192, "https://[invalid/asset",
        ):
            with self.subTest(url=url[:128]), patch.dict(G, release_repo=lambda: M["REPO_NAMES"][0], request=unittest.mock.Mock(
                    return_value=(302, [url], b""))):
                with self.assertRaisesRegex(ERROR, "Invalid GitHub asset redirect"):
                    M["fetch"]("1.2-alpha", M["MANIFEST"], 256)
                G["request"].assert_called_once()

    def test_redirect_is_followed_at_most_once(self):
        url = "https://release-assets.githubusercontent.com/asset"
        responses = [(302, [url], b""), (307, [url], b"")]
        with patch.dict(G, release_repo=lambda: M["REPO_NAMES"][0], request=unittest.mock.Mock(side_effect=responses)):
            with self.assertRaisesRegex(ERROR, "GitHub update asset unavailable"):
                M["fetch"]("1.2-alpha", M["MANIFEST"], 256)
            self.assertEqual(G["request"].call_count, 2)
        for locations in ([], [url, url]):
            with self.subTest(locations=locations), patch.dict(G, release_repo=lambda: M["REPO_NAMES"][0], request=unittest.mock.Mock(
                    return_value=(302, locations, b""))):
                with self.assertRaisesRegex(ERROR, "Invalid GitHub asset redirect"):
                    M["fetch"]("1.2-alpha", M["MANIFEST"], 256)
                G["request"].assert_called_once()

    def test_network_status_timeout_and_bad_redirect(self):
        for response in (
            (403, [], b""),
            (302, ["https://release-assets.githubusercontent.com@invalid.example/github-production-release-asset-y"], b""),
            (302, ["http://release-assets.githubusercontent.com/github-production-release-asset-y"], b""),
        ):
            with self.subTest(response=response), patch.dict(G, release_repo=lambda: M["REPO_NAMES"][0], request=lambda *_: response):
                with self.assertRaisesRegex(ERROR, "GitHub"):
                    M["fetch"]("1.2-alpha", M["MANIFEST"], 256)
        with patch.dict(G, release_repo=lambda: M["REPO_NAMES"][0], request=lambda *_, **__: (403, [], b"")):
            with self.assertRaisesRegex(ERROR, "release list unavailable"):
                M["fetch_check"]("1.1-alpha")
        with patch.object(G["http"].client,
                          "HTTPSConnection") as connection:
            connection.return_value.request.side_effect = TimeoutError
            with self.assertRaisesRegex(ERROR, "HTTPS request failed"):
                M["request"]("api.github.com", M["RELEASES"], 256)
        self.assertFalse(self.bundle.exists())

    def test_asset_tag_version_must_equal_signed_version(self):
        assets = self.assets("1.3-alpha")
        with patch.dict(G, fetch=lambda _text, name, _limit: assets[name]):
            with self.assertRaisesRegex(ERROR, "Release and manifest versions differ"):
                M["stage"]("1.1-alpha", "1.2-alpha", self.home, self.lib)
        self.assertFalse(self.bundle.exists())


if __name__ == "__main__":
    unittest.main()
