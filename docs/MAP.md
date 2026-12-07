# Repository Map

Concise architecture, routing, and progress-tracking guide for agents. Keep code rules in
[CLAUDE.md](../CLAUDE.md) / [pixel-watch/CLAUDE.md](../pixel-watch/CLAUDE.md) and design
rationale in [DESIGN.md](DESIGN.md); see [docs/README.md](README.md) for the doc index.

## Doc roles and reading order

| Read | Purpose | Update rule |
|---|---|---|
| [README.md](README.md) | Concise index of docs and preview PNGs in `docs/` | Update when adding/removing docs |
| [STATUS.md](STATUS.md) | What runs on devices now, open work, unchecked items | Rewrite affected lines in place |
| [MAP.md](MAP.md) | System map, task router, module inventory, audit tracker | Update when adding modules, scripts, or workflows |
| [CLAUDE.md](../CLAUDE.md) | Rust/Android build, preview, memory, safety rules | Update when toolchain/invariants change (`GEMINI.md` imports it) |
| [pixel-watch/CLAUDE.md](../pixel-watch/CLAUDE.md) | Watch face, tiles, ADB `watch` helper, Wear gotchas | Update when watch workflow/skills change |
| [DESIGN.md](DESIGN.md) | Rev C protocol quirks, render pipeline, visual rules | Update when hardware/visual contracts change |
| [TESTING.md](TESTING.md) | Suite commands, behavior coverage, and device checks | Update when coverage or test setup changes |
| [LOG.md](LOG.md) | Short dated history (newest first) | Append entry on completed work |
| [PLAN-push.md](PLAN-push.md) | Rollout and measurement plan for desktop push | Check off / revise during device validation |
| [AUDIT.md](AUDIT.md) | 2026-12-06 technical audit (fixed bugs, open findings, roadmap) | Refresh after major audit or remediation passes |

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
           │  Wear Data Layer (/turzx/watch/v1/snapshot, /turzx/watch/v1/refresh)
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
| Desktop feed / push protocol | `src/companion.rs`, `android/common/.../{UsageSnapshot,RefreshCadence,WatchLink}.java`, `android/app/.../{DesktopData,LiveWidgetRefresh,WidgetRefresh}.java` | `cargo test --release`, Gradle `:android:common:testDebugUnitTest :android:app:testDebugUnitTest :android:app:lintDebug`, `scripts/device_log.py` |
| Phone UI / home-screen widget | `android/app/.../{MainActivity,UsagePanel,UsageWidget}.java`, `android/app/src/main/res/`, `android/common/.../ResetCredits.java` | Gradle `:android:common:testDebugUnitTest :android:app:testDebugUnitTest :android:app:assembleDebug :android:app:lintDebug` + `turzx-phone` AVD/device |
| Watch companion tiles / complications | `android/wear/.../{WatchTileLayout,TurzxTile,AgentComplication,WatchStore,WatchSnapshotListener,WatchText}.java`, `android/common/.../ResetCredits.java` | `scripts/tile_preview.py` (ink ≤ 114 dp), Gradle `:android:wear:testDebugUnitTest :android:wear:assembleDebug :android:wear:lintDebug`, `pixel-watch/scripts/watch install android/wear` |
| Still watch face | `pixel-watch/watchfaces/still/src/main/res/raw/watchface.xml` | `/usr/bin/python3 -m unittest tests/test_still_watchface.py`, `watch validate watchfaces/still && watch face watchfaces/still && watch shot still` (+ AOD) |
| Standalone watch apps / tiles | `pixel-watch/apps/{health,weather,launcher}/src/main/java/com/adrianskw/watch/...` | Gradle `:apps:{health,weather,launcher}:testDebugUnitTest`, `watch install apps/<name>`, `watch tile apps/<name> <Service>`, `watch shot <name>` |
| Shared weather / alarm icons | `pixel-watch/design/icons/{weather_icons.py,still_icons.py}` | `/usr/bin/python3 -m unittest tests/test_watch_icons.py` + regenerate `--face` / `--app` assets |
| Timing / push / Doze delays | `scripts/device_log.py [--since 1d] [--grep ...]` | Inspect merged hop latencies & gaps |
| Whole-repo check (audits) | — | `cargo clippy --all-targets -- -D warnings && cargo test --release && /usr/bin/python3 -m unittest discover tests -v`, then in `pixel-watch/`: `mise exec -- ./gradlew lint test assembleDebug` |

## Module index (98 files, 27,390 LOC across code, scripts, XML, and tests)

- **Desktop Rust (`src/`, 25 files, 17,980 LOC):**
  - Core (16 modules, all unit-tested): `main.rs`, `app.rs` (loop, 4-thread `WorkerPool`, diffing, RSS watchdog), `driver.rs` (rev C USB + 5 s settle), `companion.rs` (HTTPS `/v1/snapshot` & `/v1/wait`, 3 s read/write deadlines, ≤ 8 waiter threads), `agentlog.rs` (incremental Claude/Codex/Antigravity session & token log), `session.rs` (Hyprland socket + `omarchy-shell`), `theme.rs`, `draw.rs`, `img.rs`, `text.rs`, `sys.rs`, `sun.rs`, `widget.rs`, `util.rs` (`run`: deadline, bounded output, process-group kill), `log.rs`, `sample.rs`.
  - Widgets (`src/widgets/`, 9 files, all 11 kinds tested): `mod.rs`, `agents.rs`, `ai_usage.rs`, `clock.rs` (`Clock`, `ClockWeather`), `weather.rs` (`Weather`, `Forecast`), `cpu.rs`, `gpu.rs` (NVML `dlopen`), `memory.rs` (`Memory`, `Network`), `burn.rs`.
  - Config & assets: `layouts/` (`compact5` active, `default`, `dense-vertical`), `assets/` (embedded PNGs), `contrib/turzx.service`, `70-turzx.rules`.
- **Android companion (`android/`, 36 Java files main+test, 5,135 LOC; built in `pixel-watch/` as `:android:{common,app,wear}`):**
  - `android/common` (10 files, 1,135 LOC): `UsageSnapshot`, `ResetCredits`, `RefreshCadence`, `EventLog`, `WatchLink`, shared `res/` (`dev.turzx.usage.common.R`); 30 JVM tests across 5 suites.
  - `android/app` (10 files, 2,355 LOC): `DesktopData`, `LiveWidgetRefresh`, `UsagePanel`, `MainActivity`, `WidgetRefresh`, `UsageWidget`, `WatchSync`, `WatchRequests`; 4 JVM tests (`DesktopDataTest`, `UsagePanelLayoutTest`).
  - `android/wear` (16 files, 1,645 LOC): `WatchTileLayout`, `TurzxTile` (`UsageTile`, `AgentsTile`), `AgentComplication` (`AgentsComplication`, `WaitingComplication`), `WatchStore`, `WatchSnapshotListener`, `WatchText`, `RefreshReceiver`, `WatchActivity` (disabled in manifest); 8 JVM tests across 4 suites.
- **Pixel Watch standalone (`pixel-watch/`, 17 Kotlin files main+test 1,734 LOC + 349 LOC WFF XML + 4 scripts/icon files 311 LOC):**
  - `watchfaces/still/` (only active face, WFF v4, 450×450 canvas; see [still/README.md](../pixel-watch/watchfaces/still/README.md)).
  - `apps/health/` (`HealthTileService`, `Recorder`, `HealthLog`, `MainActivity`, `Permissions`; 8 JVM tests across `HealthLogTest`, `HealthTileFormatTest`).
  - `apps/weather/` (`Forecast`, `WeatherTileService`, `MainActivity`, `Format`; 7 JVM tests across `ForecastTest`, `FormatTest`).
  - `apps/launcher/` (`Favorites`, `FavoritesTileService`, `MainActivity` — installed, unused; 2 JVM tests in `FavoritesTest`).
  - Build & helpers: `settings.gradle.kts`, `gradle/libs.versions.toml`, `scripts/watch`, `scripts/bootstrap.sh`, `design/icons/`, `.claude/skills/{watch,watchface,wear-app}`.
- **Scripts & tests (`scripts/` 6 files 1,098 LOC; `tests/` 9 files 783 LOC):**
  - `scripts/preview.py`, `scripts/tile_preview.py`, `scripts/device_log.py`, `scripts/phone_pair.py`, `scripts/claude_statusline.py`, `scripts/claude_resets.py`.
  - `tests/`: 9 test modules (35 tests) covering all 6 scripts plus `pixel-watch/scripts/watch`, `design/icons/`, and `watchfaces/still/`. See [TESTING.md](TESTING.md).

## Key invariants and gotchas

- **One Gradle build (`pixel-watch/`):** run via `mise exec -- ./gradlew …` (JDK 21, Gradle 9.9, AGP 9.5, compileSdk 37). `:android:app` and `:android:wear` share `applicationId = "dev.turzx.usage"` and must be signed on the same machine for Wear Data Layer sync.
- **Non-transitive R classes:** in Android code, reference shared `:android:common` resources as `dev.turzx.usage.common.R`.
- **Secrets & location:** keep `.turzx-phone/` (TLS cert/key/bearer token), signing keys, and user `TURZX_LATITUDE`/`TURZX_LONGITUDE` private.
- **Safe screen control:** stop manual runs with `pkill -x turzx` (never `pkill -f`), and avoid killing hardware runs mid-transfer.
- **Memory budget:** fixed 4-thread pool, reusable scratch/USB buffers, capped caches, midnight trim, 400 MB RSS watchdog.
- **Git archive tags:** `python-final` (retired Python dashboard + `cubs`), `1fcea65` (`compact`–`compact4` layouts), `pixel-watch-import` (retired Slate/Meridian faces, early mockups, 2026-11 audit).

## Audit and iterative improvement tracker

- **Last audit ([AUDIT.md](AUDIT.md), verified 2026-12-06):** clippy 0 warnings, **119** Rust + **35** Python + **56** JVM tests (**210** total, 0 fail), and `./gradlew lint test assembleDebug` passes with 0 lint errors. Closed P0/P1 findings from the full-repo pass (byte-249 partial update delimiter, FreeType negative-pitch blit, `companion` 3 s write timeout, `theme` reload resets & digit cap, `img`/`draw`/`util`/`widget`/`app`/`cpu`/`memory`/`network`/`ai_usage`/`agents` guards, `claude_resets` curl quoting & DB resilience, `device_log` sentinel/XDG fixes, `preview` atomic replace, `tile_preview` online/`pm path`/`--stop`, `pixel-watch/scripts/watch` `a()` + offline `.watch-serial` + `connect` + `gradle_path`, `still_icons` `main()` guard, `EventLog` rotation delete, `DesktopData` JDK Base64, `UsagePanel` div-by-zero guard, `Health` API 33–35 `BODY_SENSORS` permission) and expanded automated tests across all modules.
- **Immediate device verification ([STATUS.md](STATUS.md), [PLAN-push.md](PLAN-push.md)):** install the updated phone APK (including 2026-12-06 red-`99%` + audit fixes) onto the S26 Ultra; run Doze + 24-hour comparison; verify Still alarm/agent overlap & waiting `TimeRange` expiry; verify Health `lastMove` after a walk.
- **Open architectural & product items (see [AUDIT.md](AUDIT.md#3-open--architectural-findings-unchanged-in-this-pass)):**
  - *Wear/Android deprecation & Doze:* `LiveWidgetRefresh` `AlarmManager` Doze backoff + `STORE_LOCK` decoupling; `WatchTileLayout` inline `ImageResource` (`protolayout 1.4`) & `TurzxTile` `onRecentInteractionEventsAsync` (`tiles 1.6`); phone `targetSdk = 37` pass; delete vs fix dormant `WatchActivity` and `apps/launcher`.
  - *Desktop cleanup:* `ClockWeather` `WorkerPool` fetch, parallel `ai_usage` polling & live cached countdowns, `agentlog.rs` read cap & modularization, `compact5.toml` inert option cleanup.
  - *Pixel Watch apps/face:* Unified `apps/weather` complication for Still (`68°` vs `62°`), non-blocking `WeatherTileService`, `Health` HR accuracy filtering & compose detail screen.
