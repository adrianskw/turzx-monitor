#!/usr/bin/python3
"""Claude Code status line that saves Claude's 5h and 7d limits for the turzx screen.

Claude Code runs its status line command after each reply and passes it the session as JSON on
stdin, including `rate_limits` (subscription sign-ins only). This keeps the two windows in
`$XDG_CACHE_HOME/turzx/claude-limits.json` (default `~/.cache`), which the desktop's usage pane
reads. It prints nothing, so the status line stays empty.

Set it in Claude Code's settings.json:

    "statusLine": {"type": "command", "command": "/usr/bin/python3 /path/to/scripts/claude_statusline.py"}

Standard library only; it never reads or writes anything else.
"""

import json
import math
import os
import sys
import time
from datetime import datetime
from pathlib import Path

REWRITE_AFTER = 60  # seconds: an unchanged reading is rewritten at most this often


def epoch(value):
    """Seconds since the epoch from a number or an ISO 8601 string."""
    if isinstance(value, bool):
        return None
    if isinstance(value, (int, float)):
        return float(value) if math.isfinite(value) else None
    if isinstance(value, str):
        try:
            return datetime.fromisoformat(value.replace("Z", "+00:00")).timestamp()
        except ValueError:
            return None
    return None


def window(limits, name):
    w = limits.get(name)
    if not isinstance(w, dict):
        return None
    used, end = w.get("used_percentage"), epoch(w.get("resets_at"))
    if isinstance(used, bool) or not isinstance(used, (int, float)) or not math.isfinite(used):
        return None
    if end is None:
        return None
    return {"used_percentage": float(used), "resets_at": end}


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
        old = json.loads(path.read_text())
        if (all(old.get(k) == v for k, v in reading.items())
                and time.time() - old.get("observed_at", 0) < REWRITE_AFTER):
            return
    except (OSError, ValueError, AttributeError):
        pass
    reading["observed_at"] = time.time()
    try:
        cache.mkdir(parents=True, exist_ok=True)
        tmp = path.with_suffix(f".{os.getpid()}.tmp")
        tmp.write_text(json.dumps(reading))
        os.replace(tmp, path)
    except OSError:
        pass


if __name__ == "__main__":
    main()
