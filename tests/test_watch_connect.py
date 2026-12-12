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

    def test_offline_saved_watch_blocks_falling_back_to_phone_and_failed_connect_preserves_serial(self):
        self.serial.write_text("offline-watch:5555\n")
        adb_cmds = self.root / "scripts/adb"
        adb_cmds.write_text("""#!/bin/sh
case "$1 $2" in
    'devices ') printf 'List of devices attached\n'; cat devices ;;
    'connect '*) printf '%s\n' "$2" >> attempts; exit 0 ;;
    'shell getprop'*) exit 0 ;;
    *) exit 0 ;;
esac
""")
        adb_cmds.chmod(0o700)
        res = subprocess.run(["bash", str(self.script), "info"], env=self.env,
                             capture_output=True, text=True, timeout=5)
        self.assertNotEqual(res.returncode, 0)
        self.assertIn("Saved watch", res.stderr)

        res2 = subprocess.run(["bash", str(self.script), "connect", "192.0.2.99:9999"],
                              env=self.env, capture_output=True, text=True, timeout=5)
        self.assertNotEqual(res2.returncode, 0)
        self.assertEqual(self.serial.read_text().strip(), "offline-watch:5555")

    def test_gradle_path_validate_memory_and_tile_commands(self):
        self.script.chmod(0o700)
        fake_mise = self.root / "scripts/mise"
        fake_mise.write_text("#!/bin/sh\nprintf '%s\\n' \"$*\" >> mise_calls\n")
        fake_mise.chmod(0o700)
        adb_cmds = self.root / "scripts/adb"
        adb_cmds.write_text("""#!/bin/sh
case "$*" in
    'devices') printf 'List of devices attached\nwatch-1\tdevice\n' ;;
    *) printf '%s\\n' "$*" >> adb_calls ;;
esac
""")
        adb_cmds.chmod(0o700)
        (self.root / ".watch-serial").write_text("watch-1\n")
        wf_dir = self.root / "watchfaces/still/src/main/res/raw"
        wf_dir.mkdir(parents=True)
        (wf_dir / "watchface.xml").write_text("<WatchFace/>")
        manifest_dir = self.root / "watchfaces/still/src/main"
        (manifest_dir / "AndroidManifest.xml").write_text(
            '<manifest><application><property android:name="com.google.wear.watchface.format.version" android:value="4"/></application></manifest>')
        apk_dir = self.root / "watchfaces/still/build/outputs/apk/release"
        apk_dir.mkdir(parents=True)
        (apk_dir / "still.apk").write_bytes(b"apk")
        app_dir = self.root / "apps/health/build/outputs/apk/debug"
        app_dir.mkdir(parents=True)
        (app_dir / "health.apk").write_bytes(b"apk")
        (self.root / "apps/health/build.gradle.kts").write_text('applicationId = "dev.turzx.health"')
        (self.root / "gradlew").write_text("#!/bin/sh\nexit 0\n")

        env = dict(self.env, PATH=f"{self.root / 'scripts'}:{os.environ['PATH']}")
        for args in (["validate", "watchfaces/still/"], ["memory", "watchfaces/still"],
                     ["tile", "apps/health", "HealthTileService"]):
            r = subprocess.run(["bash", str(self.script), *args], cwd=self.root,
                               env=env, capture_output=True, text=True, timeout=10)
            self.assertEqual(r.returncode, 0, f"{args}: {r.stderr}")
        mise_log = (self.root / "mise_calls").read_text()
        self.assertIn("wff-validator.jar 4", mise_log)
        self.assertIn(":watchfaces:still:assembleRelease", mise_log)
        self.assertIn(":apps:health:assembleDebug", mise_log)
        adb_log = (self.root / "adb_calls").read_text()
        self.assertIn("dev.turzx.health/dev.turzx.health.HealthTileService", adb_log)

        # Calling `watch tile` via relative path from parent dir still finds scripts/watch.
        r_rel = subprocess.run(["bash", f"{self.root.name}/scripts/watch", "tile", "apps/health", "HealthTileService"],
                               cwd=self.root.parent, env=env, capture_output=True, text=True, timeout=10)
        self.assertEqual(r_rel.returncode, 0, r_rel.stderr)

        # Missing WFF version exits cleanly with an error instead of crashing silently.
        (manifest_dir / "AndroidManifest.xml").write_text("<manifest/>")
        r_bad_mem = subprocess.run(["bash", str(self.script), "memory", "watchfaces/still"],
                                   cwd=self.root, env=env, capture_output=True, text=True, timeout=10)
        self.assertNotEqual(r_bad_mem.returncode, 0)
        self.assertIn("can't read the WFF version", r_bad_mem.stderr)

    def test_mdns_identity_persists_across_ip_endpoint_and_trailing_dots(self):
        self.serial.write_text(WATCH_NAME + ".")
        result = self.connect()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual((self.root / ".watch-mdns").read_text().strip(), WATCH_NAME)
        self.assertEqual(self.serial.read_text().strip(), WATCH_ENDPOINT)
        # Next connect on a new port finds the watch via .watch-mdns even though .watch-serial is an IP.
        new_endpoint = "192.0.2.10:23456"
        self.devices.write_text(f"{PHONE_NAME}\tdevice\n")
        (self.root / "mdns").write_text(
            f"phone. _adb-tls-connect._tcp {PHONE_ENDPOINT}\n"
            f"watch. _adb-tls-connect._tcp {new_endpoint}\n")
        (self.root / "connected").write_text(f"{new_endpoint}\tdevice\n")
        result2 = self.connect()
        self.assertEqual(result2.returncode, 0, result2.stderr)
        self.assertEqual(self.serial.read_text().strip(), new_endpoint)
