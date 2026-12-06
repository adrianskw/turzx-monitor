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
