# Technical Audit (2026-12-06)

Full-repository audit, remediation, and automated test expansion covering desktop Rust (`src/` and all 11 widget kinds in `src/widgets/`), Python/shell tooling (`scripts/`, `tests/`, `pixel-watch/scripts/`, `pixel-watch/design/icons/`), the Android phone & Wear companion (`android/`), Pixel Watch standalone apps & face (`pixel-watch/apps/`, `pixel-watch/watchfaces/still/`), and documentation (`docs/`). Audited on commit `c005bf3` plus the active 2026-12-06 checkout.

> **Since the audit (checked 2026-12-09).** The open findings in section 3 were re-checked
> against the code and still hold. The partial-update framing fix has dropped no partial
> updates in about 39 hours of screen time (700–1,150 a day before), and the audited build
> runs on the desktop, phone and watch. The suites have grown to 213 tests (120 Rust,
> 36 Python, 57 JVM); [TESTING.md](TESTING.md) has current counts and
> [MAP.md](MAP.md#code-map) current file sizes. The tables below are the 2026-12-06 snapshot.

---

## 1. Verified Baseline & Repository Inventory

**All automated checks verified after final edits on 2026-12-06:**

| Suite | Command | Result |
|---|---|---|
| Rust lint | `cargo clippy --all-targets -- -D warnings` | **0 warnings** |
| Rust unit & integration | `cargo test --release` | **119 passed, 0 failed** |
| Desktop release binary | `cargo build --release` | **Compiled cleanly** |
| Python tooling & assets | `/usr/bin/python3 -m unittest discover tests -v` | **35 passed, 0 failed** |
| Gradle lint, JVM tests & APKs | `cd pixel-watch && mise exec -- ./gradlew lint test assembleDebug` | **56 JVM tests passed, 0 failed, 0 lint errors** |
| **Total automated suite** | All suites combined | **210 tests passing** |

**Per-module JVM test counts (`TEST-*.xml`):**
- `:android:common`: **30** (`UsageSnapshotTest`, `RefreshCadenceTest`, `ResetCreditsTest`, `EventLogTest`, `WatchLinkTest`)
- `:android:app`: **4** (`DesktopDataTest`, `UsagePanelLayoutTest`)
- `:android:wear`: **5** (`WatchStoreTest`, `AgentComplicationTest`)
- `:apps:health`: **8** (`HealthLogTest`, `HealthTileFormatTest`)
- `:apps:weather`: **7** (`ForecastTest`, `FormatTest`)
- `:apps:launcher`: **2** (`FavoritesTest`)

**Repository inventory (excluding `target/`, `build/`, binary assets):**
- **98 files, 27,390 LOC** across code, scripts, XML, and automated tests:
  - `src/`: 25 Rust files (17,980 LOC, including unit tests)
  - `scripts/`: 6 Python scripts (1,098 LOC)
  - `tests/`: 9 Python test modules (783 LOC)
  - `android/`: 36 Java files across `:android:{common,app,wear}` (5,135 LOC main + test)
  - `pixel-watch/apps/`: 17 Kotlin files across `:apps:{health,weather,launcher}` (1,734 LOC main + test)
  - `pixel-watch/watchfaces/still/`: 1 WFF v4 `watchface.xml` (349 LOC) + manifests/icons
  - `pixel-watch/scripts/` & `design/icons/`: 4 files (311 LOC)

---

## 2. Fixed & Tested Issues (2026-12-06)

### Desktop Core & Graphics (`src/`)

| Area | Issue Fixed | Regression / Behavior Test |
|---|---|---|
| `src/driver.rs` | Partial update framing omitted the `0x00` delimiter when raw body length hit `249..=250` before appending the trailing `0xEF 0x69` terminator; added `ch < 3` and bounds guards in `pixels_into` | `driver::tests::partial_update_inserts_zero_delimiter_at_every_250th_byte_boundary`, `flipped_partial_update_rotates_pixels_and_mirrors_coordinates` |
| `src/text.rs` | Negative FreeType `bitmap.pitch` (bottom-up bitmaps) caused out-of-bounds reads; replaced direct slice indexing with `blit_ft_bitmap` and guarded `width <= 0` / `height <= 0` / NUL paths | `text::tests::blit_ft_bitmap_handles_positive_and_negative_pitch_without_oob`, `font_open_rejects_missing_file_nul_bytes_and_nonpositive_sizes` |
| `src/theme.rs` | Reloading themes left omitted keys stale instead of resetting from `DEFAULT`; `capped()` overflowed on `digits > 15`; negative values in `duration_text` rendered malformed output | `theme::tests::theme_loader_applies_muted_lift_and_resets_omitted_keys_to_defaults`, `number_and_unit_formatters_preserve_digit_caps_and_unit_promotion` |
| `src/companion.rs` | `handle()` inherited a 1 ms `read_before` socket timeout without restoring the 3 s `write_timeout` before sending the HTTP response body | `companion::tests::https_handle_enforces_bearer_auth_and_routes_requests`, `a_dribbling_client_gives_up_at_the_deadline` |
| `src/util.rs` | `exchange_lines` aborted stdout draining on `BrokenPipe` if a child exited early, and checked `try_wait()` before stdout EOF | `util::tests::command_output_and_exit_status`, `a_session_deadline_covers_an_idle_read_and_a_blocked_write` |
| `src/img.rs` | `paste_masked` could step past small masks, `diff_bbox` panicked/ignored mismatched image sizes, and `upscale(k <= 0)` looped/underflowed | `img::tests::crop_paste_fill_and_diff_bbox_handle_out_of_bounds_and_mismatched_sizes`, `div255_muldiv255_and_blend_px_are_exact_across_all_byte_pairs`, `resize_rotate180_and_png_roundtrip` |
| `src/draw.rs` | `normalize_angles` could return `360.0` instead of wrapping to `[0.0, 360.0)`; `rounded_rectangle` mishandled `diameter == 0` | `draw::tests::normalize_angles_keeps_start_in_0_to_360_and_preserves_full_circle`, `primitives_clip_safely_against_negative_and_out_of_bounds_coordinates` |
| `src/widget.rs` & `src/app.rs` | Enforced minimum `interval >= 0.05 s`, clamped `next_frame >= now + 0.01`, reset `next_memory_check` on backward wall-clock jumps, and rejected empty `--layout`/`--config`/`--preview` CLI flags (`src/main.rs`) | `widget::tests::*`, `app::tests::backward_wall_clock_jump_resets_widget_session_sun_and_memory_deadlines`, `flush_sends_only_changed_bounding_box_and_coalesces_resend_into_one_full_frame`, `tests::parse_args_*` |
| `src/agentlog.rs`, `sun.rs`, `sys.rs`, `session.rs`, `log.rs`, `sample.rs` | Extracted pure parsers (`parse_cpu_times`, `parse_meminfo`, `parse_net_dev`, `read_temperatures_at`, `monitors_off_from`, `screensaver_from`, `format_record`) and covered protobuf error paths & turn tracking | Unit tests added across all 16 core Rust modules |

### Desktop Widgets (`src/widgets/`)

| Area | Issue Fixed | Regression / Behavior Test |
|---|---|---|
| `src/widgets/ai_usage.rs` | `parse_duration("500ms")` matched `'m'` and parsed as 500 minutes | `parse_duration_ignores_milliseconds_and_handles_overnight_workweek_spans`, `reset_text_formats_ten_plus_days_cleanly` |
| `src/widgets/cpu.rs` | Out-of-bounds `core_step` (`<= 0` or `> 100`) was accepted at layout load | `cpu_option_validation_rejects_removed_ram_bad_steps_and_bad_watts`, `visible_cores_preserves_single_hot_thread_when_grouped` |
| `src/widgets/memory.rs` | `Memory::new` accepted `size <= 0`; `Network` double-counted VPN/tunnel interfaces (`tailscale*`, `wg*`, `tun*`, `tap*`, `virbr*`, `docker*`, `veth*`, `br-*`) and halved the initial throughput delta with `[0.0]` seeds | `memory_styles_and_mem_numbers_toggle`, `network_filters_virtual_interfaces_and_computes_smoothed_kbps` |
| `src/widgets/agents.rs` | `known_claude_window` stat/read `~/.claude/settings.json` on every missing check during draw; added 5 s negative cache cooldown | `agents_renders_sleepy_hero_vine_detailed_compact_and_dense_history`, `model_labels_drop_the_vendor`, `phone_agents_caps_rows_at_50_while_counting_all_and_redacting_home_cwd` |
| `src/widgets/{mod,burn,gpu,clock,weather}.rs` | Full coverage across all 11 widget kinds, registry validation, Open-Meteo filtering, polar day sun calculation, and sample renders | `registry_constructs_every_declared_kind_and_rejects_unknown`, `burn_*`, `gpu_*`, `clock_*`, `weather_*`, `forecast_*` |

### Python & Watch Scripts (`scripts/`, `pixel-watch/scripts/`, `pixel-watch/design/icons/`)

| Script / Asset | Issue Fixed | Automated Verification |
|---|---|---|
| `scripts/claude_resets.py` | Corrupt/locked cookie DBs crashed discovery; cookie values could break curl `-K` config lines (missing `\`/`"` escaping and CR/LF/NUL check); `lastActiveOrg` check allowed non-ASCII numerals | `tests/test_claude_resets.py` |
| `scripts/device_log.py` | Empty `XDG_STATE_HOME=""` read `./turzx`; dotless `source` rendered `?.?`; `fetch_age_ms=-1` (missing phone timestamp sentinel) distorted watch latency averages | `tests/test_device_log.py` |
| `scripts/phone_pair.py` | Malformed IPv4 input raised an uncaught `ValueError` stack trace instead of CLI usage error | `tests/test_phone_pair.py` |
| `scripts/preview.py` | `pgrep` did not regex-escape output PNG paths; `shutil.copyfile` risked half-written frames to `imv` instead of atomic `os.replace`; missing `--crop` positive-dimension check | `tests/test_preview.py` |
| `scripts/tile_preview.py` | Substring `EMU in adb devices` matched `offline` or longer serials; `install()` trusted stale `.installed` hash without checking `pm path`; `--stop` alone triggered Gradle build and boot before stopping; leaked `emulator.log` handle | `tests/test_tile_preview.py` |
| `pixel-watch/scripts/watch` | `a()` hid `serial()` exit failures inside command substitution; offline `.watch-serial` could fall back unpredictably; failed `connect IP:PORT` still overwrote `.watch-serial`; `gradle_path` choked on trailing `/` | `tests/test_watch_connect.py` |
| `pixel-watch/design/icons/still_icons.py` & Still face | `still_icons.py` executed `rsvg-convert` at import time without a `main()` guard or `mkdir` | `tests/test_watch_icons.py`, `tests/test_still_watchface.py` |

### Android & Pixel Watch Apps (`android/`, `pixel-watch/apps/`)

| Module | Change / Fix | JVM Coverage |
|---|---|---|
| `:android:common` | `EventLog.append` deletes existing `events.1.log` before rotation rename so 1 MB log rotation never stalls | `EventLogTest`, `WatchLinkTest`, `UsageSnapshotTest`, `RefreshCadenceTest`, `ResetCreditsTest` |
| `:android:app` | `DesktopData.parse` switched to `java.util.Base64.getUrlDecoder()` (API 26+ & pure JVM safe); `UsagePanel` guards against zero/degenerate `compactHeight`/`fullHeight` division in row calculation | `DesktopDataTest`, `UsagePanelLayoutTest` |
| `:android:wear` | Extracted pure `AgentComplication.decide` | `WatchStoreTest`, `AgentComplicationTest` |
| `:apps:health` | `Permissions.tilePermissionsForSdk` requests `BODY_SENSORS` on API 33–35 (`minSdk = 33`) instead of API 36's `READ_HEART_RATE`; extracted pure `sedentarySummary` and opened `HealthLog.encode`/`decode` | `HealthLogTest`, `HealthTileFormatTest` |
| `:apps:weather` & `:apps:launcher` | Extracted pure `formatHour`, injected clock parameters in `dayLabel`, and extracted `orderApps` sorting/dedup helper | `ForecastTest`, `FormatTest`, `FavoritesTest` |

---

## 3. Open / Architectural Findings (Unchanged in This Pass)

These items were verified in code inspection and intentionally left open or deferred because they involve UX trade-offs, hardware testing, or larger cross-file refactors:

### Desktop Rust (`src/`)
- **`clock_weather` (`show = "weather"`) tick churn (`src/widgets/clock.rs`):** Defaults widget `interval = 1.0` and spawns untracked `std::thread::spawn` threads for weather fetches rather than delegating through the fixed `WorkerPool`.
- **`ai_usage` sequential refreshes & static cached countdowns (`src/widgets/ai_usage.rs`):** `AiUsage::update` polls Claude, Codex, and Antigravity sequentially on a single worker (worst-case combined timeouts ~110 s). On cached/failed refreshes, desktop countdown strings freeze while phone/watch keep counting down from `reset_at`.
- **`weather.rs` static maps across hot-reload (`src/widgets/weather.rs`):** Global `CACHE`/`LOCKS` maps accumulate entries across coordinate edits (negligible in normal single-location operation, bounded only by service lifetime).
- **`agentlog.rs` size & midnight reset (`src/agentlog.rs`):** At 1,963 lines (2026-12-09) it remains the largest core file; `read_to_end` on active session files has no byte cap, and `sessions.clear()` at local midnight resets ongoing `turn_start` durations.
- **Accept thread serialization (`src/companion.rs`):** TLS handshakes and response writes run sequentially on one accept thread (`3 s` `read_before` + `3 s` write timeout), fine on a private Tailscale/LAN endpoint unless a broken peer reconnects nonstop.
- **Inert `layouts/compact5.toml` keys:** `temp_size = 84` with `align = "time"`, `watt_digits`/`power_*` with `power = false`, `window_labels = false` with `stacked`, `spread = true` with `margin`, and `forecast` omitting `stale = "icon"` (all harmlessly ignored, minor cleanup candidate).

### Android Phone & Wear Companion (`android/`)
- **Doze `waitLock.wait()` pauses (`android/app/.../LiveWidgetRefresh.java`):** Wait loop retries still sleep on `Object.wait()` rather than `AlarmManager` during deep Doze, and reconnect handshakes lack a short timed wake lock. Pending live S26 Ultra Doze trial ([PLAN-push.md](PLAN-push.md) steps 2–3).
- **`STORE_LOCK` held across IPC (`android/app/.../DesktopData.java`):** `applySnapshot` holds `STORE_LOCK` across notification/Data Layer calls.
- **Phone widget accessibility & older API styling (`android/app/.../UsagePanel.java`):** Very large launcher `fontScale` can still clip fixed-`dp` remote view rows, and API 26–30 lacks Android 12+ `ProgressBar` tint calls (`setProgressTintList`).
- **Dormant `WatchActivity` (288 LOC in `android/wear/`):** Still disabled in the manifest (black-tile return bug on Wear OS 7). Keep deleted or fix task/theme behavior later.
- **Accepted lint warnings (`pixel-watch` Gradle lint):** `OldTargetApi` (`targetSdk = 36` vs `compileSdk = 37`), deprecated `Image.Builder().setResourceId(String)` (`protolayout 1.4`) and `TileService.onTileEnterEvent` (`tiles 1.6`), plus `NotShrinkingResources` / `WearRecents` in standalone watch apps.

### Pixel Watch Standalone & Infra (`pixel-watch/`)
- **`watchfaces/still/watchface.xml` top row geometry:** `slot_alarm` (`slotId="2"`) and `slot_agent` (`slotId="3"`) share identical `[80, 29, 290, 35]` bounds reaching close to the circular bezel near `y = 29`, and `<Variant mode="AMBIENT" target="alpha">` sits directly on `ComplicationSlot`. Wait on hardware inspection for waiting-agent overlap with real alarms.
- **`apps/health/` edge cases:** `HeartRateAccuracy` is not filtered in `Recorder.kt`, interval-straddling step batches use `getEndInstant()` bucket attribution only, and `Day.hrSum` is persisted though never graphed yet.
- **`apps/weather/` blocking tile & >24 h staleness:** `WeatherTileService.onTileRequest` calls `Weather.get` synchronously (up to ~16 s HTTP risk against Wear OS tile timeout), stale >24 h forecasts have no visual staleness badge on the tile, and `ForecastRow` allows wrapping on long labels.
- **`apps/launcher/` dormant + `loadIcon` IPC:** Not installed on the watch; eager `loadIcon` Binder calls run even for text-only tile views.
- **`pixel-watch/scripts/bootstrap.sh`:** Requests `android-37.0` instead of minor `37.2` and omits explicit `platform-tools` package install.

---

## 4. Prioritized Remediation Roadmap

### Tier 1 — Small, High-ROI Follow-Ups
1. Complete [PLAN-push.md](PLAN-push.md) steps 2–3 on the S26 Ultra + Pixel Watch 5 (Doze 15-minute holds, 24 h comparison, Still waiting complication expiry).
2. Switch `apps/weather` `WeatherTileService` to cache-first rendering + background refresh, add a >24 h stale indicator, and close `boot`/`bootstrap.sh` `37.0` -> `37.2` drift.
3. Prune inert options in `layouts/compact5.toml` and convert desktop `ai_usage` stale/cached timers to count down dynamically from saved `reset_at`.

### Tier 2 — Medium Architectural Refactors
1. Harden `LiveWidgetRefresh` wait-loop Doze backoff with `AlarmManager` + short handshake wake lock, and decouple `Wearable.putDataItem` from `DesktopData.STORE_LOCK`.
2. Migrate `WatchTileLayout` to `ProtoLayoutScope` inline resources (`ImageResource`) and `TurzxTile` to `onRecentInteractionEventsAsync` once device behavior is re-verified.
3. Move `ClockWeather` fetches onto `WorkerPool`, parallelize `ai_usage` provider polling, and cap `agentlog.rs` file reads (or split `agentlog.rs` into focused submodules).

### Tier 3 — Larger Product Features
1. Expose a `LONG_TEXT` `WeatherComplicationService` from `pixel-watch/apps/weather` and wire `watchfaces/still` to it so the watch face and Weather tile agree (`68°` vs `62°`).
2. Add a Compose detail screen to `apps/health` with full-day HR/step charts and `HeartRateAccuracy` filtering; decide whether to remove dormant `WatchActivity` and `apps/launcher`.
3. Raise `targetSdk` across phone/watch modules from `36` to `37` once platform changes on the target devices are checked.
