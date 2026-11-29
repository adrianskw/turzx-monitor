---
name: watchface
description: Design, build, validate and deploy a Watch Face Format (WFF) watch face for the Pixel Watch. Use for any request to create, restyle, or tweak a watch face, add complications, themes/user settings, or ambient (AOD) behavior.
---

# Watch faces (WFF)

Watch faces are resource-only APKs in `watchfaces/<name>/`. No Kotlin. The face is
`src/main/res/raw/watchface.xml`. `watchfaces/meridian/` is the reference example.

## Loop

1. **Design first.** Sketch in `design/<name>.svg` (450×450, round clip), render with
   `rsvg-convert -w 450 -h 450 design/<name>.svg -o design/<name>-mock.png`, Read it, and
   `show-images` it to the user. Agree on the look before writing XML.
2. **New face:** `cp -r watchfaces/meridian watchfaces/<name>`, delete its `build/`, then change
   `namespace` + `applicationId` in `build.gradle.kts` and `app_name` in `strings.xml`.
3. **Write XML**, then `watch validate watchfaces/<name>`. Fix every error before going on.
4. **Deploy:** `watch face watchfaces/<name>` (builds, installs, sets it active).
5. **Check:** `watch shot <name>`, Read the PNG, compare against the mock. Then
   `watch ambient on`, `watch shot <name>-aod`, `watch ambient off`. Show both to the user.
6. Copy the final screenshot over `src/main/res/drawable-nodpi/preview.png` (it's the picker
   thumbnail). Before calling it done: `watch memory watchfaces/<name>`.

## WFF essentials

- Root `<WatchFace width="450" height="450">`; center (225,225). Positions are in that
  canvas and scale to the device. Angles: 0 = 12 o'clock, clockwise.
- Version is set by `<property android:name="com.google.wear.watchface.format.version">` in
  the manifest; keep `minSdk` matched (v4 → 36). Only use elements/attributes from that
  version. Reference: https://developer.android.com/reference/wear-os/wff/watch-face
  (pick the version tab). Fetch the page for an element before using one you're unsure of.
- Building blocks: `Group`, `PartDraw` (Arc, Line, Rectangle, RoundRectangle, Ellipse +
  Stroke/Fill), `PartText` (`Text`/`Font`/`Template`+`Parameter`), `PartImage`,
  `DigitalClock`/`TimeText`, `AnalogClock`/`HourHand`/`MinuteHand`/`SecondHand`,
  `ComplicationSlot`, `Condition`, `Transform` (animate an attribute by expression),
  `Variant mode="AMBIENT"` (change an attribute in AOD).
- Data sources in expressions: `[HOUR_0_23]`, `[MINUTE]`, `[SECOND]`, `[DAY]`,
  `[DAY_OF_WEEK_S]`, `[MONTH_S]`, `[STEP_COUNT]`, `[HEART_RATE]`, `[BATTERY_PERCENT]`, …
  Complications: `[COMPLICATION.TEXT]`, `.TITLE`, `.MONOCHROMATIC_IMAGE`, `.RANGED_VALUE_*`.
- User settings: `UserConfigurations` → `ColorConfiguration` / `ListConfiguration` /
  `BooleanConfiguration`; reference colors as `[CONFIGURATION.<id>.<index>]`.

## Design rules for this watch

- OLED: true black background. In ambient keep lit pixels sparse (aim < 15%), no large
  fills, drop seconds, dim or outline-only elements.
- Round screen: nothing important inside ~20px of the edge; complications sit inside the
  inscribed safe area.
- Legibility at a glance: time ≥ ~100px tall in the 450 canvas, high contrast.
- Respect `hourFormat="SYNC_TO_DEVICE"` for 12/24h.
- Original designs only; don't recreate a brand's or another product's face.

## Gotchas (from building slate)
- `<Template>` must contain a `<Parameter>`; for literal text put it directly inside `<Font>`.
- `<Default>` in a `Condition` can't be empty; leave it out instead.
- Weather: `[WEATHER.IS_AVAILABLE]`, `CONDITION` (0-15), `IS_DAY`, `TEMPERATURE`,
  `DAY_TEMPERATURE_HIGH/LOW`, `HOURS.n.*`, `DAYS.n.*`. Icon per condition: see
  `watchfaces/slate` (one `Compare` per icon, first match wins).
- TimeText `format` takes `h:mm`, `hh:mm`, `h`, `mm`, ... (`h` = no leading zero).

