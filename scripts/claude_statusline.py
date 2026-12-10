#!/usr/bin/python3
"""Claude Code status line that saves Claude's 5h and 7d limits for the turzx screen.

Claude Code runs its status line command after each reply and passes it the session as JSON on
stdin, including `rate_limits` (subscription sign-ins only). This keeps the two windows in
`$XDG_CACHE_HOME/turzx/claude-limits.json` (default `~/.cache`), which the desktop's usage pane
reads. It prints nothing, so the status line stays empty.

Set it in Claude Code's settings.json:

    "statusLine": {"type": "command", "command": "/usr/bin/python3 /path/to/scripts/claude_statusline.py"}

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
            return datetime.fromisoformat(value.replace("Z", "+00:00")).timestamp()
        except (ValueError, OverflowError, OSError):
            return None
    return finite_number(value)


def window(limits, name):
    w = limits.get(name)
    if not isinstance(w, dict):
        return None
    used = finite_number(w.get("used_percentage"))
    end = epoch(w.get("resets_at"))
    if used is None or end is None:
        return None
    return {"used_percentage": used, "resets_at": end}


def save_limits(path, reading):
    try:
        old = json.loads(path.read_text())
    except (OSError, ValueError):
        old = {}
    if not isinstance(old, dict):
        old = {}
    now = time.time()
    observed_at = finite_number(old.get("observed_at"))
    for name, current in reading.items():
        if current is None or current["resets_at"] <= now:
            previous = window(old, name)
            # The weekly boundary remains useful after expiry. The desktop projects
            # it forward until the next callback supplies a newer weekly deadline.
            if previous is not None and (previous["resets_at"] > now or
                    (name == "seven_day" and
                     (current is None or previous["resets_at"] > current["resets_at"]))):
                reading[name] = previous
    if (observed_at is not None and 0 <= now - observed_at < REWRITE_AFTER
            and all(old.get(k) == v for k, v in reading.items())):
        return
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
    reading = {name: window(limits, name) for name in ("five_hour", "seven_day")}
    if not any(reading.values()):
        return
    cache = Path(os.environ.get("XDG_CACHE_HOME") or Path.home() / ".cache") / "turzx"
    path = cache / "claude-limits.json"
    try:
        cache.mkdir(parents=True, exist_ok=True)
        # The cache is shared by all Claude Code sessions. Lock the read/merge/write as one update.
        with path.with_suffix(".lock").open("a") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX)
            save_limits(path, reading)
    except OSError:
        pass


if __name__ == "__main__":
    main()
