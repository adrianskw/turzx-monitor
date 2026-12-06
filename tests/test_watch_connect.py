"""Run the real watch helper against an isolated, fake ADB device list."""

import os
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

WATCH_SCRIPT = Path(__file__).resolve().parent.parent / "pixel-watch/scripts/watch"
WATCH_NAME = "watch._adb-tls-connect._tcp"
WATCH_ENDPOINT = "192.0.2.10:12345"
PHONE_NAME = "phone._adb-tls-connect._tcp"
PHONE_ENDPOINT = "192.0.2.20:12345"


class WatchConnect(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        scripts = self.root / "scripts"
        scripts.mkdir()
        self.script = scripts / "watch"
        shutil.copyfile(WATCH_SCRIPT, self.script)
        adb = scripts / "adb"
        adb.write_text("""#!/bin/sh
case "$1 $2" in
    'mdns services') cat mdns ;;
    'devices ') printf 'List of devices attached\n'; cat devices ;;
    'connect '*) printf '%s\n' "$2" >> attempts; cp connected devices ;;
    *) exit 99 ;;
esac
""")
        adb.chmod(0o700)
        self.env = dict(os.environ, PATH=f"{scripts}:{os.environ['PATH']}")
        self.serial = self.root / ".watch-serial"
        self.devices = self.root / "devices"
        self.devices.write_text(f"{PHONE_NAME}\tdevice\n")
        (self.root / "mdns").write_text(
            f"phone _adb-tls-connect._tcp {PHONE_ENDPOINT}\n"
            f"watch _adb-tls-connect._tcp {WATCH_ENDPOINT}\n")
        (self.root / "connected").write_text(f"{WATCH_ENDPOINT}\tdevice\n")
        self.attempts = self.root / "attempts"

    def connect(self):
        return subprocess.run(["bash", str(self.script), "connect"], env=self.env,
                              capture_output=True, text=True, timeout=5)

    def test_no_saved_watch_leaves_ambiguous_devices_alone(self):
        result = self.connect()
        self.assertNotEqual(result.returncode, 0)
        self.assertFalse(self.attempts.exists())
        self.assertFalse(self.serial.exists())

    def test_saved_watch_wins_even_if_the_phone_advertises_first(self):
        self.serial.write_text(WATCH_NAME)
        result = self.connect()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.attempts.read_text().splitlines(), [WATCH_ENDPOINT])
        self.assertEqual(self.serial.read_text().strip(), WATCH_ENDPOINT)
        result = self.connect()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.attempts.read_text().splitlines(), [WATCH_ENDPOINT],
                         "an already connected endpoint needs no new connection")

    def test_an_offline_mdns_entry_is_reconnected(self):
        self.serial.write_text(WATCH_NAME)
        self.devices.write_text(f"{WATCH_NAME}\toffline\n")
        result = self.connect()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.attempts.read_text().splitlines(), [WATCH_ENDPOINT])
