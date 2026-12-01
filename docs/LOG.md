# Log

What changed and what was learned, newest first, one line each. Add an entry when you finish
something; keep [STATUS.md](STATUS.md) current alongside it. `git log` has the full detail.

## 2026-12-01

- The 5" screen wedged after unlock: the monitor's hub had powered it off overnight, and on
  wake the dashboard sent HELLO 1.5 s after the screen enumerated, while its tty was still
  echoing. The driver now waits until a new enumeration is 5 s old, stops on an echoed
  HELLO, and logs a replug hint after two minutes of a present but silent screen.

## 2026-11-30

- Rolled the shared-grid Usage and Agents layouts out to the Pixel Watch 5 as a layout-only
  build on `e79f500` (stable polling and tile refresh, push trial left out). Lint clean, all
  nine fixtures within 113.9 dp, and both live tiles match the renders (headers, footers,
  gutter and the open bottom band).
- Watch tile headers and footers stay at the same height across row counts. The first
  agent status starts at the 5h label's left edge, and the overflow count uses the same
  typography and baseline as the freshness text.
- Watch Usage gives reset countdowns more room above the quota bars and balances the
  gap beside saved reset credits with the gap between the bars.
- Usage and Agents share the header and footer bands, logo gutter, row height and row gap.
  The grid reserves 28 dp above and 50 dp below on a 240 dp screen for system indicators.
  Usage reset times and agent elapsed times share the right edge.
- Added `scripts/tile_preview.py`: tile renders on a headless 480 px emulator from fixtures, with
  per-line reach from the centre. The usage tile is bound at its corners (top logo, bottom
  bar ends), not by total height, so dropping the "5h / 7d" header or the status line frees
  nothing; narrowing the rows does (2 dp per side ≈ 7 dp of height).
- Watch Usage tile respaced from renders: rows 198 dp (was 202), 5h–7d gap 12 dp (was 8),
  5.5 dp between providers (was 2.5), percentages 20 sp (was 21; 21 left 2.5 dp before
  "4h59m"). Every fixture keeps its ink within 113.9 dp; the two-provider case no longer
  pokes 0.3 dp past the circle.
- Watch Usage tile: the saved-reset line (ticks, then the countdown) was ellipsized to "…"
  with three ticks. Only Claude and Codex have saved resets and they are the upper rows, so
  the line now reaches left into the wider part of the circle (ink within 114 dp of the
  centre) and the logo column is back to 27 dp. Countdown 13 sp, ticks and bars 10 dp,
  "5h"/"7d" 14 sp; the last hour reads "<1h" ("59m" is 4 dp wider). The app icon's bars are
  rounded.
- Added the opt-in desktop push trial with a 15-minute hold. Polling retains the saved
  cadence and is the default. The watch publishes selectively, renews persistent waiting
  data before expiry, and requests fresh readings on tile entry. The review added ordered
  snapshots, isolated wait-loop cancellation and epoch-aware latency reporting.
- Antigravity session discovery now recognizes app and IDE store locks as well as CLI locks.
  Antigravity clients share the existing project guide and status notes through `GEMINI.md`.

## 2026-11-29

- Still: the next alarm moved to the top line (a waiting agent covers it), the bottom of the
  dial is now empty, the current temperature is lighter, today's high/low is much brighter
  (alpha 150 → 225) and three sizes larger (23 → 29), and unmapped weather conditions get a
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
