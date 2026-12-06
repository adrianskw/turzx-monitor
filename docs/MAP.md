# Repository Map

Concise architecture, routing, and progress-tracking guide for agents. Keep code rules in
[CLAUDE.md](../CLAUDE.md) / [pixel-watch/CLAUDE.md](../pixel-watch/CLAUDE.md) and design
rationale in [DESIGN.md](DESIGN.md); keep this file scannable.

## Doc roles and reading order

| Read | Purpose | Update rule |
|---|---|---|
| [STATUS.md](STATUS.md) | What runs on devices now, open work, unchecked items | Rewrite affected lines in place |
| [MAP.md](MAP.md) | System map, task router, file inventory, audit tracker | Update when adding modules, scripts, or workflows |
| [CLAUDE.md](../CLAUDE.md) | Rust/Android build, preview, memory, safety rules | Update when toolchain/invariants change (`GEMINI.md` imports it) |
| [pixel-watch/CLAUDE.md](../pixel-watch/CLAUDE.md) | Watch face, tiles, ADB `watch` helper, Wear gotchas | Update when watch workflow/skills change |
| [DESIGN.md](DESIGN.md) | Rev C protocol quirks, render pipeline, visual rules | Update when hardware/visual contracts change |
| [LOG.md](LOG.md) | Short dated history (newest first) | Append one-line entry on completed work |
| [PLAN-push.md](PLAN-push.md) | Rollout and measurement plan for desktop push | Check off / revise during device validation |
| [AUDIT.md](AUDIT.md) | 2026-12-02 deep technical audit (issues + improvement roadmap) | Refresh or prune resolved items after major passes |

## System data flow

```text
Desktop collectors (/proc, /sys, NVML dlopen, Open-Meteo, codex app-server, agy, Claude Code status line, claude.ai (browser login),
                    Claude / Codex / Antigravity session logs in src/agentlog.rs)
   │
   ▼
turzx Rust daemon (src/app.rs · fixed 4-thread WorkerPool · layouts/*.toml · theme hot-reload)
   ├──► USB 5" screen (src/driver.rs, rev C 1d6b:0106) + session follow (src/session.rs)
   └──► HTTPS :8640 feed (src/companion.rs: /v1/snapshot, /v1/wait; cert pin + token in .turzx-phone/)
           │
           ▼
        Phone app & home widget (android/app: DesktopData, LiveWidgetRefresh, UsagePanel, UsageWidget)
           │  Wear Data Layer (/turzx/snapshot, /turzx/refresh)
           ▼
        Watch companion (android/wear: UsageTile, AgentsTile, WaitingComplication, AgentsComplication)
           │  Short-text complication (slot 3)
           ▼
        Still watch face (pixel-watch/watchfaces/still/src/main/res/raw/watchface.xml)

Standalone watch apps (pixel-watch/apps): Health (tile 1), Weather (tile 2), Launcher (unused)
Cross-device event trace: desktop $XDG_STATE_HOME/turzx/events.log + phone/watch files/events.log
   └─ merged by scripts/device_log.py
```

## Task router

| To change… | Edit | Verify with |
|---|---|---|
| Desktop layout / spacing | `layouts/{compact5,default,dense-vertical}.toml` | `python3 scripts/preview.py --show` (live service hot-reloads TOML) |
| Desktop widget / helper / credits | `src/widgets/<name>.rs`, `src/widgets/mod.rs`, `src/theme.rs`, `src/agentlog.rs`, `scripts/claude_statusline.py`, `scripts/claude_resets.py` | `cargo clippy --all-targets -- -D warnings && cargo test --release && /usr/bin/python3 -m unittest discover tests` + `scripts/preview.py` |
| USB protocol / wake / session follow | `src/driver.rs`, `src/session.rs`, `src/app.rs`, `70-turzx.rules` | `cargo build --release && systemctl --user restart turzx` + `journalctl --user -u turzx` |
| Desktop feed / push protocol | `src/companion.rs`, `android/common/.../{UsageSnapshot,RefreshCadence,WatchLink}.java`, `android/app/.../{DesktopData,LiveWidgetRefresh,WidgetRefresh}.java` | `cargo test --release`, Gradle `:android:common:testDebugUnitTest :android:app:assembleDebug :android:app:lintDebug`, `scripts/device_log.py` |
| Phone UI / home-screen widget | `android/app/.../{MainActivity,UsagePanel,UsageWidget}.java`, `android/app/src/main/res/`, `android/common/.../ResetCredits.java` | Gradle `:android:common:testDebugUnitTest :android:app:assembleDebug :android:app:lintDebug` + `turzx-phone` AVD/device |
| Watch companion tiles / complications | `android/wear/.../{WatchTileLayout,TurzxTile,AgentComplication,WatchStore,WatchSnapshotListener,WatchText}.java`, `android/common/.../ResetCredits.java` | `scripts/tile_preview.py` (ink ≤ 114 dp), Gradle `:android:wear:assembleDebug :android:wear:lintDebug`, `pixel-watch/scripts/watch install android/wear` |
| Still watch face | `pixel-watch/watchfaces/still/src/main/res/raw/watchface.xml` | `watch validate watchfaces/still && watch face watchfaces/still && watch shot still` (+ AOD) |
| Standalone watch apps / tiles | `pixel-watch/apps/{health,weather}/src/main/java/com/adrianskw/watch/...` | `watch install apps/<name>`, `watch tile apps/<name> <Service>`, `watch shot <name>` |
| Shared weather / alarm icons | `pixel-watch/design/icons/{weather_icons.py,still_icons.py}` | Regenerate `--face` / `--app` assets + face/app screenshot |
| Timing / push / Doze delays | `scripts/device_log.py [--since 1d] [--grep ...]` | Inspect merged hop latencies & gaps |
| Whole-repo check (audits) | — | `cargo clippy --all-targets -- -D warnings && cargo test --release && /usr/bin/python3 -m unittest discover tests`, then in `pixel-watch/`: `mise exec -- ./gradlew lint test assembleDebug` (about 30 s warm) |

## Module index (~21.3k LOC across 71 source, script, and test files)

- **Desktop Rust (`src/`, 25 files, ~14.8k LOC):**
  - Core: `main.rs`, `app.rs` (~1.4k: loop, 4-thread `WorkerPool`, diffing, RSS watchdog), `driver.rs` (rev C USB + 5 s settle), `companion.rs` (~1.0k: HTTPS `/v1/snapshot` & `/v1/wait`, one accept thread with a 3 s read deadline, ≤ 8 waiter threads), `agentlog.rs` (~1.4k: incremental Claude/Codex/Antigravity session & token log), `session.rs` (Hyprland socket + `omarchy-shell`), `theme.rs` (~1.1k), `draw.rs` (~1.1k), `img.rs`, `text.rs`, `sys.rs`, `sun.rs`, `widget.rs`, `util.rs` (`run`: deadline, bounded output, process-group kill), `log.rs`, `sample.rs`.
  - Widgets (`src/widgets/`): `mod.rs` (11 kinds), `agents.rs` (~1.6k), `ai_usage.rs` (~1.4k), `clock.rs` (~1.1k: `Clock`, `ClockWeather`), `weather.rs` (`Weather`, `Forecast`), `cpu.rs`, `gpu.rs` (NVML `dlopen`), `memory.rs` (`Memory`, `Network`), `burn.rs`.
  - Config & assets: `layouts/` (`compact5` active, `default`, `dense-vertical`), `assets/` (embedded PNGs), `contrib/turzx.service`, `70-turzx.rules`.
- **Android companion (`android/`, 25 Java files, ~4.0k LOC + 3 JVM test files; built in `pixel-watch/` as `:android:{common,app,wear}`):**
  - `android/common` (5 files, 549 LOC): `UsageSnapshot`, `ResetCredits`, `RefreshCadence`, `EventLog`, `WatchLink`, shared `res/` (`dev.turzx.usage.common.R`). JVM tests in `src/test` (JUnit 4 + `org.json`, since Android's is a stub off the device): `UsageSnapshotTest` (feed-shaped fixture; also the phone's watch-push change checks), `RefreshCadenceTest` (also the push timing, clock set back), `ResetCreditsTest`.
  - `android/app` (8 files, ~2.1k LOC): `DesktopData` (TLS pin/session reuse, backoff, cache, watch sync), `LiveWidgetRefresh` (FGS `/v1/wait` loop & exact-alarm poll fallback), `UsagePanel`, `MainActivity`, `WidgetRefresh` (JobScheduler), `UsageWidget`, `WatchSync`, `WatchRequests`.
  - `android/wear` (12 files, ~1.3k LOC): `WatchTileLayout` (shared Usage/Agents grid), `TurzxTile` (`UsageTile`, `AgentsTile`), `AgentComplication` (`AgentsComplication`, `WaitingComplication`), `WatchStore`, `WatchSnapshotListener`, `WatchText`, `RefreshReceiver`, `WatchActivity` (disabled in manifest).
- **Pixel Watch standalone (`pixel-watch/`, 12 Kotlin files, ~1.3k LOC + WFF XML):**
  - `watchfaces/still/` (only active face, WFF v4, 450×450 canvas; see [still/README.md](../pixel-watch/watchfaces/still/README.md)).
  - `apps/health/` (5 files, 541 LOC: `HealthTileService`, `Recorder`, `HealthLog`, `MainActivity`, `Permissions`; JVM test `HealthLogTest`: local-clock buckets on DST days, the 40-step moving rule).
  - `apps/weather/` (4 files, 559 LOC: `Forecast`, `WeatherTileService`, `MainActivity`, `Format`; JVM test `ForecastTest`: past hours/days drop off, stale-forecast high/low, every weather code has an icon).
  - `apps/launcher/` (3 files, 215 LOC: `Favorites`, `FavoritesTileService`, `MainActivity` — installed, unused).
  - Build & helpers: `settings.gradle.kts` (auto-discovers `watchfaces/*`, `apps/*`, `../android`), `gradle/libs.versions.toml`, `scripts/watch`, `scripts/bootstrap.sh`, `design/icons/`, `.claude/skills/{watch,watchface,wear-app}`.
- **Scripts & tests (`scripts/`, `tests/`, 6 Python files, 870 LOC):**
  - `scripts/preview.py`, `scripts/tile_preview.py`, `scripts/device_log.py`, `scripts/phone_pair.py`, `scripts/claude_statusline.py`, `scripts/claude_resets.py`, `tests/test_claude_resets.py`.

## Key invariants and gotchas

- **One Gradle build (`pixel-watch/`):** run via `mise exec -- ./gradlew …` (JDK 21, Gradle 9.9, AGP 9.5, compileSdk 37). `:android:app` and `:android:wear` share `applicationId = "dev.turzx.usage"` and must be signed on the same machine for Wear Data Layer sync.
- **Non-transitive R classes:** in Android code, reference shared `:android:common` resources as `dev.turzx.usage.common.R`.
- **Secrets & location:** keep `.turzx-phone/` (TLS cert/key/bearer token), signing keys, and user `TURZX_LATITUDE`/`TURZX_LONGITUDE` private.
- **Safe screen control:** stop manual runs with `pkill -x turzx` (never `pkill -f`), and avoid killing hardware runs mid-transfer.
- **Memory budget:** fixed 4-thread pool, reusable scratch/USB buffers, capped caches, midnight trim, 400 MB RSS watchdog.
- **Git archive tags:** `python-final` (retired Python dashboard + `cubs`), `1fcea65` (`compact`–`compact4` layouts), `pixel-watch-import` (retired Slate/Meridian faces, early mockups, 2026-11 audit).

## Audit and iterative improvement tracker

- **Immediate device verification ([STATUS.md](STATUS.md), [PLAN-push.md](PLAN-push.md)):** install the updated phone/watch companion, Still, Health, and Weather APKs (including the 2026-12-04 audit fixes built in the checkout) onto the real phone & watch; run Doze + 24-hour comparison; verify Health `lastMove` after a walk; bump `versionCode`/`versionName` when cutting a release.
- **Product backlog ([STATUS.md](STATUS.md)):** align Still vs Weather tile source (`apps/weather` complication), full-day `HealthRecorder` audit + detail screen, optional phone-timer relay and Health Connect bridge.
- **Last audit ([AUDIT.md](AUDIT.md), verified 2026-12-04):** clippy 0 warnings, 41 Rust + 4 Python + 17 JVM tests pass, and `./gradlew lint test assembleDebug` passes cleanly (0 lint errors). Fixed all 13 P0 findings (Antigravity plan-execute `4 Neon Orchestrator` -> `4 Hydrogen` mislabeling & `open_agy()` DB locks, Health `lastMove` & midnight bucket-0 spillover, phone `receipt` WakeLock / `cancelActiveWait` / polling backoff / settings switches / pairing dialog, Watch `RefreshReceiver`/`WatchStore`/`TurzxTile`/`AgentComplication`, Watch Weather off-main-thread HTTP / `CancellationSignal` / stale fallback, Still `slot_alarm="EMPTY"`, desktop `WorkerPool` join & driver guards, GPU `Device` enum & `OnceLock` NVML, `ClockWeather` `weather_interval` & `Drop` guard, widget bounds, `codex_delta` & `scan_agy` mtime retry, `70-turzx.rules` `0525:a4a7`, `watch memory` `grep -zoP`). Remaining accepted lint warnings: `OldTargetApi` (`:android:app`), `NotShrinkingResources` (`apps/{health,weather,launcher}`), and `WearRecents` (`apps/health`, `apps/launcher`).
- **Code & repo hygiene (small → medium):**
  - *Deprecated Wear tile APIs*: `Image.Builder()` / `setResourceId(String)` (protolayout 1.4 prefers inline `ImageResource`s) in `WatchTileLayout`, and `TileService.onTileEnterEvent` (tiles 1.6: `onRecentInteractionEventsAsync`) in `TurzxTile`. Migrate with `tile_preview.py` renders, then a watch check; the tile-entry refresh timing must survive.
  - *Phone target SDK*: `android/app` targets an older SDK than `compileSdk` 37 (lint `OldTargetApi`); raising it needs a pass over the new platform behaviours on the phone.
  - *Feed residue*: a client that reconnects nonstop can still delay each phone request by up to the 3 s deadline (the accept thread serves one handshake at a time). Fine on a private address; a small handshake pool would remove it.
  - *Retire or fix dormant watch code*: `android/wear/.../WatchActivity.java` (264 LOC, disabled due to black-tile bug) and `pixel-watch/apps/launcher` (215 LOC, unused).
  - *Large Rust modules*: `widgets/agents.rs` (1.6k), `widgets/ai_usage.rs` (1.4k), `agentlog.rs` (1.4k), and `app.rs` (1.4k) make up ~40% of `src/` — extract focused helpers rather than growing them further.
  - *Local cleanup*: `pixel-watch/shots/` (gitignored, 51 PNGs) holds old preview/face shots ready to prune anytime; external `pixel-watch` symlink/backup and retired faces on the watch are tracked in [STATUS.md](STATUS.md).
