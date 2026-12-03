# Still

The active (and only) watch face: a calm centred stack in Watch Face Format v4, on a 450×450
canvas that scales to the 480 px screen. All coordinates below are canvas pixels. Everything
is in `src/main/res/raw/watchface.xml`.

## Layout, top to bottom

| Row | What | Size | Tap |
|---|---|---|---|
| y 29 | Next alarm (slot 2, Clock's NextAlarmProviderService), or a waiting agent over it (slot 3) | 23, icon 21 | Clock / refresh |
| y 61 | "Sun Nov 29" in the secondary colour | 29 | Calendar |
| y 106 | Temperature, weather icon, today's high/low | 34, 40, 29 | Google Weather |
| centre | Bold `h:mm`, the hour in the accent | 150 | Clock's alarms |
| y 290 | Next event (slot 0, Calendar's NextEventComplicationService), then when/where | 29 over 24 | the event |
| bottom | Empty: the system's activity chip goes here | | |

- **Time:** the hour, colon and minutes are separate runs (WFF can't mix colours in one run).
  Roboto has tabular digits (86.1 wide at 150, colon 42.3), so one condition on
  `[HOUR_1_12] < 10` moves the split to keep 1- and 2-digit hours centred. 12-hour forced.
  At 10:00–12:59 the hour already reaches within a few pixels of the bezel, so 150 is the cap.
- **Weather row:** the icon sits near the axis (nudged 11 px left), the temperature
  END-aligned to its left, high/low START-aligned to its right. No computed positions, on
  purpose (see crashes below). The temperature uses palette slot 2 (a lighter secondary);
  high/low the secondary at alpha 225. Each mapped condition has an icon; anything else
  (0 is "unknown") falls back to partly cloudy, day or night, so there's never a gap.
- **Event:** an untimed event (no second line) drops to the secondary colour. Calendar's
  empty state, the 15-character "No events today", isn't drawn: WFF can't compare strings,
  so its length stands in.
- **Alarm:** the source sends "Set" when no alarm is set; only text longer than 3 characters
  is drawn. A waiting agent draws a black plate under its amber "● Codex waiting" text
  (`#EDC078`), so the alarm doesn't show through.
- **Palette** (`palette` config): olive (default, `#ADB57D`, an approximation of the Olive
  band), ember, glacier, mono. Slots: [0] accent, [1] secondary text, [2] lighter secondary.
- **Wrist down (ambient):** date and weather at alpha 190, the time 210, the event and alarm
  hidden, a waiting agent at 170. On waking, the event and alarm fade in with
  `Variant duration="0.6" startOffset="0.4"`, about the last 330 ms of the ~600 ms wake
  transition. A `Transform` + `Animation` doesn't replay on wake.

## System UI over the face (measured on the watch)

- **Status icons** (Do Not Disturb, disconnected, battery saver…): one ~25 px circle at the
  very top, x 213–236, y 7–30. The alarm/agent line starts just below it.
- **Ongoing-activity chip** (a running timer, a workout, navigation): about x 155–295,
  y 369–440, and **see-through**. The face can't tell when it's up, so nothing is drawn there.
  Only the watch's own Clock timers show; a timer started on the phone never reaches it.
- **Incoming notifications** cover the whole face for a moment; nothing to design around.

## Gotchas

- **Stored slot sources follow slot order** and survive `install -r`, so a changed
  `DefaultProviderPolicy` doesn't reach an existing install, and removing or reordering a
  slot hands its source to another. Slot 1 (the old timer slot) draws nothing and isn't
  customisable; it stays only to hold the order. To apply new defaults:
  `adb uninstall com.adrianskw.watch.face.still`, then `watch face watchfaces/still` (this
  also resets the accent to olive).
- **High/low must come from `WEATHER.DAYS.0.TEMPERATURE_HIGH/LOW`**, guarded by
  `WEATHER.DAYS.0.IS_AVAILABLE`. The top-level `WEATHER.TEMPERATURE_HIGH/LOW` pass the
  validator but crash the runtime ("Data source WEATHER.TEMPERATURE_LOW is invalid").
- **Runtime crashes hide the weather** until a reinstall. A `Transform` on x that read the
  forecast, and a `Transform` + `Animation` inside complication content, each crashed it. If
  the weather goes missing, look in `adb logcat` for a `com.google.wear.watchface.runtime`
  FATAL EXCEPTION.
- **Waiting expiry:** in the current checkout `AgentComplication` dropped the 60 s linger and
  watch exact alarm; waiting data carries a bounded `TimeRange` validity window (25 min in
  push mode, renewed roughly every 15 min) and clears when a fresh reading shows no waiting
  agent or goes stale. (The 2026-11-30 watch install still runs the older `e79f500` 60 s linger;
  verifying that Still drops expired `TimeRange` data is part of `docs/PLAN-push.md` step 2.)
- `ic_alarm` comes from `design/icons/still_icons.py`; `InlineImage` isn't tinted, so its
  colour is baked in. `preview.png` is a real screenshot.
