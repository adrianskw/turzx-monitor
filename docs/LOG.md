# Log

What changed and what was learned, newest first, one line each. Add an entry when you finish
something; keep [STATUS.md](STATUS.md) current alongside it. `git log` has the full detail.

## 2026-11-29

- Still: the next alarm moved to the top line (a waiting agent covers it), the bottom of the
  dial is now empty, the current temperature is lighter, today's high/low is much brighter
  (alpha 150 → 225) and a size larger (23 → 25), and unmapped weather conditions get a
  partly-cloudy icon instead of a gap.
- Measured on the watch: status icons sit in a ~25 px circle at the top (450 px canvas: x
  213–236, y 7–30); the ongoing-activity chip covers about x 155–295, y 369–440 and is
  see-through, so face content under it shows. Details in the Still notes.
- Still: dropped the face's own timer text, which showed through the system's timer chip.
  Phone timers never reach the watch's Clock complication, on Samsung or Pixel phones.
- Desktop: saved-reset ticks stop at three; the "+" marker for a fourth looked like a glitch.
- The Android companion builds in the `pixel-watch/` Gradle build (AGP 9.5, mise); the
  separate Gradle 8.13 build and its `/tmp` toolchain are gone. Took about 12 min.
- Retired the Slate and Meridian faces, the early mockups and the audit (tag
  `pixel-watch-import`); `pixel-watch/` moved into the repository.
- Phone polling uses exact alarms plus a short wakelock; Handler delays had stalled while the
  CPU slept, which explains a 6-minute stale reading.
- Event logs on the desktop, phone and watch, merged by `scripts/device_log.py`.
- Still fonts about 12% larger; the time stays at 150.

## 2026-11-28

- Still face added; it replaced Slate. Health and Weather tiles and the drawer app built.

## Earlier

- 2026-11-20: consolidated on Rust; runtime efficiency; ai_usage polish.
- 2026-10-21: dashboard ported to Rust (Python is on the `python-final` tag).
- 2026-09-23 to 09-26: the dashboard, its layouts, agent tracking, Antigravity usage.
