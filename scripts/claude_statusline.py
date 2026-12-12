#!/usr/bin/python3
"""Claude Code status line that saves Claude's 5h and 7d limits for the turzx screen.

Claude Code runs its status line command after each reply and passes it the session as JSON on
stdin, including `rate_limits` (subscription sign-ins only). This keeps the two windows in
`$XDG_CACHE_HOME/turzx/claude-limits.json` (default `~/.cache`), which the desktop's usage pane
reads. It prints nothing, so the status line stays empty.

Set it in Claude Code's settings.json:

    "statusLine": {"type": "command", "command": "/usr/bin/python3 /path/to/scripts/claude_statusline.py"}

Every open Claude Code session runs it, and a session reports the limits from its own last
reply: one idle since this morning still says 0% when it redraws. So each reading is dated by its
session's last reply (from the transcript), and the newest reading wins, not the newest callback.
A newer reading always wins, even a lower one (a server-side reset).

Standard library only. Concurrent status-line invocations share a lock in the same cache directory.
"""

import fcntl
import json
import math
import os
import sys
import time
from contextlib import suppress
from datetime import datetime
from pathlib import Path

REWRITE_AFTER = 60  # seconds: an unchanged reading is rewritten at most this often
WINDOWS = ("five_hour", "seven_day")


def finite_number(value):
    if isinstance(value, bool) or not isinstance(value, (int, float)):
        return None
    try:
        number = float(value)
    except OverflowError:
        return None
    return number if math.isfinite(number) else None


def epoch(value):
    """Seconds since the epoch from a number or an ISO 8601 string."""
    if isinstance(value, str):
        try:
            n = datetime.fromisoformat(value.replace("Z", "+00:00")).timestamp()
        except (ValueError, OverflowError, OSError):
            return None
    else:
        n = finite_number(value)
    return n if n is not None and 0 < n < 1e12 else None


def window(limits, name):
    w = limits.get(name)
    if not isinstance(w, dict):
        return None
    used = finite_number(w.get("used_percentage"))
    end = epoch(w.get("resets_at"))
    if used is None or end is None:
        return None
    return {"used_percentage": used, "resets_at": end}


def last_reply_at(transcript):
    """When a session last heard from Claude (its limits come with each reply), from the
    newest assistant entry in its transcript or its subagents'. None if it has none."""
    if not isinstance(transcript, str) or not transcript:
        return None
    main = Path(transcript)
    newest = newest_reply(main)
    with suppress(OSError):
        for sub in (main.with_suffix("") / "subagents").glob("*.jsonl"):
            if newest is None or sub.stat().st_mtime > newest:
                newest = max(filter(None, (newest, newest_reply(sub))), default=None)
    return newest


def newest_reply(path):
    """The timestamp of the last real reply in a JSONL transcript, read from the end."""
    try:
        with path.open("rb") as f:
            size = f.seek(0, os.SEEK_END)
            for span in (64 << 10, 1 << 20, 16 << 20):
                start = max(0, size - span)
                f.seek(start)
                lines = f.read(size - start).split(b"\n")
                for line in reversed(lines[1:] if start else lines):
                    if b'"assistant"' not in line:
                        continue
                    try:
                        entry = json.loads(line)
                    except ValueError:
                        continue  # a partial last line, still being written
                    if not isinstance(entry, dict) or entry.get("type") != "assistant":
                        continue
                    message = entry.get("message")
                    if isinstance(message, dict) and message.get("model") != "<synthetic>":
                        when = epoch(entry.get("timestamp"))
                        if when is not None:
                            return when
                if start == 0:
                    break
    except OSError:
        pass
    return None


def save_limits(path, reading, as_of=None):
    """Merge one session's reading into the cache. `as_of` is when that session last heard
    from Claude (None: now); a reading older than the saved one for a window doesn't replace it."""
    reading = dict(reading)
    try:
        old = json.loads(path.read_text())
    except (OSError, ValueError):
        old = {}
    if not isinstance(old, dict):
        old = {}
    now = time.time()
    dated = as_of is not None
    as_of = now if as_of is None else min(as_of, now)
    observed_at = finite_number(old.get("observed_at"))
    seen = old.get("as_of") if isinstance(old.get("as_of"), dict) else {}
    stamps = {}
    for name, current in reading.items():
        previous = window(old, name)
        previous_as_of = finite_number(seen.get(name))
        if previous_as_of is None:
            previous_as_of = observed_at or 0.0  # a cache written before readings were dated
        previous_as_of = min(previous_as_of, now)  # the clock was set back: don't wait it out
        stamps[name] = as_of
        if current is None or current["resets_at"] <= now:
            # The weekly boundary remains useful after expiry. The desktop projects
            # it forward until the next callback supplies a newer weekly deadline.
            if previous is not None and (previous["resets_at"] > now or
                    (name == "seven_day" and
                     (current is None or previous["resets_at"] > current["resets_at"]))):
                reading[name], stamps[name] = previous, previous_as_of
        elif previous is not None and previous["resets_at"] > now and previous_as_of > as_of:
            # This session last heard from Claude before the saved reading was taken.
            reading[name], stamps[name] = previous, previous_as_of
    if (observed_at is not None and 0 <= now - observed_at < REWRITE_AFTER
            and all(old.get(k) == v for k, v in reading.items())
            and (not dated or stamps == seen)):
        return
    reading["as_of"] = stamps
    reading["observed_at"] = now
    tmp = path.with_suffix(f".{os.getpid()}.tmp")
    try:
        tmp.write_text(json.dumps(reading))
        os.replace(tmp, path)
    except OSError:
        with suppress(OSError):
            tmp.unlink()
        raise


def main():
    try:
        session = json.load(sys.stdin)
    except (ValueError, UnicodeDecodeError):
        return
    limits = session.get("rate_limits") if isinstance(session, dict) else None
    if not isinstance(limits, dict):
        return  # an API-key sign-in has no subscription limits
    reading = {name: window(limits, name) for name in WINDOWS}
    if not any(reading.values()):
        return
    as_of = last_reply_at(session.get("transcript_path"))
    cache = Path(os.environ.get("XDG_CACHE_HOME") or Path.home() / ".cache") / "turzx"
    path = cache / "claude-limits.json"
    try:
        cache.mkdir(parents=True, exist_ok=True)
        # The cache is shared by all Claude Code sessions. Lock the read/merge/write as one update.
        with path.with_suffix(".lock").open("a") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX)
            save_limits(path, reading, as_of)
    except OSError:
        pass


if __name__ == "__main__":
    main()
