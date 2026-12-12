# pixel-watch: notes for agents

Personal setup for a **Pixel Watch 5 (Wear OS 7)**: watch faces, tiles and apps, sideloaded
over ADB (nothing is published). This folder is also the repository's one Gradle build: it
builds the Turzx phone app and watch companion in `../android/` as `:android:app`,
`:android:common` and `:android:wear` (`watch install android/wear`).

Where things stand and what's open: `../docs/STATUS.md`. Repo map and task router:
`../docs/MAP.md`. What changed: `../docs/LOG.md`. Update `STATUS.md` and `LOG.md` when you
finish something. The Still face has its own notes in `watchfaces/still/README.md`. Skills:
`.claude/skills/` has `watch` (device), `watchface` (WFF) and `wear-app` (Kotlin tiles and apps);
load the matching one first.

## What the user wants

- An agent that designs, builds, installs and checks faces, tiles and apps on the real watch;
  the user directs.
- A minimal, calm face that's still informative: date, time, current weather, plus the next
  event and alarm. The first face (ticks, seconds ring, complication circles) was too busy.
- Glanceable health: steps and heart rate **over the day**, and **how long they've been
  sitting**, more than every metric.
- A weather tile with highs, lows and a short forecast.
- Layout ideas from the desk dashboard (`../docs/DESIGN.md`), not its look: a shared centre
  line, right-aligned numbers with fixed digit budgets, one fixed colour per metric, no
  decoration, no labels where an icon says it.
- °F and 12-hour time. Dark and low-clutter, but dense enough to be useful.
- Screenshots from the real watch (`show-images`, one call per batch). Focus mode: everything
  goes in the final message. Ask before committing.

## Layout

- `watchfaces/<name>/`: one WFF bundle per folder (resource-only APK: `res/raw/watchface.xml`,
  `res/xml/watch_face_info.xml`, preview PNG).
- `apps/<name>/`: Kotlin + Compose apps, tiles and complication sources. `health` (tile 1:
  live HR and steps, 24 hourly bars, time sitting; Health Services passive monitoring into
  15-minute buckets), `weather` (tile 2: Open-Meteo, location rounded to 0.01°, cached 20
  min), `launcher` (drawer and Favorites tile; slow, unused).
- `design/icons/`: `weather_icons.py` is the one source of the 13 weather icons (PNGs for
  faces with `--face`, vector drawables for apps with `--app`); `still_icons.py` draws Still's
  alarm icon.
- `scripts/watch`: the device helper (on PATH via mise; `watch help`). `scripts/bootstrap.sh`
  installs the toolchain on a new machine (interactive: SDK licences) and the WFF tools into
  the ignored `tools/wff/`.
- A new module is a copy of a sibling with a new namespace/applicationId; `settings.gradle.kts`
  picks up every folder with a `build.gradle.kts`.

## Toolchain and device

- Everything runs through mise (`mise exec -- …`): JDK 21, Gradle 9.9, `ANDROID_HOME=~/Android/Sdk`,
  AGP 9.5 with built-in Kotlin (don't apply `kotlin-android`). Versions are in
  `gradle/libs.versions.toml`. compileSdk 37.2 (`minorApiLevel = 2`); faces are WFF v4, minSdk 36.
- The watch: Pixel Watch 5 LTE (`wisteria_lte`), API 37, 480×480 px at 320 dpi, already paired.
  `watch connect` finds it over mDNS while Wireless debugging is on. If that fails, ask the
  user to turn on Settings → Developer options → Wireless debugging. A new computer needs
  `watch pair IP:PORT CODE`. Emulator: `watch emu` (AVD `pw5`).
- The `mobile` MCP server in the root `.mcp.json` can tap, swipe and read the UI tree;
  `watch` covers install, screenshots and logs.

## Loop for every visual change

```sh
watch validate watchfaces/still      # faces: fix every SEVERE
watch face watchfaces/still          # build, install, set active
watch install apps/weather           # update an app or tile in place
watch tile apps/health HealthTileService   # re-add a tile at index 0 (run weather, then health)
watch shot NAME                      # then Read shots/NAME.png before reporting
watch ambient on; watch shot NAME-aod; watch ambient off   # every face change
```

## Gotchas

- **Wake the screen before every input and screenshot** (`input keyevent KEYCODE_WAKEUP`):
  while dozing, input is ignored and `screencap` returns a stale frame. `dumpsys power | grep
  mWakefulness` shows the state. Don't drive the UI while the user may be using the watch.
- **Carousel:** swiping right→left from the face opens tile 1; left→right opens "Add new"
  (BACK there opens the widget picker: one BACK out, tap nothing). HOME opens the app grid.
  The carousel caches layouts, so `watch tile` removes and re-adds at index 0.
- **WFF:** `<Template>` needs a `<Parameter>` (literal text goes straight in `<Font>`); an
  empty `<Default/>` is invalid; the canvas is 450×450; `h:mm` has no leading zero. Wear OS
  draws status icons at the top and a see-through activity chip at the bottom (measured in
  `watchfaces/still/README.md`); keep content out from under both.
- **Tiles (protolayout-material3 1.4):** about 240×240 dp with clipped corners; use small
  tokens (`NUMERAL_EXTRA_SMALL`, `LABEL_SMALL`; `textDataCard` titles clip); a live
  `LayoutString` reserves its widest pattern, so right-align labels beside it; charts are
  rows of `spacer`s.
- **Compose on a round screen:** about 24 dp of horizontal padding; a weighted label column
  with fixed number columns.
- **Health:** Health Connect is null on the watch (no sleep, HRV, SpO2 or resting HR).
  `PlatformHealthSources` and Health Services 1.1.0 work (`flushAsync()` forces a delivery).
  Background HR needs `BODY_SENSORS_BACKGROUND` on API 33–35 or
  `READ_HEALTH_DATA_IN_BACKGROUND` on API 36+; a fresh install needs the
  permissions again (the app asks, or `pm grant`). Fitbit offers complications for HR,
  steps, AZM, readiness and more.
- **Weather location:** coarse plus background location. Never print or commit the user's
  coordinates (`dumpsys location` shows them).

## Design rules

- One colour per meaning everywhere: accent orange `#FFB27A`, HR coral `#F28B82`, steps
  green `#81C995`, highs white and lows grey, rain blue `#8AB4F8`, warning amber `#FDD663`,
  muted `#9AA0A6`.
- No leading zeros, and no unit labels where an icon or position says it.
- Empty or unknown is not zero: hours before recording began show as unknown.
- Package prefix `com.adrianskw.watch.*`; debug-key signing for everything.
