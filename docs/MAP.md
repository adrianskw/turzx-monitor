# Repository map

Where everything lives, how data moves, and where to make a change. Code rules are in
[CLAUDE.md](../CLAUDE.md) and [pixel-watch/CLAUDE.md](../pixel-watch/CLAUDE.md), the reasons
behind the design in [DESIGN.md](DESIGN.md), and the doc index in [README.md](README.md).
Counts verified 2026-12-09.

## Docs and when to update them

| Doc | Holds | Update when |
|---|---|---|
| [STATUS.md](STATUS.md) | What runs on each device, open work, what hasn't been seen on hardware | Something is installed, finished or found; rewrite lines in place |
| [MAP.md](MAP.md) | This file: data flow, task router, code map | A module, script or workflow is added, moved or removed |
| [DESIGN.md](DESIGN.md) | Protocol quirks, render pipeline, visual rules, widget notes | A hardware or visual contract changes |
| [TESTING.md](TESTING.md) | Suite commands and what each suite covers | Coverage or test setup changes |
| [LOG.md](LOG.md) | One line per finished change, newest first | Every finished change |
| [PLAN-push.md](PLAN-push.md) | Desktop push design and its device trial | Trial steps are run or the design changes |
| [AUDIT.md](AUDIT.md) | The 2026-12-06 audit: fixes, open findings, roadmap | After an audit or when an open finding is closed |
| [CLAUDE.md](../CLAUDE.md) | Build, preview, safety and memory rules for agents (`GEMINI.md` imports it) | Toolchain or invariants change |
| [pixel-watch/CLAUDE.md](../pixel-watch/CLAUDE.md) | Watch faces, tiles, the `watch` helper, Wear OS gotchas | The watch workflow changes |
| [android/README.md](../android/README.md) | Phone app, widget and watch companion: build, pairing, behaviour | Companion behaviour changes |

## Data flow

```text
Desktop sources
  /proc, /sys (sys.rs) · NVML via dlopen (gpu.rs) · Open-Meteo (weather.rs)
  codex app-server · agy -p /usage · ~/.cache/turzx/claude-limits.json (claude_statusline.py)
  claude.ai saved resets (claude_resets.py) · Claude/Codex/Antigravity session logs (agentlog.rs)
        │
        ▼
turzx (src/app.rs): layout TOML + theme, 4-thread WorkerPool, deadline loop, dirty-rect diff
  ├─► Turzx 5" over USB serial (driver.rs, rev C), dimmed/off with the session (session.rs)
  └─► HTTPS :8640 (companion.rs): /v1/snapshot and /v1/wait, pinned cert + token in .turzx-phone/
        │
        ▼
Phone app and widget (android/app): DesktopData, LiveWidgetRefresh, UsagePanel, UsageWidget
        │  Wear Data Layer: /turzx/watch/v1/snapshot (phone→watch), /turzx/watch/v1/refresh (watch→phone)
        ▼
Watch companion (android/wear): Usage and Agents tiles, Waiting and Agents complications
        │  short-text complication
        ▼
Still watch face (pixel-watch/watchfaces/still): waiting agent over the alarm line

Standalone watch apps (pixel-watch/apps): Health (tile 1), Weather (tile 2), Launcher (not installed)
Event logs: desktop $XDG_STATE_HOME/turzx/events.log, phone and watch files/events.log,
            merged by scripts/device_log.py
```

## Task router

| To change… | Edit | Check with |
|---|---|---|
| Desktop layout or spacing | `layouts/*.toml` | `/usr/bin/python3 scripts/preview.py -l compact5 --show`; the service hot-reloads TOML |
| A desktop widget | `src/widgets/<name>.rs`, helpers in `src/theme.rs` | `cargo clippy --all-targets -- -D warnings`, `cargo test --release`, a preview |
| Usage sources or saved resets | `src/widgets/ai_usage.rs`, `scripts/claude_statusline.py`, `scripts/claude_resets.py` | Rust tests, `/usr/bin/python3 -m unittest discover tests`, `scripts/preview.py --live 8` |
| Agent sessions and tokens | `src/agentlog.rs`, `src/widgets/agents.rs` | `cargo test --release agentlog`, `TURZX_SAMPLE_AGENTS=5` sample preview |
| USB protocol, wake, session following | `src/driver.rs`, `src/session.rs`, `src/app.rs`, `70-turzx.rules` | Rust tests, then `cargo build --release && systemctl --user restart turzx` and `journalctl --user -u turzx` |
| Phone feed or push | `src/companion.rs`; `android/common/.../{UsageSnapshot,RefreshCadence,WatchLink}.java`; `android/app/.../{DesktopData,LiveWidgetRefresh,WidgetRefresh}.java` | Rust tests, Gradle `:android:common:test :android:app:test`, `scripts/device_log.py` |
| Phone app or widget look | `android/app/.../{MainActivity,UsagePanel,UsageWidget}.java`, `android/app/src/main/res/` | Gradle `:android:app:lintDebug :android:app:assembleDebug`, the `turzx-phone` AVD, then the phone |
| Watch tiles and complications | `android/wear/.../{WatchTileLayout,TurzxTile,AgentComplication,WatchStore,WatchText}.java` | `scripts/tile_preview.py` (ink within 114 dp), Gradle `:android:wear:test`, `watch install android/wear` |
| Still face | `pixel-watch/watchfaces/still/src/main/res/raw/watchface.xml` | `/usr/bin/python3 -m unittest tests/test_still_watchface.py`, `watch validate watchfaces/still`, `watch face`, `watch shot` (and AOD) |
| Health, Weather or Launcher tile | `pixel-watch/apps/<name>/src/main/java/com/adrianskw/watch/<name>/` | Gradle `:apps:<name>:test`, `watch install apps/<name>`, `watch tile apps/<name> <Service>` |
| Weather or alarm icons | `pixel-watch/design/icons/{weather_icons.py,still_icons.py}` | `/usr/bin/python3 -m unittest tests/test_watch_icons.py`, regenerate with `--face` / `--app` |
| Update timing and Doze | `scripts/device_log.py [--since 1d] [--grep …]` | The merged timeline's hop latencies and gaps |
| Everything | | The four commands in [TESTING.md](TESTING.md#run-the-suites) |

## Code map

213 tracked text files (242 with images). Lines include unit tests; Rust tests sit in each file's `mod tests`.

### Desktop (`src/`, Rust, 18,036 lines, 120 tests)

| File | Lines | Tests | Role |
|---|---|---|---|
| `main.rs` | 260 | 2 | CLI (`parse_args`), signal handlers, `--list`, preview or hardware run |
| `app.rs` | 1,587 | 11 | Layout loading and validation, `WorkerPool` (4 threads), deadline loop, dirty-rectangle flush, full repaints, layout and theme hot-reload, session modes, night brightness, hourly `malloc_trim`, 400 MB RSS watchdog |
| `driver.rs` | 903 | 8 | `TurzxDisplay`: port discovery by serial and vid:pid, 5 s settle, HELLO, full frames, partial updates and `needReSend`; `PreviewDisplay` writes PNGs |
| `companion.rs` | 1,157 | 9 | Phone feed: TLS (rustls), bearer token, `/v1/snapshot`, `/v1/wait` long polls (8 waiters at most), revisions, waiting debounce, 3 s read and write deadlines |
| `agentlog.rs` | 1,963 | 12 | `TokenLog`: reads new bytes of Claude Code and Codex session logs, Antigravity presence locks and conversation databases (protobuf); sessions, titles, models, context, token burn; shrinks at midnight |
| `session.rs` | 214 | 4 | `Mode` (on, dim, off) from Hyprland's socket and `omarchy-shell lock isLocked` |
| `theme.rs` | 1,223 | 4 | Omarchy palette, fonts (fontconfig), capped font and icon caches, `D` drawing context: `bar`, `stat_line`, `fields_right`, `sparkline`, `icon`, `text_right`; digit-capped formatters `capped`, `pct_text`, `temp_text`, `watts_text` |
| `text.rs` | 376 | 3 | FreeType and raqm text shaping and glyph blits |
| `draw.rs` | 1,123 | 2 | Lines, rounded rectangles, polygons, arcs and ellipses |
| `img.rs` | 606 | 3 | `Image`: crop, paste, blend, diff bounding box, resize, rotate, PNG |
| `sys.rs` | 250 | 3 | `/proc` and `/sys` readers: CPU times, memory, network counters, hwmon temperatures |
| `sun.rs` | 106 | 2 | Sun elevation, sunrise and sunset, for `night_brightness` and the clock's sun line |
| `widget.rs` | 212 | 2 | `Widget` trait and `Opts` option parsing (`interval`, `smooth`) |
| `util.rs` | 439 | 11 | Time helpers; `run` and `run_session`: deadlines, 4 MB output cap, process-group kill |
| `log.rs` | 61 | 1 | Journal-style logging |
| `sample.rs` | 32 | 1 | The fixed clock for `--sample-data` |
| `widgets/mod.rs` | 72 | 1 | Widget registry (11 kinds) |
| `widgets/ai_usage.rs` | 2,090 | 18 | Claude, Codex and Antigravity 5h and 7d limits, pace ticks (`linear` or `workweek`), saved-reset ticks, `stacked`, `dense` and labelled arrangements, the phone's usage rows |
| `widgets/agents.rs` | 1,888 | 5 | Agent sessions: rows, status dots, waiting bell, context bars, grow, nudge, sleepy icons, the phone's agent rows |
| `widgets/clock.rs` | 1,211 | 5 | `Clock`, `ClockWeather` (time, date, sun line, weather in one or two cards) |
| `widgets/weather.rs` | 758 | 4 | Open-Meteo fetch and cache, `Weather`, `Forecast` |
| `widgets/cpu.rs` | 529 | 4 | Load, temperature, RAPL package power, core bars, inline RAM bar, history graph |
| `widgets/gpu.rs` | 425 | 2 | NVIDIA load, temperature, power and VRAM via NVML |
| `widgets/memory.rs` | 406 | 2 | `Memory` (RAM) and `Network` (rates over physical interfaces) |
| `widgets/burn.rs` | 145 | 1 | Token burn rate, cache-hit ring, today's total |

Also: `layouts/` (`compact5` active, `default`, `dense-vertical`), `assets/` (Claude, Codex and
agy logos, embedded), `contrib/turzx.service`, `70-turzx.rules`, `Cargo.toml`.

### Phone app and watch companion (`android/`, Java, built from `pixel-watch/`)

| Module | Main (files, lines) | Tests | Classes |
|---|---|---|---|
| `:android:common` | 5, 606 | 30 | `UsageSnapshot` (feed parsing, quota display rules, ordering), `RefreshCadence`, `ResetCredits`, `EventLog`, `WatchLink` (Data Layer paths); shared resources as `dev.turzx.usage.common.R` |
| `:android:app` | 8, 2,237 | 4 | `DesktopData` (pairing, fetch, cache, publishing to the watch), `LiveWidgetRefresh` (foreground service: `/v1/wait` push or exact-alarm polling), `WidgetRefresh` (job fallback), `MainActivity`, `UsagePanel` (one renderer for app and widget), `UsageWidget`, `WatchSync`, `WatchRequests` (refresh requests from the watch) |
| `:android:wear` | 12, 1,440 | 5 | `TurzxTile` with `UsageTile` and `AgentsTile`, `WatchTileLayout` (round tile grid), `AgentComplication` with `WaitingComplication` and `AgentsComplication`, `WatchStore` (cached reading), `WatchSnapshotListener`, `WatchText`, `RefreshReceiver`; `WatchActivity` is disabled in the manifest |

The phone app and watch companion are version 0.5.2 (code 15) and share the application ID
`dev.turzx.usage`, so both must be signed on the same machine.

### Pixel Watch (`pixel-watch/`)

| Part | Files, lines | Tests | Contents |
|---|---|---|---|
| `apps/health` | 5, 584 Kotlin | 8 | `HealthTileService` (live HR and steps, hourly chart, sitting line), `Recorder` (Health Services passive data, `BootReceiver`), `HealthLog` (15-minute buckets), `Permissions`, `MainActivity` |
| `apps/weather` | 4, 598 Kotlin | 8 | `Weather` in `Forecast.kt` (Open-Meteo, 20-minute cache), `WeatherTileService`, `Format`, `MainActivity` (full forecast) |
| `apps/launcher` | 3, 228 Kotlin | 2 | `Favorites`, `FavoritesTileService`, `MainActivity` (drawer); kept as a template, not installed |
| `watchfaces/still` | `watchface.xml`, 349 lines | Python | The only face, WFF v4 |
| `design/icons` | `weather_icons.py`, `still_icons.py`, 13 SVGs | Python | The one source of the weather and alarm icons |
| `scripts` | `watch` (device helper), `bootstrap.sh` | Python | Connect, install, tiles, screenshots, validation; toolchain setup |
| Build | `settings.gradle.kts`, `gradle/libs.versions.toml`, `mise.toml` | | JDK 21, Gradle 9.9, AGP 9.5, compileSdk 37; includes `../android` |

### Python tools (`scripts/`, 1,102 lines; `tests/`, 9 modules, 36 tests)

| Script | Does |
|---|---|
| `preview.py` | Renders a layout to a PNG (sample data by default, `--live`), crops and zooms, keeps an `imv` window open |
| `tile_preview.py` | Renders the watch tiles on a headless emulator from fixtures and measures ink reach |
| `claude_statusline.py` | Claude Code's status line command: saves the 5h and 7d limits for the desktop |
| `claude_resets.py` | Claude's saved resets from claude.ai with the browser's login cookies |
| `phone_pair.py` | Creates `.turzx-phone/` (certificate, key, token) and prints the pairing code |
| `device_log.py` | Pulls and merges the desktop, phone and watch event logs into one timeline |

## Invariants

- **One Gradle build** in `pixel-watch/`, run through `mise exec -- ./gradlew …`.
- **Non-transitive R classes:** shared resources are `dev.turzx.usage.common.R`.
- **Private:** `.turzx-phone/`, signing keys, browser cookies and the keyring key, and the
  user's location (`TURZX_LATITUDE`, `TURZX_LONGITUDE`, never in committed layouts).
- **The screen:** stop a manual run with `pkill -x turzx`, never `pkill -f`; don't kill a
  hardware run mid-transfer.
- **Memory:** fixed 4-thread pool, reused scratch and USB buffers, capped caches (128 fonts,
  64 icons, 256 faded icons), midnight shrink in `agentlog.rs`, hourly trim, 400 MB watchdog.
- **Archive tags:** `python-final` (Python dashboard and `cubs`), `1fcea65` (`compact` to
  `compact4` layouts), `pixel-watch-import` (retired faces, early mockups, the 2026-11 audit).

## Open engineering items

Full detail and a roadmap in [AUDIT.md](AUDIT.md#3-open--architectural-findings-unchanged-in-this-pass);
product work in [STATUS.md](STATUS.md#open-most-useful-first).

- **Desktop:** `clock_weather` fetches weather on its own thread rather than the pool;
  `ai_usage` polls providers one after another and its countdowns only advance when a fetch
  succeeds; `agentlog.rs` (1,963 lines) reads whole active logs without a cap; a few inert
  keys in `compact5.toml`.
- **Phone and watch:** push trial steps 2–3 in [PLAN-push.md](PLAN-push.md); Doze handling in
  `LiveWidgetRefresh`; `STORE_LOCK` held across Data Layer calls; deprecated tile APIs;
  `targetSdk` 36; decide on the disabled `WatchActivity` and `apps/launcher`.
- **Watch apps:** the Weather tile fetches synchronously; Health doesn't filter HR accuracy;
  Still's weather comes from the system, not `apps/weather`.
