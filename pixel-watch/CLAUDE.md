# pixel-watch

> Part of the turzx repository (moved in 2026-11-29). This folder holds the repository's one
> Gradle build. It also builds the Turzx phone app and watch companion in `../android/` as
> `:android:app`, `:android:common` and `:android:wear` (`watch install android/wear`).

> Picking this up mid-stream? Read `HANDOFF.md` first: what the user wants, current state, open threads.

Personal customization repo for a **Pixel Watch 5 (Wear OS 7)**: watch faces,
tiles, apps, and the app drawer. Everything is sideloaded over ADB; nothing
here is published to Play.

## Layout
- `watchfaces/<name>/` — one Watch Face Format (WFF) bundle per folder. Resource-only
  APK: `res/raw/watchface.xml`, `res/xml/watch_face_info.xml`, preview PNG. No code.
- `apps/<name>/` — Kotlin + Compose for Wear OS apps, tiles, complication providers.
- `design/` — SVG mockups and reference renders (design before writing WFF XML).
  `design/icons/weather_icons.py` is the one source for weather icons: PNGs for faces
  (`--face <name>`) and vector drawables for apps/tiles (`--app <name>`).
- `scripts/watch` — device helper (on PATH via mise). `watch help` lists commands.
- `scripts/bootstrap.sh` — one-time toolchain install (JDK, SDK, emulator, WFF tools).
- `tools/wff/` — Google's `wff-validator.jar` and `memory-footprint.jar` (gitignored).
- New module = copy a sibling folder and change namespace/applicationId; `settings.gradle.kts`
  picks up every folder with a `build.gradle.kts` automatically.

## Toolchain
- Run everything through mise (`mise exec -- …` or an activated shell): JDK 21, Gradle 9.9,
  `ANDROID_HOME=~/Android/Sdk`. AGP 9.5 with built-in Kotlin (don't apply `kotlin-android`).
- Versions live in `gradle/libs.versions.toml`.
- compileSdk 37. Watch faces: WFF v4 / minSdk 36. The watch is API 37, so WFF v5
  is likely available (blend modes, text line spacing, auto-size TextCircular, etc.).

## Device
- **The watch** (checked 2026-11-28): Pixel Watch 5 LTE (`wisteria_lte`), API 37 / Android 17
  base (build CP3A.260905.002), 480×480 px at 320 dpi. Already paired with this computer.
- Reconnect: `watch connect` (no args) finds it over mDNS while Wireless debugging is on and
  uses its stable mDNS name as the serial. New computer: on the watch, Wireless debugging →
  Pair new device, then `watch pair IP:PORT CODE` (the pairing port shows in `adb mdns services`).
- Platform limits found on this watch: Health Connect's service exists but isn't exposed to
  apps (`getSystemService` returns null), so sleep/HRV/SpO2/resting HR aren't readable on-watch.
  Tiles get live HR, steps, calories, distance, floors via `PlatformHealthSources`.
  Health Services passive monitoring works (HR + step batches arrive in the background;
  `flushAsync()` forces a delivery); `apps/health` records 15-minute buckets from it.
  Fitbit exposes complications (HR, steps, calories, distance, floors, AZM, cardio load,
  readiness) that watch faces can use.
- Tile carousel: swipe left from the face = first tile; swipe right = "Add new", then the
  last tile. `add-tile` inserts at index 0. Wake the screen (`input keyevent KEYCODE_WAKEUP`)
  before *every* swipe or screenshot: while dozing, input is ignored and `screencap` returns a
  stale frame. BACK on the "Add new" slot opens the widget picker; swipe back to the face instead.
- Emulator: `watch emu` (AVD `pw5`, Wear OS API 37, large round).
- After every visual change: `watch face <module>` or `watch install <module>`, then
  `watch shot <name>` and Read the PNG to check it yourself before reporting.
- To show images to the user, use `show-images FILE...` (one call per batch).
- The `mobile` MCP server (`.mcp.json` at the repository root, mobile-mcp over adb) can tap, swipe and read the UI
  tree; use it for driving app UI. `watch` covers install/screenshot/logs.

## Current setup
- Face: `watchfaces/still` (active, the only face). A centred stack: waiting agent (Turzx
  complication), date, system weather, bold time, next event, alarm/timer. The retired Slate and
  Meridian faces and their mockups are on the `pixel-watch-import` git tag.
- Tiles, swipe left from the face: 1 `apps/health` (live HR/steps + hourly charts + sitting),
  2 `apps/weather` (Open-Meteo: now, 2-hourly, 3 days; tap for 12 h + 7 days).
- Visual rules borrowed from `../docs/DESIGN.md`: one fixed color per metric,
  right-align labels, fixed digit budgets, no decoration.

## Conventions
- Package prefix `com.adrianskw.watch.*`. Debug-key signing for everything.
- Validate WFF XML (`watch validate <module>`) before installing; fix every error.
- Check ambient mode for every watch face (`watch ambient on`, screenshot, `watch ambient off`).
