# turzx

Modular dashboard for the Turzx / Turing Smart Screen 5" (800×480, USB, "rev C" protocol).
Colors come from your Omarchy theme, and the screen follows the desktop session:
it dims during the screensaver and turns off when you lock.

![compact5 layout](docs/compact5.png)

For a walkthrough from each data source to the desktop, phone and watch, see [Runtime logic](docs/LOGIC.md).

Design notes, protocol quirks and the reasoning behind the visual rules are in
[docs/DESIGN.md](docs/DESIGN.md). The repo map and task router are in
[docs/MAP.md](docs/MAP.md); what runs today and what's open in
[docs/STATUS.md](docs/STATUS.md); what changed, in [docs/LOG.md](docs/LOG.md); and the full
doc index in [docs/README.md](docs/README.md). Test commands and coverage are in
[docs/TESTING.md](docs/TESTING.md), and the 2026-12-09 technical audit is in
[docs/AUDIT.md](docs/AUDIT.md).

The dashboard is implemented in Rust (`src/`). The original Python implementation and
the `cubs` animation were retired after the Rust port reached parity; the last
Python-only state remains on the `python-final` git tag.

The [Android companion](android/README.md) shows usage quotas and agent status
as an app, a home-screen widget, and two Pixel Watch tiles over home Wi-Fi or
Tailscale. The desktop feed keeps collecting data while the USB monitor is
blanked or unplugged.

[`pixel-watch/`](pixel-watch/README.md) holds the Pixel Watch 5 customizations:
Watch Face Format faces (including **Still**, which shows the Turzx waiting-agent
complication), standalone tiles and apps, and the `watch` device helper. Its Gradle
build also builds the Android companion in `android/`.

## Setup

```sh
cargo build --release                    # needs fontconfig, freetype, libraqm and sqlite
sudo cp 70-turzx.rules /etc/udev/rules.d/ && sudo udevadm control --reload && sudo udevadm trigger --subsystem-match=tty
```

## Run

```sh
target/release/turzx                          # drive the screen with layouts/default.toml
target/release/turzx --layout compact5        # dense card-aligned layout with 3-bar Antigravity and agent focus
target/release/turzx --layout dense-vertical   # smaller clock, five stacked forecast hours
target/release/turzx --list                   # list layout presets and widget types
target/release/turzx --preview                # render to preview.png instead of the hardware (live)
target/release/turzx --preview --once         # render one frame and exit
target/release/turzx --preview --duration 6   # collect live data for 6 seconds and exit
target/release/turzx --preview --once --sample-data  # fixed clock and sample values; no live data fetches
TURZX_SAMPLE_AGENTS=5 target/release/turzx --preview --once --sample-data  # preview a busier agent card (0-12)
target/release/turzx -c path/to/file.toml     # use any layout file
```

## Run at login

```sh
mkdir -p "$HOME/.local/bin"
ln -sfn "$PWD/target/release/turzx" "$HOME/.local/bin/turzx"
systemctl --user link "$PWD/contrib/turzx.service"
systemctl --user enable --now turzx
journalctl --user -u turzx -f            # logs
systemctl --user restart turzx           # after rebuilding code (layout edits hot-reload live)
```

To make the service use another layout persistently:

```sh
systemctl --user edit turzx              # add:  [Service]
                                         #       Environment=TURZX_LAYOUT=compact5
systemctl --user restart turzx
```

## Layouts

A layout is a TOML file in `layouts/`. It has a `[display]` table and a list of
`[[widget]]` entries. Each widget entry has a `type`, a `box = [x, y, width, height]`
on the 800×480 canvas, and any widget options.

To try a variant, copy `layouts/default.toml`, edit the copy, and check it with
`--preview --once --sample-data` before running it on the screen. Sample data is
available for the built-in widgets, so repeated renders use the same clock and
readings. The configured theme still determines the colors.

The example layouts leave location unset. Set `TURZX_LATITUDE` and
`TURZX_LONGITUDE` in your environment (or a private systemd user drop-in) to
show local weather and control `night_brightness`. Keep coordinates out of
committed layouts. A widget's own coordinates override the environment when
you need a different location for that widget.

Several widgets can share one card. Add a `[[card]]` entry with its own `box`,
then give each widget inside it `frame = false`. The default layout uses this
for the bottom row: AI limits on the left and agents on the right, in one card.
Layout loading checks that boxes fit the 800×480 screen, widgets do not overlap,
frameless widgets sit inside a shared card, and update intervals are positive.

### `[display]` options

| key | default | meaning |
|---|---|---|
| `port` | `"auto"` | serial device path, or `"auto"` to find the awake screen |
| `brightness` | `50` | 0–100 while the desktop is active |
| `night_brightness` | unset | 0–100 at night. Brightness fades from `brightness` to this as the sun goes from 6° above to 6° below the horizon (and back at dawn). Sun position is computed locally, no network |
| `latitude`, `longitude` | environment or weather widget | location for `night_brightness` |
| `dim_brightness` | `10` | 0–100 while the Omarchy screensaver runs |
| `follow_session` | `true` | dim during the screensaver; turn off when locked or when all monitors are off |
| `flip` | `false` | rotate 180° if the screen is mounted upside down |
| `theme` | `"current"` | an Omarchy theme name, or `"current"` to follow the active theme live |
| `muted_lift` | `0` | 0–1: brighten secondary text from the theme's dark foreground toward the main text color |
| `font` | JetBrains Mono | a monospaced Nerd Font family installed for fontconfig, e.g. `"UbuntuMono Nerd Font"` (the icons come from it) |
| `font_scale` | `"match"` | `"match"` scales `font` so its characters are as wide as JetBrains Mono's (0.6 em), which layout sizes are tuned to; or a number above 0 and at most 4 |
| `margin` | unset | px from each card's edges to its content, on all four sides; supported by the compact5 arrangements (clock and weather rows with a line below, forecast rows, inline CPU/GPU, stacked AI limits, single-row agents). Rows run from the top margin to the bottom one with whole-pixel gaps: lines of one block close together, the spare height between blocks. Unset keeps the older per-widget spacing |

### Widgets

Every widget also accepts `interval`: the number of seconds between data refreshes. `cpu`, `gpu` and `memory` accept `smooth`: a rolling-mean window in seconds for the displayed numbers (default 2, 0 disables). `cpu` and `gpu` also accept `graph_smooth` for their history graphs (default 2, 0 = raw spikes). `color` options take a palette role name: `accent`, `cyan`, `magenta`, `green`, `yellow`, `orange` or `red`.

| type | options | shows |
|---|---|---|
| `clock_weather` | all `clock` + `weather` options, `icon_behind`, `ampm_behind`, `hourly_icon_behind`, `stale` (`text` / `icon`), `hours` (5), `humidity_min` (0), `temp_size` (90), `hilo_size` (24), `hilo_style = "below"` (high, low and humidity on one line under the temperature, told apart by color alone; with `icon_left`, the icon grows to fill the card's height; the temperature keeps its size), `date_size` (38), `time_size` (132), `condense_one` (true), `ampm_style` (`watermark` behind the digits / `raised` / `side` / `below`: small, under the time, right-aligned), `ampm_size`, `sun` (false; true fills the `below` AM/PM line with AM/PM, the next sunrise and the next sunset, spread across the digits' width; needs a location), `align = "time"` (weather card: temperature at the time card's digit size, on the same bottom line), `arrangement` (`split` / `row`: everything side by side in one short band), `split` (0.5, time/weather boundary for `row`), `show` (`both` / `time` / `weather`: one part per card), `gap` (14), `forecast` / `hilo` (true; false leaves them to a `forecast` widget), `style` (`dense` / `band`: horizontal time, weather and hourly columns) | full-width card: time and date on the left; current weather and a 5-hour forecast on the right |
| `clock` | `format` (strftime, default `%-I:%M`), `ampm` | time, AM/PM, date |
| `weather` | `latitude`, `longitude`, `units` (`imperial`/`metric`) | current conditions + 5-hour forecast (Open-Meteo) |
| `cpu` | `label`, `color`, `size` (30), `temp_unit` (`°C`), `watt_digits` (2), `ram` (`bar`: RAM bar at the bottom of the card; `column`: icon over a vertical RAM bar at the right edge; `inline`: RAM bar in the headline between the icon and the readings, graph under the headline), `cores` (true; false hides the per-core bars), `power` (true; false hides wattage), `core_step` (5% in the regular layout), `temp_warn`, `temp_crit`, `power_warn`, `power_crit`, `style = "dense"` | one-line load / temperature / package power over a history graph, per-core bars |
| `gpu` | `index`, `label`, `color`, `size` (30), `temp_unit` (`°C`), `power` (true; false hides wattage), `mem_numbers` (true; false hides RAM/VRAM used/total), `vram` (`inline`: VRAM bar in the headline between the icon and the readings instead of the bottom bar, graph under the headline), `temp_warn`, `temp_crit`, `power_warn`, `power_crit`, `style = "dense"` | one-line NVIDIA load / temperature / power over a history graph, VRAM bar |
| `ai_usage` | `providers` (`claude`, `codex`, `agy`: Antigravity's shared Gemini and dedicated Argon quota pools from one `agy -p /usage` fetch each update (every minute by default, like the other providers); when both are present in `arrangement = "stacked"`, Antigravity shows 3 full-width bars—Gemini `5h`, Gemini `7d`, and Argon `7d`—with right-aligned reset timers and Argon's percentage in the header's right column; other arrangements show the shared Gemini pool, or Argon if only Argon is reported; the Antigravity Claude/GPT pool is left out), `resets` (`always` / `soon`), `window_labels` (true; false = thick 5h / thin 7d rows), `arrangement = "stacked"` (per provider: a large logo spanning its lines, then 5h and 7d % over the 5h and 7d bars (the header shrinks to fit the bars' width); an unstarted window shows its full `5h00m` or `7d00h` countdown, and a started one counts down from `4h59m` or `6d23h` (rounded down, on the phone and watch too); Codex shows green ticks for saved resets above the 5h timer, with a rough countdown to the next credit expiry, from `codex app-server` (its expiries refreshed every five minutes); Claude's limits come from Claude Code's status line (`scripts/claude_statusline.py`, set as `statusLine` in Claude Code's settings; a passed weekly reset rolls on to the same time next week until Claude Code reports again), and its saved resets from claude.ai with the browser's login (`scripts/claude_resets.py`, every five minutes)), `session_pct` (0; e.g. 10: notch the 7d bar every 10 % as an estimate of one full 5h session's weekly share), `pace_7d` (`linear` / `workweek`: the 7d pace tick follows a weekly routine: `work_hours` (`9-18`) on `workdays` (`mon-fri`) count fully, other waking weekday hours `evening_weight` (0.25), waking weekend hours `weekend_weight` (0.15), `sleep_hours` (`1-7`) not at all), `stale` (`text` / `icon`), `style = "dense"` (one provider per 80 px card) | 5-hour / 7-day limits with pace markers |
| `memory` | `color`, `label`, `size` (30), `style` (`dense`, `strip`: one line, `card`: headline + bar with no graph, `vertical`: icon over a bottom-up bar for a narrow card), `mem_numbers` (true; false hides used/total) | one-line RAM %, used/total, full-width bar |
| `agents` | `active_minutes` (30; up to 1440; sessions whose process has exited (Claude Code's `~/.claude/sessions` registry, Codex's open rollout logs) drop out a minute after their last write, as does a Claude session replaced by `/clear`; Codex subagent threads are never listed; Antigravity sessions are discovered from open presence locks in CLI, app and IDE stores, including locks held by the language server; titles and context size come from the owning store, with model and effort when a CLI launch supplies them; no token counts, and a `/model` switch inside agy isn't seen), `working_seconds` (60), `rate_minutes` (5; up to 1440), `stats` (`top` / `left` / `none`), `rows` (`double` / `single`), `max_rows` (cap before "+N more"), `waiting` (false; true shows a bell and a magenta timer when a session is stopped on a tool call: a question or plan approval at once, a permission prompt after `working_seconds` of silence; a long-running command looks the same), `summary` (false; true adds sessions per tool and the working count to the "+N more" row), `row_height` (28), `spread` (false; true spreads single rows over the card height), `context_bar` (false; true puts context tokens and a slim fill bar between name and timer on single rows), `time_colors` (working dot colored by how long the job has run, idle timer by how long it has sat idle: green → yellow at `time_warn` 10 min → red at `time_crit` 20 min), `context_colors` (name → yellow → red as context grows: `context_warn_pct`/`context_crit_pct` 60/85 % of the window when logged (Codex), else `context_warn`/`context_crit` 200K/400K tokens (Claude)), `status` (`text` / `dot`), `pulse` (10 s breathing cycle), `pulse_step` (1 s redraw while a dot or bell shows; otherwise the card redraws only when an idle timer ticks over, at least once a minute), `cache_ring` (per-session cache-hit ring), `tokens` (true; false hides the per-session token column), `detail_rows` (0; with that many sessions or fewer, each gets a second line: model, context-fill bar and context tokens, with the logo spanning both lines; as on the phone and watch, the model line is tinted toward the tool's brand color and the effort and context bar take the color itself), `grow` (false; true: a single session gets the card to itself (large name, model, context of the window with a full-width bar), two share it in halves, each with the same lines a size down), `sleepy` (false; true: with no sessions, the Claude, Codex and agy icons doze in a row, breathing out of step, with z's drifting up), `nudge` (false; with `grow`, a vine creeps along under a single session for as long as it runs alone, its leaves swaying and the caption nudging from "just one agent" to "spin up another?"; after `nudge_minutes` (30) it is overgrown: the leaves yellow and the caption shows the solo time), `claude_window` (`auto`: Claude Code's `autoCompactWindow` from `~/.claude/settings.json`, else 1M; Claude's context window, which its logs don't state; when known, Claude names color by % of it like Codex), `name_weight` (`regular`), `style = "dense"`, `show_history` | token burn (tok/min, today) and active Claude Code / Codex / Antigravity sessions |
| `forecast` | weather options, `hours` (12), `columns` (2), `fill` (fonts and icons sized to the rows, shrunk to fit the width), `summary` (hi/lo/humidity header), `stale` | hourly forecast list wrapped into columns; shares the weather fetch |
| `burn` | `rate_minutes` (5; up to 1440), `cache_ring` | one line: rolling tokens/min, rolling cache-hit ring, today's running total |
| `network` | `interface` (default: all physical), `smooth` (samples, 2) | download/upload rate, never below the K unit (not in the default layout) |

Presets: `compact5` (shown above) uses consistent `14 px` card margins, inline
RAM/VRAM bars in the hardware row, stacked AI limits (with Claude/Codex reset
inventories and 3-bar Antigravity Gemini/Argon pools), adaptive agent rows
(single-session grow/nudge, two-line details, sleepy idle icons), and sun
sunrise/sunset times. `default` ([sample preview](docs/default.png)) uses word
labels and 30 px stat lines. `dense-vertical` ([sample preview](docs/dense-vertical.png))
uses a 120 px header with five vertically stacked forecast hours, a 72 px
hardware row, side-by-side AI cards, and full-width single-line session rows
(drawing larger CPU/GPU history graphs when three or fewer sessions are active).
Earlier experimental presets (`compact`–`compact4`, `cubs`) are archived in git
history and documented in [docs/DESIGN.md](docs/DESIGN.md#retired-layouts-recoverable-from-git).

## Writing a widget

Add `src/widgets/<name>.rs` implementing the `Widget` trait (`src/widget.rs`)
and register its type name in `src/widgets/mod.rs`. Draw through `theme::D`,
using the helpers in `src/theme.rs` (`pct_text`, `temp_text`,
`watts_text`, `stat_line`, `bar`, `sparkline`, `text_right`, `fields_right`,
`icon`) so a new widget follows the same visual rules as the others (see
[docs/DESIGN.md](docs/DESIGN.md)).

Then add a `[[widget]]` entry with `type = "<name>"` and a `box` to a layout.
Only pixels that changed since the last draw are sent to the screen.

## Tools

- `scripts/preview.py` wraps `target/release/turzx` to render `preview.png`,
  without the hardware. By default it uses fixed sample data (identical every
  run, good for before/after comparisons). `--live 6` runs with `--duration 6`
  so graphs fill in. `-l <layout>` picks a preset, and `--crop X,Y,W,H -z 3`
  zooms into one region to check pixel detail. `--show` keeps an `imv` window
  open on the PNG; imv reloads on every render, so one window always shows the
  latest preview.

- `scripts/tile_preview.py` renders the Wear companion's Usage and Agents tiles
  on a headless 480 px emulator from fixtures and reports per-line ink reach from
  the centre (keep it within 114 dp). The emulator stays up between runs and shuts
  itself down after 10 minutes without one (`--idle MIN`, or `--stop` at once).

- `scripts/phone_pair.py` generates `.turzx-phone/` (TLS certificate/key and
  bearer token) and prints the pairing code for the Android companion.

- `scripts/device_log.py` merges the event logs of the desktop feed, the phone
  app, and the watch app into one timeline with timing stats (see
  [android/README.md](android/README.md#event-log)).

- `scripts/claude_statusline.py` is Claude Code's status line command
  (`"statusLine": {"type": "command", "command": "/usr/bin/python3 <repo>/scripts/claude_statusline.py"}`
  in `~/.claude/settings.json`). It prints nothing and saves the 5h and 7d limits
  Claude Code passes it to `~/.cache/turzx/claude-limits.json` for the usage pane.
  The reading changes after each Claude Code reply; claude.ai use shows up at the next one.
- `scripts/claude_resets.py` reads Claude's saved resets from claude.ai with the signed-in
  browser's cookies (Chrome, Chromium or Brave; key from the desktop keyring via `secret-tool`,
  decrypted in the script so the key never shows in a process list, sent with `curl` on stdin). Standard library only; it prints only
  counts and expiry times. All Python suites: `/usr/bin/python3 -m unittest discover tests -v`.

## Code map

See [docs/MAP.md](docs/MAP.md) for the full subsystem map, data flow, and task router.

- `src/main.rs`: CLI; `src/app.rs`: layout loading, fixed worker pool, deadline-driven loop, dirty-region diffing, live layout & theme hot-reload, session following, memory watchdog
- `src/driver.rs`: rev C serial protocol (`TurzxDisplay` with reusable transfer buffers) and `PreviewDisplay`
- `src/companion.rs`: HTTPS `/v1/snapshot` & `/v1/wait` feed for the Android companion
- `src/session.rs`: desktop session state via Hyprland UNIX socket IPC (`j/monitors`, `j/clients`, `hyprctl` fallback) and `omarchy-shell`
- `src/theme.rs`: palette (from Omarchy), fonts, embedded brand icons (`assets/`), drawing helpers, number formatting
- `src/text.rs`, `src/draw.rs`, `src/img.rs`: FreeType/raqm text, shapes, and raster image operations
- `src/widget.rs` + `src/widgets/`: widget trait and implementations
- `src/agentlog.rs`: incremental Claude Code / Codex / agy session & token tracking
- `src/sys.rs`: CPU, temperature, memory, and network readings from `/proc` and `/sys`
- `assets/`: Claude, Codex, and agy logos embedded into the binary
- `layouts/`: layout presets
- `contrib/turzx.service`: systemd user unit
- `android/`: phone app, widget, and Wear OS companion (tiles, complications); built by the `pixel-watch/` Gradle build
- `pixel-watch/`: watch faces, standalone watch apps and tiles, `watch` helper, and the repo's one Gradle build (see `pixel-watch/CLAUDE.md`)
- `70-turzx.rules`: udev rule that gives the logged-in user access to the screen
