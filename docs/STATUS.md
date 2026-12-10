# Status

The live picture: what runs today, what's open, what hasn't been checked. Rewrite entries in
place as things change (this is not a history; that's [LOG.md](LOG.md)). See [MAP.md](MAP.md)
for the system map and task router. Last updated 2026-12-09.

## Running now

| Part | State |
|---|---|
| **Desktop screen** (`src/`, `turzx` user service) | `compact5` layout. Running the build from 2026-12-08 21:35 (commit `a78b201` plus the Claude weekly-reset fix, since committed as `53031f0`). Usage from `codex app-server` (with saved resets), Claude Code's status line (`scripts/claude_statusline.py`) plus claude.ai saved resets (`scripts/claude_resets.py`), and `agy -p /usage`. No dropped partial updates since the framing change of 2026-12-06 16:59, across about 39 hours of screen time (before: 700–1,150 a day). The screen drops off USB while the session is locked and reconnects on unlock. |
| **Phone feed** (`src/companion.rs`) | Serving the phone over Tailscale with push: `/v1/wait` holds and releases appear in `$XDG_STATE_HOME/turzx/events.log` through today. |
| **Phone app** (`android/app`, 0.5.2) | On the S26 Ultra since 2026-12-06 19:15: red `99%` for exhausted quotas, desktop push on (polling is the fallback). |
| **Watch companion** (`android/wear`, 0.5.2) | On the Pixel Watch 5 since 2026-12-06: Usage and Agents tiles, and the waiting-agent complication on Still. |
| **Still face** (`pixel-watch/watchfaces/still`) | The only face, installed 2026-12-04. Top to bottom: next alarm (a waiting agent covers it), date, weather, time, next event; the bottom stays clear for the system's activity chip. Notes: [still/README.md](../pixel-watch/watchfaces/still/README.md). |
| **Watch tiles** (`pixel-watch/apps`) | Health (tile 1) and Weather (tile 2) from 2026-12-04, then Usage and Agents. Launcher isn't installed. |

**Committed 2026-12-09, not yet built or installed** (all suites pass with them):
- Claude's weekly reset rolls on to the same time next week instead of freezing (the desktop
  half is already running).
- From Antigravity on 2026-12-09: the status-line helper keeps an expired weekly reset until a
  newer one arrives; a layout reload applies the dim level and with `follow_session = false`
  wakes a locked screen; `widgets::make` lost an unused argument; the Weather app caches only
  a forecast it could parse.

## Open, most useful first

0. **Usage card as rings.** Three drafts of an annulus version of the AI usage card (rows of
   ring pairs, a dial per window, or three gauges). Waiting on the user's pick; it goes in as
   a new arrangement in its own layout file, leaving `compact5` as it is.
1. **Desktop push trial.** Push has been the default since 2026-12-01 and is running. Next:
   the Doze checks and the day-by-day comparison with polling in
   [PLAN-push.md](PLAN-push.md) (steps 2–3); switch back to polling if push loses.
2. **Face and tile weather disagree.** Still reads the system's weather; the Weather tile
   reads Open-Meteo (once 68° vs 62°). Fix: give `apps/weather` a complication source and
   point Still's weather row at it. Waiting on the user's choice.
3. **Health recording after a day of wear.** The 2026-12-04 fixes (`lastMove` from 40-step
   buckets and activity changes, the midnight bucket, `BootReceiver` `goAsync()`) are on the
   watch. Confirm `lastMove` fires on real walks (`HealthRecorder` tag), the HR chart scale,
   and the wake-up reset.
4. **Health detail screen.** Tapping the tile opens only setup; a screen with bigger HR and
   step charts would answer "plot over time".
5. **Phone timers on the face.** Only the watch's own Clock timers reach it (as the system
   chip). Mirroring the phone's clock-app timer notifications is about 15–20 minutes of work;
   the user hasn't chosen.
6. **Tasks and reminders on the face.** No installed source offers them; needs a tasks app
   with a complication on the watch.
7. **Not readable on the watch:** sleep, HRV, SpO2, resting HR (Health Connect isn't exposed
   on Wear OS 7). The way round is the phone app reading Health Connect and relaying it.
8. Smaller: the drawer loads in about 3 s and has no favorites; sitting reminders (Fitbit
   already has them, so offer first); a "Claude on the watch" voice app (needs a model
   choice and an API key); a desktop strip for now-playing, the next event, or disk I/O.
9. Code health: open engineering items in [MAP.md](MAP.md#open-engineering-items), with
   detail and a roadmap in [AUDIT.md](AUDIT.md).

## Not yet seen on the device

- The phone app's newer layouts and saved-reset badge on the real phone's screen (seen on
  the headless `turzx-phone` AVD; on the phone the event log shows them running).
- The orchestrator fork on a real Antigravity orchestrator run, on the phone and watch.
- A real alarm on Still's top line (only the idle "Set" was forced on in a test build), and a
  waiting agent covering it.
- An event with a second line on Still.
- Still dropping expired waiting data at the 25-minute `TimeRange` during Doze
  ([PLAN-push.md](PLAN-push.md) step 2).
