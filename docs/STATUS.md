# Status

The live picture: what runs today, what's open, what hasn't been checked. Rewrite entries in
place as things change (this is not a history; that's [LOG.md](LOG.md)). See [MAP.md](MAP.md)
for the system map and task router. Last updated 2026-12-06.

## Running now

| Part | State |
|---|---|
| **Desktop screen** (`src/`, `turzx` user service) | `compact5` layout. Serves the phone feed; logs each request to `$XDG_STATE_HOME/turzx/events.log`. Restarted 2026-12-04 with the 2026-12-02/04 audit fixes (`4 Neon Orchestrator` plan-execute / `open_agy()` DB tracking, `WorkerPool` shutdown join, GPU `Device`/NVML hardening, `ClockWeather` `weather_interval`/`Drop` guard, `codex_delta` & widget bounds). Usage sources since 2026-12-04: Codex from `codex app-server` (with saved resets), Claude's limits from Claude Code's status line and its saved resets from claude.ai with the browser's login, Antigravity from `agy`. |
| **Phone app** (`android/app`, 0.5.2) | Paired with the desktop. Device runs the 2026-12-01 build (`19:13`) with Desktop push on; polling every 60 s with exact alarms is the fallback. Checkout adds `receipt` WakeLock, `NetworkCallback`/`UNSUPPORTED`/backoff, `updatingSettings` & dialog/socket fixes (built & linted; pending phone reinstall). |
| **Watch companion** (`android/wear`, 0.5.2) | Usage and Agents tiles; "waiting agent" complication on Still. The 2026-12-06 build is installed on the Pixel Watch 5 and adds red `99%` labels for exhausted quotas. |
| **Still face** (`pixel-watch/watchfaces/still`) | The only face. Top to bottom: next alarm (a waiting agent covers it), date, weather, time, next event; the bottom stays empty for the system's activity chip. `slot_alarm` falls back to `EMPTY` (installed 2026-12-04). Notes: [still/README.md](../pixel-watch/watchfaces/still/README.md). |
| **Watch tiles** (`pixel-watch/apps`) | Health (tile 1), Weather (tile 2), then Usage and Agents; set up again 2026-12-04 after the watch's reset, with the audit's Health `lastMove`/bucket-0/`BootReceiver` `goAsync` and Weather off-main-thread/cancel/`Forecast` fixes. Favorites/launcher isn't installed. |

Antigravity project memory is shared through the root `GEMINI.md`. The running collector tracks Antigravity sessions via both `presence/*.lock` and annotated open `conversations/*.db` files, and skips plan-execute `4 Hydrogen` execution turns so `4 Neon Orchestrator` renders as `4 Neon ⑂`.

The checkout gives desktop reset countdowns and ticks more room, preserves recent Codex reset
data across refresh failures, and reuses the Antigravity discovery scan for liveness checks.
Applied in the desktop service restart at 4:25 p.m. PST on 2026-12-04.

The 2026-12-06 checkout adds full-repo P0/P1 audit fixes and automated regression
coverage across every desktop Rust module (16 core + 9 widget files / 11 kinds),
all Python scripts and watch assets, and all 6 Gradle code modules (210 tests total:
119 Rust, 35 Python, 56 JVM). Desktop `turzx` service restarted with the audited build.
See [TESTING.md](TESTING.md) and [AUDIT.md](AUDIT.md) for details.

Claude Code's status-line helper now preserves an active quota window across partial
callbacks. The desktop service reads the same cache path on each quota refresh.
The desktop build restarted at 11:29 a.m. PST on 2026-12-06, with red quota
labels for exhausted windows and 4 px between saved-reset ticks.

The phone APK includes red `99%` labels in the app and widget, both verified with
emulator data. Installed on the S26 Ultra, and the watch companion on the watch, at 7:15 p.m.
PST on 2026-12-06 (no crashes); the desktop service restarted with the same commit (`ed74580`).

## Open, most useful first

0. **Desktop push, now the default (installed 2026-12-01).** The phone holds one 15-minute
   connection instead of polling every minute; the saved interval is the fallback. Polling
   backs off while the desktop is unreachable, and the phone reuses its TLS setup. Next: the
   Doze checks and the 24-hour comparison in [PLAN-push.md](PLAN-push.md); switch back to
   polling if push loses.
1. **Face and tile weather disagree.** Still reads the system's weather; the Weather tile
   reads Open-Meteo (once 68° vs 62°). Fix: give `apps/weather` a complication source and
   point Still's weather row at it. Waiting on the user's choice.
2. **Health recording after a day of wear.** Bucket-aggregated `lastMove` (`>= 40` steps + `USER_ACTIVITY_EXERCISE`/wake transitions), midnight bucket-0/`ZonedDateTime` fix, `"Collecting data…"` tint guard, `FITBIT_TODAY` error catch, and `BootReceiver` `goAsync()` are on the watch since 2026-12-04. Confirm `lastMove` fires on real walks (`HealthRecorder` tag), HR chart scale, and wake-up resets.
3. **Health detail screen.** Tapping the tile opens only setup; a screen with bigger HR and
   step charts would answer "plot over time".
4. **Phone timers on the face.** Only the watch's own Clock timers reach it (as the system
   chip). Mirroring Samsung/Google Clock timer notifications through the phone app is about
   15–20 min of work; the user hasn't chosen.
5. **Tasks/reminders on the face.** No installed source offers them; needs a tasks app with a
   complication on the watch.
6. **Not readable on the watch:** sleep, HRV, SpO2, resting HR (Health Connect isn't exposed
   on Wear OS 7). The way round is the phone app reading Health Connect and relaying it.
7. Smaller: the drawer loads in about 3 s and has no favorites; sitting reminders (Fitbit
   already has them, so offer first); a "Claude on the watch" voice app (needs a model
   choice and an API key); a desktop strip for now-playing, the next event, or disk I/O.
8. Code health: full bug and improvement inventory in [AUDIT.md](AUDIT.md) (2026-12-06); short tracker and
   open architectural notes in [MAP.md](MAP.md#audit-and-iterative-improvement-tracker).

## Not yet seen on the device

- The phone app and widget on the real phone (installed 2026-12-01 and running, per the
  event log; the screen was locked, so the new layouts and badge were seen only on the
  headless `turzx-phone` AVD).
- The orchestrator fork on a real Antigravity orchestrator run, on the phone and watch.
- A real alarm on Still's top line (only the idle "Set" was forced on in a test build), and a
  waiting agent covering it.
- An event with a second line on Still.
- A full day on the new partial-update framing (`src/driver.rs`): no dropped partial updates
  in its first two hours, against 700–1,150 a day before. Check the count in the journal.
