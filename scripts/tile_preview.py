#!/usr/bin/env python3
"""Render the watch companion's tiles locally, with fixture data, for layout work.

Boots the `turzx-preview` Wear OS emulator headless (if it isn't running), sized like the Pixel Watch
(480x480 px at 320 dpi), installs the companion, writes a fixture snapshot into its store, shows
the tile and saves a screenshot per scenario. Nothing touches the real watch.

    scripts/tile_preview.py                 # build, then render every scenario
    scripts/tile_preview.py widest typical  # just these
    scripts/tile_preview.py --no-build --stop
    scripts/tile_preview.py --idle 30       # keep the emulator up for 30 idle minutes

The emulator stays up between runs so iterating doesn't pay for a boot each time, and shuts
itself down after `--idle` minutes (10 by default) without a run; `--stop` shuts it at once.

Each PNG gets a `-guide` twin showing the safe circle and the top and bottom clearances.
The script measures how far the tile content reaches toward those limits.
"""

import argparse
import hashlib
import html
import json
import math
import os
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
GRADLE_ROOT = ROOT / "pixel-watch"
APK = ROOT / "android/wear/build/outputs/apk/debug/wear-debug.apk"
OUT = ROOT / "pixel-watch/shots/preview"
EMU = "emulator-5554"
AVD_HOME = Path.home() / ".config/.android/avd"
PACKAGE = "dev.turzx.usage"
VERBOSE = False
INK = 30  # brighter than the black page in any channel; catches the dark bar tracks too
SAFE_DP = 114  # usage rows keep their ink within this radius (see WatchTileLayout)
TOP_CLEARANCE_DP = 28
BOTTOM_CLEARANCE_DP = 50
PX_PER_DP = 2
AVD = "turzx-preview"
LAST_RUN = OUT / ".last-run"  # touched by each run; the idle watcher reads its age
WATCHER_LOCK = OUT / ".idle-watcher.lock"

H, D = 3600, 86400


def quota(used, reset_in, pace=None, unstarted=False):
    now = time.time()
    return {"used_percent": used, "pace_percent": pace if pace is not None else max(0.0, used - 5.0),
            "reset_at": None if unstarted else now + reset_in, "unstarted": unstarted}


def provider(pid, short, weekly, resets=0, expiry_in=None):
    now = time.time()
    saved = None
    if pid != "agy":
        saved = {"available": resets, "next_expiry_at": now + expiry_in if expiry_in else 0}
    return {"id": pid, "argon": None, "observed_at": now, "stale": False,
            "saved_resets": saved, "short": short, "weekly": weekly}


def session(tool, topic, status, since_min, model, effort, orchestrator=False, remote_id=None):
    return {"tool": tool, "topic": topic, "status": status, "since": time.time() - since_min * 60,
            "model": model, "effort": effort, "orchestrator": orchestrator,
            "context_percent": 40, "context_tokens": 120000, "remote_id": remote_id}


SCENARIOS = {
    # What a normal afternoon looks like.
    "typical": lambda: ("UsageTile", [
        provider("claude", quota(18, 2 * H + 47 * 60), quota(47, 21 * H), 1, 10 * D - 60),
        provider("codex", quota(2, 4 * H + 45 * 60), quota(24, 5 * D + 15 * H), 3, 17 * H),
        provider("agy", quota(0, 5 * H, unstarted=True), quota(19, 2 * D + 2 * H)),
    ], []),
    # Widest text everywhere: three ticks, two-digit percentages, the longest reset times.
    "widest": lambda: ("UsageTile", [
        provider("claude", quota(88, 4 * H + 59 * 60), quota(88, 6 * D + 23 * H), 3, 99 * D - 60),
        provider("codex", quota(88, 4 * H + 59 * 60), quota(88, 6 * D + 23 * H), 3, 23 * H - 60),
        provider("agy", quota(88, 4 * H + 59 * 60), quota(88, 6 * D + 23 * H)),
    ], []),
    # An exhausted window beside a genuine 99%, with a reset expiring within the hour.
    "maxed": lambda: ("UsageTile", [
        provider("claude", quota(100, 1 * H + 5 * 60), quota(100, 2 * D), 2, 30 * 60),
        provider("codex", quota(100, 4 * H + 59 * 60), quota(99, 6 * D + 23 * H), 3, 59 * 60),
        provider("agy", quota(100, 4 * H + 59 * 60), quota(100, 6 * D + 23 * H)),
    ], []),
    # Without Antigravity.
    "two": lambda: ("UsageTile", [
        provider("claude", quota(18, 2 * H + 47 * 60), quota(47, 21 * H), 1, 10 * D - 60),
        provider("codex", quota(2, 4 * H + 45 * 60), quota(24, 5 * D + 15 * H), 3, 17 * H),
    ], []),
    "agents": lambda: ("AgentsTile", [
        provider("claude", quota(18, 2 * H), quota(47, 21 * H)),
    ], [
        session("claude", "turzx-5in-display", "working", 12, "opus-5-5", "high",
                remote_id="session_01PreviewBridge"),
        session("codex", "pipeline-v3", "idle", 40, "gpt-6.2-astra", "xhigh"),
        session("agy", "notes", "idle", 90, "gemini-4-neon", "xhigh", True),  # widest model line
    ]),
    "agents-busy": lambda: ("AgentsTile", [], [
        session("codex", "Review the mobile sync and preferred notification settings",
                "possibly_waiting", 5, "gpt-6.2-astra", "xhigh"),
        session("claude", "Summarize the test results and open issues", "working", 67, "opus-5-5", "high"),
        session("agy", "Compare all the watch preview scenarios", "working", 722, "gemini-4-hydrogen", "high"),
        session("codex", "Follow up on the wear app", "idle", 85, "gpt-6.2-astra", "low"),
    ]),
    "agents-one": lambda: ("AgentsTile", [], [
        session("claude", "Polish the tile spacing", "working", 19, "opus-5-5", "high"),
    ]),
}
SCENARIOS["agents-two"] = lambda: ("AgentsTile", [], SCENARIOS["agents"]()[2][:2])
SCENARIOS["agents-idle"] = lambda: ("AgentsTile", [], [
    dict(agent, status="idle") for agent in SCENARIOS["agents-busy"]()[2]
])
SCENARIOS["agents-empty"] = lambda: ("AgentsTile", [], [])


def run(*args, check=True, **kw):
    return subprocess.run(args, check=check, text=True, capture_output=True, **kw)


def adb(*args, check=True, **kw):
    return run("adb", "-s", EMU, *args, check=check, **kw)


def mise(*args, **kw):
    return subprocess.run(["mise", "exec", "--", *args], cwd=GRADLE_ROOT, check=True, **kw)


def emulator_online():
    return any(l.split()[:2] == [EMU, "device"] for l in run("adb", "devices").stdout.splitlines())


def ensure_emulator():
    if emulator_online():
        if not ours():
            sys.exit(f"{EMU} is running a different AVD; the preview needs {AVD}.")
        return
    env = dict(os.environ, ANDROID_AVD_HOME=str(AVD_HOME))
    with (OUT / "emulator.log").open("w") as log:
        subprocess.Popen(["mise", "exec", "--", "emulator", "-avd", AVD, "-no-snapshot-save",
                          "-no-window", "-no-audio"], cwd=GRADLE_ROOT, env=env, stdout=log,
                         stderr=subprocess.STDOUT, start_new_session=True)
    deadline = time.time() + 300
    while time.time() < deadline:
        if emulator_online() and adb("shell", "getprop", "sys.boot_completed", check=False).stdout.strip() == "1":
            break
        time.sleep(3)
    else:
        sys.exit("emulator didn't boot; see " + str(OUT / "emulator.log"))
    if not ours():
        sys.exit(f"{EMU} is running a different AVD; the preview needs {AVD}.")
    adb("shell", "wm", "size", "480x480")
    adb("shell", "wm", "density", "320")
    adb("shell", "settings", "put", "system", "screen_off_timeout", "1800000")
    time.sleep(20)  # first-boot prompts settle before the first render


def ours():
    """True if emulator-5554 is this script's AVD (not `watch emu`'s, which is left alone)."""
    r = adb("emu", "avd", "name", check=False)
    return r.returncode == 0 and r.stdout.splitlines()[:1] == [AVD]


def watch_idle(minutes):
    """Shut the preview emulator down once no run has touched LAST_RUN for `minutes`."""
    import fcntl
    with WATCHER_LOCK.open("w") as lock:
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except OSError:
            return  # another watcher is already on it
        while emulator_online() and ours():
            try:  # the latest run's --idle wins over the one this watcher started with
                minutes = float(LAST_RUN.read_text() or minutes)
                idle = time.time() - LAST_RUN.stat().st_mtime
            except (OSError, ValueError):
                idle = math.inf
            if idle >= minutes * 60:
                adb("emu", "kill", check=False)
                return
            time.sleep(60)


def start_idle_watcher(minutes):
    subprocess.Popen([sys.executable, __file__, "--watch-idle", str(minutes)], stdin=subprocess.DEVNULL,
                     stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True)


def focus():
    out = adb("shell", "dumpsys", "window").stdout
    return next((l for l in out.splitlines() if "mCurrentFocus" in l), "")


def to_home():
    """Back out of setup, Find Hub and other prompts until the system UI has focus."""
    adb("shell", "dumpsys", "battery", "unplug")  # no charging screen on wake
    adb("shell", "input", "keyevent", "KEYCODE_WAKEUP")
    time.sleep(1.5)
    for _ in range(6):
        if "SysUiActivity" in focus():
            return
        adb("shell", "input", "keyevent", "KEYCODE_BACK")
        time.sleep(1.5)
    sys.exit("couldn't reach the watch face: " + focus())


def install(apk):
    installed = bool(adb("shell", "pm", "path", PACKAGE, check=False).stdout.strip())
    digest = hashlib.sha256(apk.read_bytes()).hexdigest()
    stamp = OUT / ".installed"
    if installed and stamp.exists() and stamp.read_text() == digest:
        return
    adb("install", "-r", str(apk))
    stamp.write_text(digest)


def prefs_xml(usage, sessions):
    now = time.time()
    body = {"version": 1, "epoch": "preview", "rev": 1, "sample": 1, "usage": usage,
            "agents": {"observed_at": now, "session_count": len(sessions), "sessions": sessions,
                       "working": sum(s["status"] == "working" for s in sessions),
                       "idle": sum(s["status"] == "idle" for s in sessions),
                       "possibly_waiting": sum(s["status"] == "possibly_waiting" for s in sessions),
                       "stale": False, "waiting_key": None}}
    return ("<?xml version='1.0' encoding='utf-8' standalone='yes' ?>\n<map>\n"
            '    <long name="max_age" value="3600000" />\n'
            f'    <long name="fetched_at" value="{int(now * 1000)}" />\n'
            '    <string name="state">connected</string>\n'
            '    <boolean name="failed" value="false" />\n'
            f'    <string name="body">{html.escape(json.dumps(body))}</string>\n</map>\n')


def surface(op, tile):
    adb("shell", "am", "broadcast", "-a", "com.google.android.wearable.app.DEBUG_SURFACE",
        "--es", "operation", op, "--ecn", "component", f"{PACKAGE}/{PACKAGE}.{tile}")


def render(name, tile, usage, sessions):
    adb("shell", "am", "force-stop", PACKAGE)
    adb("shell", f"run-as {PACKAGE} sh -c 'mkdir -p shared_prefs && cat > shared_prefs/watch_snapshot.xml'",
        input=prefs_xml(usage, sessions))
    for other in ("UsageTile", "AgentsTile"):
        surface("remove-tile", other)
    surface("add-tile", tile)
    to_home()
    adb("shell", "input", "swipe", "420", "240", "60", "240", "250")
    time.sleep(3.5)
    if "SysUiActivity" not in focus():
        sys.exit(f"{name}: something covered the tile: {focus()}")
    png = OUT / f"tile-{name}.png"
    png.write_bytes(subprocess.run(["adb", "-s", EMU, "exec-out", "screencap", "-p"],
                                   check=True, capture_output=True).stdout)
    return png


def analyze(png):
    from PIL import Image, ImageDraw
    im = Image.open(png).convert("RGB")
    w, h = im.size
    cx, cy = w / 2, h / 2
    worst, spot, outside = 0.0, None, 0
    px = im.load()
    row_max = {}  # y -> (furthest radius, x0, x1) of that pixel row's ink
    for y in range(h):
        for x in range(w):
            if max(px[x, y]) > INK:
                r = math.hypot(x + 0.5 - cx, y + 0.5 - cy) / PX_PER_DP
                rm, x0, x1 = row_max.get(y, (0.0, x, x))
                row_max[y] = (max(rm, r), min(x0, x), max(x1, x))
                if r > SAFE_DP:
                    outside += 1
                if r > worst:
                    worst, spot = r, (x, y)
    # Bands of ink separated by blank pixel rows: the tile's lines, top to bottom (in dp).
    bands, start = [], None
    for y in range(h + 1):
        if y in row_max and start is None:
            start = y
        elif y not in row_max and start is not None:
            ys = range(start, y)
            bands.append((start / PX_PER_DP, y / PX_PER_DP, max(row_max[i][0] for i in ys),
                          min(row_max[i][1] for i in ys) / PX_PER_DP, (max(row_max[i][2] for i in ys) + 1) / PX_PER_DP))
            start = None
    if VERBOSE:
        for top, bottom, r, x0, x1 in bands:
            print(f"    y {top:5.1f}-{bottom:5.1f} dp  x {x0:5.1f}-{x1:5.1f}  furthest {r:5.1f} dp")
    guide = im.copy()
    d = ImageDraw.Draw(guide)
    r = SAFE_DP * PX_PER_DP
    d.ellipse((cx - r, cy - r, cx + r, cy + r), outline=(255, 0, 255))
    for y in (TOP_CLEARANCE_DP * PX_PER_DP, h - BOTTOM_CLEARANCE_DP * PX_PER_DP):
        half_chord = math.sqrt((w / 2) ** 2 - (y - cy) ** 2)
        d.line((cx - half_chord, y, cx + half_chord, y), fill=(96, 176, 184))
    guide.save(png.with_name(png.stem + "-guide.png"))
    if not bands:
        raise ValueError(f"{png} has no tile content")
    return worst, spot, outside, bands[0][0], h / PX_PER_DP - bands[-1][1]


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("scenarios", nargs="*", default=None)
    ap.add_argument("--no-build", action="store_true")
    ap.add_argument("--stop", action="store_true", help="shut the emulator down afterwards")
    ap.add_argument("--idle", type=float, default=10, metavar="MIN",
                    help="shut the emulator down after MIN minutes without a run (default 10)")
    ap.add_argument("--watch-idle", type=float, help=argparse.SUPPRESS)
    ap.add_argument("-v", "--verbose", action="store_true", help="print each line's extent and radius")
    args = ap.parse_args()
    if args.watch_idle is not None:
        return watch_idle(args.watch_idle)
    if args.stop and not args.scenarios:
        if emulator_online() and ours():
            adb("emu", "kill", check=False)
        return
    scenarios = args.scenarios or list(SCENARIOS)
    unknown = [name for name in scenarios if name not in SCENARIOS]
    if unknown:
        sys.exit(f"unknown scenario(s): {', '.join(unknown)} (valid: {', '.join(SCENARIOS)})")
    global VERBOSE
    VERBOSE = args.verbose
    OUT.mkdir(parents=True, exist_ok=True)
    LAST_RUN.touch()  # a waiting idle watcher leaves the emulator up for this run
    failed_clearance = False
    try:
        if not args.no_build:
            mise("./gradlew", "-q", ":android:wear:assembleDebug")
        ensure_emulator()
        install(APK)
        for name in scenarios:
            LAST_RUN.touch()
            tile, usage, sessions = SCENARIOS[name]()
            png = render(name, tile, usage, sessions)
            print(png.relative_to(ROOT))
            worst, spot, outside, top, bottom = analyze(png)
            if worst > SAFE_DP or top < TOP_CLEARANCE_DP or bottom < BOTTOM_CLEARANCE_DP:
                failed_clearance = True
            flag = "" if worst <= SAFE_DP else f"  ** {outside} px beyond {SAFE_DP} dp"
            print(f"    furthest ink {worst:.1f} dp at {spot}{flag}")
            flag = "" if top >= TOP_CLEARANCE_DP and bottom >= BOTTOM_CLEARANCE_DP else "  ** icon clearance too small"
            print(f"    clear space {top:.1f} dp above, {bottom:.1f} dp below{flag}")
    finally:
        LAST_RUN.write_text(str(args.idle))
        if args.stop or args.idle <= 0:
            if ours():
                adb("emu", "kill", check=False)
        else:
            start_idle_watcher(args.idle)
    if failed_clearance:
        sys.exit(1)


if __name__ == "__main__":
    main()
