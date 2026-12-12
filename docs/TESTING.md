# Testing Turzx

Add an automated regression test for each fix and a behavior test for each new feature.
Use the existing suite that exercises the behavior at its entry point. Keep a second layer
of coverage when it verifies a separate contract, such as desktop JSON output and Android's
interpretation of that output.

## Run the suites

From the repository root:

```sh
cargo test --release
cargo clippy --all-targets -- -D warnings
/usr/bin/python3 -m unittest discover tests -v
(cd pixel-watch && mise exec -- ./gradlew lint test assembleDebug)
```

Rust uses the native libraries listed in the [setup guide](../README.md#setup). The render tests
use the configured font or its default. IPC, USB protocol fixtures, and the companion's local
listener tests require local sockets. Python uses the standard library, Pillow, OpenSSL for the
cookie and pairing fixtures, `rsvg-convert` for icon checks, and Bash with a fake ADB executable
for the watch helper. Gradle uses the JDK, Android SDK, and tooling declared in
[the watch build](../pixel-watch/mise.toml); add `--offline` when those dependencies are already
cached. Pure JUnit 4 suites run without Robolectric, keeping tested Android/Watch helpers free
of framework stubs (using `java.util.Base64`, `java.time.*`, and `org.json`).

For a focused run:

```sh
cargo test --release agentlog::tests
/usr/bin/python3 -m unittest tests/test_device_log.py
(cd pixel-watch && mise exec -- ./gradlew :android:common:testDebugUnitTest :android:wear:testDebugUnitTest)
```

Gradle test reports live under each module's `build/reports/tests/testDebugUnitTest/` and XML
results under `build/test-results/testDebugUnitTest/`.

## Coverage by behavior

All core Rust modules (16/16), widget implementations (9/9 files, all 11 kinds), Python scripts
(6/6), Still watch face & icons, and Gradle code modules (6/6) carry automated tests (**261**
total: **133** Rust, **50** Python, **78** Gradle JVM, as of 2026-12-11):

| Area | Suite | What it verifies |
|---|---|---|
| Desktop app & core (`16/16`) | `src/{main,app,driver,companion,session,agentlog,theme,draw,img,text,sun,sys,widget,util,log,sample}.rs` | CLI parsing, deadline loop & clock jumps, layout/font atomic reload & session following (including stale Hyprland socket recovery), WorkerPool & frame flush diffing, rev C 250-byte framing & `needReSend`, HTTPS `/v1/snapshot` & `/v1/wait` auth/ordering/deadlines & `bridges` revisions, bounded protobuf/JSONL agent parsing, verified Claude registry `bridgeSessionId` extraction & midnight rollover preservation, FreeType positive/negative pitch blits, theme reload & digit formatting, subprocess timeouts, `/proc`/`hwmon` parsing. |
| Desktop widgets (`11/11`) | `src/widgets/{mod,agents,ai_usage,burn,clock,cpu,gpu,memory,weather}.rs` | Registry creation & option bounds, model labels, 50-row phone redaction & safe `remote_id` export, bounded `WorkWeek` pace, live countdowns, Codex retry/reconciliation & reset formatting, Claude weekly reset validation, burn cache ring, `show = "weather"` interval/synchronous update & polar day sun, RAPL wrap & core grouping, NVML sample/unavailable renders, network virtual-interface filtering & `smooth` bounds, single-hour null resilience & forecast layout. |
| Python tooling & assets (`9` files) | `tests/test_*.py` | `claude_statusline.py` atomic locking, epoch bounds (`0 < t < 1e12`), non-mutating save, kept weekly reset & readings dated by the session's last reply (stale idle sessions dropped, unchanged newer replies advance stamps, newer lower readings kept); `claude_resets.py` grants, WAL/SHM cookie reads & curl header escaping; `phone_pair.py` cert/token existence/`0o600` permissions & IPv4 validation; `preview.py` atomic crop/zoom replace & bounds; `device_log.py` log merge, `getprop` filtering & `-1` sentinel handling; `tile_preview.py` scenario validation, emulator ownership & clearance exit status; `pixel-watch/scripts/watch` relative paths, persistent `.watch-mdns`, serial safety, `validate`, `memory`, `tile`; icon generation & Still WFF XML consistency. |
| Phone & shared data (`:android:common` **36**, `:android:app` **8**) | `android/{common,app}/src/test/` | Feed parsing, Claude and Codex `remote_id` validation, exact links for same-title Codex rows, dashboard fallback, inert sample rows, unified `[1m]`/2-part model labels, exhausted red `99%` & `pacePercent` diffs, push cadences, saved reset expiries, `EventLog` sanitization/rotation, `WatchLink` constants, `DesktopData.parse` URL/token/DER cert verification, symmetric `evaluateWatchPublish` decisions, and `UsagePanel` layout scaling & zero-height guards. |
| Watch companion (`:android:wear` **13**) | `android/wear/src/test/` | Snapshot transitions, raw `fetchedAt` clock-skew evaluation, horizon changes & waiting renewals, `AgentActionActivity` row action spec, exact thread routing from row extras and destination captions (`AgentActionTest`), and waiting/working complication decisions & valid ranges (tile geometry is checked by `scripts/tile_preview.py`). |
| Standalone watch apps (`:apps:health` **9**, `:apps:weather` **10**, `:apps:launcher` **2**) | `pixel-watch/apps/{health,weather,launcher}/src/test/` | Health DST buckets, 40-step move rule, multi-bucket proportional step intervals, JSON round-trip, midnight `asleep` rollover & sedentary warnings, API <33/33–35/36+ background & tile permissions; Weather 12h/24h labels, Open-Meteo parsing, location `timezone`, mismatched array lengths, null/NaN & icon fallbacks, caching only a parsed forecast; Launcher favorite ordering, dedup, `TileApp` & hidden filtering. |

These regressions exercise handoffs that can fail under load or clock changes.

- `log_records_are_consumed_before_reading_more_input` verifies that a complete agent record reaches the parser before the next read, even if that read fails. The tailing and rotation tests cover partial last records and token accounting.
- `lateSnapshotCannotOverwriteAnAlreadyEnqueuedUnpair` forces calls to reach the Wear publisher out of sequence. Only the unpair and subsequent new pairing reach the sink.
- `cacheAgeHandlesClockRollbackAndBothRefreshBoundaries` checks future timestamps, the 20-minute refresh boundary and the 24-hour stale heading.
- `parallel_refresh_keeps_each_providers_reset_deadline` simulates a 42-second gap between provider replies. It checks the fast provider’s elapsed countdown and whole-second deadlines exported for Codex, Gemini and Argon after a fractional observation.

Keep parser tests focused on field interpretation, policy tests focused on decisions, and
integration tests focused on data crossing a boundary. Tests use fixed timestamps or isolated
fixtures so live user quotas, credentials, logs, and devices stay out of the suite.

## Device checks

- Use `scripts/preview.py -l <layout>` (sample data by default, `--live SECONDS` for real data) or
  `target/release/turzx -l <layout> --preview <png> --once --sample-data` for visual review, and
  the physical display for USB wake, reconnect, and brightness checks.
- Use `scripts/tile_preview.py` for tile spacing checks (`<= 114 dp`). Verify actual launcher
  and Wear OS overlays, permissions, and complication delivery on the phone and watch when those
  paths change.
- Follow the [push verification plan](PLAN-push.md) for Wi-Fi transitions, Doze, and battery
  behavior. Gradle's JVM suites cover the update policies with synthetic readings.
