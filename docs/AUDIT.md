# Turzx Repository Audit Report (Pixel Watch Focus)

**Date:** 2026-11-29  
**Scope:** Full read-only audit of the repository (`src/`, `scripts/`, `layouts/`, `android/common`, `android/app`, `android/wear`, docs), with primary focus on the Pixel Watch / Wear OS stack and its phone-to-desktop companion pipeline. No source files were modified.

---

## 1. Executive Summary & Health Snapshot

The desktop Rust daemon (`src/`) is in solid shape overall (`cargo clippy --all-targets` exits with **0 warnings**; `cargo test --release` passes **23/23 tests**), and the security model for the new desktop ↔ phone HTTPS feed (pinned self-signed EC P-256 certificate with IP SAN, 256-bit constant-time Bearer token, `Proxy.NO_PROXY`, `allowBackup="false"`, `backup_rules.xml`) is unusually clean for a personal companion app.

However, the **Pixel Watch / Wear OS stack** (`android/wear`, `android/common`, and the phone relay in `android/app`) has several concrete functional bugs, layout overlap hazards on 41 mm watches, battery-drain patterns, and zero automated tests. Most notably:

1. **Tap-to-refresh on watch tiles silently does nothing** inside the polling cadence window (and `DataClient.putDataItem` suppresses duplicate unchanged payloads).
2. **Antigravity's Argon weekly quota is dropped** on the watch `UsageTile` whenever Gemini's 5h window is present.
3. **Percentage and reset-countdown text overlap** in `WatchTileLayout.figures()` on 41 mm Pixel Watches (and whenever `"Reset due"` appears or font scale > 1.0×).
4. **Watch battery & Doze issues:** both watch tiles wake every 60 s via `setFreshnessIntervalMillis(60_000)`, the phone marks every routine 1-minute push `setUrgent()`, yet the phone's `LiveWidgetRefresh` uses `Handler.postDelayed()` which freezes during Doze—starving the watch when the phone is asleep in a pocket.
5. **Disabled `WatchActivity`** (`android:enabled="false"`) leaves 259 lines of dead code, has concrete Wear OS lifecycle/surface causes for the "black Agents tile" symptom, and lacks initial `DataClient.getDataItems()` hydration on cold install/reboot.
6. **Desktop companion server (`src/companion.rs`)** handles TLS/HTTP synchronously on a single accept thread and permanently exits on any transient `listener.incoming()` error; meanwhile `src/widgets/ai_usage.rs` removed the 5-minute throttle on `agy -p /usage`, spawning a ~4 s CLI every 60 seconds 24/7.

### Verification Snapshot (Read-Only)
| Check | Result | Notes |
|---|---|---|
| `cargo clippy --all-targets` | **0 warnings** | Clean across all Rust modules including new `src/companion.rs` |
| `cargo test --release` | **23 / 23 passed** (1.14 s) | Covers layouts, driver PTY, IPC, memory stability, `companion` export |
| Android Lint (existing reports) | **0 errors**, 1–2 warnings | Only AGP/Gradle version notices (`8.13.2` / `8.13`) |
| Android / Wear unit tests | **0 tests** | No `src/test` or `src/androidTest` in `common`, `app`, or `wear` |
| Working tree | **Uncommitted** | `android/`, `src/companion.rs`, `scripts/phone_pair.py`, + 9 modified files |

---

## 2. Pixel Watch / Wear OS Deep Audit

### High Severity Findings

#### W1. Tap-to-refresh on watch tiles is silently dropped inside the cadence window
- **Locations:**
  - `android/wear/src/main/java/dev/turzx/usage/TurzxTile.java:43-45`
  - `android/wear/src/main/java/dev/turzx/usage/WatchStore.java:56-63`
  - `android/app/src/main/java/dev/turzx/usage/WatchRequests.java:10-14`
  - `android/app/src/main/java/dev/turzx/usage/WidgetRefresh.java:73-80`
  - `android/app/src/main/java/dev/turzx/usage/WatchSync.java:22-32`
- **What happens:**
  1. Tapping either tile fires `LoadAction` with clickable ID `"refresh"`, which calls `WatchStore.requestRefresh(this)` and sends `/turzx/watch/v1/refresh` with an empty `byte[0]` payload.
  2. On the phone, `WatchRequests.onMessageReceived()` calls:
     ```java
     DesktopData.publishWatch(this, false);
     WidgetRefresh.refreshNow(this, false);
     ```
  3. Because `manual` is hardcoded to `false`, `WidgetRefresh.refreshNow()` checks `(!manual && DesktopData.timeUntilRefresh(context) > 0)` and **immediately returns without scheduling a fetch** whenever the last attempt was within the configured interval (1 min to 60 min).
  4. `DesktopData.publishWatch(this, false)` writes the **identical** `DataMap` (same `STATE`, `BODY`, `FETCHED_AT`, `MAX_AGE`, `FAILED`). Wear OS `DataClient.putDataItem()` is a **no-op when the serialized DataItem bytes are unchanged**, so `WatchSnapshotListener.onDataChanged()` does not even fire on the watch.
- **Impact:** Tapping a tile on a 5/15/30/60-minute cadence (or within 60 s at 1-minute cadence) silently does nothing—contradicting `android/README.md:118-119`.
- **Recommendation:** Distinguish user taps from automatic sync requests (e.g., pass a `byte[]{1}` payload for explicit tile taps vs `byte[]{0}` for `onTileAddEvent`), pass `manual = true` to `WidgetRefresh.refreshNow` for explicit taps (or execute directly on `WidgetRefresh.NETWORK` with a short cooldown like 5–10 s so rapid double-taps don't hammer the desktop), and give immediate visual feedback or a brief freshness confirmation.

#### W2. Antigravity's Argon weekly quota is dropped on the watch `UsageTile` (and its header check is dead)
- **Locations:**
  - `android/wear/src/main/java/dev/turzx/usage/WatchTileLayout.java:109, 113, 134-142`
- **What happens:**
  ```java
  boolean argonOnly = providers.stream().allMatch(p -> p.shortWindow() == null && p.argon() != null);
  ...
  Quota first = provider.shortWindow() == null ? provider.argon() : provider.shortWindow();
  Quota weekly = provider.weeklyWindow();
  ```
  - Whenever Antigravity reports both the shared Gemini pool (`shortWindow` + `weeklyWindow`) and the Argon pool (`argon`), `provider.shortWindow()` is non-null, so **`provider.argon()` is completely ignored**—unlike desktop `compact5` (3 bars) and phone `UsagePanel` (extra Argon row).
  - Even if Antigravity reports *only* Argon (`shortWindow == null && argon != null`), `argonOnly` uses `allMatch(...)` across **all** providers. Because Claude and Codex always have `shortWindow != null` and `argon == null`, `argonOnly` evaluates to `false`, so Argon silently renders under the `"5h"` column header in Gemini blue (`R.color.gemini`) instead of `R.color.argon`.
- **Recommendation:** Either add a compact 3rd bar/sub-row for Argon under Antigravity (matching desktop `compact5` and phone `UsagePanel`, colored `R.color.argon`) or explicitly show Argon in its own labeled cell when present rather than relying on `allMatch`.

#### W3. Text overlap & clipping hazards in `WatchTileLayout` (especially 41 mm Pixel Watches & `"Reset due"`)
- **Locations:**
  - `android/wear/src/main/java/dev/turzx/usage/WatchTileLayout.java:52-71, 144-182`
  - `android/wear/src/main/java/dev/turzx/usage/WatchText.java:26-38`
- **Exact geometry check:**
  - `rowWidth = Math.min(202, width - 38)`, `cell = (rowWidth - 27 - 8) / 2`.
  - On a **41 mm Pixel Watch (`192 dp`)**: `rowWidth = 154 dp` → **`cell = 59 dp`**.
  - On a **45 mm Pixel Watch (`227 dp`)**: `rowWidth = 189 dp` → **`cell = 77 dp`**.
  - Inside `figures(Quota, cell)`, both the percentage (`21 sp` bold, `"99%"` ≈ `44 dp`) and the reset countdown (`11 sp` monospace, `"4d05h"` ≈ `33 dp`) are placed as **overlapping sibling children of a `Box`** (`HORIZONTAL_ALIGN_START` and `HORIZONTAL_ALIGN_END`), not a `Row`:
    - At `cell = 59 dp`, `44 + 33 = 77 dp` → **18 dp of direct text overlap** on 41 mm watches.
    - At `cell = 77 dp` (45 mm), `44 + 33 = 77 dp` → **0 dp gap**, colliding immediately if the user increases Wear OS font size (`sp` scales with user font preference while `dp` `cell` width does not!).
  - When `quota.resetDue(now)` is `true`, `WatchText.reset()` returns `"Reset due"` (**9 chars** ≈ `60 dp` at `11 sp` mono), which overlaps the percentage on **every** Pixel Watch size.
  - When `minutes < 60`, `WatchText.reset()` formats `0h45m` (5 chars) instead of `45m` (3 chars like desktop), unnecessarily crowding the cell.
  - In `addUsageRows()` (`lines 144-160`), `credits` sits inside `LOGO_COLUMN = 27 dp`: 3 ticks (`3 × 4 dp = 12 dp`) + `"12d"` (`10 sp` mono ≈ `18 dp`) = **`30 dp` > `27 dp`**, clipping/ellipsizing the expiry text.
- **Recommendation:**
  - Use a `Row` with weighted/constrained children (or scale percentage font size down for `width < 210` / use `dp` or capped font scaling where appropriate), shorten `"Reset due"` to `"now"` or `"0m"` on the watch, format `< 60 min` as `"45m"` instead of `"0h45m"`, and widen `LOGO_COLUMN` or tighten credit tick spacing so `3 ticks + "99d"` fits cleanly.

#### W4. Watch battery drain (`60 s` tile freshness + `setUrgent()` pushes) vs. missing initial Data Layer hydration
- **Locations:**
  - `android/wear/src/main/java/dev/turzx/usage/TurzxTile.java:52-53`
  - `android/wear/src/main/java/dev/turzx/usage/WatchStore.java:16-54`
  - `android/wear/src/main/java/dev/turzx/usage/WatchSnapshotListener.java:11-32`
  - `android/app/src/main/java/dev/turzx/usage/WatchSync.java:31`
- **Issues:**
  1. **Unconditional 1-minute freshness on both tiles:** `setFreshnessIntervalMillis(RefreshCadence.DEFAULT_MILLIS)` (`60_000 ms`) wakes both `UsageTile` and `AgentsTile` every minute—even when the phone cadence is 15/30/60 minutes or no agents are active. Wear OS recommends avoiding sub-20-minute `freshnessIntervalMillis` (and throttles it under Doze), favoring push-driven `TileService.getUpdater().requestUpdate()` plus ProtoLayout `Timeline` entries / `DynamicBuilders` for ticking countdowns and elapsed minutes.
  2. **Every routine sync is marked `setUrgent()`:** `WatchSync.java:31` calls `.setUrgent()` on every background poll, bypassing Wear OS Data Layer batching and waking the watch BLE/Wi-Fi radio every 60 seconds even while the watch screen is off. `setUrgent()` should be reserved for user-initiated refreshes or state transitions (e.g., an agent entering `WAITING` or pairing changes), not routine background polls.
  3. **No initial `DataClient.getDataItems()` hydration:** `WatchStore` only populates `SharedPreferences` when `WatchSnapshotListener.onDataChanged()` fires. If the watch app is installed/reinstalled/cleared while the phone already holds an up-to-date DataItem at `/turzx/watch/v1/snapshot`, `onDataChanged()` will not fire until the next *changed* phone snapshot (and tapping the tile hits Bug W1). Querying `Wearable.getDataClient(app).getDataItems(uri)` when `WatchStore.read()` finds an empty store (or in `onTileAddEvent`) immediately hydrates the watch from the already-replicated Data Layer.
  4. **Silent Wear API failures:** Neither `WatchSync.publish()` (`putDataItem`) nor `WatchStore.requestRefresh()` (`getConnectedNodes` / `sendMessage`) attaches an `OnFailureListener` or logs failures—making signature mismatches, disconnected nodes, or Play Services errors invisible.

#### W5. Disabled `WatchActivity` ("Agents tile comes back black") — root-cause analysis & dead code
- **Locations:**
  - `android/wear/src/main/AndroidManifest.xml:8-16`
  - `android/wear/src/main/java/dev/turzx/usage/WatchActivity.java:1-259`
  - `android/wear/src/main/res/values/styles.xml:1-7`
- **Likely causes of the "black Agents tile" after opening `WatchActivity`:**
  1. **Raw `Activity` + `Theme.Material.NoActionBar` instead of Wear OS swipe-to-dismiss theme (`Theme.DeviceDefault`):** On Pixel Watch (Wear OS 4/5/6), `Theme.Material.NoActionBar` with `windowBackground = #000000` disables/breaks standard Wear OS `windowSwipeToDismiss` translucent transitions and task return animation back to the SysUI tile carousel. Combined with `android:taskAffinity="dev.turzx.usage"` and `launchMode="singleTop"`, dismissing or backgrounding `WatchActivity` can leave a black window surface or trigger a tile-host surface loss.
  2. **Push update while Activity obscures the Tile in the same process:** `WatchActivity.onStart()` calls `WatchStore.requestRefresh(this)` (`line 69`), which causes `WatchSnapshotListener` to call `TileService.getUpdater(this).requestUpdate(AgentsTile.class)` while `WatchActivity` is in the foreground over the carousel. Updating a tile while an Activity from the same package covers the tile host is a known trigger for blank/black tile frames on Pixel Watch unless the tile also refreshes cleanly on `onTileEnterEvent`.
- **Additional issues in `WatchActivity.java` (currently dead code with `android:enabled="false"`):**
  - `onStart()` / `render()` builds `cache.getAll() + "@..."` (`line 85`), copying and stringifying the entire 32 KB JSON on every `SharedPreferences` callback.
  - Line 107–108 always formats `R.string.watch_agent_summary` (`"%1$d working · %2$d waiting?"`), so 3 idle sessions display `"0 working · 0 waiting?"`.
  - No `isScreenRound()` / chin-aware circular padding (`16 dp` horizontal padding clips corners on round displays) and no rotary input handler (`InputDevice.SOURCE_ROTARY_ENCODER` scrolling requires explicit handling or `WearableRecyclerView` / Wear Compose `ScalingLazyColumn` for crisp crown haptics).
  - **Dead code / unused resources** left behind while disabled: `WatchActivity.java` (259 lines), `WatchActivity.AGENTS`, `WatchText.pool()`, `WatchTileLayout.ROW_GAP`, `R.string.watch_window_usage`, `R.string.watch_window_empty`, `R.string.watch_agent_summary`, `R.string.watch_context_description`.

---

### Medium Severity Findings (Watch & Phone Relay)

#### W6. Phone `LiveWidgetRefresh` pauses during Doze & cannot start from `BOOT_COMPLETED` on Android 15/16 (`targetSdk = 36`)
- **Locations:**
  - `android/app/src/main/java/dev/turzx/usage/LiveWidgetRefresh.java:46-50, 66, 110`
  - `android/app/src/main/java/dev/turzx/usage/UsageWidget.java:22-24`
  - `android/app/src/main/AndroidManifest.xml:7, 40-42`
- **Issues:**
  1. **`Handler.postDelayed()` stops in Doze:** `LiveWidgetRefresh.java:110` schedules the next poll via `handler.postDelayed(poll, DesktopData.timeUntilRefresh(context))`. `Handler` runs on `SystemClock.uptimeMillis()`, which **stops advancing whenever the phone CPU enters sleep/Doze**. When the phone is locked in a pocket and the user checks their Pixel Watch, polls stall until the phone wakes up (screen on or maintenance window), leaving watch tiles stale.
  2. **`BOOT_COMPLETED` FGS restriction on API 35/36:** `UsageWidget.onReceive()` calls `WidgetRefresh.syncSchedule()` → `LiveWidgetRefresh.sync()` → `startForegroundService()` on `ACTION_BOOT_COMPLETED`. Starting a `connectedDevice` foreground service from `BOOT_COMPLETED` is disallowed on Android 15/16 (`targetSdk = 36`) and throws `ForegroundServiceStartNotAllowedException` (caught and swallowed at `LiveWidgetRefresh.java:48`), silently degrading post-reboot watch updates to 15-minute `JobScheduler` until the user opens the phone app.
  3. **`startForeground()` type argument:** `LiveWidgetRefresh.java:66` calls the legacy 2-arg `startForeground(NOTIFICATION_ID, notification())` rather than `ServiceCompat.startForeground` / 3-arg `startForeground(..., FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE)` on API 29+. Also note: using `connectedDevice` + `CHANGE_NETWORK_STATE` for an HTTPS polling loop over Tailscale is fine for sideloaded personal use, but would be rejected by Google Play policy if ever published (`dataSync` or `remoteMessaging` / WorkManager would be scrutinized).

#### W7. Outdated Wear OS Tile Preview PNGs
- **Locations:**
  - `android/wear/src/main/res/drawable-nodpi/tile_preview_{usage,agents}.png`
  - `android/wear/src/main/res/drawable-round-nodpi/tile_preview_{usage,agents}.png`
- **Issue:** All four preview PNGs depict an older tile design (grey `#171C25` cards on `#10141B` background, `"Usage"`/`"Agents"` titles, 2-line stacked percentages/timers, right-edge agent dot without logo badge) that no longer matches `WatchTileLayout.java` (pure-black `#000000` OLED, no card backgrounds, single-line `5h`/`7d` column headers, logo badge dots).

#### W8. Watch UI & Data Formatting Inconsistencies
- **Stale cache dimming (`WatchTileLayout.java:135`):** `addUsageRows` dims a provider bar only when `provider.stale()` is true, **not** when `reading.stale()` is true (phone hasn't reached desktop). Compare with phone `UsagePanel.java:269` (`provider.stale() || cached`).
- **Stale provider hides timestamp (`WatchTileLayout.java:123-124`):** If one provider (e.g., `agy`) is stale, the footer replaces `"2 min. ago"` with `"Some quotas stale"`, hiding how old the overall snapshot is.
- **Credit expiry under 24 hours (`WatchTileLayout.java:151`, `UsagePanel.java:299`):** `(expiry + 86_399) / 86_400` rounds a 5-hour expiry up to `"1d"` in green (`R.color.credit`), unlike desktop `src/widgets/ai_usage.rs:903-912` which switches to `"5h"` in amber/yellow within 24 hours. Also, `>3` saved credits silently cap at 3 ticks with no `+` cue.
- **Low-resolution watch bars (`WatchTileLayout.java:291`):** `pill(Math.max(height, width * percent / 100), height, color)` floors any non-zero fill at `6 dp` (~8–10% width)—the exact rounding bug `docs/DESIGN.md:148-151` eliminated on desktop.
- **Relative timestamp phrasing (`WatchText.java:20-23`):** For `< 60 s`, `DateUtils.getRelativeTimeSpanString(..., MINUTE_IN_MILLIS, ...)` renders `"0 min. ago"`. And if `fetchedAt == 0` ever slips through with a cached body, it formats as `"56 years ago"`.
- **Empty `counts()` row (`WatchTileLayout.java:225-244`):** If every session has `AgentState.UNKNOWN`, `counts()` returns an empty 0 dp `Row` with a 10 dp spacer below it. Also `R.string.watch_count_waiting` says `"%1$d waiting"` without the `?` used on phone (`"waiting?"`) and `WatchActivity` (`"waiting?"`).
- **Frozen `observedAt` on `AgentsTile` (`WatchTileLayout.java:209`):** `long observedAt = Math.min(now, snapshot.agentObservedAt)` pins elapsed minutes to the desktop snapshot's capture time rather than `now`. Good when stale (`"Last seen"`), but at a 15-minute phone cadence a live working agent's timer appears frozen for 15 minutes even when the tile re-renders every minute.

---

## 3. Desktop Companion & Core Rust Audit (`src/`)

### High Severity Findings

#### R1. Single-threaded blocking accept loop & permanent death on transient `accept()` error in `src/companion.rs`
- **Locations:** `src/companion.rs:59-76, 120-129, 180-236`
- **Issues:**
  1. **Permanent server death on transient error:**
     ```rust
     for socket in listener.incoming() {
         let Ok(socket) = socket else { break };
         let _ = handle(socket, config.clone(), &shared, &authorization);
     }
     ```
     Any transient `accept()` error (`ECONNABORTED`, `EMFILE`, `ENFILE`, `EAGAIN`, `EINTR`) breaks out of the loop and **silently kills the `turzx-phone` thread permanently** until `turzx.service` is restarted—with zero log output.
  2. **Head-of-line blocking:** `handle()` executes the TLS handshake, request read, and response write synchronously on the accept thread. A stalled mobile socket (common when a phone roams between Wi-Fi and LTE on Tailscale) blocks all subsequent connections for up to 3–6 seconds. Spawning a bounded connection handler or using a small 2-thread pool / short handshake timeout avoids stalling.
  3. **No shutdown check in `bind()`:** `bind()` (`lines 59-76`) sleeps in an infinite 10 s retry loop without checking `crate::app::RUNNING`, and `config_path()` (`line 82`) still ties `.turzx-phone` to `CARGO_MANIFEST_DIR` (breaking if the binary is deployed outside the source checkout without `TURZX_PHONE_DIR`).

#### R2. Removal of 5-minute `agy` throttle causes `agy -p /usage` to run every 60 seconds 24/7
- **Locations:** `src/widgets/ai_usage.rs:561, 630, 1116-1140` (vs. `README.md:114`, `docs/DESIGN.md:214`)
- **What happened:** The uncommitted diff deleted `fetch_every("agy")` (300 s) and `State::tried`, so `AiUsage::update()` now invokes `agy -p /usage --output-format json` **every 60 seconds**. Because `companion::shares("ai_usage")` keeps `ai_usage` updating continuously even when the USB display is off or unplugged (`src/app.rs:947`), `agy` (which takes ~4 s per invocation) now runs ~1,440 times/day (~96 minutes/day of CLI cold-starts) and risks hitting upstream quota/API rate limits.
- **Docs drift:** Both `README.md` and `docs/DESIGN.md` still state Antigravity is fetched every 5 minutes.

### Medium / Minor Rust & Script Findings

#### R3. Subtle companion widget behavior differences (`src/companion.rs`, `src/app.rs`, `src/widgets/agents.rs`)
- **`waiting` detection depends on the active display layout (`src/companion.rs:47-53`, `src/widgets/agents.rs:104`):** When `companion` reuses the layout's visible `Agents` widget, `self.waiting()` honors that layout's `waiting` option. In `compact5.toml`, `waiting = true`; in `default.toml` and `dense-vertical.toml`, `waiting` defaults to `false`, so the phone and Pixel Watch will never show `"Possibly waiting"` unless the layout enables it.
- **`pace_7d` mismatch on hidden fallback providers (`src/companion.rs:40-45`):** Hidden `AiUsage` collectors created by `missing_widgets()` use `Opts::default()` (`pace_7d = "linear"`), even if the active layout uses `pace_7d = "workweek"` for its visible providers.
- **Layout hot-reload momentarily resets companion cache (`src/app.rs:785-786`):** `reload_layout()` replaces `self.slots` and calls `sync_companion_widgets()`, briefly serving empty/stale companion readings until the fresh widgets complete their first fetch.
- **`since <= 0` edge case (`src/widgets/agents.rs:103-120`, `UsageSnapshot.java:63-65`):** If an agent session ever reports `mtime == 0.0`, `elapsedMinutes(now)` will display ~29 million minutes (`~490000h`). Guarding `since <= 0` on either side prevents garbage durations.
- **`scripts/phone_pair.py`:** Self-signed cert expires in 730 days with no expiry check/warning; no `--rotate` flag to regenerate a leaked token without manually deleting `.turzx-phone/`; IPv4-only (`ipaddress.IPv4Address`).

---

## 4. What Is Done Right

- **End-to-end companion security model:** Private TLS with a pinned EC P-256 certificate + IP SAN (`phone_pair.py` + `DesktopData.trustPairingCertificate`), 256-bit Bearer token checked with `subtle::ConstantTimeEq` (`src/companion.rs:215`), `Proxy.NO_PROXY`, `usesCleartextTraffic="false"`, `Cache-Control: no-store`, `allowBackup="false"`, `backup_rules.xml` excluding `sharedpref`, and `0700` umask/permission validation in `phone_pair.py`.
- **Clean privacy boundary:** Full filesystem paths, session transcripts, and provider cookies/tokens stay strictly on the desktop; `Agents::phone_agents()` sanitizes control chars, caps topic length (96 chars) and session count (50), and strips bare `$HOME` labels.
- **Headless / unplugged resilience (`src/app.rs`):** Moving `TurzxDisplay::open()` onto the `WorkerPool` (`Event::DisplayOpened`) lets the desktop continue collecting usage and serving the phone/watch feed seamlessly while the 5" USB display is blanked, locked, or unplugged.
- **Wear OS resource versioning (`TurzxTile.java:28-34`):** Tying `resourcesVersion()` to `packageInfo.lastUpdateTime` neatly avoids the classic Wear OS Tiles bug where changed `R.drawable.*` IDs across rebuilds render blank icons.
- **Pure-black OLED aesthetic (`android/wear/src/main/res/values/colors.xml`):** Overriding `page` to `#000000` and dropping card backgrounds on the watch eliminates bezel clipping and saves OLED power.
- **Rust quality & memory discipline:** Zero `clippy` warnings, 23 passing tests (including a 40-frame flat-RSS test and `O_CLOEXEC` PTY fix in `src/driver.rs`), fixed 4-thread `WorkerPool`, reusable image/serial buffers, and `Drop` for FreeType `FT_Face`.

---

## 5. Testing, Documentation & Repo Hygiene Gaps

1. **Zero automated Android / Wear OS tests:** Neither `android/common`, `android/app`, nor `android/wear` has a single unit test. High-value pure-Java classes (`UsageSnapshot.parse`, `RefreshCadence`, `WatchText`, `WatchTileLayout` geometry math, `DesktopData.parse`) can all be covered with fast JVM JUnit tests without an emulator.
2. **Stale documentation:**
   - `CLAUDE.md` and `docs/DESIGN.md` do not yet document `src/companion.rs`, `scripts/phone_pair.py`, `android/` (`:common`, `:app`, `:wear`), the new `rustls`/`httparse`/`subtle` crates, or async headless display reconnection in `src/app.rs`.
   - `README.md` and `docs/DESIGN.md` still claim `agy` refreshes every 5 minutes (now 60 s).
3. **Build / release hygiene:**
   - `android/app/build.gradle` and `android/wear/build.gradle` have no `release` build type, R8/ProGuard config, or shared signing config block—both rely on the local machine's debug keystore (which `android/README.md:35-37` correctly warns must match between phone and watch).
   - `scripts/__pycache__` and `tests/__pycache__` contain both `.cpython-314.pyc` and `.cpython-315.pyc` artifacts on disk (gitignored, harmless, just noisy).
   - All companion/Android/Wear work is currently uncommitted in the working tree.

---

## 6. Prioritized Action Plan

### P0 — Fix Functional Bugs (Pixel Watch & Companion Core)
1. **Fix watch tap-to-refresh (`WatchStore`, `TurzxTile`, `WatchRequests`):** Send a distinct payload for explicit tile taps so `WatchRequests` runs a real refresh (`manual = true` with a short debounce) and always pushes a fresh DataItem timestamp back to the watch.
2. **Hydrate watch on cold install/empty store (`WatchStore`, `TurzxTile`):** Call `Wearable.getDataClient(app).getDataItems(uri)` when local prefs are empty or in `onTileAddEvent()`, and add `.addOnFailureListener(...)` logging on Wear `DataClient`/`MessageClient` calls.
3. **Fix `WatchTileLayout` text overlap & Argon quota (`WatchTileLayout`, `WatchText`):**
   - Replace the overlapping `Box` in `figures()` with a non-overlapping `Row` (and adapt font size for `width < 210` / 41 mm watches).
   - Shorten `"Reset due"` to `"now"`/`"0m"` and format `< 60 min` as `"45m"` instead of `"0h45m"`.
   - Surface Antigravity's `argon` weekly quota on `UsageTile` (or fix the column/header logic so Argon is never dropped or mislabeled as `"5h"`).
   - Widen `LOGO_COLUMN` or tighten credit spacing so 3 ticks + `"99d"` fits without clipping.
4. **Harden `src/companion.rs` accept loop:** Log and `continue` (don't `break`!) on transient `listener.incoming()` errors, and avoid head-of-line blocking on stalled mobile sockets.

### P1 — Battery, Reliability & Watch UX Polish
5. **Fix watch & phone battery/Doze behavior:**
   - Remove `setUrgent()` from routine 1-minute `WatchSync.publish()` calls (reserve it for explicit watch refreshes, pairing changes, or state transitions).
   - Raise `TurzxTile.setFreshnessIntervalMillis` (or replace static countdown strings with ProtoLayout `Timeline` / `DynamicBuilders` entries so Wear OS ticks countdowns locally without waking the `TileService` every 60 s).
   - Replace `Handler.postDelayed()` in `LiveWidgetRefresh` with an alarm/Doze-aware trigger (or `WorkManager` / `AlarmManager.setAndAllowWhileIdle` fallback) so pocketed phones keep updating the Pixel Watch.
6. **Re-evaluate `agy` polling interval (`src/widgets/ai_usage.rs`):** Restore a 3–5 minute cadence (or configurable per-provider throttle) for `agy -p /usage`—or intentionally document the 60 s cadence if the ~4 s/min cost is acceptable.
7. **Decide on `WatchActivity`:** Either delete the disabled `WatchActivity.java` and its dead resources/strings cleanly, **or** rebuild it with `Theme.DeviceDefault` + Wear OS swipe-to-dismiss + `onTileEnterEvent` refresh + round-screen padding so returning to `AgentsTile` never blanks out.
8. **Regenerate `tile_preview_{usage,agents}.png`** to match the current pure-black OLED tile layout, and align stale dimming + `<24h` credit expiry formatting across watch, phone, and desktop.

### P2 — Tests, Docs & Commit Hygiene
9. **Add JVM unit tests under `android/common` and `android/wear`** for `UsageSnapshot.parse()`, `WatchText` formatting, `RefreshCadence`, and `DesktopData.parse()`.
10. **Update `CLAUDE.md`, `docs/DESIGN.md`, and `README.md`** to document the Android/Pixel Watch architecture, `src/companion.rs`, async display reconnect, and accurate `agy` cadence, then commit the companion work cleanly.

---

## 7. Improvement Roadmap: From Quick Wins to Bigger Ideas

Organized from lowest-effort / highest-certainty improvements up to larger Pixel Watch and ecosystem bets.

### Tier 1 — Small & Obvious (High Confidence, Minutes Each)

- **Fix watch countdown formatting (`WatchText.java`):**
  - Format `< 60 min` as `"45m"` instead of `"0h45m"` (saves 2 characters inside tight watch cells and matches desktop `reset_text()`).
  - Replace `"Reset due"` with `"now"` or `"0m"` on the watch so it never collides with percentages.
  - Format `< 60 s` relative age as `"Just now"` instead of `"0 min. ago"`, and guard `fetchedAt == 0` / `since <= 0` so corrupt timestamps never render `"56 years ago"` or `"490000h"`.
- **Make tap-to-refresh actually refresh (`TurzxTile.java`, `WatchStore.java`, `WatchRequests.java`):**
  - Send `new byte[]{1}` for explicit tile taps vs `new byte[]{0}` for automatic `onTileAddEvent` hydration.
  - In `WatchRequests.onMessageReceived`, treat `byte[]{1}` as a manual refresh (with a short 5–10 s debounce) so tapping a watch tile works regardless of the phone's 5/15/60-minute slider setting.
- **Hydrate the watch from existing Data Layer state (`WatchStore.java`):**
  - When local `SharedPreferences` is empty (fresh install, cleared cache, or `onTileAddEvent`), read `/turzx/watch/v1/snapshot` via `Wearable.getDataClient(app).getDataItems(uri)` so the tile populates immediately without waiting for a new desktop change.
  - Add `.addOnFailureListener(...)` logging to `putDataItem`, `getConnectedNodes`, and `sendMessage` so pairing/signature issues surface in `logcat`.
- **Prevent silent server death in `src/companion.rs`:**
  - Change `let Ok(socket) = socket else { break };` to log the `accept()` error and `continue` (with a tiny backoff on `EMFILE`/`ENFILE`).
  - Check `crate::app::RUNNING` inside `bind()` so shutdown is clean if Tailscale isn't up yet.
- **Stop dimming mismatch & copy drift:**
  - In `WatchTileLayout.addUsageRows()`, dim provider bars when `reading.stale() || provider.stale()` (matching phone `UsagePanel.java:269`).
  - Match `< 24 h` saved-reset expiry to desktop (`"5h"` in amber `R.color.agent_waiting` instead of `"1d"` in green), and show a `+` cue when `savedResets > 3`.
  - Align `"waiting?"` phrasing across phone, watch tile, and watch activity, and hide `counts()` when all counts are zero (`UNKNOWN`-only sessions).
- **Drop dead code & refresh stale previews:**
  - Remove unused symbols (`WatchText.pool`, `WatchTileLayout.ROW_GAP`, `WatchActivity.AGENTS`, unused `strings.xml` entries) and regenerate the 4 `tile_preview_{usage,agents}.png` assets to match the pure-black OLED tiles.
  - Restore a 3–5 minute per-provider throttle for `agy -p /usage` in `src/widgets/ai_usage.rs` (or update `README.md` / `docs/DESIGN.md` if 60 s is intentional).

---

### Tier 2 — Refinement & Polishing (Pixel Watch Feel, Battery & Reliability)

- **Bulletproof round-screen typography & layout across 41 mm and 45 mm Pixel Watches (`WatchTileLayout.java`):**
  - Replace the overlapping `Box` in `figures()` with a true `Row` (weight/ellipsize-safe) and scale type down cleanly on `width < 210 dp` (41 mm) and under larger system `fontScale`.
  - Widen `LOGO_COLUMN` (or place credit ticks compactly under the logo without colliding with `"99d"`).
  - Surface Antigravity's **Argon** weekly quota properly on `UsageTile`—either as a slim 3rd progress bar beneath Antigravity's weekly bar (mirroring desktop `compact5`'s sky-blue Argon bar) or as a dedicated toggle/compact third line when present.
  - Clip bar fills cleanly (or use a thin 4–5 dp track) so 1–5% usage doesn't look like 10%.
- **Real ProtoLayout Timelines & Dynamic Expressions instead of 60 s polling (`TurzxTile.java`, `WatchTileLayout.java`):**
  - Stop waking both `TileService`s every 60 seconds with `setFreshnessIntervalMillis(60_000)`.
  - Use Wear ProtoLayout **Dynamic Expressions** (`DynamicInstant.platformTimeWithSecondsPrecision()` / `DynamicDuration`) or multi-entry `Timeline` validity windows (e.g., 1-minute or 5-minute timeline entries for the next 15–30 minutes) so countdowns (`2h41m`), agent elapsed times (`6m`), and `"Updated 2m ago"` tick smoothly on-watch with **zero process wakeups**!
  - Remove `.setUrgent()` from routine 1-minute `WatchSync.publish()` calls; keep `.setUrgent()` only for explicit watch tap refreshes, pairing/sync toggles, and state transitions (e.g., an agent newly entering `WAITING`).
- **Keep the Pixel Watch fresh while the phone sleeps (`LiveWidgetRefresh.java`, `WidgetRefresh.java`):**
  - `Handler.postDelayed()` pauses in Doze. Use `AlarmManager.setAndAllowWhileIdle()` (or a `Wakeful`/coroutine ticker synced to `elapsedRealtime`) when Watch Sync is on at short cadences, or trigger a phone refresh whenever the watch tile enters the viewport (`TileService.onTileEnterEvent()` -> lightweight message to phone -> immediate refresh if older than e.g. 60 s).
  - That **`onTileEnterEvent()` pull-on-glance** pattern is huge for battery: the phone doesn't even *need* to wake the watch every 60 s while your wrist is down—simply swiping to the Turzx tile triggers an immediate fresh pull!
- **Give visual tap-to-refresh feedback on the watch:**
  - When tapping a tile, store a short `refreshRequestedAt` timestamp in `WatchStore` and briefly show `"Refreshing…"` in the tile footer (or a subtle tint) until `WatchSnapshotListener` delivers the updated snapshot, so the user knows the tap registered.
- **Harden `src/companion.rs` concurrency & config:**
  - Dispatch accepted sockets to a tiny bounded pool (e.g., 2 threads) or short handshake timeout so a half-open roaming phone connection cannot block another request.
  - Resolve `.turzx-phone` via `TURZX_PHONE_DIR` → `~/.config/turzx/phone` → `CARGO_MANIFEST_DIR/.turzx-phone`, and add `--rotate` + certificate-expiry warnings to `scripts/phone_pair.py`.
- **Add fast JVM unit tests for Android & Wear (`:common`, `:app`, `:wear`):**
  - Cover `UsageSnapshot.parse()` (all providers, Argon-only, missing agents, malformed fields), `WatchText` formatting, `RefreshCadence.staleAfter()`, `DesktopData.parse()` (valid/invalid URIs & tokens), and `WatchTileLayout` width calculations for 192 dp (41 mm) and 227 dp (45 mm).

---

### Tier 3 — Bigger Things to Try (High-Value Pixel Watch Upgrades)

1. **Watch Face Complications (`ComplicationDataSourceService`) — glanceable without swiping to a tile:**
   - Expose 2–3 native Wear OS complications straight from `android/wear` using the existing `WatchStore` cache:
     - **Active Agents (`SHORT_TEXT` / `SMALL_IMAGE`):** e.g., `"2● 1!"` or `"3 agents"` with an amber tint whenever any session is `WAITING`—one glance at your watch face tells you an agent needs approval.
     - **Primary Quota (`RANGED_VALUE`):** a circular arc gauge around the watch face showing your highest-used 5h quota (or Claude/Codex 5h %) with a clear label.
     - **Next Reset / Burn (`SHORT_TEXT`):** countdown to the soonest quota reset.
   - Pushing a complication update via `ComplicationDataSourceUpdateRequester` inside `WatchSnapshotListener.onDataChanged()` costs almost zero extra code and makes the Pixel Watch dramatically more useful day-to-day.

2. **Proactive Wrist Haptics when an Agent Is Waiting (`possibly_waiting`):**
   - You already detect `possibly_waiting` on desktop (Claude/Codex stopped on a permission prompt or question) and sync it to the phone/watch!
   - Adding an opt-in **"Alert when agent waits"** toggle (on phone or watch) that posts a subtle, deduplicated Wear notification (bridged or local on-watch via `WatchSnapshotListener` when `waiting` count transitions `0 → ≥1` or a new session enters `WAITING`) turns the Pixel Watch from a passive glance display into an active nudge so you never leave an agent stalled for 20 minutes while grabbing coffee.
   - Include a cooldown/dedupe per `(tool, topic, since)` so it taps your wrist once per prompt, not every minute.

3. **Proper Full-Screen Watch App (Rebuilding `WatchActivity` cleanly in Wear Compose or Material 3 Expressive):**
   - If you want the full agent list (all 5–10 sessions + context-fill bars + model/effort + pull-to-refresh) back on the watch without the black-tile bug:
     - Use **`androidx.wear.compose:compose-material3`** (`ScalingLazyColumn` + `TimeText` + `PositionIndicator` + `SwipeDismissableNavHost`) with `Theme.DeviceDefault` so rotary crown scrolling, haptics, round-screen edge scaling, and swipe-to-dismiss back to the tile carousel work natively as Wear OS expects.
     - Avoid calling `TileService.getUpdater().requestUpdate()` while `WatchActivity` is foregrounded; instead trigger a clean refresh in `TileService.onTileEnterEvent()` when the user returns to the tile.
     - Keep **tap-header = refresh**, **tap-list / "+N more" = open full agent list**, so both actions are intuitive and unambiguous.

4. **Direct Watch-to-Desktop Mode over Wi-Fi (Phone-Optional Fallback):**
   - When the Pixel Watch is on home Wi-Fi (or LTE with Wear Tailscale, if ever installed) and the phone is out of Bluetooth range or Dozing, the watch could optionally fetch `/v1/snapshot` directly if the phone shares the pairing config (or stay phone-relayed by default and only fall back when `getConnectedNodes()` is empty). Probably unnecessary if your phone is always nearby, but worth considering if you leave your phone on your desk while walking around the house.

5. **Interactive Tile Switching / Multi-Page or Configurable Tile:**
   - Wear OS Tiles support `State` (`StateBuilders.State`) inside `LoadAction`, which lets a single tile toggle views in-place without launching an Activity—for example:
     - On `UsageTile`: tap the Antigravity row (or toggle button) to flip between **5h / 7d** and **Argon / Saved Resets detail** (or toggle `workweek` vs `linear` pace).
     - On `AgentsTile`: tap `"+3 more"` to **page through sessions in-place** (`page 0` → `page 1` → `page 0`) right inside the tile! That completely sidesteps launching `WatchActivity` (zero risk of the black-tile bug, instant response, zero activity transition overhead!).

6. **Richer Telemetry Snapshot (`version: 2` or additive v1 fields):**
   - Add optional lightweight desktop telemetry to `/v1/snapshot` (e.g., CPU/GPU temp alert flag when throttling, or today's token burn rate from `agentlog.rs`) so the phone app (or an optional watch complication) can surface thermal warnings or daily burn alongside quotas—without breaking v1 clients thanks to additive JSON fields.

7. **Automated Tile Render Snapshot Tests:**
   - Add a Robolectric + Wear ProtoLayout test (or `androidx.wear.tiles:tiles-testing` + `tiles-renderer`) that renders `UsageTile` and `AgentsTile` at both `192 dp` (41 mm) and `227 dp` (45 mm) across sample states (empty, stale, 3+ agents, Argon present, `"Reset due"`, 3+ saved credits) and exports PNGs—so `tile_preview_*.png` can be auto-generated from the real `WatchTileLayout` code and never go stale again!
