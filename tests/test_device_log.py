"""Merged desktop, phone and watch logs from local fixtures."""

import contextlib
import io
import os
import sys
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "scripts"))
import device_log  # noqa: E402


class DeviceLog(unittest.TestCase):
    def test_cli_merges_both_log_generations_filters_by_age_and_saves_in_order(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            state = root / "turzx"
            state.mkdir()
            (state / "events.1.log").write_text(
                "900000\tdesktop\tserve\tstatus=200\n"
                "960000\tdesktop\tbump\tepoch=current\trev=1\n")
            (state / "events.log").write_text("980000\tdesktop\tserve\tstatus=200\n")
            phone = [
                b"950000\tphone\tfetch.ok\tms=21\n",
                b"970000\tphone\tfetch.fail\terror=code=503\ntruncated\n",
            ]
            output = root / "events.tsv"
            with patch.dict(os.environ, {"XDG_STATE_HOME": tmp, "PHONE_SERIAL": "phone",
                                         "WATCH_SERIAL": "watch"}), \
                    patch.object(sys, "argv", ["device_log.py", "--since", "1m",
                                               "--summary-only", "--save", str(output)]), \
                    patch.object(device_log.time, "time", return_value=1000), \
                    patch.object(device_log, "adb", side_effect=[
                        *phone, b"cat: missing rotated log\n",
                        b"965000\twatch\tsnapshot\tstate=connected\n",
                    ]), contextlib.redirect_stdout(io.StringIO()) as stdout:
                device_log.main()
            self.assertEqual(output.read_text().splitlines(), [
                "950000\tphone\tfetch.ok\tms=21",
                "960000\tdesktop\tbump\tepoch=current\trev=1",
                "965000\twatch\tsnapshot\tstate=connected",
                "970000\tphone\tfetch.fail\terror=code=503",
                "980000\tdesktop\tserve\tstatus=200",
            ])
            self.assertIn("5 events since", stdout.getvalue())

    def test_revision_latency_pairs_one_successful_receipt_per_epoch_and_revision(self):
        events = device_log.parse([
            "1000\tdesktop\tbump\tepoch=old\trev=1",
            "2000\tdesktop\tbump\tepoch=new\trev=1",
            "2100\twatch\tsnapshot\tepoch=new\trev=1\tstate=connected\tfailed=true",
            "2150\twatch\tsnapshot\tepoch=other\trev=1\tstate=connected",
            "2200\twatch\tsnapshot\tepoch=new\trev=1\tstate=connected",
            "2300\twatch\tsnapshot\tepoch=new\trev=1\tstate=connected",
            "2400\twatch\tsnapshot\tepoch=old\trev=1\tstate=connected",
        ])
        line = next(line for line in device_log.summary(events) if "desktop rev ->" in line)
        self.assertIn("median 0.8s, p95 1.4s, max 1.4s (n=2)", line)

    def test_empty_xdg_state_and_missing_fetch_age_sentinel_handling(self):
        with tempfile.TemporaryDirectory() as tmp:
            state = Path(tmp) / ".local/state/turzx"
            state.mkdir(parents=True)
            (state / "events.log").write_text("1000\tdesktop\tserve\tstatus=200\n")
            with patch.dict("os.environ", {"HOME": tmp, "XDG_STATE_HOME": ""}):
                self.assertEqual(len(device_log.desktop_lines()), 1)

        events = device_log.parse([
            "1000\tphone\tfetch.ok\tms=12\tsource=direct",
            "1100\twatch\tsnapshot\tstate=connected\tfetch_age_ms=-1",
            "1200\twatch\tsnapshot\tstate=connected\tfetch_age_ms=-300",
            "1300\twatch\tsnapshot\tstate=connected\tfetch_age_ms=100",
        ])
        out = "\n".join(device_log.summary(events))
        self.assertIn("'direct': 1", out)
        self.assertIn("median -0.1s, p95 0.1s, max 0.1s (n=2)", out)

    def test_empty_getprop_device_is_not_misclassified_as_phone(self):
        listing = "List of devices attached\ndead-dev device\nphone-1 device\nwatch-1 device\n"
        with patch.dict(os.environ, {}, clear=True), \
                patch.object(device_log.subprocess, "run",
                             return_value=SimpleNamespace(stdout=listing)), \
                patch.object(device_log, "adb", side_effect=[
                    b"", b"default\n", b"nosdcard,watch\n",
                ]):
            self.assertEqual(device_log.serials(), ("phone-1", "watch-1"))
