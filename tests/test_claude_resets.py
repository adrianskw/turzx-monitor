"""Tests for scripts/claude_resets.py: /usr/bin/python3 -m unittest tests/test_claude_resets.py"""
import hashlib
import io
import sqlite3
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "scripts"))
import claude_resets  # noqa: E402
from claude_resets import claude_grants, decrypt  # noqa: E402

NOW = 2_000_000_000


class Grants(unittest.TestCase):
    def test_only_usable_grants_count(self):
        data = {"cedar_ember": {"eligible": True, "grants": [
            {"resets_left": 1, "ends_at": "2033-05-20T00:00:00Z"},
            {"resets_left": 2, "ends_at": None, "paused": True},
            {"resets_left": 1, "ends_at": NOW - 1},
            {"resets_left": 1, "starts_at": NOW + 60, "ends_at": None},
            {"resets_left": 0, "ends_at": None},
        ]}}
        grants = claude_grants(data, NOW)
        self.assertEqual([g["count"] for g in grants], [1])
        self.assertGreater(grants[0]["expires_at"], NOW)

    def test_ineligible_means_none_and_missing_means_error(self):
        self.assertEqual(claude_grants({"cedar_ember": {"eligible": False, "grants": None}}, NOW), [])
        self.assertEqual(claude_grants({"cedar_ember": {"grants": None}}, NOW), [])
        with self.assertRaises(ValueError):
            claude_grants({}, NOW)
        with self.assertRaises(ValueError):
            claude_grants({"cedar_ember": {"grants": [{"resets_left": -1}]}}, NOW)


class Cookies(unittest.TestCase):
    def encrypt(self, key, plain):
        out = subprocess.run(["openssl", "enc", "-aes-128-cbc", "-K", key.hex(), "-iv", "20" * 16],
                             input=plain, capture_output=True, check=True)
        return out.stdout

    def test_v11_cookie_with_and_without_the_host_hash(self):
        key = hashlib.pbkdf2_hmac("sha1", b"secret", b"saltysalt", 1, 16)
        keys = {b"v11": key}
        host = ".claude.ai"
        old = b"v11" + self.encrypt(key, b"value-1")
        new = b"v11" + self.encrypt(key, hashlib.sha256(host.encode()).digest() + b"value-2")
        self.assertEqual(decrypt(old, keys, host, 20), "value-1")
        self.assertEqual(decrypt(new, keys, host, 24), "value-2")
        self.assertIsNone(decrypt(new, keys, "other.ai", 24))
        self.assertIsNone(decrypt(b"v10" + b"x" * 16, keys, host, 24))

    def test_the_key_never_reaches_a_subprocess(self):
        # Regression: the key went to `openssl -K <hex>`, readable by anyone via `ps`.
        key = hashlib.pbkdf2_hmac("sha1", b"secret", b"saltysalt", 1, 16)
        blobs = {n: b"v11" + self.encrypt(key, bytes(range(n))) for n in (0, 1, 15, 16, 17, 47)}
        with mock.patch.object(subprocess, "run", side_effect=AssertionError("subprocess")), \
                mock.patch.object(subprocess, "Popen", side_effect=AssertionError("subprocess")):
            for n, blob in blobs.items():
                self.assertEqual(decrypt(blob, {b"v11": key}, ".claude.ai", 20),
                                 bytes(range(n)).decode(), n)

    def test_aes_matches_the_standard_and_rejects_bad_input(self):
        from claude_resets import _decrypt_block, _round_keys, aes128_cbc_decrypt
        key = bytes(range(16))  # FIPS-197 appendix C.1
        cipher = bytes.fromhex("69c4e0d86a7b0430d8cdb78070b4c55a")
        self.assertEqual(_decrypt_block(cipher, _round_keys(key)).hex(),
                         "00112233445566778899aabbccddeeff")
        good = self.encrypt(key, b"cookie")
        self.assertEqual(aes128_cbc_decrypt(key, b" " * 16, good), b"cookie")
        self.assertIsNone(aes128_cbc_decrypt(key, b" " * 16, good[:-1]))  # not whole blocks
        self.assertIsNone(aes128_cbc_decrypt(bytes(16), b" " * 16, good))  # wrong key: bad padding
        self.assertIsNone(aes128_cbc_decrypt(key, b" " * 16, b""))


class Hardening(unittest.TestCase):
    def test_curl_header_escaping_and_crlf_rejection(self):
        captured = {}

        def fake_run(cmd, **kw):
            captured["cmd"] = cmd
            captured["stdin"] = kw["stdin"].decode()
            return mock.Mock(returncode=0, stdout=b'{"cedar_ember":{}}\n200')

        with mock.patch.object(claude_resets, "run", side_effect=fake_run), \
                mock.patch.object(claude_resets, "browser_version", return_value="140"):
            res = claude_resets.get(
                "https://claude.ai/api/x",
                {"sessionKey": 'a"b\\c', "lastActiveOrg": "org-1"},
                "Chrome",
            )
        self.assertEqual(res, {"cedar_ember": {}})
        self.assertIn('header = "Cookie: sessionKey=a\\"b\\\\c; lastActiveOrg=org-1"', captured["stdin"])
        with self.assertRaises(ValueError):
            claude_resets.get("https://claude.ai/api/x", {"sessionKey": "ok\nheader = evil"}, "Chrome")

    def test_corrupt_cookie_db_is_skipped_and_bad_org_rejected(self):
        with tempfile.TemporaryDirectory() as tmp:
            cfg = Path(tmp)
            profile = cfg / "google-chrome" / "Default"
            profile.mkdir(parents=True)
            db_file = profile / "Cookies"
            db_file.write_bytes(b"not sqlite")
            with mock.patch.dict("os.environ", {"XDG_CONFIG_HOME": str(cfg)}):
                with self.assertRaises(claude_resets.Unavailable):
                    claude_resets.browser_cookies()

        for bad_org in ("", "../etc", "org\u0661"):
            with mock.patch.object(claude_resets, "browser_cookies",
                                   return_value=({"sessionKey": "x", "lastActiveOrg": bad_org}, "Chrome")):
                with self.assertRaises(ValueError):
                    claude_resets.fetch()

    def test_wal_cookies_are_copied_when_main_db_header_alone_is_incomplete(self):
        with tempfile.TemporaryDirectory() as tmp:
            cfg = Path(tmp)
            profile = cfg / "google-chrome" / "Default"
            profile.mkdir(parents=True)
            db_path = profile / "Cookies"
            conn = sqlite3.connect(db_path)
            conn.execute("PRAGMA journal_mode=WAL")
            conn.execute("create table meta(key text, value text)")
            conn.execute("create table cookies(host_key text, name text, value text, encrypted_value blob)")
            conn.commit()
            conn.execute("insert into meta values('version', '20')")
            conn.execute("insert into cookies values('.claude.ai', 'sessionKey', 'sk-test', x'')")
            conn.execute("insert into cookies values('.claude.ai', 'lastActiveOrg', 'org-1', x'')")
            conn.commit()  # data lives in Cookies-wal until checkpoint
            try:
                with mock.patch.dict("os.environ", {"XDG_CONFIG_HOME": str(cfg)}), \
                        mock.patch.object(claude_resets, "keyring_password", return_value=None):
                    jar, product = claude_resets.browser_cookies()
                self.assertEqual(jar, {"sessionKey": "sk-test", "lastActiveOrg": "org-1"})
                self.assertEqual(product, "Chrome")
            finally:
                conn.close()


if __name__ == "__main__":
    unittest.main()
