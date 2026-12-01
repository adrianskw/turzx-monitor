# Status

The live picture: what runs today, what's open, what hasn't been checked. Rewrite entries in
place as things change (this is not a history; that's [LOG.md](LOG.md)). Last updated
2026-11-30.

## Running now

| Part | State |
|---|---|
| **Desktop screen** (`src/`, `turzx` user service) | `compact5` layout. Serves the phone feed; logs each request to `$XDG_STATE_HOME/turzx/events.log`. |
| **Phone app** (`android/app`, 0.5.2) | Paired with the desktop. Polls every 60 s with exact alarms while live (checked: 60.1 s gaps while dozing). Home-screen widget, watch sync on. |
| **Watch companion** (`android/wear`, 0.5.2) | Usage and Agents tiles; "waiting agent" complication on Still. Readings arrive about 1 s after each phone fetch. Installed 2026-11-30 23:33: the shared-grid Usage and Agents layouts, built on `e79f500` with the stable refresh behaviour (no push-trial changes). Both tiles checked on the watch and match the emulator renders. |
| **Still face** (`pixel-watch/watchfaces/still`) | The only face. Top to bottom: next alarm (a waiting agent covers it), date, weather, time, next event; the bottom stays empty for the system's activity chip. Notes: [still/README.md](../pixel-watch/watchfaces/still/README.md). |
| **Watch tiles** (`pixel-watch/apps`) | Health (tile 1), Weather (tile 2). The drawer app and Favorites tile are installed but unused. |

Antigravity project memory is shared through the root `GEMINI.md`. The collector in this
checkout also recognizes Antigravity language-server session locks.

## Open, most useful first

0. **Desktop-driven push trial.** The checkout keeps one-minute polling as the default and
   offers an opt-in 15-minute held connection. Existing polling preferences serve as fallback.
   Pending device validation includes Doze, Still's waiting expiry and a 24-hour comparison.
   See [PLAN-push.md](PLAN-push.md).
1. **Face and tile weather disagree.** Still reads the system's weather; the Weather tile
   reads Open-Meteo (once 68° vs 62°). Fix: give `apps/weather` a complication source and
   point Still's weather row at it. Waiting on the user's choice.
2. **Health recording after a day of wear.** Check how often Health Services delivers (log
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

## Not yet seen on the device

- A real alarm on Still's top line (only the idle "Set" was forced on in a test build), and a
  waiting agent covering it.
- An event with a second line on Still.
- The shared Usage and Agents grid on the real watch. `scripts/tile_preview.py` checks
  the 28 dp top and 50 dp bottom clearances on a 240 dp screen.

## Loose ends outside the repo

- `~/Projects/github.com/adrianskw/pixel-watch` is a link to `pixel-watch/`, and
  `pixel-watch.git-backup-empty` sits beside it; both can go once no old session uses them.
- The retired Slate and Meridian faces are still installed on the watch.
