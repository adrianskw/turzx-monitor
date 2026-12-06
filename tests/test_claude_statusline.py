"""Tests for scripts/claude_statusline.py: /usr/bin/python3 -m unittest tests/test_claude_statusline.py"""
import io
import json
import os
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "scripts"))
import claude_statusline  # noqa: E402

NOW = 2_000_000_000.0


class StatusLine(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.cache = Path(tmp.name)
        self.path = self.cache / "turzx" / "claude-limits.json"

    def run_with(self, session, now=NOW):
        stdin = io.StringIO(session if isinstance(session, str) else json.dumps(session))
        with mock.patch.dict(os.environ, {"XDG_CACHE_HOME": str(self.cache)}), \
                mock.patch.object(sys, "stdin", stdin), \
                mock.patch.object(claude_statusline.time, "time", return_value=now), \
                mock.patch("sys.stdout", new_callable=io.StringIO) as out:
            claude_statusline.main()
        self.assertEqual(out.getvalue(), "", "the status line stays empty")
        return json.loads(self.path.read_text()) if self.path.exists() else None

    def test_both_kinds_of_reset_time_are_saved_as_epoch_seconds(self):
        saved = self.run_with({"rate_limits": {
            "five_hour": {"used_percentage": 12.5, "resets_at": "2033-05-18T03:33:20Z"},
            "seven_day": {"used_percentage": 40, "resets_at": NOW + 3600},
        }})
        self.assertEqual(saved["five_hour"], {"used_percentage": 12.5, "resets_at": NOW})
        self.assertEqual(saved["seven_day"], {"used_percentage": 40.0, "resets_at": NOW + 3600})
        self.assertEqual(saved["observed_at"], NOW)

    def test_a_window_not_started_is_saved_as_null(self):
        # Claude Code sends null until the first message after a reset; the pane reads that
        # as "not started", not as unavailable.
        saved = self.run_with({"rate_limits": {
            "five_hour": None, "seven_day": {"used_percentage": 3, "resets_at": NOW + 60}}})
        self.assertIsNone(saved["five_hour"])

    def test_nothing_to_save_leaves_the_last_reading(self):
        before = self.run_with({"rate_limits": {
            "five_hour": {"used_percentage": 1, "resets_at": NOW + 60},
        }})
        for session in ["not json", {"model": {}}, {"rate_limits": None},
                        {"rate_limits": {"five_hour": None, "seven_day": None}},
                        {"rate_limits": {"five_hour": {"used_percentage": float("nan"),
                                                       "resets_at": NOW}}},
                        {"rate_limits": {"five_hour": {"used_percentage": 10 ** 400,
                                                       "resets_at": NOW}}}]:
            self.assertEqual(self.run_with(session, NOW + 1), before, session)

    def test_an_unchanged_reading_is_rewritten_once_a_minute(self):
        session = {"rate_limits": {"five_hour": {"used_percentage": 1, "resets_at": NOW + 60}}}
        self.run_with(session)
        self.assertEqual(self.run_with(session, NOW + 59)["observed_at"], NOW)
        self.assertEqual(self.run_with(session, NOW + 60)["observed_at"], NOW + 60)
        session["rate_limits"]["five_hour"]["used_percentage"] = 2
        self.assertEqual(self.run_with(session, NOW + 61)["observed_at"], NOW + 61, "a change")
        self.assertEqual(self.run_with(session, NOW - 1)["observed_at"], NOW - 1, "clock set back")

    def test_a_damaged_saved_file_is_replaced(self):
        session = {"rate_limits": {"five_hour": {"used_percentage": 1, "resets_at": NOW + 60}}}
        before = self.run_with(session)
        for damaged in ["{trunc", "[]", json.dumps(dict(before, observed_at="soon")),
                        json.dumps(dict(before, observed_at=float("inf")))]:
            self.path.write_text(damaged)
            self.assertEqual(self.run_with(session, NOW + 1)["observed_at"], NOW + 1, damaged)

    def test_failed_atomic_replace_preserves_the_last_reading_and_removes_the_temp_file(self):
        session = {"rate_limits": {"five_hour": {"used_percentage": 1, "resets_at": NOW + 60}}}
        before = self.run_with(session)
        with mock.patch.object(claude_statusline.os, "replace", side_effect=OSError):
            self.assertEqual(self.run_with(session, NOW + 60), before)
        self.assertEqual(list(self.path.parent.iterdir()), [self.path])


if __name__ == "__main__":
    unittest.main()
