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
        props = adb(parts[0], "shell", "getprop", "ro.build.characteristics").strip()
        if not props:
            continue
        if b"watch" in props:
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
    state = Path(os.environ.get("XDG_STATE_HOME") or (Path.home() / ".local/state")) / "turzx"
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
        out.append(f"desktop  {len(serves)} snapshot requests {dict(sorted(codes.items()))}; serve time {spread([num(e[3], 'ms') for e in serves], 'ms', 1)}")
    waits = by("desktop", "wait")
    if waits:
        reasons = {}
        for e in waits:
            r = e[3].get("released_by", "?")
            reasons[r] = reasons.get(r, 0) + 1
        out.append(f"         {len(waits)} held waits {dict(sorted(reasons.items()))}; hold {spread([num(e[3], 'held_ms') for e in waits])}")
    bumps = by("desktop", "bump", "hold", "release")
    if bumps:
        kinds = {}
        for e in bumps:
            kinds[e[2]] = kinds.get(e[2], 0) + 1
        out.append(f"         revision events: {dict(sorted(kinds.items()))}")

    phone_waits = by("phone", "wait.ok", "wait.fail")
    fetches = by("phone", "fetch.ok", "fetch.fail")
    if fetches:
        fails = [e for e in fetches if e[2] == "fetch.fail"]
        interval = next((num(e[3], "interval_ms") for e in reversed(events)
                         if e[1] == "phone" and e[2] in ("live.start", "schedule") and num(e[3], "interval_ms")), 60_000)
        gaps = [b[0] - a[0] for a, b in zip(fetches, fetches[1:])]
        late = [] if phone_waits else [(a, b) for a, b in zip(fetches, fetches[1:]) if b[0] - a[0] > 1.5 * interval]
        sources = {}
        for e in fetches:
            src = e[3].get("source", "?")
            key = f"{src.split('.')[0]}.{src.split('.')[-1]}" if "." in src else src
            sources[key] = sources.get(key, 0) + 1
        out.append(f"phone    {len(fetches)} desktop fetches, {len(fails)} failed; interval {interval // 1000}s")
        out.append(f"         gap between fetches: {spread(gaps)}")
        out.append(f"         fetch time: {spread([num(e[3], 'ms') for e in fetches], 'ms', 1)}")
        out.append(f"         agent data age at fetch: {spread([num(e[3], 'agents_lag_ms') for e in fetches])}")
        out.append(f"         by source: {dict(sorted(sources.items()))}")
        if late:
            worst = sorted(late, key=lambda p: p[1][0] - p[0][0], reverse=True)[:5]
            out.append(f"         {len(late)} gaps over {1.5 * interval / 1000:.0f}s; longest:")
            for a, b in worst:
                out.append(f"           {stamp(a[0])} -> {stamp(b[0])}  {(b[0] - a[0]) / 1000:.0f}s  (next via {b[3].get('source', '?')})")
        for e in fails[-3:]:
            out.append(f"         last failures: {stamp(e[0])} {e[3].get('error', '')}")
    if phone_waits:
        w_ok = [e for e in phone_waits if e[2] == "wait.ok"]
        w_fail = [e for e in phone_waits if e[2] == "wait.fail"]
        out.append(f"phone    {len(w_ok)} wait answers, {len(w_fail)} failed; hold {spread([num(e[3], 'held_ms') for e in w_ok])}")
        for e in w_fail[-3:]:
            out.append(f"         last wait failures: {stamp(e[0])} {e[3].get('error', '')}")
    publishes = by("phone", "watch.publish")
    skips = by("phone", "watch.skip")
    if publishes or skips:
        urgent = sum(e[3].get("urgent") == "true" for e in publishes)
        out.append(f"         watch publishes: {len(publishes)} ({urgent} urgent), {len(skips)} skipped")

    received = by("watch", "snapshot")
    if received:
        ages = [v for e in received if (v := num(e[3], "fetch_age_ms")) not in (None, -1)]
        out.append(f"watch    {len(received)} readings received; phone fetch -> watch: {spread(ages, signed=True)}")
        out.append("         (a negative fetch -> watch time is the watch clock running behind the phone's)")
        revision_times = {}
        for timestamp, _, _, fields in by("desktop", "bump", "release"):
            epoch, rev = fields.get("epoch"), num(fields, "rev")
            if epoch and rev is not None:
                revision_times.setdefault((epoch, rev), timestamp)
        bump_lags = []
        for timestamp, _, _, fields in received:
            if fields.get("state") != "connected" or fields.get("failed") == "true":
                continue
            key = (fields.get("epoch"), num(fields, "rev"))
            started = revision_times.pop(key, None)
            if started is not None:
                bump_lags.append(timestamp - started)
        if bump_lags:
            out.append(f"         desktop rev -> watch receipt (cross-clock): {spread(bump_lags, signed=True)}")
    for name, label in (("tile", "tile renders"), ("complication", "complication requests")):
        shown = by("watch", name)
        if shown:
            stale = sum(e[3].get("stale") == "true" for e in shown)
            out.append(f"         {len(shown)} {label}, {stale} stale; reading age: {spread([num(e[3], 'age_ms') for e in shown])}")
    enters = by("watch", "tile.enter")
    if enters:
        old = sum(e[3].get("old") == "true" for e in enters)
        out.append(f"         {len(enters)} tile enters ({old} requested refresh)")
    taps = by("watch", "refresh.request")
    if taps:
        out.append(f"         {len(taps)} refresh requests ({sum(e[3].get('tap') == 'true' for e in taps)} taps, {sum(e[3].get('view') == 'true' for e in taps)} views)")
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
