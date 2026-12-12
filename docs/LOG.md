# Log

What changed and what was learned, newest first, one line each. Add an entry when you finish
something; keep [STATUS.md](STATUS.md) current alongside it. `git log` has the full detail.

## 2026-12-11

- Reviewed the day's commits one by one, then put the current builds on the desktop and watch. [Handoff](HANDOFF.md#review-and-deployment)
- Agent rows in the phone app and home-screen widget open the selected conversation or provider dashboard. Added routing tests and verified both Codex tap paths on the S26 Ultra. [Phone setup](../android/README.md)
- Added **Open on phone** to the Agents tile. Claude and Codex can open the selected session, and Antigravity opens its dashboard. Verified a Codex conversation handoff on the physical watch and phone. [Setup](../android/README.md#pixel-watch-setup)
- Consolidated the desktop, mobile, and watch audit fixes into focused commits. The Claude cache now accepts valid replies after non-object transcript records and preserves the newer reply timestamp when usage is unchanged. Companion quota deadlines keep the whole-second boundary when providers are sampled between seconds. [Verification](TESTING.md) · [Device state](STATUS.md)

## 2026-12-10

- Claude Code cache entries use the session’s last reply time so an idle session cannot replace a newer reading after a redraw. The desktop projects the last known weekly boundary forward until Claude reports a newer one.
- Saved reset expiry shows minutes in the last hour on the phone, widget, and watch. The watch slot fits `59m` at 12 sp with 3 dp clearance from the bars.
- Shutdown cancels subprocess waits and bounds worker joins. A long-poll request supersedes only an older wait from the same client.

## 2026-12-09

- Hardened agent parsing, atomic theme reload, session detection, USB rendering, quota refresh, Android snapshot ordering, and standalone watch app caches. [Audit findings and tests](AUDIT.md)
- Stamped quota readings when each provider reply was parsed so slow providers could finish without shifting the others’ reset timers. Added a regression with a 42-second gap.
- Removed the browser key from the saved-reset helper’s process arguments and handled browser SQLite WAL and SHM files. [Saved resets helper](../scripts/claude_resets.py)

## 2026-12-08

- Claude's weekly countdown no longer freezes at the full week after a reset. The weekly
  window is anchored (Tue 18:00 to Tue 18:00, whenever it's first used), so a passed weekly
  reset now rolls on to the same time next week at 0% until Claude Code reports again.

## 2026-12-06

- Saved resets now survive one failed poll without blinking: a reading lasts 11 minutes (two
  five-minute polls plus the slowest fetch) instead of 10, which the next poll could overrun.
  Commented the Codex saved-reset reconciliation in
  `resets()`. Merged the overlapping test entries below.

- Reviewed the audit pass below. Kept its partial-update framing (zeros counted after the
  `EF 69` terminator): with it live since 16:59 the screen has dropped no partial updates,
  against 700–1,150 a day before. Removed `WatchText.formatReset`/`formatElapsed` and
  `WatchTileLayout.maxCornerRadiusDp`, copies used only by their own tests, and those tests
  (210 tests now: 119 Rust, 35 Python, 56 JVM). Installed on the desktop, phone and watch.

- Full-repo audit, P0/P1 hardening, test expansion, and documentation refresh ([AUDIT.md](AUDIT.md),
  [docs/README.md](README.md)). Fixed byte-249 partial-frame delimiter framing (`driver.rs`),
  negative-pitch FreeType blits (`text.rs`), theme reload reset & 15-digit cap (`theme.rs`),
  companion write timeout (`companion.rs`), virtual-interface filtering & `parse_duration` ms /
  widget bounds (`ai_usage.rs`, `cpu.rs`, `memory.rs`, `agents.rs`), curl header escaping & DB error
  handling (`claude_resets.py`), `-1` sentinel filtering (`device_log.py`), atomic `preview.py`
  writes, `tile_preview.py` online/`pm path`/`--stop` checks, `pixel-watch/scripts/watch` `a()` &
  offline `.watch-serial` safety, `still_icons.py` `main()` guard, `EventLog` rotation cleanup,
  `DesktopData` standard-JVM Base64, `UsagePanel` zero-divisor guards, and `Health` API 33–35
  `BODY_SENSORS` permission handling. Added/expanded tests across all 16 Rust core modules, all
  11 widget kinds, 9 Python suites, and all 6 Gradle modules (**213** total: **119** Rust,
  **35** Python, **59** JVM).

- Matched desktop quota labels on the phone app, home-screen widget, and watch Usage
  tile. Exhausted quotas display red `99%`. A shared regression test checks that a
  transition from 99% to 100% changes the color and publishes an update to the watch.

- Spaced the desktop's saved-reset ticks 4 px apart. The compact layout regression
  checks three ticks beside a `59m` expiry and a two-digit weekly percentage.

- Desktop quota labels keep the two-digit `99%` cap and turn red at exhaustion.
  Tests cover the 100% boundary for each provider and check the rendered colors
  across desktop layouts.

- Fixed Claude's 5h bar dropping to 0% when a status-line callback reports only the
  weekly window. Cache writes merge partial readings under a lock and keep each window
  until its reset time or a fresh reading. Added tests for partial callbacks, expiry,
  and a genuine 0% reading.

- Audited the automated suites and documented coverage in [TESTING.md](TESTING.md).
  Combined subprocess reply cases, removed duplicate layout validation fixtures and a
  sample-only Android assertion, and added checks for JSONL rotation, the Codex handshake,
  long-poll release, phone snapshot ordering, merged event logs, and Health heart-rate ranges.

- First round of tests for the recent fixes: Claude status-line script, RAPL counter wrap
  (`energy_used`), the clock's tick never becoming the weather poll, bad widget options, worker
  shutdown, Codex refresh failures and reply framing, Antigravity liveness, compact reset spacing,
  the phone's watch-push rules (`RefreshCadence.republishDue`, `UsageSnapshot.agentsDiffer`/
  `usageDiffers`), and the first JVM tests in `apps/health` (DST buckets, moving rule) and
  `apps/weather` (stale-forecast high/low, icon coverage). Fake-ADB tests caught three helper
  bugs: `watch connect` now reconnects offline entries and accepts a saved IP endpoint, and
  `tile_preview` refuses an emulator running another AVD.
- Claude's 5h showed a dash (phone, watch) or "n/a" (desktop) whenever no 5-hour window was
  running: Claude Code sends `five_hour: null` until the first message after a reset, and the
  2026-12-04 cleanup had turned a missing window into "unavailable". It reads as not started
  again (0 %, 5h00m), like Codex and Antigravity.

## 2026-12-04

- Set the Pixel Watch 5 up again after a factory reset: re-paired ADB, installed today's Still,
  Health, Weather and companion builds (so the audit fixes are on the watch), granted Health's
  activity/heart-rate/background and Weather's location permissions, started Health recording,
  set Still and added tiles Health, Weather, Usage, Agents. Face and all four tiles checked on the
  watch (Usage shows Claude's and Codex's saved resets). `watch connect` now only connects to the
  saved watch, never the phone that also advertises wireless debugging.
- Desktop reset spacing and collector cleanup: reserved a wider column for three credit ticks
  and a two-digit expiry, verified with the compact layout's `59m` fixture. Codex now bounds
  the full CLI exchange and keeps recent reset data across refresh failures. The Claude
  status-line helper recovers from malformed cache timestamps, while the agent collector
  shares Antigravity discovery and liveness checks. Release build, 46 Rust tests, 3 Python
  tests, and Clippy passed.

- Usage pane off `waybar-ai-usage` (uninstalled with ~30 Python dependencies), with no new
  packages: Codex reads `codex app-server` (limits, saved resets and expiries under the CLI's own
  login, via `util::run_session`); Claude's limits come from Claude Code's status line
  (`scripts/claude_statusline.py`, set in `~/.claude/settings.json`) and its saved resets from
  claude.ai with Chrome's cookies (`scripts/claude_resets.py`: keyring key via `secret-tool`,
  `openssl`, `curl`, stdlib only). Anthropic's OAuth usage endpoint answers "ineligible: surface"
  to anything but its own apps, so Claude Code's login can't stand in for the cookies.
  `scripts/reset_credits.py` and its test removed. Checked live: all three bars, Claude one tick
  "6d", Codex two ticks "8d"; 44 Rust tests, 3 Python tests, 0 clippy warnings.

## 2026-12-03

- `scripts/tile_preview.py` no longer leaves its emulator running: a detached watcher shuts it
  down after 10 minutes without a run (`--idle MIN`; `--stop` at once), and only if it's the
  `turzx-preview` AVD.
- Fixed the [AUDIT.md](AUDIT.md) P0/P1 bugs and verified the full repo (41 Rust tests, 0 clippy
  warnings, 4 Python tests, `./gradlew lint test assembleDebug` with 0 lint errors and 17 JVM
  tests; `turzx` user service restarted): fixed `4 Neon Orchestrator` plan-execute / `4 Hydrogen`
  mislabeling & `open_agy()` DB tracking (`src/agentlog.rs`), `codex_delta` negative-fresh clamping
  & `scan_agy` mtime retry, `WorkerPool` shutdown join & USB/companion/math/widget guards
  (`gpu.rs` `Device`/NVML `OnceLock`, `ClockWeather` `weather_interval`/`Drop` guard, `agents.rs`
  `model_label`/`head`/`draw_summary`, `ai_usage.rs`, `cpu.rs`, `memory.rs`, `70-turzx.rules`),
  phone `receipt` WakeLock / `cancelActiveWait` network / backoff / settings switches / dialog
  lifecycle, watch companion `RefreshReceiver`/`WatchStore`/`TurzxTile`/`AgentComplication`, Health
  `lastMove`/bucket-0/`BootReceiver` `goAsync()`, Weather off-main-thread/`CancellationSignal`/tile
  retry, Still `slot_alarm="EMPTY"`, and `pixel-watch/scripts/watch` `memory` `grep -zoP` (phone
  and watch APKs pending reinstall).
- Checked the `workweek` 7d pace ticks: the live ticks (Claude 22 %, Codex 1 %, Antigravity
  38 % on Thursday morning) match the weighted model, and a new test pins its landmarks (Monday
  work day 15 %, Friday 18:00 88 %, flat while asleep, weekend under 9 % of the week).
- Set up the new Pixel Watch 5 (Wear OS 7, API 37, 480 px) in place of the old one: paired
  ADB, installed Still (set as the face), Health, Weather and the companion from the checkout,
  granted Health's activity, heart-rate and background-health permissions and Weather's
  location, started Health recording, and ordered the tiles Health, Weather, Usage, Agents.
  All four tiles, the face and the waiting complication checked on the watch; the companion
  gets snapshots from the phone. The drawer app, Favorites tile and old faces were left off.

## 2026-12-02

- Evening repo audit ([AUDIT.md](AUDIT.md)): audited the afternoon widget/layout edits and
  diagnosed why `4 Neon Orchestrator` renders as `4 Hydrogen` (`src/agentlog.rs`: plan-execute
  orchestrator execution turns emit `gemini-4-hydrogen` with no `"worker"` tag, `LOOK_BACK = 16`
  is too short for long worker/execution runs, and `open_agy()` misses open `conversations/*.db`
  sessions without `presence/*.lock`).
- PC screen: larger logos. In the agents card the logo spans the name and model lines (about
  48 px with three sessions, 36 px with five, up to 56 px for one or two; compact rows 26 px,
  was 22), and as on the phone and watch the model line is tinted toward the tool's brand
  color, with the effort and the context bar in the color itself. In the usage card each
  provider's logo sits beside its header and bars (about 42 px, was 24) and the bars start
  after it. The header's percents are 24 px bold (were 22) with "5h"/"7d" at 20 px on their
  baseline, the reset countdowns 18 px (were 17) and centred on their bars, and the bars match
  (5h 14 px, 7d 9; 12 and 8 with Argon's third bar). Agent names stay in the text color
  (`context_colors` off in `compact5`); the context bar already shows the fill. With three to
  five sessions the context count is 20 px bold (was 16) and its bar starts after it, so it is
  shorter. Desktop restarted.
- Removed `../pixel-watch` (the link left for old sessions after the move) and
  `pixel-watch.git-backup-empty` beside the repo. The backup held only a Codex checkpoint of
  2026-11-28: 95 of its 99 files are in this repo as they were, and the other four are earlier
  drafts of files on the `pixel-watch-import` tag. Nothing in the repo or the user config named
  the old path; its stale mise trust entry went too.
- Full repo audit: wrote [AUDIT.md](AUDIT.md) covering confirmed bugs, races, battery/Doze issues,
  Health `lastMove` root cause, deprecated APIs, doc drift, and a tiered improvement roadmap;
  linked from [MAP.md](MAP.md) and [STATUS.md](STATUS.md). Verified 0 Rust clippy warnings,
  35 Rust + 4 Python + 16 JVM tests passing, and clean `./gradlew lint test`.
- Reset countdowns read the same everywhere: a window with any usage shows "4h59m" and "6d23h"
  the moment it starts, and only an unstarted one shows its full "5h00m" / "7d00h". The phone
  and watch rounded minutes up, so an Antigravity window (exact seconds) read "5h00m" and
  "7d00h" after it started; they now round down like the desktop. The feed's `reset_at` is the
  latest time the usage CLI's truncated text allows ("4h59m" plus 59 s, "6d23h" plus 59 min), so
  rounding down reproduces the desktop's text. Desktop restarted; phone and watch installed.

## 2026-12-01

- Watch Usage: the saved-reset expiry ("9d") was cut off at the bottom: its 13 sp line box
  is taller than the 12 dp bar line it sat in. The logo column now spans both lines with the
  expiry at its foot, and the provider block runs 1.5 dp into the gap below (taken from the
  status gap when all three rows show) so the digits centre on the bars. In the renders the
  digits are whole and centred on the bar to the pixel; everything else is where it was.
  Installed; not yet looked at on the watch.
- Installed the checkout's phone app and the watch companion, Health, Weather and Still. Push
  started on the phone and works end to end: a waiting agent reached the watch's complication
  about 3 s after the desktop saw it. The watch's Usage tile shows the saved-reset badges and
  the Agents tile "Opus 5.5 • high". The watch's crash log showed the Health app crashing about
  hourly since 11-29: `TileService.getUpdater()` binds SysUI through the context it gets, and
  the passive-data service that called it is gone by the time the library unbinds. Every tile
  update now passes the application context (Health, Weather and the companion). Also seen:
  the Health tile's "Still 19h 19m+" after 9,875 steps.
- Audit pass. The phone feed's one accept thread could be held by any client on the network,
  token or not, that sent its TLS handshake a byte at a time (rustls' blocking read restarts
  the timeout on every byte; a test client held it 11 s and could have gone on): reads now
  stop at the 3 s deadline (`read_before`, with a regression test). A timed-out collector
  command now ends its whole process group, so a CLI's helpers can't outlive it. `./gradlew
  lint` failed on two errors: Still lacked the standalone flag (and lint can't see resources
  that WFF names from XML) and the Health tile's permission guard was invisible to lint. Also
  the Weather app finds icons by resource id rather than `getIdentifier`, the Health boot receiver
  checks the action, prefs use `edit { }`, and the widget reads its sizes with the typed API
  on Android 14+. `:android:common` has its first JVM tests (15: the feed parser against a
  feed-shaped fixture, cadence and backoff, saved resets); a null `waiting_key` no longer
  reads as "null". The whole Gradle build passes `lint test assembleDebug`. Desktop restarted
  with it; the watch apps and face need reinstalling to pick up their changes.
- Antigravity's model comes from the conversation's own generation records, so app and IDE
  sessions show it (before, only a CLI launch named one: the PC showed "?", the phone the
  state, the watch "Antigravity"), and a CLI that switches models mid-conversation updates.
  Orchestrator workers' records are skipped, and "XHigh" is an effort. Labels drop the vendor
  and read the same on the PC, phone and watch: "Opus 5.5 • high", "6.6 Astra • xhigh" (the feed
  still sends ids). Orchestrator mode shows its planner with a fork (Octicons' repo-forked: the
  Nerd Font glyph on the PC, `ic_fork` on Android), then the effort: "4 Neon ⑂ • high". The
  feed sends it as `"orchestrator": true` beside a real effort. Antigravity records no effort
  for orchestrator runs (its picker offers none), so the effort shows only when a CLI launch
  passes `--effort`. The dot between model and effort is a bullet sized per font (smaller on
  the watch, bold on the phone, slightly larger on the PC) and set closer than whole spaces.
  Desktop restarted with it; the phone and watch need the new builds.
- Repo audit and onboarding pass: added [MAP.md](MAP.md) (system data flow, task router,
  ~20.5k LOC / 68-file module index, and iterative hygiene tracker), wired it into `README.md`,
  `CLAUDE.md`, `GEMINI.md`, and `pixel-watch/CLAUDE.md`, and fixed doc drift across
  `STATUS.md`, `PLAN-push.md`, `DESIGN.md`, `android/README.md`, and
  `pixel-watch/watchfaces/still/README.md`.
- Phone battery: desktop push is the default (the switch is now "Desktop push"; turning it
  off polls). While polling, an unreachable desktop backs off to 2, 5, then 15 minutes after
  two failures, and a network change, screen-on or watch look still tries at once. The TLS
  setup for the paired certificate is built once, so requests resume the TLS session.
  Checked on the phone emulator against a stand-in desktop: push fell back to polling on a
  404, polls resumed TLS sessions, and the backoff spacing held. Not yet on the devices.

- Phone app and widget use their space better: "5h" and "7d" label the columns once (as on the
  watch) instead of every quota, so the percentages are larger (25 sp, bold). The app, and a
  widget with height left after all its agent rows, use taller provider rows (31 sp figures,
  32 dp icons, 12 dp bars; `usage_provider_tall.xml`). On Android 12+ the widget lays out
  once per size the launcher reports; before, it sized for the landscape height in portrait
  and left room unused.
- Saved resets on the phone app, its widget and the watch Usage tile: a count on a small green
  disc at the logo's top right (ringed in the card colour, like the Agents state dot) instead
  of up to three ticks, and the next expiry centred under the logo, level with the bars. The
  phone now counts down in hours in the last day ("18h", amber) and shows "<1h" in the last
  hour, as the watch did; `ResetCredits` in `android/common` holds the rule for both. The
  phone's sample data shows a Claude reset 18 h from expiry. Checked in local renders (watch
  emulator and a new headless phone AVD, `turzx-phone`), not on the devices.
- The 5" screen wedged after unlock: the monitor's hub had powered it off overnight, and on
  wake the dashboard sent HELLO 1.5 s after the screen enumerated, while its tty was still
  echoing. The driver now waits until a new enumeration is 5 s old, stops on an echoed
  HELLO, and logs a replug hint after two minutes of a present but silent screen.

## 2026-11-30

- Rolled the shared-grid Usage and Agents layouts out to the Pixel Watch 5 as a layout-only
  build on `e79f500` (stable polling and tile refresh, push trial left out). Lint clean, all
  nine fixtures within 113.9 dp, and both live tiles match the renders (headers, footers,
  gutter and the open bottom band).
- Watch tile headers and footers stay at the same height across row counts. The first
  agent status starts at the 5h label's left edge, and the overflow count uses the same
  typography and baseline as the freshness text.
- Watch Usage gives reset countdowns more room above the quota bars and balances the
  gap beside saved reset credits with the gap between the bars.
- Usage and Agents share the header and footer bands, logo gutter, row height and row gap.
  The grid reserves 28 dp above and 50 dp below on a 240 dp screen for system indicators.
  Usage reset times and agent elapsed times share the right edge.
- Added `scripts/tile_preview.py`: tile renders on a headless 480 px emulator from fixtures, with
  per-line reach from the centre. The usage tile is bound at its corners (top logo, bottom
  bar ends), not by total height, so dropping the "5h / 7d" header or the status line frees
  nothing; narrowing the rows does (2 dp per side ≈ 7 dp of height).
- Watch Usage tile respaced from renders: rows 198 dp (was 202), 5h–7d gap 12 dp (was 8),
  5.5 dp between providers (was 2.5), percentages 20 sp (was 21; 21 left 2.5 dp before
  "4h59m"). Every fixture keeps its ink within 113.9 dp; the two-provider case no longer
  pokes 0.3 dp past the circle.
- Watch Usage tile: the saved-reset line (ticks, then the countdown) was ellipsized to "…"
  with three ticks. Only Claude and Codex have saved resets and they are the upper rows, so
  the line now reaches left into the wider part of the circle (ink within 114 dp of the
  centre) and the logo column is back to 27 dp. Countdown 13 sp, ticks and bars 10 dp,
  "5h"/"7d" 14 sp; the last hour reads "<1h" ("59m" is 4 dp wider). The app icon's bars are
  rounded.
- Added the opt-in desktop push trial with a 15-minute hold. Polling retains the saved
  cadence and is the default. The watch publishes selectively, renews persistent waiting
  data before expiry, and requests fresh readings on tile entry. The review added ordered
  snapshots, isolated wait-loop cancellation and epoch-aware latency reporting.
- Antigravity session discovery now recognizes app and IDE store locks as well as CLI locks.
  Antigravity clients share the existing project guide and status notes through `GEMINI.md`.

## 2026-11-29

- Still: the next alarm moved to the top line (a waiting agent covers it), the bottom of the
  dial is now empty, the current temperature is lighter, today's high/low is much brighter
  (alpha 150 → 225) and three sizes larger (23 → 29), and unmapped weather conditions get a
  partly-cloudy icon instead of a gap.
- Measured on the watch: status icons sit in a ~25 px circle at the top (450 px canvas: x
  213–236, y 7–30); the ongoing-activity chip covers about x 155–295, y 369–440 and is
  see-through, so face content under it shows. Details in the Still notes.
- Still: dropped the face's own timer text, which showed through the system's timer chip.
  Phone timers never reach the watch's Clock complication, on Samsung or Pixel phones.
- Desktop: saved-reset ticks stop at three; the "+" marker for a fourth looked like a glitch.
- The Android companion builds in the `pixel-watch/` Gradle build (AGP 9.5, mise); the
  separate Gradle 8.13 build and its `/tmp` toolchain are gone. Took about 12 min.
- Retired the Slate and Meridian faces, the early mockups and the audit (tag
  `pixel-watch-import`); `pixel-watch/` moved into the repository.
- Phone polling uses exact alarms plus a short wakelock; Handler delays had stalled while the
  CPU slept, which explains a 6-minute stale reading.
- Event logs on the desktop, phone and watch, merged by `scripts/device_log.py`.
- Still fonts about 12% larger; the time stays at 150.

## 2026-11-28

- Still face added; it replaced Slate. Health and Weather tiles and the drawer app built.

## Earlier

- 2026-11-20: consolidated on Rust; runtime efficiency; ai_usage polish.
- 2026-10-21: dashboard ported to Rust (Python is on the `python-final` tag).
- 2026-09-23 to 09-26: the dashboard, its layouts, agent tracking, Antigravity usage.
