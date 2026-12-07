---
name: watch
description: Connect to the Pixel Watch or the Wear OS emulator and operate it over ADB - pairing, installing, screenshots, ambient mode, logs, listing apps. Use whenever a task needs the device or the emulator.
---

# Device operations

Everything goes through `scripts/watch` (on PATH inside the repo via mise; else call
`scripts/watch`). `watch help` lists commands.

## Connecting

- **Real watch (wireless debugging).** The user must do the on-watch steps:
  Settings → System → About → Versions → tap *Build number* 7× → Developer options →
  enable *ADB debugging* and *Wireless debugging* → *Pair new device*. Ask them for the
  pairing `IP:PORT` and 6-digit code, then run `watch pair IP:PORT CODE`, then
  `watch connect IP:PORT` with the address on the main Wireless debugging screen (a
  different port). Watch and computer must be on the same Wi-Fi.
- **Emulator.** `watch emu` boots AVD `pw5` and waits until it's ready.
- `watch info` prints model, API level and screen size. Record anything new (e.g. actual
  API level) in CLAUDE.md.
- Several devices attached → `watch use <serial>`.

## Seeing the screen

- `watch shot <name>` writes `shots/<name>.png` (round-masked) and prints its path. Read it
  to check your work; `show-images` it for the user.
- The `mobile` MCP server can take screenshots, list UI elements, tap and swipe; prefer
  it for interactive flows, `watch shot` for quick checks.
- Wireless ADB drops when the watch sleeps deeply or is charging; if `adb devices` shows it
  offline, `watch connect` again (the port can change, ask the user).

## Useful raw commands

- **Saved watch safety:** `.watch-serial` refuses to fall back to the phone if the saved watch is offline; `watch connect IP:PORT` updates `.watch-serial` only after verifying the device connected.
- Set watch face: `adb shell am broadcast -a com.google.android.wearable.app.DEBUG_SURFACE --es operation set-watchface --es watchFaceId <applicationId>`
- Tiles: `watch tile apps/<name> <ServiceClass>` (re-adds via `remove-tile`/`add-tile` and swipes to it; `show-tile` isn't supported on Wear OS 7).
- Watch face checks: `watch validate watchfaces/<name>` (WFF XSD), `watch memory watchfaces/<name>` (memory footprint).
- Uninstall: `adb uninstall <applicationId>`.
