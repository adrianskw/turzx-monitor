# Status

The live picture: what runs today, what's open, what hasn't been checked. Rewrite entries in
place as things change (this is not a history; that's [LOG.md](LOG.md)). See [MAP.md](MAP.md)
for the system map and task router. Last updated 2026-12-03 (new watch set up).

## Running now

| Part | State |
|---|---|
| **Desktop screen** (`src/`, `turzx` user service) | `compact5` layout. Serves the phone feed; logs each request to `$XDG_STATE_HOME/turzx/events.log`. Restarted 2026-12-01 with the audit fixes (feed reads end at the 3 s deadline; timed-out commands end their process group). |
| **Phone app** (`android/app`, 0.5.2) | Paired with the desktop. Installed 2026-12-01 19:13 with Desktop push on: it holds a connection to the desktop and gets changes as they happen (a waiting agent reached the watch about 3 s after the desktop saw it); polling every 60 s with exact alarms is the fallback. Home-screen widget, watch sync on. |
| **Watch companion** (`android/wear`, 0.5.2) | Usage and Agents tiles; "waiting agent" complication on Still. Readings arrive about 1 s after each phone fetch. On the new Pixel Watch 5 (replaced the old one 2026-12-03) with the checkout's build; both tiles and the complication checked there, getting snapshots from the phone. |
| **Still face** (`pixel-watch/watchfaces/still`) | The only face. Top to bottom: next alarm (a waiting agent covers it), date, weather, time, next event; the bottom stays empty for the system's activity chip. Notes: [still/README.md](../pixel-watch/watchfaces/still/README.md). |
| **Watch tiles** (`pixel-watch/apps`) | Health (tile 1), Weather (tile 2), then Usage and Agents; set up on the new watch 2026-12-03 with permissions granted over ADB and Health recording. The watch's own tiles (a Keep note and others) follow. The drawer app and Favorites tile aren't installed. |

Antigravity project memory is shared through the root `GEMINI.md`. The collector in this
checkout also recognizes Antigravity language-server session locks.

## Open, most useful first

0. **Desktop push, now the default (installed 2026-12-01).** The phone holds one 15-minute
   connection instead of polling every minute; the saved interval is the fallback. Polling
   backs off while the desktop is unreachable, and the phone reuses its TLS setup. Next: the
   Doze checks and the 24-hour comparison in [PLAN-push.md](PLAN-push.md); switch back to
   polling if push loses.
1. **Face and tile weather disagree.** Still reads the system's weather; the Weather tile
   reads Open-Meteo (once 68° vs 62°). Fix: give `apps/weather` a complication source and
   point Still's weather row at it. Waiting on the user's choice.
2. **Health recording after a day of wear.** The app crashed about once an hour
   (22 times since 11-29) when it asked for a tile refresh; fixed and installed 19:17, confirm
   no new crashes with `adb logcat -b crash`. The tile read "Still 19h 19m+" at 19:19 after
   9,875 steps, so `lastMove` may never fire. Check how often Health Services delivers (log
   tag `HealthRecorder`), whether `lastMove` fires on real walks (≥40 steps at ≥8 steps/min,
   `Recorder.kt`), the HR chart's scale, and whether `HealthLog` survives `install -r`.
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
8. Code health: full bug and improvement inventory in [AUDIT.md](AUDIT.md); short tracker and
   deprecated Wear tile / target SDK notes in [MAP.md](MAP.md#audit-and-iterative-improvement-tracker).

## Not yet seen on the device

- The phone app and widget on the real phone (installed 2026-12-01 and running, per the
  event log; the screen was locked, so the new layouts and badge were seen only on the
  headless `turzx-phone` AVD).
- The orchestrator fork on a real Antigravity orchestrator run, on the phone and watch.
- A real alarm on Still's top line (only the idle "Set" was forced on in a test build), and a
  waiting agent covering it.
- An event with a second line on Still.
