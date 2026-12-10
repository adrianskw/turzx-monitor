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
(6/6), Still watch face & icons, and Gradle code modules (6/6) carry automated tests (**213**
total: **120** Rust, **36** Python, **57** Gradle JVM, as of 2026-12-09):

| Area | Suite | What it verifies |
|---|---|---|
| Desktop app & core (`16/16`) | `src/{main,app,driver,companion,session,agentlog,theme,draw,img,text,sun,sys,widget,util,log,sample}.rs` | CLI parsing, deadline loop & clock jumps, layout reload brightness & session following, WorkerPool & frame flush diffing, rev C 250-byte framing & `needReSend`, HTTPS `/v1/snapshot` & `/v1/wait` auth/ordering/deadlines, Hyprland IPC, protobuf/JSONL agent parsing, FreeType positive/negative pitch blits, theme reload & digit formatting, subprocess timeouts, `/proc`/`hwmon` parsing. |
| Desktop widgets (`11/11`) | `src/widgets/{mod,agents,ai_usage,burn,clock,cpu,gpu,memory,weather}.rs` | Registry creation & option bounds, model labels & 50-row phone redaction, WorkWeek pace & reset formatting, Claude weekly reset roll-over, burn cache ring, clock/weather alignment & polar day sun, RAPL wrap & core grouping, NVML sample/unavailable renders, network virtual-interface filtering, Open-Meteo parsing & forecast layout. |
| Python tooling & assets (`9` files) | `tests/test_*.py` | `claude_statusline.py` atomic locking, partial callbacks & the kept weekly reset; `claude_resets.py` grants, browser cookies & curl header escaping; `phone_pair.py` cert/token permissions & IPv4 validation; `preview.py` atomic crop/zoom replace; `device_log.py` log merge & `-1` sentinel filtering; `tile_preview.py` emulator ownership & `pm path`; `pixel-watch/scripts/watch` serial safety, `validate`, `memory`, `tile`; icon generation & Still WFF XML consistency. |
| Phone & shared data (`:android:common` **30**, `:android:app` **4**) | `android/{common,app}/src/test/` | Feed parsing, exhausted red `99%` boundary & diffs, push cadences, saved reset expiries, `EventLog` sanitization/rotation, `WatchLink` constants, `DesktopData.parse` URL/token/DER cert verification, and `UsagePanel` layout scaling & zero-height guards. |
| Watch companion (`:android:wear` **5**) | `android/wear/src/test/` | Snapshot transitions & waiting renewals, and waiting/working complication decisions & valid ranges (tile geometry is checked by `scripts/tile_preview.py`). |
| Standalone watch apps (`:apps:health` **8**, `:apps:weather` **8**, `:apps:launcher` **2**) | `pixel-watch/apps/{health,weather,launcher}/src/test/` | Health DST buckets, 40-step move rule, JSON round-trip, sedentary warnings, API 33–35 vs 36+ permissions; Weather 12h/24h labels, Open-Meteo parsing, null/NaN & icon fallbacks, caching only a parsed forecast; Launcher favorite ordering, dedup & hidden filtering. |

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
