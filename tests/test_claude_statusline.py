"""Tests for scripts/claude_statusline.py: /usr/bin/python3 -m unittest tests/test_claude_statusline.py"""
import io
import json
import os
import sys
import tempfile
import unittest
from datetime import datetime, timezone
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

    def transcript(self, name, *replies, subagent=None):
        """A Claude Code transcript whose assistant replies came at the given epoch times."""
        path = self.cache / "projects" / f"{name}.jsonl"
        if subagent:
            path = path.with_suffix("") / "subagents" / f"{subagent}.jsonl"
        path.parent.mkdir(parents=True, exist_ok=True)
        with path.open("a") as f:
            for at in replies:
                when = datetime.fromtimestamp(at, timezone.utc).isoformat(timespec="milliseconds")
                f.write(json.dumps({"type": "user", "timestamp": when.replace("+00:00", "Z"),
                                    "message": {"role": "user", "content": "go"}}) + "\n")
                f.write(json.dumps({"type": "assistant", "timestamp": when.replace("+00:00", "Z"),
                                    "message": {"model": "claude-opus-5-5", "role": "assistant",
                                                "content": [{"type": "text", "text": "ok"}]}}) + "\n")
        if replies:
            os.utime(path, (max(replies), max(replies)))  # written when the last reply came
        return str(self.cache / "projects" / f"{name}.jsonl")

    def test_a_session_idle_since_before_the_saved_reading_cannot_replace_it(self):
        # 2026-12-10: a session idle overnight redrew its status line with what it last heard
        # (5h 0%, 7d 15%) and the pane showed that for a minute over the busy session's 26%/20%.
        busy = self.transcript("busy", NOW - 30)
        idle = self.transcript("idle", NOW - 16 * 3600)
        fresh = {"five_hour": {"used_percentage": 26, "resets_at": NOW + 3 * 3600},
                 "seven_day": {"used_percentage": 20, "resets_at": NOW + 4 * 86400}}
        stale = {"five_hour": {"used_percentage": 0, "resets_at": NOW + 3 * 3600},
                 "seven_day": {"used_percentage": 15, "resets_at": NOW + 4 * 86400}}
        self.run_with({"rate_limits": fresh, "transcript_path": busy})
        saved = self.run_with({"rate_limits": stale, "transcript_path": idle}, NOW + 1)
        self.assertEqual({k: saved[k] for k in fresh}, fresh)
        self.assertEqual(saved["as_of"], {"five_hour": NOW - 30, "seven_day": NOW - 30})

        # Once the idle session hears from Claude again, its reading is the newest one.
        self.transcript("idle", NOW + 5)
        newer = {"five_hour": dict(fresh["five_hour"], used_percentage=27),
                 "seven_day": dict(fresh["seven_day"], used_percentage=21)}
        saved = self.run_with({"rate_limits": newer, "transcript_path": idle}, NOW + 6)
        self.assertEqual({k: saved[k] for k in newer}, newer)

    def test_a_newer_lower_reading_wins_after_a_server_side_reset(self):
        before = self.transcript("before", NOW - 60)
        after = self.transcript("after", NOW - 5)
        high = {"five_hour": {"used_percentage": 80, "resets_at": NOW + 3600}}
        low = {"five_hour": {"used_percentage": 3, "resets_at": NOW + 5 * 3600}}
        self.run_with({"rate_limits": high, "transcript_path": before})
        self.assertEqual(self.run_with({"rate_limits": low, "transcript_path": after},
                                       NOW + 1)["five_hour"], low["five_hour"])
        # ...and the session that last heard of 80% can't bring it back.
        self.assertEqual(self.run_with({"rate_limits": high, "transcript_path": before},
                                       NOW + 2)["five_hour"], low["five_hour"])

    def test_a_new_reply_with_unchanged_usage_still_advances_the_window_stamp(self):
        busy = self.transcript("busy", NOW - 10)
        delayed = self.transcript("delayed", NOW + 5)
        limits = {"five_hour": {"used_percentage": 26, "resets_at": NOW + 3600}}
        self.run_with({"rate_limits": limits, "transcript_path": busy})
        self.transcript("busy", NOW + 10)
        self.run_with({"rate_limits": limits, "transcript_path": busy}, NOW + 11)

        stale = {"five_hour": dict(limits["five_hour"], used_percentage=0)}
        saved = self.run_with({"rate_limits": stale, "transcript_path": delayed}, NOW + 12)
        self.assertEqual(saved["five_hour"], limits["five_hour"])
        self.assertEqual(saved["as_of"]["five_hour"], NOW + 10)

    def test_a_session_without_a_dated_reply_counts_as_current(self):
        older = self.transcript("older", NOW - 60)
        first = {"five_hour": {"used_percentage": 10, "resets_at": NOW + 3600}}
        second = {"five_hour": {"used_percentage": 11, "resets_at": NOW + 3600}}
        self.run_with({"rate_limits": first, "transcript_path": older})
        for missing in [None, "", str(self.cache / "nowhere.jsonl"), 7]:
            second["five_hour"]["used_percentage"] += 1
            saved = self.run_with({"rate_limits": second, "transcript_path": missing}, NOW + 1)
            self.assertEqual(saved["five_hour"], second["five_hour"], missing)

    def test_a_clock_set_back_does_not_freeze_the_reading(self):
        first = {"five_hour": {"used_percentage": 10, "resets_at": NOW + 3600}}
        self.run_with({"rate_limits": first}, NOW + 600)
        later = {"five_hour": {"used_percentage": 12, "resets_at": NOW + 3600}}
        self.assertEqual(self.run_with({"rate_limits": later}, NOW)["five_hour"], later["five_hour"])

    def test_a_cache_written_before_readings_were_dated_uses_its_observed_time(self):
        self.path.parent.mkdir(parents=True, exist_ok=True)
        old = {"used_percentage": 30, "resets_at": NOW + 3600}
        self.path.write_text(json.dumps({"five_hour": old, "observed_at": NOW - 100}))
        stale = self.transcript("stale", NOW - 200)
        reading = {"five_hour": {"used_percentage": 5, "resets_at": NOW + 3600}}
        saved = self.run_with({"rate_limits": reading, "transcript_path": stale})
        self.assertEqual(saved["five_hour"], old)
        self.assertEqual(saved["as_of"]["five_hour"], NOW - 100)

    def test_last_reply_is_the_newest_real_reply_of_the_session_or_its_subagents(self):
        main = self.transcript("main", NOW - 500, NOW - 400)
        last_reply_at = claude_statusline.last_reply_at
        self.assertEqual(last_reply_at(main), NOW - 400)

        # A synthetic reply (an error or "no response requested") isn't a reply from Claude,
        # and a line still being written is skipped.
        with open(main, "a") as f:
            f.write(json.dumps({"type": "assistant", "timestamp": "2033-05-18T03:33:10Z",
                                "message": {"model": "<synthetic>"}}) + "\n")
            f.write('["assistant"]\n')
            f.write('{"type":"assistant","timestamp":"2033-05-18T03:33:1')
        self.assertEqual(last_reply_at(main), NOW - 400)

        self.transcript("main", NOW - 200, subagent="agent-a1")
        self.transcript("main", NOW - 450, subagent="agent-a2")
        self.assertEqual(last_reply_at(main), NOW - 200)

        # The last reply is found behind a long run of other entries.
        with open(main, "a") as f:
            f.write("\n" + ("x" * 100 + "\n") * 3000)
        self.assertEqual(last_reply_at(main), NOW - 200)
        self.assertIsNone(last_reply_at(str(self.cache / "missing.jsonl")))
        self.assertIsNone(last_reply_at(None))

    def test_helpers_reject_bools_non_finite_and_empty_xdg_cache(self):
        self.assertIsNone(claude_statusline.finite_number(True))
        self.assertIsNone(claude_statusline.finite_number(float("nan")))
        self.assertIsNone(claude_statusline.finite_number(10 ** 400))
        self.assertIsNotNone(claude_statusline.epoch("2030-01-01T00:00:00Z"))
        self.assertIsNone(claude_statusline.epoch("not-a-date"))
        self.assertIsNone(claude_statusline.epoch(0))
        self.assertIsNone(claude_statusline.epoch(-5))
        self.assertIsNone(claude_statusline.epoch(2_000_000_000_000))
        self.assertIsNone(claude_statusline.window({"five_hour": "bad"}, "five_hour"))

    def test_save_limits_does_not_mutate_caller_reading(self):
        reading = {"five_hour": None, "seven_day": {"used_percentage": 5, "resets_at": NOW + 100}}
        snapshot = {k: (dict(v) if isinstance(v, dict) else v) for k, v in reading.items()}
        self.path.parent.mkdir(parents=True, exist_ok=True)
        with mock.patch.object(claude_statusline.time, "time", return_value=NOW):
            claude_statusline.save_limits(self.path, reading)
        self.assertEqual(reading, snapshot)
        self.assertNotIn("observed_at", reading)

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
