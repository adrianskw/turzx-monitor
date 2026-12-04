# Technical Audit (2026-12-02)

Full read-only repository audit across desktop Rust (`src/`), Android companion (`android/`), Pixel Watch standalone (`pixel-watch/`), Python/shell tooling (`scripts/`, `pixel-watch/scripts/`), and documentation (`docs/`). Audited on commit `0954602` plus the uncommitted 2026-12-01/02 working tree (48 modified/deleted files, 8 untracked files/dirs, updated 2026-12-02 evening after the larger-logos desktop changes and `4 Neon Orchestrator -> 4 Hydrogen` root-cause investigation).

> **Resolution status (2026-12-04):** All 13 P0 items (section 2) and targeted P1 reliability/edge-case fixes (Antigravity `4 Neon Orchestrator` + `open_agy()`, Health `lastMove`/bucket-0, Phone `receipt`/network/backoff/settings/Dialog, Watch `RefreshReceiver`/`WatchStore`/`TurzxTile`/`AgentComplication`, Watch Weather off-main-thread/`CancellationSignal`/`Forecast` fallback/retry freshness, Still `slot_alarm`, `watch memory`, and desktop shutdown/companion/math/widget guards) are implemented and verified (`cargo clippy --all-targets -- -D warnings` 0 warnings, 41 Rust tests, 4 Python tests, `./gradlew lint test assembleDebug` with 0 lint errors and 17 JVM tests). Desktop `turzx` service restarted with the new release build; Android/Watch APK fixes are built in checkout and pending device install.

---

## 1. Baseline & Executive Summary

**Build and test checks verified 2026-12-02 (re-verified evening for Rust & Python):**
- `cargo clippy --all-targets -- -D warnings`: **0 warnings**
- `cargo test --release`: **35 passed, 0 failed**
- `/usr/bin/python3 -m unittest tests/test_reset_credits.py`: **4 passed, 0 failed**
- `cd pixel-watch && mise exec -- ./gradlew lint test`: **BUILD SUCCESSFUL** (verified 2026-12-02 morning; no Android/Watch files changed since) — **0 lint errors** across all 7 modules, **16 JVM unit tests** in `:android:common` (`UsageSnapshotTest` 11, `RefreshCadenceTest` 4, `ResetCreditsTest` 1). Remaining lint warnings are `OldTargetApi` (`:android:app`), `NotShrinkingResources` (`apps/{health,weather,launcher}`), and `WearRecents` (`apps/health`, `apps/launcher`).

**Top findings at a glance:**
1. **`4 Neon Orchestrator` renders as `"4 Hydrogen"` & active sessions missed (`src/agentlog.rs`):** Plan-execute orchestrators record execution turns directly as `"gemini-4-hydrogen"` / `"Gemini 4 Hydrogen (High)"` (`1525`) with no `"worker"` substring (`agentlog.rs:868-920`), legacy orchestrator workers exceed `LOOK_BACK = 16`, and `open_agy()` ignores active conversations held via `conversations/*.db` without `presence/*.lock`.
2. **Watch Health sitting timer stuck (`Recorder.kt:80`) & midnight bucket pollution (`HealthLog.kt:65`):** `MOVE_STEPS = 40` is evaluated per raw `IntervalDataPoint` instead of aggregated buckets, explaining `"Still 19h 19m+"` after 9,875 steps (`STATUS.md:32-33`); yesterday's `23:45–23:59` points also spill into today's bucket `0`.
3. **Phone push WakeLock & cancel races (`LiveWidgetRefresh.java:310-331`, `DesktopData.java:322-334`):** Reference-counted `receipt` WakeLock can throw `RuntimeException("WakeLock under-locked ...")` after 15 s and kill `turzx-wait`; startup `cancelActiveWait()` races `HttpEngine` init; Doze freezes `waitLock.wait()`; polling backoff (`LiveWidgetRefresh.java:361-366`) skips/resets on screen-on/network events.
4. **Watch Weather main-thread I/O & leaks (`pixel-watch/apps/weather/MainActivity.kt:78-81, 164-176`):** `LaunchedEffect(Unit)` calls `Weather.get()` synchronously on `Dispatchers.Main`; `seedLocation()` leaks an `ExecutorService` per refresh and `Activity` context on timeout; `WeatherTileService.onTileRequest` blocks up to 16+ s on synchronous HTTP.
5. **Desktop USB shutdown race (`app.rs:1200-1210`), GPU FFI sentinel (`gpu.rs:276`), `ClockWeather` bugs (`clock.rs:145-146, 1035-1054`), & tooling gaps:** Stopping `turzx` does not join `WorkerPool` or stop an in-flight `TurzxDisplay::open`; `Gpu::sample` writes `Some(1)` into an FFI handle; `ClockWeather` overloads `interval` onto `WeatherSource` and can wedge `fetching` on panic; `watch memory` fails multi-line `grep -oP` (`pixel-watch/scripts/watch:96`); `tile_preview.py` skips installs across `-no-snapshot-save` boots.

---

## 2. P0 — Confirmed Bugs, Crash/Segfault Hazards & Data Corruption

### Antigravity Orchestrator & Session Discovery (`4 Neon Orchestrator -> 4 Hydrogen`)
Verified directly against all 28 local SQLite DBs (`~/.gemini/antigravity*/conversations/*.db`), `annotations/*.pbtxt`, and `/proc` FDs of `language_server`:
0. **Why `"4 Hydrogen"` shows when `4 Neon Orchestrator` is used (`src/agentlog.rs:609-624, 674-721, 728-770, 868-920`):**
   - **Bug A — Plan-execute orchestrator execution turns have no `"worker"` marker (`868-920`):** Antigravity's newer two-phase orchestrator sets `plan_execute:true` in `annotations/<id>.pbtxt`, `plan_execute_protocol` in `executor_metadata` field `17.1.46.2.2`, and the execution model enum in `executor_metadata` field `17.1.60.1` (`1525` = `Gemini 4 Hydrogen (High)`). Planning turns (`executor_metadata` top field `1 = 12`, `17.1.1 = 1532/1535`) write `gen_metadata` rows with `f19 = "gemini-4-neon"`, `f21 = "Gemini 4 Neon (High)"` / `"Gemini 4 Neon (XHigh)"`, `f3 = 1532/1535`. Execution turns (`top 1 = 4`, `17.1.1 = 1525`) write `gen_metadata` with `f19 = "gemini-4-hydrogen"`, `f21 = "Gemini 4 Hydrogen (High)"`, `f3 = 1525` — **without** `"worker"` or `"(Orchestrator)"`. Because `agy_generation()` (`911`) only skips `f19.contains("worker")`, every execution turn **and every idle conversation** (completed turns end on execution, verified in open conversations `241d772a` and `5ebe1f2f`, both ending on 4× `Gemini 4 Hydrogen (High)` after 21× `Gemini 4 Neon (High)`) displays `4 Hydrogen • high` with no `⑂` fork. Even during planning turns, `gen_metadata` carries no orchestrator flag so `⑂` never renders.
   - **Bug B — Legacy orchestrator `LOOK_BACK = 16` is too small (`869, 890-918`):** Legacy `Orchestrator (Neon)` (`1537`) / `Orchestrator (Argon)` (`1668`) workers do log `f19 = "gemini-flash-worker-agy"`, `f21 = "Gemini 4 Hydrogen (Orchestrator)"`, `f3 = 1669`, but runs routinely exceed 16 consecutive worker/execution generations (observed **20 consecutive** `gemini-flash-worker-agy` rows at `idx 56..75` and **19 consecutive** `gemini-4-hydrogen` rows at `idx 166..184`). Once `> 16` rows exist, `agy_generation()` misses the planner and falls back to `worker` (`918`) -> `"4 Hydrogen ⑂"`.
   - **Bug C — Active `language_server` conversations without open `presence/*.lock` (`609-624, 674-721`):** `open_agy()` only accepts `presence/<id>.lock` FDs. Live `/proc` inspection showed `language_server` holding top-level `antigravity/conversations/0fdf5e74-....db` (`+ -wal/-shm`, with `annotations/0fdf5e74-....pbtxt`) open with no FD on `presence/0fdf5e74-....lock`, making the active session invisible. Subagent DBs also hold `conversations/*.db` open, cleanly distinguished by having no `annotations/<id>.pbtxt`.
   - **Fix:** Inspect the latest `executor_metadata` row (`ORDER BY idx DESC LIMIT 1`) for execution enum (`17.1.60.1`) and `plan_execute_protocol` (`17.1.46.2.2`), plus `plan_execute:true` in `annotations/<id>.pbtxt`; widen `gen_metadata` lookback (`LIMIT 128`), skipping `f19.contains("worker")` or execution-model rows (`f3 == exec_enum`) while plan-execute is active, and set `orchestrator = true` so `4 Neon ⑂ • xhigh`/`high` renders cleanly across PC, phone, and watch (while non-orchestrator `Gemini 4 Hydrogen` sessions still display `4 Hydrogen • high`). Extend `open_agy()`/`agy_database()` to include open `conversations/<id>.db` FDs backed by `annotations/<id>.pbtxt`.

### Watch Health (`pixel-watch/apps/health/`)
1. **Sitting timer (`lastMove`) never updates on fine-grained step deliveries (`Recorder.kt:22-23, 74-81`):**
   - `this.steps[b] += n` accumulates all step `IntervalDataPoint`s into 15-minute buckets, but `n >= MOVE_STEPS && n / maxOf(minutes, 1.0) >= MOVE_RATE` runs per individual point `p`. Short sensor-hub intervals (each `< 40` steps) never qualify, leaving `lastMove == 0L` all day (`"Still 19h 19m+"` on `audit-tile3.png`). `maxOf(minutes, 1.0)` also penalizes sub-minute intervals.
   - **Fix:** Evaluate movement over aggregated 15-minute buckets (or a rolling 5–15 min step accumulator) and count `UserActivityState.USER_ACTIVITY_EXERCISE` as movement.
2. **Yesterday's `23:45–23:59` points spill into today's bucket 0 & DST shift (`HealthLog.kt:64-66`):**
   - `((t.toEpochMilli() - start) / BUCKET_MS).toInt().takeIf { it in 0 until BUCKETS }` uses truncating integer division toward zero, mapping `start - 15 min .. start - 1 ms` to `0`, and shifting/dropping hours across DST transitions.
   - **Fix:** Convert `t.atZone(zone)`, require `zdt.toLocalDate() == day.date`, and compute `zdt.hour * 4 + zdt.minute / 15`.

### Phone App & Companion Push/Polling (`android/app/`)
3. **Reference-counted `receipt` WakeLock can crash `turzx-wait` (`LiveWidgetRefresh.java:310-331`):**
   - `receipt` (`"turzx:desktop-receipt"`) stays reference-counted and calls `receipt.release()` unconditionally in `finally`. If `STORE_LOCK` + `Tasks.await(publishTask, 8s)` + `UsageWidget.redraw()` exceeds the 15 s `WAKE_MILLIS` timeout, `receipt.release()` throws `RuntimeException("WakeLock under-locked ...")`, which escapes `waitLoop`'s catch (`287`) and kills `turzx-wait` permanently while `active`/`runningPush` remain `true`.
   - **Fix:** Add `receipt.setReferenceCounted(false);` and guard `if (receipt.isHeld()) receipt.release();`.
4. **`cancelActiveWait()` race can hang `/v1/wait` for 17 minutes (`DesktopData.java:322-334`, `LiveWidgetRefresh.java:158, 224-234`, `MainActivity.java:188-189`):**
   - Disconnecting an `HttpURLConnection` before `getResponseCode()` initializes OkHttp's `HttpEngine` is a no-op in AOSP `HttpURLConnectionImpl`. On startup, `registerDefaultNetworkCallback` fires `onAvailable()` immediately and `MainActivity.showPairing()` calls `syncSchedule()` followed by `reconnect()`, firing back-to-back cancellations in this window.
   - **Fix:** Ignore initial/unchanged `NetworkCallback.onAvailable`, avoid `reconnect()` right after `syncSchedule()`, and re-check cancellation around connect (or use a cancellable socket/client call).
5. **Polling backoff ignores screen-on/network triggers and resets backoff backward (`LiveWidgetRefresh.java:79, 195, 361-366`, `DesktopData.java:248`):**
   - `pollSoon("network")` and `pollSoon("screen_on")` call `DesktopData.refresh(..., false, ...)` which skips via `timeUntilRefresh()` (`lastAttempt` set by the failed poll), then `scheduleNext(Math.max(timeUntilRefresh, retryDelay))` pushes a 15-min backoff out to a full 15 min from *now* on every screen unlock.
   - **Fix:** Allow `live.network` and `live.screen_on` to bypass `sinceAttempt` (with a short cooldown) when `FAILED == true`, and schedule relative to remaining backoff rather than resetting it on skipped polls.
6. **Dragging settings switches does not save preferences (`MainActivity.java:96-105`):**
   - `pushTrial` and `watchSync` attach `setOnClickListener` instead of `setOnCheckedChangeListener`; dragging either `Switch` thumb toggles visual state without saving prefs until overwritten by the next redraw.

### Watch Weather (`pixel-watch/apps/weather/`)
7. **Main-thread HTTP (`NetworkOnMainThreadException`) & executor/context leaks (`MainActivity.kt:78-81, 164-176`):**
   - `LaunchedEffect(Unit)` calls `Weather.get(context)` synchronously on `Dispatchers.Main` (`Forecast.kt:54, 82-92`), throwing when cache is missing/stale. `seedLocation()` creates a new `Executors.newSingleThreadExecutor()` on every `refresh()` without calling `shutdown()`, passes `null` `CancellationSignal`, and captures `Activity` context in a 10 s `Thread.sleep` fallback.
   - **Fix:** Run initial `Weather.get` on `Dispatchers.IO`, reuse/shutdown the executor, pass a `CancellationSignal` cancelled on timeout/dispose, and bind lifecycle via `LaunchedEffect`/coroutine cancellation.

### Desktop Rust Core & Widgets (`src/`)
8. **Shutdown skips in-flight USB open/handshake and worker subprocesses (`src/app.rs:56-113, 686-690, 1200-1210`, `src/main.rs:149-163`):**
   - `WorkerPool` stores no `JoinHandle`s (`WorkerPool::drop` leaves workers detached). `App::close()` only inspects `self.display.as_mut()`, missing `TurzxDisplay::open()` running on a worker (`opening_display == true`), so `SIGINT`/`SIGTERM` can terminate mid-USB handshake/transfer and wedge the screen, and can abandon active `util::run` child process groups without cleanup.
9. **GPU FFI fake pointer sentinel & NVML lifecycle leaks (`src/widgets/gpu.rs:43-76, 144-158, 242-258, 276`):**
   - `sample()` sets `s.handle = Some(1)`, the same `Option<usize>` field `update()` casts to `*mut c_void` and passes to `nvmlDeviceGetUtilizationRates` (instant segfault if `update()` ever follows `sample()`). Additionally `nvmlShutdown` is never called (refcount leaks on hot-reload/reconnect), `dlopen` leaks on partial `dlsym` failure, and `!h.is_null()` is not checked.
   - **Fix:** Replace `Option<usize>` with `enum Device { Live(usize), Sample }`, `dlclose` on symbol error, verify `!h.is_null()`, and initialize NVML once via `OnceLock`.
10. **`ClockWeather` overloads `interval` onto Open-Meteo & can wedge on panic (`src/widgets/clock.rs:145-146, 1035-1054`):**
    - Passing the same `opts` to `WeatherSource::new(&opts, 600.0)` means setting `interval = 5` on `clock_weather` sets weather polling interval to 5 s. Separately, `ClockWeather::update` spawns an untracked OS thread and clears `self.fetching` only at the end (`1051`), permanently wedging weather refreshes if `weather.update()` panics.
11. **TOML options can panic/OOM every frame (`src/widgets/cpu.rs:298, 329`, `gpu.rs:177, 308`, `memory.rs:84`, `agents.rs:46-50, 1025, 1309-1329`, `img.rs:448-456`):**
    - Negative `watt_digits` casts `i64 as u32` inside `capped()` (attempting ~4 GB formatting allocation); invalid `color`/`ram_color` panics every frame in `D::role` (`theme.rs:670`); `row_height <= 0` divides by 0; `head(&st.active, rows - 1)` uses Python-style negative slicing when `rows == 0` or `max_rows < 0`, drawing rows off-card; `icon <= 0` panics/OOMs in `Image::resize`.
12. **`agentlog.rs` negative Codex fresh delta & permanent SQLite retry drop (`src/agentlog.rs:298-307, 1257-1265`):**
    - `codex_delta` (`306`) computes `inp - read + output` without `.max(0)` (corrupts `today`/events if cumulative `cached` outpaces cumulative `input`). `scan_agy` (`1261-1264`) updates `s.mtime = written` *before* calling `agy_generation(&path)`, so any transient `SQLITE_BUSY`/WAL error wipes `s.agy_context = None` and prevents retries until the next DB write.

### Tooling (`pixel-watch/scripts/watch`)
13. **`watch memory` always fails (`pixel-watch/scripts/watch:96`):**
    - Uses `grep -oP` without `-z` (unlike `validate` on line `91`), failing under `set -euo pipefail` because `android:name` and `android:value` wrap across two lines in `AndroidManifest.xml`.

---

## 3. P1 — Reliability, Concurrency, Battery, Security & UX Issues

### Desktop Core & Companion Server (`src/`)
- **Companion server hardening (`src/companion.rs`):**
  - `Shared::capture` (`260`), `Companion::set_widgets` (`391`), and `snapshot` (`420`) use bare `.lock().unwrap()` — any panic inside a widget snapshot reader poisons `sample` and permanently kills the `"turzx-phone"` thread.
  - `read_before` (`585-612`) bounds `read_tls` to the 3 s deadline but forgets to clamp `set_write_timeout` to `remaining`, and all TLS handshakes/writes (`handle`, `629-704`) still serialize on one accept thread (so a slow reader or reconnect storm stalls healthy phone requests).
  - `/v1/wait` waiter threads (`754-777`) block in `cv.wait_timeout` up to 30 min without detecting peer TCP close, holding one of the 8 `MAX_ACTIVE_WAITERS` slots until timeout/supersede; `enable_tcp_keepalive` (`481-517`) ignores `setsockopt` return codes, and `TCP_KEEPIDLE = 120 s` wakes the phone/Tailscale radio ~30×/hr overnight.
  - Accept/bind thread (`360-377`) never checks `Shared::closed`; unsynchronized `record_event` (`459-479`) can race `events.log` -> `events.1.log` rotation; `evaluate_agents` (`144-186`) starts debounce timers on transition away from `last_state` rather than stability of the current value; `>= 4096 B` requests drop silently (`644-646`).
- **Core utilities, math & rendering (`src/util.rs`, `src/sun.rs`, `src/text.rs`, `src/theme.rs`):**
  - `util::run` (`151-165`) treats `EINTR` on blocking `stdout.read()` as fatal, skips `group > 0` check before `kill(-group, SIGKILL)`, has a narrow post-reap PGID race, and panics on huge timeout floats (`102`); `from_ts` (`51`) can round `nanos` to `1_000_000_000`.
  - `sun::elevation` (`24-38`) does not clamp `.asin()` to `[-1.0, 1.0]` (`NaN` turns into brightness `0` via `sun::level`).
  - `text.rs:270-289` reads out-of-bounds if FreeType returns `bitmap.pitch < 0`.
  - `theme.rs`: `spread` (`569-570`) underflows on empty groups; `use_font` (`316-318`) divides by 0-advance `"0"`; `theme::font` (`341`) panics if a font file vanishes at runtime; `icon_image`/`faded_icon` use bare `.lock().unwrap()`; `fc_file` (`283-301`) spawns `fc-match` with no timeout on the main thread; `fit_text` (`643-652`) scans linearly instead of binary search.
- **Session, driver & hot-reload (`src/app.rs`, `src/driver.rs`, `src/session.rs`, `70-turzx.rules`):**
  - `70-turzx.rules` grants `uaccess` to `1a86:ca21`, `1d6b:0106`, `1d6b:0121` — missing `0525:a4a7` listed in `driver.rs:35`.
  - `driver.rs`: `Serial::write_all` (`320-331`) can spin on `n == 0`; `AWAKE_SINCE` lives in memory only (adds 5 s sleep every service restart); `565-572` checks `body_buf.len() > 250` before pushing `[0xEF, 0x69]`, skipping the byte-249 `0x00` delimiter when `len` is `249..=250`; `PreviewDisplay` (`613-621`) writes `preview.png` non-atomically.
  - `app.rs`: `reload_layout` (`799-834`) mutates global `THEME` before validating `use_font`, briefly pushes unpolled empty widgets to companion, misses `dim_brightness` while dimmed, and ignores `port`/`flip` changes; `flush()` (`1040-1068`) continues sending ignored `show_region` frames after `needs_full()` triggers; `--once` writes `preview.png` 8× for a single frame (`1073-1086`); `--duration` & `next_memory_check` use wall clock instead of monotonic time.
  - `session.rs`: `locked()` spawns `omarchy-shell` every 2 s; `hypr_ipc_query` (`54-75`) applies 2 s timeout per read; a Hyprland restart rotating `$HYPRLAND_INSTANCE_SIGNATURE` leaves the service permanently stuck `Mode::On`.
  - Binary paths (`app.rs:33`, `companion.rs:93`, `ai_usage.rs:318`) bake compile-time `CARGO_MANIFEST_DIR` instead of resolving relative to CWD / executable.
- **Session log reader (`src/agentlog.rs`):**
  - `read_to_end` (`1054`) has no byte cap (huge JSONL can trip the 400 MB RSS watchdog); `ctime_ns` mismatch (`1011`) resets logs on metadata changes (`chmod`/xattrs); `varint` (`793-806`) lacks a 10-byte limit and `agy_context` (`930-935`) casts `u64 as i64` without range validation; `gen_metadata` query (`882`) lacks `LIMIT 16`; `TokenLog::refresh` holds `self.inner` across disk/SQLite/`/proc` I/O (`1345-1393`); `events` clones full `PathBuf` per token event (`943`).

### Desktop Widgets (`src/widgets/`)
- **`ai_usage.rs`:**
  - Desktop countdown (`draw_stacked:1075` et al.) freezes on cached/stale text while pace ticks and phone/watch keep counting down; `reset_text` (`90-107`) overflows 5-char column width when `days >= 10`.
  - Dynamic `logo` (`draw_stacked:865-874, 900`, `min_span * 0.82`) lacks a `.max(1.0)` guard (panics/OOMs in `img::resample` on tight cards); `head_h` (`802`) measures `bold(25.0)` before `(f, lf)` fit (`882-886`); `stale_mark` (`1082`) at `logo_y - 6.0` can crowd the top margin on `i == 0`.
  - `reset_resolution` (`80-87, 541-543`): adds `+3599 s` on any bare hour string without minutes (e.g. `"2h"` -> `"2h59m"` on phone/watch) and adds `+59 s` past 5 h on `"5h00m"`.
  - `parse_duration` (`48-75`) misparses `"500ms"` as `500m` and doesn't guard `inf`/huge `f64`, which can trigger an **infinite loop** (`at + 3600.0 == at`) in `WorkWeek::pace`; `WorkWeek::pace` also omits `.min(end)` on `at + 3600.0`; `hours_span` rejects `"7-25"` (contradicting doc comment) and wraps `start == end` (`"0-0"`) to 24 h; `WorkWeek::weight` shifts night-shift day boundaries incorrectly.
  - `AiUsage::update` polls providers sequentially (up to 175 s on one worker), stamps `s.fetched`/`updated_at` *after* 20 s `reset_credits.py`, and wipes `s.reset_inventory` on any transient error despite the 600 s grace window; `codex_reset_credits` hardcodes a 75 s mtime cap and breaks on future mtimes; `run_cli` ignores non-zero exit codes; `draw_dense` (`1110-1117`) hardcodes `177 px` / `400 px` card geometry and `"100%"` width.
- **`agents.rs`:**
  - `model_label` (`66-93`) formats `"claude-opus-4-20250514"` as **`"Opus 4.20250514"`** and drops friendly names for `[1m]` or suffix variants (`claude-opus-4-6-fast`); `draw_list_single` (`1313-1318`) caps sessions at `max_rows` instead of total rows (`cap.min(rows - 1)` allows `max_rows + 1` rows when `rows > cap`).
  - `draw_detailed` (`1039, 1084-1099`): larger `icon = px(span)` (up to 48 px) lacks `.max(1)` guard and leaves `<= 0 px` bar width on cards narrower than ~380 px (fits `compact5`'s `w = 485` with ~93 px bar); `model_w` (`1024`) can still squeeze narrow cards.
  - `draw_hero` / `big_text_x` (`1129, 1142, 1480-1482`): `big_text_x(k)` hardcodes `BIG_ICON` (`56`), misaligning the `nudge` vine if `draw_big`'s `icon = px(span).min(BIG_ICON)` is smaller than 56 px.
  - `draw_summary` (`1451-1455`) counts `possibly_waiting` sessions (< 60 s) as working (double-counting and disagreeing with `phone_agents`); `draw_big` (`1231-1233`) omits `fit_text`; `known_claude_window` (`848-874` / `989-995`) stats/reads `~/.claude/settings.json` on the UI `draw()` path (up to 1 Hz when pulsing).
- **`cpu.rs`, `memory.rs`, `weather.rs`, `clock.rs`:**
  - `cpu.rs` (`103-118, 264-269`) ignores RAPL `max_energy_range_uj` wraparound and clears wattage on glitch; temperature discovery (`sys.rs:50-85`) misses `zenpower`/`Tdie`/`acpitz`.
  - `weather.rs`: `CACHE_SECONDS` (`191`) uses wall clock instead of `mono()`; unbounded static `CACHE`/`LOCKS` maps (`96-110`); `parse()` (`270-300`) aborts all conditions on a single `null` hourly point; `ts <= now_s` (`279`) skips future fall-back DST hours.
  - `clock.rs`: `draw_dense` (`369`) hardcodes `.take(5)` ignoring `hours`; `Weather::draw` (`weather.rs:358`) ignores `stale = "icon"` and `ClockWeather` `show = "weather"` wakes every 1 s (`1035`).
  - `memory.rs`: `Network` (`211-236`) takes sample-count `smooth` instead of seconds, halves the first rate via `[0.0]` seed, and double-counts `tailscale*`/`wg*`/`tun*` interfaces.

### Android Phone & Wear Companion (`android/`)
- **Phone FGS & network (`android/app/`):**
  - `LiveWidgetRefresh.java`: `sleepWait()` (`339`) uses `Object.wait(millis)` (pauses during Doze, stalling 1–2 s retries for 15+ min), and no short wakelock protects the reconnect handshake against the desktop's 3 s `read_before`; `WidgetRefresh` periodic job (`122-124`) calls `sync()` which never checks whether an active wait loop is hung or backed off; `startForeground` (`145`) lacks `try/catch` (`ForegroundServiceStartNotAllowedException`) and 3-arg `FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE`; `404 UNSUPPORTED` (`268-285`) skips `WidgetRefresh.syncSchedule()` and `DesktopData.publishWatch()`; `InterruptedException` (`322, 341`) is never cleared.
  - `DesktopData.java`: `STORE_LOCK` (`442`) stays held across 32 KB JSON parsing, `NotificationManager` IPC, and `Wearable.putDataItem` (contending with `MainActivity`/`UsageWidget` on the main thread); `addOnCompleteListener` (`522`) defaults to `MAIN_THREAD`; `pendingWatch` (`489-501`) ignores reverting non-waiting agent/usage snapshots; `UsageSnapshot.quotaChanged` (`242-258`) ignores `pacePercent`; `WATCH_PUB_AT` / `WATCH_PUB_WAITING_AT` (`485, 488`) stall on backward clock jumps; `socketFactory()` (`593-602`) is unsynchronized; `applyWaitResponse` (`351`) never resets `pollFailures`; `UsageSnapshot.parse` (`170`) turns `"epoch": null` into `"null"`.
  - `WidgetRefresh.java:103`: `setOverrideDeadline(0)` overrides `NETWORK_TYPE_ANY`, forcing guaranteed offline failures; `WatchRequests` (`22-27`) tap cooldown (`10 s`) is bypassed across separate job IDs (`MANUAL_REFRESH_JOB` vs `WATCH_VIEW_REFRESH_JOB`).
  - `UsagePanel.java` / `UsageWidget.java` / `MainActivity.java`: TalkBack omits window names for null/due quotas (`354, 365-367`), shows `100%` instead of `99%` (`388-389`), clips large `fontScale` text inside fixed `dp` heights, and clips `agent_fork`/`agent_effort` (`widget_agent.xml:64-99`); `UsageWidget` reads prefs twice per `redraw()` (`85-93`) and doesn't redraw on `MY_PACKAGE_REPLACED` (`33`); `MainActivity` leaks its `AlertDialog` on destroy and allows autofill on pairing tokens.
- **Wear companion (`android/wear/`):**
  - `RefreshReceiver.onReceive` (`10-13`) omits `goAsync()`, risking dropped complication taps when idle; `WatchStore.requestRefresh` (`128-131`) logs success before `sendMessage` finishes.
  - `WatchStore.hydrate` (`144-161`) races `onDataChanged()` and lacks `try/finally` around `items.release()`.
  - Clock skew > 60 s ahead (`WatchStore.java:35-44`, `WatchText.java:25-29`) marks watch readings permanently stale and renders `"Cached · Just now"`.
  - `AgentComplication` (`40, 71, 78, 84`) omits `TimeRange` on `N working`, shows agent #1's topic as `title` when `>= 2` agents wait, omits `title` from TalkBack `contentDescription`, and never calls `WatchStore.hydrate()`.
  - `TurzxTile.onTileEnterEvent` (`91-102`) triggers phone wake + urgent DataItem churn on every swipe when `UNPAIRED` or `PAUSED`; `resourcesVersion()` (`32-38`) hits `PackageManager` every tile render.
  - `WatchTileLayout` (`270-272, 368-383`) hides staleness when `> 3` agents overflow (`"+N more"`), clips `ic_fork`/effort when a model name is long, and lacks row/tile TalkBack semantics; `WatchText.elapsed` (`54-58`) exceeds 5 chars (`"48h12m"`) after 24 h.

### Pixel Watch Standalone (`pixel-watch/`)
- **`apps/health/`:**
  - `Recorder.kt:64, 88-91` pins `since ≈ 00:00` on first passive HR callback and never resets sitting time when `asleep` transitions `true -> false` or refreshes the tile on activity state changes.
  - `HealthTileService.kt:195-207`: when `day.since == 0L`, `stillMin` uses epoch `0` and colors `"Collecting data…"` warning amber; `stillMin` can also go negative on clock rollback.
  - Unfiltered `HeartRateAccuracy` (`Recorder.kt:67`) and linear chart scaling (`HealthTileService.kt:135-159`) allow one sensor glitch to crush HR bars and let a 4,000-step peak hour flatten 250–500 step active hours to `3 dp`.
  - `BootReceiver` (`Recorder.kt:98-104`) lacks `goAsync()`; `Permissions.kt` lacks API 33–35 `BODY_SENSORS` handling despite `minSdk = 33`; `MainActivity.kt` prints 24-hour time (`66-67`) and omits `ActivityNotFoundException` catch on Fitbit intent (`87`).
- **`apps/weather/`:**
  - `WeatherTileService.onTileRequest` (`38-49`) runs 16+ s synchronous HTTP inline against SysUI's ~10 s tile timeout; `"No connection"` locks `FRESHNESS_MS = 30 min` (`31, 74`); >24 h stale caches collapse daily high/low to `0°/0°` (`125-126`); `Forecast.kt:87` doesn't close `inputStream`; °F/°C changes don't invalidate cache; `Weather.get` is unsynchronized; high/low colors conflict across tile (`WARM`/`COOL`), app (`MUTED`), and `pixel-watch/CLAUDE.md:99` (`white`/`grey`).
- **`apps/launcher/`:**
  - ~3 s startup lag comes from eager `it.loadIcon(pm)` Binder IPC for every installed app (`Favorites.kt:29-50`, even synchronously on main thread inside `FavoritesTileService.onTileRequest:30` which displays only text initials!) plus synchronous `toBitmap(96, 96)` during composition (`MainActivity.kt:52-54`).
- **`watchfaces/still/`:**
  - `slot_alarm` (`watchface.xml:286`) falls back to `defaultSystemProvider="NEXT_EVENT"` instead of `"EMPTY"`; `slot_alarm` and `slot_agent` (`281-346`) share identical customizable bounds; `slot_event` length filters (`211, 244`) drop real titles `<= 3` or `== 15` chars.

### Python & Shell Tooling (`scripts/`, `pixel-watch/scripts/`)
- **`scripts/tile_preview.py`:** `.installed` APK cache check (`131, 166-172`) skips `adb install -r` after `-no-snapshot-save` wipes the emulator; `EMU = "emulator-5554"` (`31, 127`) collides with `turzx-phone` and matches `offline`; `--stop` is not inside `finally:` (`268-282`), leaking ~2 GB RAM emulators on any failure; `SCENARIOS` stamps `time.time()` at import time (drifting during build/boot); exits `0` even on `> 114 dp` clearance failure.
- **`scripts/reset_credits.py`:** crashes on `"credits": null` / `"grants": null` (`30, 45`); `len(available) > count` runs before filtering expired grants (`45-51`); `lastActiveOrg` cookie interpolated into URL unvalidated (`94-97`); expired ChatGPT session sends `Bearer None`; makes two unpooled `requests.get` calls against Rust's 20 s timeout.
- **`scripts/device_log.py`:** `spread(..., signed=True)` (`188`) averages `-1` missing-timestamp sentinels into watch delivery stats; separate `events.1.log` / `events.log` reads (`67-82`) drop rotated history; empty `XDG_STATE_HOME=""` (`76`, also `companion.rs:461`) reads `./turzx`; ADB errors are swallowed; dotless `source` prints `?.?` (`160`).
- **`scripts/phone_pair.py`:** no cert expiry check (730 d) or `--rotate` flag, skips `private.der`/`token` permissions check on re-run, IPv4-only.
- **`pixel-watch/scripts/watch` & `bootstrap.sh`:** `connect` (`45-49`) can pair to phone over mDNS and overwrite `.watch-serial`; `emu` (`55-56`) hardcodes `emulator-5554`; `bootstrap.sh` installs `android-37.0` instead of `android-37.2`, omits `platform-tools`, and uses unpinned `releases/download/release/` jars.

---

## 4. P2 — Hygiene, Dead Code, Deprecated APIs, Test Gaps & Doc Drift

- **Large uncommitted working tree:** 48 modified/deleted + 8 untracked files on `0954602` spanning desktop push default, UI/badges, Antigravity models, audit fixes, countdown rounding, and larger desktop logos. Split into logical commits once device validation completes. (External `../pixel-watch` symlink and `pixel-watch.git-backup-empty` were removed on 2026-12-02 per `LOG.md:19-23`.)
- **Disabled / dormant watch code:**
  - `android/wear/.../WatchActivity.java` (288 LOC, disabled due to black Agents tile on back): manifest `taskAffinity="dev.turzx.usage"` + `singleTop` + `Theme.Material.NoActionBar` breaks swipe-dismiss return (unlike `pixel-watch/apps/*` which use `taskAffinity=""` and `Theme.DeviceDefault`), exacerbated by the old pre-fix `TileService.getUpdater(this)` leak; also lacks `hydrate()`, uses `cache.getAll()`, and leaves 3 unused strings + `WatchTheme` in the APK. Delete unless a >3-agent scrollable list is required.
  - `pixel-watch/apps/launcher` (215 LOC, `FAVORITES` empty, unused, slow).
- **Redundant code & inert config:** `_sources` unused in `widgets::make` (`src/widgets/mod.rs:36`, `src/app.rs:379-384`); unused `HealthLog.hrSum` (`HealthLog.kt:25`); unused `inventory_status` (`reset_credits.py:57`); unused `wx_wind.xml` (`apps/weather`); inert keys in `layouts/compact5.toml` (`window_labels`, `temp_size` with `align = "time"`, `cores`/`power_warn`/`watt_digits` while `power = false`); duplicated `[display]` parsing (`app.rs`), `truthy` (4×), and weather/day-color/hi-lo formatting across `clock.rs` and `weather.rs`.
- **Deprecated APIs & SDK gap:** `Image.Builder()` / `setResourceId(String)` (`protolayout:1.4.2`, `WatchTileLayout.java:373, 458`), `TileService.onTileEnterEvent` (`tiles:1.6.2`, `TurzxTile.java:91-102`), `statusBarColor`/`navigationBarColor` (`styles.xml`), `new URL(...)` (`DesktopData.java:588`), `targetSdk = 36` vs `compileSdk = 37` (`android/app`, `OldTargetApi`).
- **Test coverage gaps:** Zero unit tests in 10/16 Rust core modules (`text`, `img`, `draw`, `theme`, `sun`, `sys`, `widget`, `main`, `log`, `sample`), 6/9 Rust widgets (`cpu`, `gpu`, `memory`, `burn`, `clock`, `weather`), `:android:app`, `:android:wear`, all `pixel-watch/apps/*`, and 4/5 Python scripts. Key missing cases: `agentlog` plan-execute orchestrator / SQLite / protobuf / `open_agy()` DB locks, `companion::handle` HTTP/auth, `WorkWeek::pace` DST, `agents::model_label` dates, and pure-Java `DesktopData`/`LiveWidgetRefresh`/`WatchStore`/`AgentComplication` state machines.
- **Doc & layout-comment drift spotted 2026-12-02:**
  - `layouts/compact5.toml:3-4`: header comment still says `"name colors carry what matters"` after line `104` set `context_colors = false`.
  - `STATUS.md`: header/table misses late 2026-12-01 Watch Usage expiry fix, 2026-12-02 reset-countdown rounding installs, and 2026-12-02 larger-logos desktop restart (`LOG.md:8-42`); line `15` (`Health (tile 1), Weather (tile 2)`) disagrees with `audit-tile1..4.png` (`Usage 1 / Agents 2 / Health 3 / Weather 4`); line `35` `HealthLog` `install -r` survival is already confirmed yes.
  - `MAP.md`: line `90` still instructs installing the 2026-12-01 build; line `92` cites `34 Rust + 4 Python + 15 JVM` tests (now **35 Rust + 4 Python + 16 JVM**); minor LOC and `shots/` counts (57 top-level / 81 total PNGs).
  - `PLAN-push.md:3-6`: still says `"not yet installed"`.
  - `pixel-watch/watchfaces/still/README.md:67-68`: still says watch runs `e79f500` 60 s linger.
  - `README.md:122`: still says Antigravity only gets model from CLI flags and misses `/model` switches.
  - `DESIGN.md`: line `228` says `"five-minute Antigravity fetch"` (code default is 60 s); line `185` (`"3 samples"`) contradicts line `272` (`"2-sample mean"`).
  - `pixel-watch/.claude/skills/`: `wear-app/SKILL.md` recommends copying unused `apps/launcher` and adding an already-present complications dep; `watch/SKILL.md` cites unsupported `show-tile --ei index N`.

---

## 5. Potential Improvements Roadmap

### Tier 1 — Quick Wins (Small, High-ROI Fixes)
- **Antigravity Orchestrator (`src/agentlog.rs`):** read latest `executor_metadata` (`17.1.60.1` execution enum + `17.1.46.2.2` `plan_execute_protocol`) and `annotations/<id>.pbtxt` `plan_execute:true`; widen `gen_metadata` lookback to `LIMIT 128` skipping `worker` and plan-execute execution rows (`f3 == exec_enum`), setting `orchestrator = true` so `4 Neon ⑂` displays correctly; teach `open_agy()` to also accept open `conversations/<id>.db` FDs backed by `annotations/<id>.pbtxt`, with unit tests.
- **Watch Health:** aggregate `steps[b]` (or trailing 5–15 min window) + `USER_ACTIVITY_EXERCISE` for `lastMove`; use `ZonedDateTime` day/bucket math in `HealthLog`; keep `"Collecting data…"` muted when `since == 0L`; add `goAsync()` to `BootReceiver`.
- **Phone & Watch Companion:** set `receipt.setReferenceCounted(false)` + `isHeld()` (`LiveWidgetRefresh.java`); switch `MainActivity` toggles to `OnCheckedChangeListener`; drop `setOverrideDeadline(0)` (`WidgetRefresh.java`); add `goAsync()` to `RefreshReceiver`; wrap `items.release()` in `try/finally` and guard `hydrate()`/`put()` synchronization; skip `onTileEnterEvent` refresh when `UNPAIRED`/`PAUSED` and cache `resourcesVersion()`; fix `AgentComplication` `TimeRange` for `N working`, multi-waiting `title`, and `hydrate()`.
- **Watch Weather:** move `MainActivity` initial `Weather.get()` off main thread, shutdown `ExecutorService` + pass `CancellationSignal`, close HTTP `inputStream`, shorten error freshness to 2–5 min.
- **Desktop Rust & Tooling:** `gpu.rs` `Device` enum + `OnceLock` NVML + `dlclose`; validate TOML `color`/`watt_digits`/`row_height`/`max_rows`; guard dynamic `logo`/`icon` `.max(1)` (`ai_usage.rs:900`, `agents.rs:1039`) and align `big_text_x` with `draw_big`'s actual icon size; fix `agents.rs` `head()`/`max_rows`/`model_label` date suffix/`draw_summary`; separate `weather_interval` + `Drop` guard for `ClockWeather::fetching`; clamp `codex_delta` & advance `scan_agy` mtime only after DB read succeeds; add `0525:a4a7` to `70-turzx.rules`; fix `watch memory` (`grep -zoP`); harden `tile_preview.py`, `reset_credits.py`, and `device_log.py`.
- **Docs & git hygiene:** reconcile the 2026-12-02 doc/comment drift above and commit clean logical slices after phone/watch verification.

### Tier 2 — Medium Refactors & Polish
- **Push/Poll Engine Hardening (`LiveWidgetRefresh.java`, `DesktopData.java`, `companion.rs`):** eliminate startup `cancelActiveWait()` races; protect handshake & 1–2 s retry with short timed wakelock; use `AlarmManager` for long wait backoff; check wait-loop health inside `job.periodic`; bypass `sinceAttempt` on `network`/`screen_on` when `FAILED`; move GMS/Notification IPC out of `STORE_LOCK` and fix `pendingWatch` reversions; tune `TCP_KEEPIDLE` from Doze battery trial results; move TLS handshakes/writes onto a bounded desktop pool with total deadline and waiter disconnect detection.
- **Split & Decouple `agentlog.rs` & `App` Config:** break `agentlog.rs` (1,535 LOC) into focused submodules with disk/SQLite/`/proc` I/O outside the mutex and bounded streaming reads; cache `known_claude_window` during `update()`; unify `[display]` parsing across `App::new` and `reload_layout`.
- **Modernize Wear Companion & Trim Dead Weight:** migrate `WatchTileLayout` to `Image.Builder(scope).setImageResource(...)` (`ProtoLayoutScope`), dropping `onTileResourcesRequest()`; decide delete vs fix for `WatchActivity.java` and `apps/launcher`; expand unit tests across `WorkWeek`, `agents`, `weather`, `cpu`, and pure-Java phone/watch policy classes.

### Tier 3 — Larger Product & Architecture Upgrades
- **Unified Watch Weather (`apps/weather` Complication → Still Slot 4):** make `WeatherTileService` cache-first/non-blocking, expose a `LONG_TEXT` `WeatherComplicationService` sharing `wx_*.xml` vectors, and append `slotId="4"` to `watchface.xml` — eliminating face/tile disagreement (`68°` vs `62°`) and deleting 13 raster PNGs + the 15-branch WFF condition table.
- **Health Accuracy & Detail Screen:** filter `HeartRateAccuracy`, switch charts to log/capped scaling so normal waking active hours read clearly, reset sitting time on `ASLEEP -> AWAKE`, and build a Compose detail view with full hourly HR/step charts (`STATUS.md:36-37`).
- **API 37 (`targetSdk 37`) & Companion Roadmap:** verify `connectedDevice` FGS + `POST_NOTIFICATIONS` + `onRecentInteractionEventsAsync` latency on Pixel Watch 5, then tackle phone timer/Health Connect relays if desired (`STATUS.md:38-44`).
