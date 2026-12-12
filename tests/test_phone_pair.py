"""Tests for scripts/phone_pair.py: /usr/bin/python3 -m unittest tests/test_phone_pair.py"""

import io
import json
import os
import stat
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "scripts"))
import phone_pair  # noqa: E402


class PhonePairTests(unittest.TestCase):
    def test_mints_pairing_material_with_private_permissions_and_idempotence(self):
        with tempfile.TemporaryDirectory() as tmp:
            pair_dir = Path(tmp) / "pair"
            stdout = io.StringIO()
            with mock.patch.object(sys, "argv", ["phone_pair.py", "100.64.1.2", "--port", "8640", "--directory", str(pair_dir)]), \
                    mock.patch("sys.stdout", stdout):
                phone_pair.main()

            self.assertEqual(stat.S_IMODE(pair_dir.stat().st_mode), 0o700)
            for name in ("certificate.der", "private.der", "token", "listen"):
                mode = stat.S_IMODE((pair_dir / name).stat().st_mode)
                self.assertEqual(mode & 0o077, 0, f"{name} must not have group/other permissions")

            first = stdout.getvalue().strip().splitlines()[-1]
            self.assertTrue(first.startswith("https://100.64.1.2:8640#"))
            token, cert_b64 = first.split("#", 1)[1].split(".", 1)
            self.assertEqual(len(token), 64)
            self.assertGreater(len(cert_b64), 40)

            stdout2 = io.StringIO()
            with mock.patch.object(sys, "argv", ["phone_pair.py", "100.64.1.2", "--port", "8640", "--directory", str(pair_dir)]), \
                    mock.patch("sys.stdout", stdout2):
                phone_pair.main()
            second = stdout2.getvalue().strip().splitlines()[-1]
            self.assertEqual(second, first)

            stdout3 = io.StringIO()
            with mock.patch.object(sys, "argv", ["phone_pair.py", "100.64.1.9", "--port", "9443", "--directory", str(pair_dir)]), \
                    mock.patch("sys.stdout", stdout3):
                phone_pair.main()
            third = stdout3.getvalue().strip().splitlines()[-1]
            self.assertTrue(third.startswith("https://100.64.1.9:9443#"))
            self.assertNotEqual(third.split("#", 1)[1], first.split("#", 1)[1])

            # Deleting token regenerates pairing files even if listen matches.
            (pair_dir / "token").unlink()
            os.chmod(pair_dir / "listen", 0o644)
            stdout4 = io.StringIO()
            with mock.patch.object(sys, "argv", ["phone_pair.py", "100.64.1.9", "--port", "9443", "--directory", str(pair_dir)]), \
                    mock.patch("sys.stdout", stdout4):
                phone_pair.main()
            self.assertEqual(stat.S_IMODE((pair_dir / "token").stat().st_mode) & 0o077, 0)
            self.assertEqual(stat.S_IMODE((pair_dir / "listen").stat().st_mode) & 0o077, 0)
            fourth = stdout4.getvalue().strip().splitlines()[-1]
            self.assertNotEqual(fourth.split("#", 1)[1], third.split("#", 1)[1])

    def test_rejects_bad_addresses_and_ports(self):
        with tempfile.TemporaryDirectory() as tmp:
            for args in (
                ["not-an-ip"],
                ["0.0.0.0"],
                ["224.0.0.1"],
                ["100.64.1.2", "--port", "0"],
                ["100.64.1.2", "--port", "70000"],
            ):
                with mock.patch.object(sys, "argv", ["phone_pair.py", *args, "--directory", tmp]), \
                        mock.patch("sys.stderr", new_callable=io.StringIO):
                    with self.assertRaises(SystemExit) as ctx:
                        phone_pair.main()
                    self.assertNotEqual(ctx.exception.code, 0)


if __name__ == "__main__":
    unittest.main()
