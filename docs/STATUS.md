# Status

The live picture: what runs today, what's open, what hasn't been checked. Rewrite entries in
place as things change (this is not a history; that's [LOG.md](LOG.md)). See [MAP.md](MAP.md)
for the system map and task router, and [HANDOFF.md](HANDOFF.md) for the current agent handoff log. Last updated 2026-12-11.

## Running now

| Part | State |
|---|---|
| **Desktop screen** (`src/`, `turzx` user service) | `compact5` layout (pruned inert keys, `forecast` `stale = "icon"`). Running the current release build since 2026-12-11 21:06 on `/dev/ttyACM0` and serving the feed on Tailscale port 8640. The feed exports `remote_id` for Codex threads and Claude Remote Control sessions. Usage from `codex app-server`, `scripts/claude_statusline.py` + `scripts/claude_resets.py`, and `agy -p /usage`. Zero dropped partial updates since 2026-12-06 16:59. |
| **Phone feed** (`src/companion.rs`) | Serving the phone over Tailscale with push: `/v1/wait` holds and releases appear in `$XDG_STATE_HOME/turzx/events.log` (now wakes routine push revisions on Claude `bridgeSessionId` changes). |
| **Phone app** (`android/app`, 0.5.2) | Updated on the S26 Ultra on 2026-12-11. Agent rows open provider links from the app and widget. Both tap paths opened the selected live Codex conversation in ChatGPT on the phone. |
| **Watch companion** (`android/wear`, 0.5.2) | Updated in place on the Pixel Watch 5 at 21:07 PST on 2026-12-11. The Agents tile opens detail cards for Claude, Codex and Antigravity. Claude can open the bridged session, Codex the selected conversation, and Antigravity its dashboard. |
| **Still face** (`pixel-watch/watchfaces/still`) | The only face, installed 2026-12-04. Top to bottom: next alarm (a waiting agent covers it), date, weather, time, next event; the bottom stays clear for the system's activity chip. Notes: [still/README.md](../pixel-watch/watchfaces/still/README.md). |
| **Watch tiles** (`pixel-watch/apps`) | Health (tile 1) and Weather (tile 2) from 2026-12-04, then Usage and Agents; 2026-12-09 audit fixes built (`Health` midnight sleep carryover, proportional step intervals & HR accuracy filter; `Weather` cache-first non-blocking tile, unit cache check & >24h stale indicator) installed 2026-12-10 18:50 (permissions kept). Launcher isn't installed. |

A physical watch tap opened the selected Codex conversation on the phone. The cleanup build includes the follow-up Claude cache and quota timing fixes. Device installs have their own timestamps above. [Handoff](HANDOFF.md) · [Tests](TESTING.md)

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
3. **Health recording after a day of wear.** The 2026-12-04 and 2026-12-09 fixes (`lastMove`
   from 40-step buckets and activity changes, proportional multi-bucket step intervals, HR
   accuracy filtering, midnight sleep carryover, `BootReceiver` safety) have been
   on the watch since 2026-12-10. Confirm on real walks that `lastMove` fires (`HealthRecorder`
   tag), then check the HR chart scale and the wake-up reset.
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
- Live Claude **Open on phone** handoff from the real Pixel Watch `AgentsTile` (`RemoteActivityHelper` -> `com.anthropic.claude`) on the S26 Ultra.
- Tapping a Claude agent row in the phone app or widget (both checks so far were Codex rows).
