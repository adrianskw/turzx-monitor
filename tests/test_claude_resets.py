"""Tests for scripts/claude_resets.py: /usr/bin/python3 -m unittest tests/test_claude_resets.py"""
import hashlib
import subprocess
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "scripts"))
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


if __name__ == "__main__":
    unittest.main()
