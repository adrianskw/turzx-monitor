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

    def test_a_partial_callback_cannot_erase_an_active_five_hour_window(self):
        active = {"used_percentage": 42, "resets_at": NOW + 300}
        weekly = {"used_percentage": 40, "resets_at": NOW + 3600}
        self.run_with({"rate_limits": {"five_hour": active, "seven_day": weekly}})

        partial = {"seven_day": dict(weekly, used_percentage=41)}
        saved = self.run_with({"rate_limits": partial}, NOW + 1)
        self.assertEqual(saved["five_hour"], active)
        self.assertEqual(saved["seven_day"], partial["seven_day"])

        partial["five_hour"] = None
        self.assertEqual(self.run_with({"rate_limits": partial}, NOW + 2)["five_hour"], active)
        partial["five_hour"] = {"used_percentage": 90, "resets_at": NOW - 1}
        self.assertEqual(self.run_with({"rate_limits": partial}, NOW + 3)["five_hour"], active)
        partial["five_hour"] = None
        self.assertIsNone(self.run_with({"rate_limits": partial}, NOW + 300)["five_hour"])

    def test_a_fresh_zero_usage_reading_replaces_the_previous_window(self):
        active = {"used_percentage": 42, "resets_at": NOW + 300}
        self.run_with({"rate_limits": {"five_hour": active}})
        started = {"used_percentage": 0, "resets_at": NOW + 18001}
        saved = self.run_with({"rate_limits": {"five_hour": started}}, NOW + 1)
        self.assertEqual(saved["five_hour"], started)

    def test_partial_callback_preserves_expired_weekly_anchor_until_replaced(self):
        weekly = {"used_percentage": 98, "resets_at": NOW}
        self.run_with({"rate_limits": {"seven_day": weekly}}, NOW - 1)
        update = {"five_hour": {"used_percentage": 2, "resets_at": NOW + 300}}
        for missing in [None, dict(weekly, resets_at=NOW - 100)]:
            update["seven_day"] = missing
            saved = self.run_with({"rate_limits": update}, NOW + 1)
            self.assertEqual(saved["seven_day"], weekly)
        update["seven_day"] = {"used_percentage": 1, "resets_at": NOW + 604800}
        self.assertEqual(self.run_with({"rate_limits": update}, NOW + 2)["seven_day"], update["seven_day"])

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
        self.assertEqual(list(self.path.parent.glob("*.tmp")), [])

    def test_helpers_reject_bools_non_finite_and_empty_xdg_cache(self):
        self.assertIsNone(claude_statusline.finite_number(True))
        self.assertIsNone(claude_statusline.finite_number(float("nan")))
        self.assertIsNone(claude_statusline.finite_number(10 ** 400))
        self.assertIsNotNone(claude_statusline.epoch("2030-01-01T00:00:00Z"))
        self.assertIsNone(claude_statusline.epoch("not-a-date"))
        self.assertIsNone(claude_statusline.window({"five_hour": "bad"}, "five_hour"))

    def test_empty_xdg_cache_falls_back_to_home_and_bad_stdin_exits_silently(self):
        with tempfile.TemporaryDirectory() as tmp, \
                mock.patch.dict(os.environ, {"HOME": tmp, "XDG_CACHE_HOME": ""}), \
                mock.patch.object(sys, "stdin", io.StringIO("{not json")), \
                mock.patch("sys.stdout", new_callable=io.StringIO) as out:
            claude_statusline.main()
        self.assertEqual(out.getvalue(), "")
        self.assertFalse((Path(tmp) / ".cache/turzx/claude-limits.json").exists())


if __name__ == "__main__":
    unittest.main()
