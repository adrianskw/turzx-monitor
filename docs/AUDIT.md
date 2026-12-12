# Technical Audit (2026-12-09)

Full-repository audit, remediation, and regression test expansion covering desktop Rust (`src/` and all 11 widget kinds in `src/widgets/`), `layouts/compact5.toml`, Python/shell tooling (`scripts/`, `tests/`, `pixel-watch/scripts/`, `pixel-watch/design/icons/`), the Android phone & Wear companion (`android/{common,app,wear}`), Pixel Watch standalone apps & face (`pixel-watch/apps/{health,weather,launcher}`, `pixel-watch/watchfaces/still/`), `pixel-watch/mise.toml`, and project documentation (`docs/`). Audited and verified across commit `eebba98` and the active 2026-12-09 working tree (building on the [2026-12-06](LOG.md#2026-12-06) hardening pass).

---

## 1. Verified Baseline & Repository Inventory

**All automated checks verified after final edits on 2026-12-09:**

| Suite | Command | Result |
|---|---|---|
| Rust lint | `cargo clippy --all-targets -- -D warnings` | **0 warnings** |
| Rust unit & integration | `cargo test --release` | **129 passed, 0 failed** |
| Desktop release binary | `cargo build --release` | **Compiled cleanly** |
| Python tooling & assets | `/usr/bin/python3 -m unittest discover tests -v` | **43 passed, 0 failed** |
| Gradle lint, JVM tests & APKs | `cd pixel-watch && mise exec -- ./gradlew lint test assembleDebug` | **65 JVM tests passed, 0 failed, 0 lint errors** |
| **Total automated suite** | All suites combined | **237 tests passing** |

**Per-module JVM test counts (`TEST-*.xml`):**
- `:android:common`: **32** (`UsageSnapshotTest`, `RefreshCadenceTest`, `ResetCreditsTest`, `EventLogTest`, `WatchLinkTest`)
- `:android:app`: **6** (`DesktopDataTest`, `UsagePanelLayoutTest`)
- `:android:wear`: **6** (`WatchStoreTest`, `AgentComplicationTest`)
- `:apps:health`: **9** (`HealthLogTest`, `HealthTileFormatTest`)
- `:apps:weather`: **10** (`ForecastTest`, `FormatTest`)
- `:apps:launcher`: **2** (`FavoritesTest`)

Debug lint reports contain six warnings across the phone, Health, Weather and Launcher modules. The reported categories are `OldTargetApi`, `NotShrinkingResources` and `WearRecents`. JVM counts above use one build variant to avoid counting the same tests twice. The source inventory is in the [code map](MAP.md#code-map).

## Follow-up review

| Failure path | Effect | Change and evidence |
|---|---|---|
| Desktop catches up on a large session log | The 16 MiB cap bounded each record, but a vector retained every complete raw record until the entire append was read. A busy session could cause a large allocation on startup or reconnect. | Parse each record before reading the next and accumulate only the derived state and events. Publish the offset and derived results together after the fingerprint reads succeed. The streaming regression forces a read failure after a valid record, and rotation tests check total counts. [Log reader](../src/agentlog.rs) |
| Two phone threads publish to Wear | An older caller could reserve its sequence, stall, then overwrite a newer snapshot or unpair on the single Wear data item. The successful-callback sequence check protected only the phone’s bookkeeping. | Serialize enqueue calls outside the cache lock and drop overtaken sequences. The reversed-order regression covers unpair followed by a new pairing. [Publisher](../android/app/src/main/java/dev/turzx/usage/DesktopData.java) · [Regression](../android/app/src/test/java/dev/turzx/usage/DesktopDataTest.java) |
| Watch clock moves backward | The Weather tile requested a refresh, but the fetcher treated the same future-dated cache as fresh. | The tile and fetcher now share the same freshness check. A future-dated fallback is labelled cached. Unit tests cover both sides of the 20-minute and 24-hour boundaries. [Forecast cache](../pixel-watch/apps/weather/src/main/java/com/adrianskw/watch/weather/Forecast.kt) |
| Parallel quota reads finish at different times | The collector stamped all results after the last provider finished. That shifted a faster provider’s reset deadline by the wait for the rest of the batch. | Each provider records wall and monotonic time when its reset timestamps are parsed. The regression simulates a 42-second gap and checks both the desktop countdown and the deadlines exported to the phone and watch. [Quota refresh and feed](../src/widgets/ai_usage.rs) |

**Runtime observation.** During a 15-second sample of the installed desktop process on December 9, CPU time was 1.93% of one core, RSS was 35.7 MiB and anonymous RSS was 15.7 MiB. The available service journal for the preceding 24 hours contained 84 lines and zero USB resend warnings. The sample predates the final streaming change and excludes child processes. Peak memory during cold catch-up and mobile battery drain need separate measurements.

The earlier fixes for the Claude weekly anchor, session-follow reload and validating a forecast before persisting it are in this checkout. For the operating rules and freshness thresholds, see the [runtime walkthrough](LOGIC.md).

---

## 2. Fixed & Tested Issues (2026-12-09 Pass)

### Desktop Core & Drivers (`src/`, `70-turzx.rules`)

| Area | Issue Fixed | Regression / Behavior Test |
|---|---|---|
| `src/agentlog.rs` | Replaced uncapped `read_to_end` with `read_bounded_line` (`MAX_LINE_BYTES = 16 MiB`); dropped false `ctime_ns` file-replacement trigger & cleared `identity` on rotation failure; preserved active sessions/offsets/`turn_start` across midnight rollover while zeroing daily totals; handled tool-use-only Claude interrupts, `"timestamp": null` (`Value::is_string`), `note_pe` on `scan_agy`, 10th-byte protobuf varint overflow, inline `title:` in `agy_title`, and `rate(minutes <= 0.0)` | `audit_hardening_covers_interrupted_tool_use_null_timestamp_ctime_oversize_and_midnight`, `protobuf_decoder_rejects_truncated_records_field_zero_and_overlong_varints` |
| `src/app.rs` | Validated `use_font` and `lift` before `theme::load` in `apply_display_theme` so bad font names leave the active theme intact; switched `next_wait`/`stop_at` to monotonic `Instant`; polled `RUNNING` inside `--once` wait; seeded `--sample-data` before `connect()` so `--preview --once --sample-data` skips an initial blank repaint | `failed_font_in_apply_display_theme_leaves_prior_theme_unchanged`, `all_committed_layouts_render_sample_data_and_keep_memory_flat` |
| `src/driver.rs` | Fixed `reserve` byte sizing (`needed` without doubling) in `chunk_join_into`/`pixels_into`; atomic `.tmp` + `rename` in `PreviewDisplay::save`; 1 ms sleep on `WouldBlock` in `Serial::write_all`; post-settle `RUNNING` check; explicit `InvalidInput` error on bad `show_full` frame size | `preview_display_composes_full_and_regional_updates_to_png`, `driver::tests::*` |
| `src/session.rs` | Added `hypr_socket_candidates()` scanning `$XDG_RUNTIME_DIR/hypr/*/.socket.sock` and stripping stale `HYPRLAND_INSTANCE_SIGNATURE` in `hyprctl` fallback | `hypr_socket_fallback_recovers_from_stale_signature` |
| `src/theme.rs`, `draw.rs`, `img.rs`, `text.rs` | Added 5 s timeout + status check to `fc_file`; `NaN`-safe `capped` clamp; `denom > 0.0` guard in `spread` (`zero_ratio` spreads `[0, 40]` without `Inf*0` `NaN`); empty/negative guards in `fit_text`/`sparkline`/`bar`/`vbar`/`ring`; clipping fixes in `draw.rs` (`ellipse`, `rounded_rectangle`, `rectangle`, `polyline`, `arc`); removed duplicate RGBA blend in `img::paste_masked` + added `writer.finish()`; `size <= 0` and `-xx as i64` pitch offset in `text.rs` | `rolling_and_spread_layout_math`, `drawing_primitives_bar_vbar_sparkline_ring_and_time_right`, `font_open_rejects_missing_file_nul_bytes_and_nonpositive_sizes`, `img::tests::*`, `draw::tests::*` |
| `src/companion.rs`, `util.rs`, `sun.rs`, `main.rs`, `70-turzx.rules` | Stopped spinning on spurious wakeups in `bind()`, spawned waiter thread before bumping `waiter_gen`, ignored empty `TURZX_PHONE_DIR`, reaped exited children in `util::run` without waiting for pipe EOF, guarded non-finite `sun::level`, cleaned up CLI/udev ModemManager ignore (`ID_MM_DEVICE_IGNORE`) | `companion::tests::*`, `util::tests::*`, `sun::tests::*` |

### Desktop Widgets & Layouts (`src/widgets/`, `layouts/compact5.toml`)

| Area | Issue Fixed | Regression / Behavior Test |
|---|---|---|
| `src/widgets/ai_usage.rs` | **P0 infinite-loop guard:** bounded `WorkWeek::pace` (`!is_finite`, `remaining <= 0`, `>= WEEK`, max 172 iterations); live desktop countdowns (`remaining_reset`) across all 4 draw styles; concurrent `std::thread::scope` refresh; Codex detail retry on failure and mismatch reconciliation; `parse_duration_and_res` rejecting negatives (`"-5m"`); `parse_claude_limits` rejecting `end <= 0`; `hours_span` `start < 24`; duplicate provider rejection; `format_expiry_caption` (`"59m"` -> `"1h"` -> `"1d"`) | `audit_hardening_guards_pace_loop_negatives_rollover_countdowns_and_codex_retries`, `compact_reset_expiry_and_three_ticks_clear_the_weekly_label` |
| `src/widgets/agents.rs` | Enforced `max_rows > 0` and `rows >= 1`; unified `model_label` (`[1m]`/`[1M]` strip, 2-part Claude versions); throttled `known_claude_window` filesystem stats across active files; prevented negative `draw_vine` length/overlap; shared `big_text_x`; added `min_x` collision guard in `draw_summary` | `model_labels_drop_the_vendor`, `agents_renders_sleepy_hero_vine_detailed_compact_and_dense_history` |
| `src/widgets/clock.rs` & `weather.rs` | Reused `weather::{HUMIDITY, day_color}` in `clock.rs`; made `show = "weather"` default to `weather.interval` and run synchronously without detached threads; wired `hours` in `draw_dense`; switched `weather::CACHE_SECONDS` to `mono()`, bounded `CACHE`/`LOCKS` to 16 entries, and skipped single `null` Open-Meteo hours without failing the forecast | `weather_only_clock_uses_weather_interval_and_dense_respects_hours`, `open_meteo_parser_filters_past_hours_and_maps_day_night_glyphs` |
| `src/widgets/gpu.rs` & `memory.rs` | Released `Gpu::state` mutex around NVML FFI init/queries; bounded `Network` `smooth` (`1..=3600`, non-bool) and `Memory` `size`/`detail_size` (`try_num` positive finite) | `gpu_option_validation_and_unavailable_state_render_cleanly`, `memory_styles_and_mem_numbers_toggle`, `network_filters_virtual_interfaces_and_computes_smoothed_kbps` |
| `layouts/compact5.toml` | Pruned inert keys (`temp_size`, `cores`, `watt_digits` on CPU, `power_warn`/`power_crit`, `window_labels`, `spread`) and enabled `stale = "icon"` on `forecast` | `all_committed_layouts_render_sample_data_and_keep_memory_flat` |

### Python Tooling & Watch Helper (`scripts/`, `pixel-watch/`, `tests/`)

| File | Issue Fixed | Verification |
|---|---|---|
| `scripts/claude_statusline.py` | Validated `0 < epoch < 1e12` for both numeric and ISO strings; stopped mutating caller's `reading` dict in `save_limits` | `tests/test_claude_statusline.py` |
| `scripts/claude_resets.py` | Copied SQLite `-wal`/`-shm` sibling files before reading browser `Cookies`; guarded vanishing `path.stat()` and missing CLI binaries cleanly | `tests/test_claude_resets.py` |
| `scripts/tile_preview.py` | Evaluated `SCENARIOS` lazily at run time; validated unknown scenarios before build/boot; switched `watch_idle` to exact `emulator_online()`; wrapped cleanup in `try...finally`; exited non-zero on >114 dp/clearance violation | `tests/test_tile_preview.py` |
| `scripts/phone_pair.py` | Verified all 4 TLS/token/listen files exist before reusing and enforced `0o600` permissions on all of them | `tests/test_phone_pair.py` |
| `scripts/device_log.py` | Skipped devices with empty `getprop` output instead of misclassifying as phone; sorted summary breakdown dicts | `tests/test_device_log.py` |
| `scripts/preview.py` | Rejected non-finite `--live` values and out-of-bounds `--crop` rectangles before cropping | `tests/test_preview.py` |
| `pixel-watch/scripts/{watch,bootstrap.sh}`, `mise.toml` | Replaced `"$0"` recursive calls with `"$ROOT/scripts/watch"`; preserved `.watch-mdns` across endpoint changes & stripped trailing `.`; guarded missing WFF version in `memory`; installed `android-37.2` + `platform-tools` with `trap` temp cleanup and added `platform-tools` to `mise.toml` `PATH` | `tests/test_watch_connect.py` |

### Android Phone & Wear Companion (`android/`)

| Module | Issue Fixed | JVM Test |
|---|---|---|
| `:android:common` | Moved `getFilesDir()` inside `EventLog` writer executor; unified `UsageSnapshot.modelLabel` (`[1m]`/`[1M]`, 2-part Claude versions, trailing 8-digit dates) and included `pacePercent` in `quotaChanged` | `UsageSnapshotTest`, `EventLogTest` |
| `:android:app` | **P0 lock fix (`DesktopData`):** extracted `evaluateWatchPublish` under `STORE_LOCK` and released `STORE_LOCK` before all `WatchSync.publish` calls; symmetric `queuedWaitingChanged`; dedicated `CALLBACK_EXECUTOR`; `responseOrder` stamped at HTTP receipt; wait loop woken via `reconnect()` on poll recovery; `recordWaitFailure` timestamped at failure time; `onLookDelay` 5 s cooldown. Hardened `LiveWidgetRefresh` wake init, spurious wakeups, interrupt handling, and in-place HTTP 404 fallback; added live pref listener + `timeUntilRefresh` polling in `MainActivity`; guarded `updatedAt <= 0`, future clock skew, and `<60m` reset labels in `UsagePanel` | `DesktopDataTest`, `UsagePanelLayoutTest` |
| `:android:wear` | Locked `WatchStore.read()`; extracted `evaluateReading` preserving raw `fetchedAt`; tracked `maxAge`/`waitingMaxAge` changes in `changesBetween`; added `addOnCanceledListener` in `requestRefresh`. Handled future clock skew in `WatchText`; guarded empty `effortTail` & fixed mixed Argon column placement in `WatchTileLayout`; enforced `SHORT_TEXT`, `fetchedAt <= 0`, and non-redundant empty topic in `AgentComplication` | `WatchStoreTest`, `AgentComplicationTest` |

### Pixel Watch Standalone Apps (`pixel-watch/apps/`)

| Module | Issue Fixed | JVM Test |
|---|---|---|
| `:apps:health` | **P0 (`Permissions.kt`):** requested `BODY_SENSORS_BACKGROUND` on API 33–35 (`READ_HEALTH_DATA_IN_BACKGROUND` on API 36+); **P0 (`HealthLog.kt`):** carried `asleep` across midnight from yesterday; checked `asleep` before `since == 0L`; rejected `n <= 0` in `addSteps`; added proportional multi-bucket `addStepInterval`; filtered `HeartRateAccuracy` via `isUsableHrAccuracy` + `Math.round` + today-only `since` in `Recorder.kt`; hardened `flush()` against clock rollbacks and wrapped `BootReceiver` safely | `HealthLogTest`, `HealthTileFormatTest` |
| `:apps:weather` | Cached and checked temperature unit (`F`/`C`) in `Weather.cached()`/`get()`; parsed Open-Meteo `timezone` & guarded mismatched array lengths in `Forecast.parse`; made `WeatherTileService` render cache-first with async background refresh, empty-row guards, and `>24h` `"Cached · …"` stale heading; added `softWrap = false`, `"Retry"` button, and `CancellationSignal` `DisposableEffect` cleanup in `MainActivity` | `ForecastTest`, `FormatTest` |
| `:apps:launcher` | Filtered `HIDDEN` before `loadIcon` and added icon-free `loadTileApps`; moved `FavoritesTileService` loading onto an `ExecutorService`; wrapped `Context.launch` in `runCatching` | `FavoritesTest` |

---

## 3. Open / Architectural Findings (Intentionally Deferred or Hardware-Dependent)

These items require on-device observation, platform SDK upgrades, or product direction before changing:

- **Push & Doze hardware verification ([PLAN-push.md](PLAN-push.md) steps 2–3):** Live 24-hour S26 Ultra Doze comparison, `AlarmManager`-backed wait-loop Doze retries in `LiveWidgetRefresh`, and Pixel Watch 5 `AgentComplication` expiry at the 25-minute `TimeRange` mark.
- **Standalone watch hardware checks:** Verify new `Recorder.kt` `HeartRateAccuracy` filtering, multi-bucket `addStepInterval`, and midnight sleep continuity after a full day on the Pixel Watch 5 (`HealthRecorder` logcat tag).
- **Still face & Weather source alignment (`watchfaces/still/watchface.xml`):** Real-alarm waiting-agent overlap at `y = 29` awaits an active alarm check; unifying Still's system weather (`68°` vs `62°`) with `apps/weather` needs a `WeatherComplicationService` decision from the user.
- **Accepted library deprecations & cleanup candidates:** `OldTargetApi` (`targetSdk 36` vs `compileSdk 37.2`), `protolayout` / `tiles 1.6` deprecation warnings (`ImageResource`, `onTileEnterEvent`), dormant `WatchActivity` (disabled in `:android:wear` manifest due to black-tile return on Wear OS 7), `apps/launcher` kept only as a template, and extracting/modularizing large desktop modules (`agentlog.rs`, `ai_usage.rs`, `agents.rs`) further if they keep growing.

---

## 4. Next Steps Roadmap

1. **Deploy & hardware-verify 2026-12-09 builds:** Install updated APKs (`app-debug.apk`, `wear-debug.apk`, `apps/health`, `apps/weather`) on the S26 Ultra and Pixel Watch 5, then complete [PLAN-push.md](PLAN-push.md) steps 2–3 and the full-day Health logcat check.
2. **Product choices waiting on user:** Usage card annulus/ring layout variant (`compact5` stays intact), optional `WeatherComplicationService` so Still matches the Weather tile, optional Health full-day detail screen, and whether to prune dormant `WatchActivity` / `apps/launcher`.
3. **Platform modernization:** Bump `targetSdk` to `37` across modules once platform behavior changes are checked on device, and migrate `WatchTileLayout`/`TurzxTile` away from deprecated `protolayout`/`tiles` builder APIs.
