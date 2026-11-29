#!/usr/bin/env python3
"""Merge the turzx event logs from the desktop, phone, and watch into one timeline.

Each part of the desktop -> phone -> watch chain keeps a small rotating log of tab-separated
events (wall-clock ms, component, event, key=value fields):

  desktop  $XDG_STATE_HOME/turzx/events.log      (each phone-feed request)
  phone    files/events.log of dev.turzx.usage   (polls, fetches, watch publishes, widget redraws)
  watch    files/events.log of dev.turzx.usage   (readings received, tiles, complications, taps)

The phone and watch logs are read over adb with run-as, so it needs debug builds and adb access.
Serials come from PHONE_SERIAL / WATCH_SERIAL, or from `adb devices -l`.

  scripts/device_log.py                 summary + the last 40 events of the past 2 hours
  scripts/device_log.py --since 1d --summary-only
  scripts/device_log.py --since 30m --tail 0 --grep fetch
  scripts/device_log.py --save /tmp/events.tsv
"""

import argparse
import os
import re
import statistics
import subprocess
import sys
import time
from datetime import datetime
from pathlib import Path

PACKAGE = "dev.turzx.usage"
FILES = ("events.1.log", "events.log")


def adb(serial, *args, timeout=20):
    try:
        return subprocess.run(["adb", "-s", serial, *args], capture_output=True, timeout=timeout,
                              check=False).stdout
    except (OSError, subprocess.TimeoutExpired):
        return b""


def serials():
    phone, watch = os.environ.get("PHONE_SERIAL"), os.environ.get("WATCH_SERIAL")
    if phone and watch:
        return phone, watch
    try:
        listing = subprocess.run(["adb", "devices", "-l"], capture_output=True, text=True,
                                 timeout=20, check=False).stdout
    except (OSError, subprocess.TimeoutExpired):
        listing = ""
    for line in listing.splitlines()[1:]:
        parts = line.split()
        if len(parts) < 2 or parts[1] != "device":
            continue
        is_watch = b"watch" in adb(parts[0], "shell", "getprop", "ro.build.characteristics")
        if is_watch:
            watch = watch or parts[0]
        else:
            phone = phone or parts[0]
    return phone, watch


def device_lines(serial):
    if not serial:
        return []
    lines = []
    for name in FILES:
        out = adb(serial, "exec-out", "run-as", PACKAGE, "cat", f"files/{name}")
        if out.startswith(b"run-as:") or out.startswith(b"cat:"):
            continue
        lines += out.decode("utf-8", "replace").splitlines()
    return lines


def desktop_lines():
    state = Path(os.environ.get("XDG_STATE_HOME", Path.home() / ".local/state")) / "turzx"
    lines = []
    for name in FILES:
        try:
            lines += (state / name).read_text(errors="replace").splitlines()
        except OSError:
            pass
    return lines


def parse(lines):
    events = []
    for line in lines:
        parts = line.split("\t")
        if len(parts) < 3 or not parts[0].isdigit():
            continue
        fields = dict(p.split("=", 1) for p in parts[3:] if "=" in p)
        events.append((int(parts[0]), parts[1], parts[2], fields))
    return events


def since_ms(text):
    match = re.fullmatch(r"(\d+)([smhd])", text)
    if not match:
        sys.exit(f"--since wants e.g. 30m, 2h or 1d, not {text!r}")
    unit = {"s": 1, "m": 60, "h": 3600, "d": 86400}[match[2]]
    return int((time.time() - int(match[1]) * unit) * 1000)


def num(fields, key):
    try:
        return int(fields[key])
    except (KeyError, ValueError):
        return None


def spread(values, unit="s", scale=1000, signed=False):
    """Median, p95 and max. Ages are dropped when negative (-1 is "unknown") unless {signed}."""
    values = sorted(v for v in values if v is not None and (signed or v >= 0))
    if not values:
        return "-"
    p95 = values[min(len(values) - 1, int(len(values) * 0.95))]
    fmt = (lambda v: f"{v / scale:.1f}{unit}") if scale != 1 else (lambda v: f"{v}{unit}")
    return f"median {fmt(statistics.median(values))}, p95 {fmt(p95)}, max {fmt(values[-1])} (n={len(values)})"


def stamp(ms):
    return datetime.fromtimestamp(ms / 1000).strftime("%m-%d %H:%M:%S.%f")[:-3]


def summary(events):
    by = lambda comp, *names: [e for e in events if e[1] == comp and e[2] in names]
    out = []

    serves = by("desktop", "serve")
    if serves:
        codes = {}
        for e in serves:
            codes[e[3].get("status", "?")] = codes.get(e[3].get("status", "?"), 0) + 1
        out.append(f"desktop  {len(serves)} requests {codes}; serve time {spread([num(e[3], 'ms') for e in serves], 'ms', 1)}")

    fetches = by("phone", "fetch.ok", "fetch.fail")
    if fetches:
        fails = [e for e in fetches if e[2] == "fetch.fail"]
        interval = next((num(e[3], "interval_ms") for e in reversed(events)
                         if e[1] == "phone" and e[2] in ("live.start", "schedule") and num(e[3], "interval_ms")), 60_000)
        gaps = [b[0] - a[0] for a, b in zip(fetches, fetches[1:])]
        late = [(a, b) for a, b in zip(fetches, fetches[1:]) if b[0] - a[0] > 1.5 * interval]
        sources = {}
        for e in fetches:
            key = e[3].get("source", "?").split(".")[0] + "." + e[3].get("source", "?").split(".")[-1]
            sources[key] = sources.get(key, 0) + 1
        out.append(f"phone    {len(fetches)} desktop fetches, {len(fails)} failed; interval {interval // 1000}s")
        out.append(f"         gap between fetches: {spread(gaps)}")
        out.append(f"         fetch time: {spread([num(e[3], 'ms') for e in fetches], 'ms', 1)}")
        out.append(f"         agent data age at fetch: {spread([num(e[3], 'agents_lag_ms') for e in fetches])}")
        out.append(f"         by source: {sources}")
        if late:
            worst = sorted(late, key=lambda p: p[1][0] - p[0][0], reverse=True)[:5]
            out.append(f"         {len(late)} gaps over {1.5 * interval / 1000:.0f}s; longest:")
            for a, b in worst:
                out.append(f"           {stamp(a[0])} -> {stamp(b[0])}  {(b[0] - a[0]) / 1000:.0f}s  (next via {b[3].get('source', '?')})")
        for e in fails[-3:]:
            out.append(f"         last failures: {stamp(e[0])} {e[3].get('error', '')}")

    received = by("watch", "snapshot")
    if received:
        out.append(f"watch    {len(received)} readings received; phone fetch -> watch: {spread([num(e[3], 'fetch_age_ms') for e in received], signed=True)}")
        out.append("         (a negative fetch -> watch time is the watch clock running behind the phone's)")
    for name, label in (("tile", "tile renders"), ("complication", "complication requests")):
        shown = by("watch", name)
        if shown:
            stale = sum(e[3].get("stale") == "true" for e in shown)
            out.append(f"         {len(shown)} {label}, {stale} stale; reading age: {spread([num(e[3], 'age_ms') for e in shown])}")
    taps = by("watch", "refresh.request")
    if taps:
        out.append(f"         {len(taps)} refresh requests ({sum(e[3].get('tap') == 'true' for e in taps)} taps)")
    return out


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--since", default="2h", help="how far back: 30m, 2h, 1d (default 2h)")
    parser.add_argument("--tail", type=int, default=40, help="timeline events to print (0: none, -1: all)")
    parser.add_argument("--grep", help="only timeline events whose line matches this regex")
    parser.add_argument("--summary-only", action="store_true")
    parser.add_argument("--save", type=Path, help="also write the merged events here as TSV")
    args = parser.parse_args()

    phone, watch = serials()
    events = parse(desktop_lines() + device_lines(phone) + device_lines(watch))
    start = since_ms(args.since)
    events = sorted((e for e in events if e[0] >= start), key=lambda e: e[0])
    print(f"{len(events)} events since {stamp(start)}  (phone {phone or 'not found'}, watch {watch or 'not found'})")
    for line in summary(events):
        print(line)
    if args.save:
        args.save.write_text("".join(
            f"{e[0]}\t{e[1]}\t{e[2]}\t" + "\t".join(f"{k}={v}" for k, v in e[3].items()) + "\n" for e in events))
        print(f"saved {len(events)} events to {args.save}")
    if args.summary_only or args.tail == 0:
        return
    rows = [f"{stamp(e[0])}  {e[1]:<8} {e[2]:<16} " + " ".join(f"{k}={v}" for k, v in e[3].items()) for e in events]
    if args.grep:
        rows = [r for r in rows if re.search(args.grep, r)]
    print()
    print("\n".join(rows if args.tail < 0 else rows[-args.tail:]))


if __name__ == "__main__":
    main()
