"""Exercise preview emulator ownership and its idle timer with fake ADB."""

import os
import sys
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import call, patch

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "scripts"))
import tile_preview  # noqa: E402


class PreviewEmulator(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        root = Path(tmp.name)
        self.last_run = root / ".last-run"
        self.last_run.write_text("2")
        os.utime(self.last_run, (1000, 1000))
        with_paths = patch.multiple(tile_preview, LAST_RUN=self.last_run,
                                    WATCHER_LOCK=root / ".idle-watcher.lock")
        with_paths.start()
        self.addCleanup(with_paths.stop)
        devices = patch.object(tile_preview, "run", return_value=SimpleNamespace(
            stdout="List of devices attached\nemulator-5554\tdevice\n"))
        self.run_adb = devices.start()
        self.addCleanup(devices.stop)

    def test_idle_watcher_uses_the_latest_duration_and_kills_at_the_boundary(self):
        avd = SimpleNamespace(returncode=0, stdout="turzx-preview\nOK\n")
        with patch.object(tile_preview, "adb", return_value=avd) as adb, \
                patch.object(tile_preview.time, "time", side_effect=[1119, 1120]), \
                patch.object(tile_preview.time, "sleep") as sleep:
            tile_preview.watch_idle(10)
        sleep.assert_called_once_with(60)
        self.assertEqual(adb.call_args_list, [
            call("emu", "avd", "name", check=False),
            call("emu", "avd", "name", check=False),
            call("emu", "kill", check=False),
        ])

    def test_a_foreign_emulator_is_not_reused_or_stopped(self):
        avd = SimpleNamespace(returncode=0, stdout="pw5\nOK\n")
        with patch.object(tile_preview, "adb", return_value=avd) as adb, \
                patch.object(tile_preview.subprocess, "Popen") as launch:
            tile_preview.watch_idle(10)
            with self.assertRaisesRegex(SystemExit, "different AVD"):
                tile_preview.ensure_emulator()
        self.assertEqual(adb.call_args_list, [call("emu", "avd", "name", check=False)] * 2)
        launch.assert_not_called()

    def test_emulator_online_requires_exact_serial_and_install_checks_pm_path(self):
        with patch.object(tile_preview, "run", return_value=SimpleNamespace(
                stdout="List of devices attached\nemulator-55540\tdevice\nemulator-5554\toffline\n")):
            self.assertFalse(tile_preview.emulator_online())
        with patch.object(tile_preview, "run", return_value=SimpleNamespace(
                stdout="List of devices attached\nemulator-5554\tdevice\n")):
            self.assertTrue(tile_preview.emulator_online())

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            apk = root / "wear.apk"
            apk.write_bytes(b"apk-bytes")
            out_dir = root / "out"
            out_dir.mkdir()
            with patch.object(tile_preview, "OUT", out_dir), \
                    patch.object(tile_preview, "adb", side_effect=[
                        SimpleNamespace(stdout=""),
                        SimpleNamespace(stdout="Success\n"),
                        SimpleNamespace(stdout="package:/data/app/wear.apk\n"),
                    ]) as adb:
                tile_preview.install(apk)
                tile_preview.install(apk)
            self.assertEqual(adb.call_args_list[1], call("install", "-r", str(apk)))
            self.assertEqual(len(adb.call_args_list), 3)

    def test_stop_without_scenarios_skips_gradle_and_rendering(self):
        avd = SimpleNamespace(returncode=0, stdout="turzx-preview\nOK\n")
        with patch.object(sys, "argv", ["tile_preview.py", "--stop"]), \
                patch.object(tile_preview, "mise") as mise, \
                patch.object(tile_preview, "adb", return_value=avd) as adb:
            tile_preview.main()
        mise.assert_not_called()
        self.assertIn(call("emu", "kill", check=False), adb.call_args_list)

    def test_unknown_scenarios_fail_before_build_and_clearance_violations_exit_nonzero(self):
        with patch.object(sys, "argv", ["tile_preview.py", "no-such-scenario"]), \
                patch.object(tile_preview, "mise") as mise, \
                patch.object(tile_preview, "ensure_emulator") as emu:
            with self.assertRaisesRegex(SystemExit, "unknown scenario"):
                tile_preview.main()
        mise.assert_not_called()
        emu.assert_not_called()

        with tempfile.TemporaryDirectory() as tmp:
            png = Path(tmp) / "tile-typical.png"
            png.write_bytes(b"png")
            avd = SimpleNamespace(returncode=0, stdout="turzx-preview\nOK\n")
            with patch.object(tile_preview, "ROOT", Path(tmp)), \
                    patch.object(tile_preview, "OUT", Path(tmp)), \
                    patch.object(tile_preview, "LAST_RUN", Path(tmp) / ".last-run"), \
                    patch.object(tile_preview, "mise"), \
                    patch.object(tile_preview, "ensure_emulator"), \
                    patch.object(tile_preview, "install"), \
                    patch.object(tile_preview, "render", return_value=png), \
                    patch.object(tile_preview, "analyze", return_value=(120.0, (10, 10), 4, 30.0, 60.0)), \
                    patch.object(tile_preview, "adb", return_value=avd), \
                    patch.object(sys, "argv", ["tile_preview.py", "--no-build", "--idle", "0", "typical"]), \
                    patch("builtins.print"):
                with self.assertRaises(SystemExit) as ctx:
                    tile_preview.main()
                self.assertEqual(ctx.exception.code, 1)
