# Handoff: pixel-watch

Read this, then `CLAUDE.md` (toolchain, device facts, conventions). This file covers what
the user wants and where things stand; `CLAUDE.md` covers how to work here. Status as of
2026-11-28.

On 2026-11-29 this folder moved into the turzx repository as `pixel-watch/` (it had no git
history of its own). `../pixel-watch` beside the repo is a link here, kept for old sessions.

## What the user wants (my reading)

The goal is a personal Pixel Watch 5 setup: an agent designs and builds faces, tiles and
apps, sideloads them, and checks them on the real watch. The user directs; the agent builds,
verifies and shows the result.

The user's words, in order, with how I read them:

1. *"customize my pixel watch 5, everything from you designing the watch face, setting up
   the apps screen, making custom apps"*: the agent owns design and implementation, not
   just code.
2. *"one screen swiping right to have all the health stats showing in one place"*: one
   glanceable health screen. Swiping right isn't possible: the system always puts "Add new"
   there. The tiles are one and two swipes to the left instead. The user was told this.
3. *"steps and heart rate, and plot of those two over time. Tracking sedentary or
   sitting"*: they care less about every metric and more about **trends through the day**
   and **how long they've been sitting**.
4. *"Main watch face should be focused on a minimalist yet sleek design. Informative yet.
   It[s] too cluttered. Date, day, time, current weather."*: the old face (Meridian: ticks,
   seconds ring, two complication circles) was too busy. Only those four things belong on
   the face.
5. *"Another screen just for weather high lows and some forecast"*: a weather tile.
6. *"Look at ../turxz-monitor for some idea of the display and split, but not that style
   necessarily"*: that's the parent turzx repository (an 800×480 desk dashboard). Borrow its
   **layout ideas**, not its look (monospace, cards):
   - Content split on a shared center line.
   - Right-aligned numbers and fixed digit budgets.
   - One fixed color per metric.
   - No decoration and no labels where an icon says it.
   - Its design rules are in `../docs/DESIGN.md`.

Preferences seen so far:
- °F and 12-hour time.
- Dark, calm, low clutter, but dense enough to be useful.
- Wants to see screenshots from the real watch. Use `show-images`, all images in one call
  (see the global `CLAUDE.md`).
- Works in focus mode, so put everything in the final message.
- Hasn't asked for commits. Nothing is committed yet.

## What exists

| Piece | Path | State |
|---|---|---|
| **Slate** face (active) | `watchfaces/slate` | Done; ambient mode checked. Big light `h:mm`. Under it, a split on x=225: full day name and "Nov 28" right-aligned on the left; weather icon, temp and ↑hi ↓lo on the right. Weather comes from the system `WEATHER.*` sources. Accent options: Ember, Glacier, Moss, Mono. |
| Meridian face | `watchfaces/meridian` | Old and busy; kept as an alternative. Nits: leading-zero hour, untinted steps icon. |
| **Health** tile + app | `apps/health` | Tile 1. Live HR and steps (`PlatformHealthSources`). 24 hourly bars per chart: HR min–max and step totals, with finished waking hours under 250 steps in grey. Footer like "Still 42m · 6 of 9 hrs active", amber after 60 min still. The data comes from Health Services **passive monitoring**: `Recorder.kt` writes 15-minute buckets to `HealthLog.kt` (SharedPreferences, today only). Tapping opens a setup/permissions screen with a Fitbit Today link. |
| **Weather** tile + app | `apps/weather` | Tile 2. Open-Meteo (no key), coarse location rounded to 0.01°, cached 20 min. Tile: condition, now, hi/lo, 5 hours in 2-hour steps, 3 days. App: 12 hours and 7 days with rain %. |
| Drawer app + Favorites tile | `apps/launcher` | Works. The `FAVORITES` list is empty, and loading takes about 3 s. |
| Weather icons | `design/icons/weather_icons.py` | One source for 13 line icons. Writes PNGs for faces (`--face`) and vector drawables for apps (`--app`). |
| Mockups | `design/slate-a.svg`, `design/slate-b.svg` (B was built), `design/meridian.svg` | |

## Open threads, most useful first

1. **Weather mismatch.** The face uses the system's weather and the tile uses Open-Meteo. On
   2026-11-28 the face showed 68°, ↑74 ↓54 while the tile showed 62°, ↑72 ↓58. I offered to
   unify them but the user hasn't chosen yet. Proposed fix: add a complication data source
   to `apps/weather` (SHORT_TEXT with a monochrome icon) and point Slate's right side at that
   complication instead of `WEATHER.*`. A face can't read app data any other way.
2. **Check the health recording after a day of wear.** Things to check:
   - How often Health Services delivers data (log tag `HealthRecorder`).
   - Whether `lastMove` gets set on real walks. The threshold is ≥40 steps at ≥8 steps/min
     in one batch (`Recorder.kt`). Tune it from real data.
   - Whether the HR chart's scaling looks right.
   - `since` looked like it reset across a reinstall once (unconfirmed). Check `HealthLog`
     survives `adb install -r`.
3. **Health detail screen.** Tapping the tile opens only the setup screen. A Compose screen
   with bigger HR and steps charts would fit the "plot over time" request. Optional:
   yesterday's data or a rolling 24 hours.
4. **Sitting reminders.** Not built, because Fitbit already has "Reminders to move". Offer
   this before building it.
5. **Not readable on the watch:** sleep, HRV, SpO2 and resting HR. Health Connect isn't
   exposed to apps on Wear OS 7. The way around it is a phone app on the user's Galaxy
   S26 Ultra that reads Health Connect and sends data over the Wearable Data Layer. This is
   a bigger project and needs debugging enabled on the phone.
6. Smaller items:
   - Meridian nits.
   - Drawer load speed and its empty favorites.
   - A "Claude on the watch" voice app idea. It needs the user's model choice and an API
     key; nothing is built.
7. **Housekeeping:**
   - git is initialized on `main` with nothing committed. Ask before committing.
   - The `mobile` MCP in `.mcp.json` needs a Claude Code restart and approval. It's
     optional, because `scripts/watch` and plain `adb shell input` cover everything.

## Getting set up (new agent)

The toolchain is already installed on this machine. Check it in this order:

```sh
cd ~/Projects/github.com/adrianskw/turzx-5in-display/pixel-watch
mise exec -- ./gradlew -q :apps:health:assembleDebug   # builds; JDK 21 and Gradle come from mise
scripts/watch devices                                   # watch shows as adb-…_adb-tls-connect._tcp
scripts/watch connect                                   # if it's missing: finds it over mDNS
```

- **If `connect` fails:** Wireless debugging on the watch is off, or the watch is on a
  different network. Ask the user to turn on Settings → Developer options → Wireless
  debugging. Pairing is already done; re-pairing is only needed on a new computer (see
  `.claude/skills/watch/SKILL.md`).
- **Skills:** `.claude/skills/` has `watch` (device), `watchface` (WFF), and `wear-app`
  (Kotlin tiles and apps). Load the matching one before working.
- **New machine:** run `scripts/bootstrap.sh`. It is interactive because of SDK licenses.
  It also downloads `tools/wff/*.jar`.

### Loop for every visual change

```sh
scripts/watch validate watchfaces/slate                 # faces only; fix every SEVERE
scripts/watch face watchfaces/slate                     # build, install, set active
scripts/watch tile apps/health HealthTileService        # build, install, re-add tile at index 0, swipe to it
scripts/watch install apps/weather                      # app or tile update without moving it
scripts/watch shot NAME && Read shots/NAME.png          # always look before reporting
scripts/watch ambient on; scripts/watch shot NAME-aod; scripts/watch ambient off
```

## Gotchas that cost time

- **Wake the screen before every input and every screenshot**
  (`scripts/watch shell input keyevent KEYCODE_WAKEUP`). While the watch is dozing, swipes
  are ignored and `screencap` returns a **stale frame**, so screenshots can show screens
  that are already gone. `dumpsys power | grep mWakefulness` tells you the state.
- **Moving between screens:**
  - From the face: finger right→left (`input swipe 400 240 80 240 300`) opens tile 1;
    left→right opens "Add new".
  - BACK on "Add new" opens the widget picker. Get out with a single BACK, and don't tap
    anything in the picker.
  - HOME from the face opens the app grid.
- **Tile order:** `watch tile` removes the tile and re-adds it at index 0, because the
  carousel caches old layouts. Re-adding the weather tile makes it first. To keep Health
  first, run weather, then health. `show-tile` doesn't exist on Wear OS 7.
- **WFF:**
  - `<Template>` needs a `<Parameter>`; put literal text directly in `<Font>`.
  - An empty `<Default/>` is invalid.
  - The canvas is 450×450 and scales to the 480 px screen.
  - TimeText format `h:mm` gives no leading zero.
- **Tiles (protolayout-material3 1.4):**
  - The screen is about 240×240 dp and the corners clip.
  - Use `NUMERAL_EXTRA_SMALL`, `LABEL_SMALL` and similar small tokens; `textDataCard`
    titles clip.
  - A live `LayoutString` reserves width for its widest pattern, so right-align labels next
    to it.
  - Charts are rows of `spacer`s with a background and clip; there is no chart widget.
- **Compose on a round screen:** rows need about 24 dp of horizontal padding. Use a weighted
  label column with fixed number columns.
- **Health:**
  - `HealthConnectManager` is null on the watch.
  - `PlatformHealthSources` and Health Services (`androidx.health:health-services-client`
    1.1.0) work.
  - Background HR needs `android.permission.health.READ_HEALTH_DATA_IN_BACKGROUND`.
  - The permissions were granted with `adb shell pm grant`. A fresh install needs them again:
    the app asks, or grant them over adb.
- **Weather location:** the app needs `ACCESS_COARSE_LOCATION`, plus
  `ACCESS_BACKGROUND_LOCATION` for the tile. Don't print or commit the user's coordinates.
  `dumpsys location` shows them, so keep that out of anything you report.
- **Privacy:** the user's personal details stay out of anything sent to outside services.

## Design rules in use

- **Colors:** one fixed color per meaning everywhere.
  - Accent orange `#FFB27A`: weather icons, Slate's Ember accent.
  - HR coral `#F28B82`.
  - Steps green `#81C995`.
  - Highs white, lows grey.
  - Rain % blue `#8AB4F8`.
  - Warning amber `#FDD663`.
  - Muted text `#9AA0A6`.
- **No leading zeros** and no unit labels where an icon or position makes them clear.
- **Empty or unknown is not zero.** Hours before recording began are shown as unknown, not
  sedentary.
- **Faces:** mock in `design/*.svg` first, then build. Check always-on mode every time.

## Still (watch face, added 2026-11-28 by the turzx session)
- `watchfaces/still`: a minimal face beside Slate (Slate is untouched).
  - **Time:** bold `h:mm` at 150, centred on the dial (digits span about y 180–298 px of 480). The hour uses the accent colour, the colon and minutes warm white. WFF can't mix colours in one text run, so the hour, colon and minutes are separate runs. The device font (Roboto) has tabular digits (86.1 wide at size 150, colon 42.3), so a single condition on `[HOUR_1_12] < 10` moves the split point to keep 1- and 2-digit hours centred. The face forces 12-hour time (`hourFormat="12"`).
  - **Palette:** the `palette` config defaults to **olive** `#ADB57D`, an approximation of the Pixel Watch 5's Olive band (no official hex). Other options: ember, glacier, mono. It was renamed from `theme` so existing installs pick up the new default.
  - **Layout: a centred stack** (2026-11-29). Every row sits on the vertical axis: weather, date, time, next event, alarm/timer line.
    - **Sizes** (2026-11-29, about 12% up to fill the dial): date 29, temperature 34, icon 40, high/low 23, event 29 over 24, alarm/timer 25, waiting agent 23. The time stays at 150: at 10:00–12:59 the two-digit hour already reaches within a few pixels of the bezel.
    - **Order** (2026-11-29): the date "Sun Nov 29" (29) on top, then the weather, then the time. The narrower row goes higher, where the dial is narrower.
    - **Weather:** the icon (40) is pinned near the axis, nudged 11 px left. The temperature (34) is END-aligned to its left, and today's high/low ("69°/49°", 23, alpha 150) START-aligned to its right. The two sides are about the same width. The row uses no computed positions on purpose (see below).
    - **High/low must come from `WEATHER.DAYS.0.TEMPERATURE_HIGH/LOW`**, guarded by `WEATHER.DAYS.0.IS_AVAILABLE`. The top-level `WEATHER.TEMPERATURE_HIGH/LOW` pass the validator but crash the runtime on this watch ("Data source WEATHER.TEMPERATURE_LOW is invalid"), and the face comes back without its weather group.
    - **Runtime crashes hide the weather:** an earlier build centred the row with a `Transform` on x that read the forecast. A `Transform` + `Animation` inside complication content was also tried. One of them crashed the runtime (an NPE at 08:36), and it came back without the weather until a reinstall. Both were removed. If the weather goes missing, check `adb logcat` for a `com.google.wear.watchface.runtime` FATAL EXCEPTION, and "Registered weather data sources" in the runtime dump.
  - **Wrist down (ambient):** the weather and date drop to alpha 190 and the time to 210. The system already lowers the brightness a lot wrist-down, and alpha 110 left the weather nearly invisible. The event and alarm lines go to 0. A running timer (150) and a waiting agent (170) stay. On waking, the event and alarm fade in with `Variant duration="0.6" startOffset="0.4"`. A screen recording measured a wake transition of about 600 ms: the time brightens first, and the event follows over the last ~330 ms. That's the longest fade possible, because Variant timing is a fraction of the vendor's transition. A `Transform` + `Animation` (alpha 0 → 255) was tried; it doesn't replay on wake, so it was removed.
  - **Taps (all checked on the watch):** weather opens Google Weather (the same source the face reads, via a `Launch` with its component), the date opens Calendar (`Launch CALENDAR`), the time opens Clock's alarms (`Launch ALARM`), and the event opens Calendar through the complication's own tap action. The alarm and timer lines use their complications' own actions (Clock).
  - **Below the time:** slot 0 is the next event (Calendar's NextEventComplicationService, LONG_TEXT, falling back to NEXT_EVENT). An untimed event (no second line) drops to the secondary colour. Calendar's empty state, the untitled 15-character "No events today", isn't drawn: WFF can't compare strings, so its length stands in. The event is at 29, with its second line at 24 (y=290). Under it, one line at y=364: slot 2 is the next alarm (deskclock NextAlarmProviderService), and slot 1 is the running timer (deskclock TimerProviderService), drawn on a black plate over the alarm only while it runs. Both sources send "Set" when idle, and the face only draws text longer than 3 characters.
  - **Stored slot sources:** the runtime keeps each slot's chosen source by slot order across `install -r`, so a changed `DefaultProviderPolicy` doesn't reach an existing install. The alarm slot had been holding the timer source until the face was uninstalled and reinstalled on 2026-11-29. To apply a new default: `adb uninstall com.adrianskw.watch.face.still`, then `watch face watchfaces/still` (it also resets the accent to olive).
  - **Waiting agent** (2026-11-29): slot 3, last in the file so it took a fresh stored slot, at y=29 above the date (text 23). It defaults to the Turzx watch app's `WaitingComplication` (SHORT_TEXT) and draws "● Claude waiting" in amber `#EDC078`. The source sends no data unless an agent is waiting, so the row is normally empty. Tapping it asks the phone for a fresh reading. The line lingers 60 s after the last reading that showed a wait (the watch app re-sends the last "waiting" text with a valid-until time). The face ignores valid-until, so an exact alarm (`USE_EXACT_ALARM`) asks for a redraw when the 60 s run out. Checked with seeded readings: still shown at +16 s, gone by +74 s. A stale reading (the phone couldn't reach the desktop) clears it at once.
  - **Icons:** `ic_alarm` and `ic_timer` come from `design/icons/still_icons.py`. `InlineImage` isn't tinted, so their colours are baked in.
- **Not yet seen on the device:** a real alarm or a running timer on that line (only the idle "Set" with the icon was forced on in a test build), which of the two overlapping slots takes a tap while both show, and an event with a second line. `preview.png` is a real screenshot.
- **Reminders:** no installed complication source exposes reminders or tasks. Calendar's source shows only today's events ("No events today").
