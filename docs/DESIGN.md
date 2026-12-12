# Design notes

Why things are the way they are. Read this before changing the driver, the
render loop, or the visual rules.

## Hardware and protocol

The Turzx 5" is a Turing Smart Screen "rev C" device. The protocol comes from
[turing-smart-screen-python](https://github.com/mathoudebine/turing-smart-screen-python)
(`library/lcd/lcd_comm_rev_c.py`); `src/driver.rs` (ported from the earlier Python
`driver.py`) is a minimal reimplementation of the 5" subset.

**USB identities.** The screen shows up as two CDC-ACM devices on one internal
hub:

| id | serial | role |
|---|---|---|
| `1a86:ca21` | `CT21INCH` | helper/"sleeping" identity; opening it wakes the display |
| `1d6b:0106` | `20080411` | the display itself, the one we talk to |

The `CT21INCH` serial looks like a 2.1" screen, but it belongs to this 5" unit:
both identities re-enumerate together when the screen is replugged. The
`ttyACM` number of the display is not stable (it moved from 1 to 2 after a
self-reset), so the driver finds it by serial / vid:pid (`find_port`).

**Permissions.** `70-turzx.rules` tags the devices `uaccess`. The file must sort
*before* systemd's `73-seat-late.rules`, which is what turns the tag into an
ACL for the logged-in user. A `99-` prefix silently does nothing.

**Framing.** Every message is padded to a multiple of 250 bytes. Bulk pixel
payloads get a `0x00` inserted after every 249 bytes — counting after appending the
two-byte `0xEF 0x69` frame terminator (`src/driver.rs`), so payloads landing at
`249..=250` raw bytes still insert the delimiter at byte 249. (The reference Python code
chunked before appending the terminator. With this framing, live since 2026-12-06 16:59, the
screen went from 700–1,150 dropped partial updates a day to none in about 39 hours of screen
time through 2026-12-09.) Handshake reply:
`chs_5inch.dev1_rom1.88`, where `88` is the ROM version.

**Pixel formats.**
- Full frames: 800×480 BGRA, 4 bytes per pixel, landscape, row-major.
- Partial updates on ROM ≤ 88: 3-byte BGR. The reference code hints that ROM ≤ 88
  reads the low bits of B/G as alpha. `scripts/colortest.py` (now retired in git
  history) verified this: plain BGR, alpha-forced BGR and full frames rendered
  identically. 4-byte BGRA partials are *rejected* on ROM 88.

**Partial update layout.** Each row is sent as `3-byte (y*800 + x)`, then a
`2-byte width`, then the pixels. A header gives the total size and a counter.
After each update we send `QUERY_STATUS` and read a 1024-byte reply.

### The "needReSend" problem

Every 20–60 seconds, and often right after startup, the screen drops a partial
update. After that it answers `needReSend:1|renderCnt:0` to every status query
and **ignores all further partial updates** until it gets a full frame. The first
version froze because of this. The fix is in `TurzxDisplay.show_region`: any
status other than `needReSend:0…` sets `needs_full`, and the app then resends the
whole composed canvas (about 0.6 s). The root cause is unknown; the warnings in
the journal show how often it happens.

### Don't kill it mid-transfer

If the process dies halfway through a message, the screen can be left waiting
for bytes. It then either stalls (writes block even with CTS asserted) or resets
and re-enumerates. Consequences:
- Every write waits for the port with a 10 s deadline (`Serial` in `src/driver.rs`
  polls for `POLLOUT`), so a stall returns a timeout error instead of hanging. The main
  loop drops the display and reconnects.
- SIGTERM and SIGINT clear `app::RUNNING` (`src/main.rs`), so the loop exits between
  messages. On exit the backlight goes to 0 (`src/app.rs`), so a stopped dashboard
  doesn't show a frozen clock.
- If the screen still wedges, unplugging and replugging it recovers it. After two minutes of
  a present but silent screen the journal says so (`display present but not answering`).

### Don't say HELLO too early

The screen sits on the monitor's USB hub, so it loses power whenever the monitor sleeps and
boots again when it wakes (on unlock). The awake identity enumerates a moment before the
firmware's app opens its end: a HELLO sent then comes straight back as an echo, and the
firmware later misreads those queued bytes and stops reading, which needs a replug
(2026-12-01: HELLO 1.5 s after enumeration). `settle` in `driver.rs` waits until a newly
enumerated device (keyed by its USB bus/device number) is 5 s old, and an echoed HELLO stops
the handshake and restarts that wait instead of sending more.

## Render pipeline (`src/app.rs`)

1. A layout gives a list of **slots**, each a widget plus a box and a pre-allocated
   reusable `scratch` image buffer.
2. `schedule()` dispatches each due widget's `update()` onto a fixed 4-thread
   `WorkerPool`. Slow sources (the usage CLIs, the weather HTTP call) never block
   the screen, and a bounded worker count avoids OS thread-creation churn and
   unbounded glibc allocator arenas. Due times align to the wall clock, so the
   clock flips on the minute.
3. Workers send a completion event back to the main loop over an `mpsc` channel.
   The main loop sleeps via `recv_timeout()` until the exact next due deadline
   (widget update, animation frame, session/sun/memory check, capped at 250 ms for
   signal responsiveness) instead of busy-polling.
4. `flush()` renders each dirty widget into its reusable `scratch` buffer, diffs
   against `last`, crops the changed rectangle into a reusable `crop_buf`, swaps
   `scratch` and `last` in place, and sends only the changed pixels. `TurzxDisplay`
   reuses its pixel/body/packet transfer buffers across updates.
5. `repaint()` composes every widget into one canvas and sends a full frame. It
   runs at connect, after a resend request, after waking from "off", on a theme
   change, and on a live layout TOML reload, so there's never a flash of blank
   cards and no USB teardown is needed when tweaking a layout.

Widgets draw through `theme::D` only and never touch the device, which is why
`--preview` (PNG output) shows what the screen will show.

## Session following (`src/session.rs`)

This Omarchy version has no hypridle and no idle/lock hooks, so the app polls
every 2 s on the worker pool:

| check | how | effect |
|---|---|---|
| locked | `omarchy-shell lock isLocked` (not `-q`, which also suppresses the answer) | off |
| all monitors DPMS-off | Hyprland UNIX IPC socket `j/monitors` (`hyprctl` fallback) | off |
| screensaver | Hyprland UNIX IPC socket `j/clients` for class `org.omarchy.screensaver` (`hyprctl` fallback) | dim |

Talking directly to `$XDG_RUNTIME_DIR/hypr/$HYPRLAND_INSTANCE_SIGNATURE/.socket.sock`
avoids spawning `hyprctl` subprocesses every 2 seconds while keeping bounded
timeouts and a 2 MB response cap.

The first screensaver check used `pgrep -f`, which matched unrelated command
lines that happened to contain the class name. Matching the window class avoids
that.

"Off" means backlight 0 and no rendering. Waking triggers a full repaint.

The systemd user service is wanted by `graphical-session.target`. Under UWSM
that session environment already includes `HYPRLAND_INSTANCE_SIGNATURE`,
`WAYLAND_DISPLAY` and `OMARCHY_PATH`, so the Hyprland socket, `omarchy-shell`,
and the usage CLIs all work from the service.

## Theming

`theme.load()` maps roles to keys in an Omarchy `colors.toml`:

| role | Omarchy key | used for |
|---|---|---|
| BG | `darker_background` | gaps between cards |
| CARD | `background` | card fill |
| TEXT | `bright_foreground` | values |
| MUTED | `dark_foreground` | labels, titles |
| TRACK | `selection` | empty bar track |
| ACCENT | `accent` | CPU graph |
| GREEN / YELLOW / RED | `green` / `yellow` / `red` | level colors (<50 / 50–79 / ≥80 %) |
| ORANGE | `bright_yellow` | weather day icons |
| CYAN / MAGENTA | `bright_cyan` / `bright_magenta` | net down / up, GPU, night icons |

`theme = "current"` reads `~/.local/state/omarchy/current/theme/colors.toml`,
which includes user overlays, and watches its mtime to recolor live. The Claude
and Codex logos are brand colors, not theme colors.

## Visual rules

These come from iterating on the real panel. Keep them when adding widgets.

- **Fixed digit budgets.** Percentages and °C are capped at 99, CPU watts at 99,
  GPU watts at 999 (`capped`, `pct_text`, `temp_text`, `watts_text`). The labels
  are space-padded, and the font (JetBrains Mono Nerd Font) is monospace, so a
  new digit never shifts neighboring text. The weather temperature is °F and
  can pass 100, so it gets three digits and drops the unit.
- **Right-align anything that can change width.** Headline percentages
  (capped at "99%" by `pct_text`), header readings (`fields_right`),
  the clock (time, AM/PM and date share a right edge), the weather temperature,
  RAM used/total, and network rates.
- **Nothing resizes with its data.** The VRAM bar's length is computed from the
  widest possible label (`999.9M/<total>`), not the current one.
- **Bars show the real value.** `bar()` clips an exact-width fill to the rounded
  track, instead of drawing a rounded fill that can't be narrower than its end
  caps. That was the original "low resolution" bug: a 12 px tall core bar
  couldn't show anything under about 45 %. Regular CPU bars use 5 % steps by
  default; dense CPU bars use 10 %. VRAM, RAM and AI usage use 1 % steps.
- **Squarish corners.** Cards use a 4 px radius and bars 3 px.
- **One grid.** Every row splits at x=400, and the bottom row also splits at 600,
  so the card edges line up down the screen. Row heights are 190 / 90 / 200.
  The top and bottom rows are single full-width cards. The middle row is
  CPU / GPU / RAM, sized 314 / 332 / 154 to fit their stat lines at 30 px:
  CPU needs 2 watt digits, GPU 3, and RAM only a percentage. Fitting three stat
  lines in 800 px is why the stat font went from 34 back to 30.
- **Use space for size, not decoration.** Headers only appear where the content
  isn't obvious. The AI card relies on logos, CPU and GPU are plain labels (model
  names were dropped), and weather has no condition text because the icon says
  it. CPU and GPU put usage %, temperature and watts on one `stat_line`, drawn
  over a faint history graph, with the core or VRAM bar underneath (no "VRAM"
  label). That keeps those cards 90 px tall, which leaves more room for the
  clock and weather. Graphs were dropped where they added
  nothing: RAM barely moves, so its graph was a flat shaded box, and the network
  graph was just noise.
- **Stable readouts.** Network rates are averaged over 2 samples (`smooth`) and never drop
  below the K unit (idle reads `0.0K/s`), so idle chatter doesn't jump between
  B, K and M.
- **One fixed color per widget.** Bars and headline numbers don't change color
  with their value. Each widget has its own color: CPU accent blue, GPU magenta,
  RAM cyan, and Claude/Codex their brand colors. Load-based green/yellow/red was
  dropped because it made the RAM card yellow and the core bars green for no
  useful reason. Color changes are reserved for real warnings: temperature and
  power thresholds, and AI usage ahead of pace or at 80 % or more.
- **Bars fill their row.** Columns next to a bar are sized for their widest
  possible value ("99%", "6d23h"), and the bar takes all remaining width.
- **Warnings are per field.** Temperature and power turn yellow or red past
  per-widget thresholds. Defaults follow the hardware limits: the 7600X3D's
  Tjmax is 89 °C and its package power about 88 W; the 4070 SUPER throttles
  around 83 °C and has a 220 W board limit.

## Widget notes

- **cpu.** Package power comes from RAPL energy deltas at
  `/sys/class/powercap/intel-rapl:0/energy_uj`, which also exists on AMD and is
  world-readable here. Temperature is k10temp `Tctl`.
- **gpu.** NVML loaded at run time via `dlopen` (`libnvidia-ml.so.1`); in-process,
  cheaper than running `nvidia-smi` and requires no NVIDIA headers at build time.
- **ai_usage.** Codex: `codex app-server` (the CLI's JSON-RPC mode) answers
  `account/rateLimits/read` with both windows and the saved resets, under the CLI's
  own login. The 45-second subprocess deadline covers the request write and reply read.
  Claude: Claude Code passes `rate_limits` to its status line command, and
  `scripts/claude_statusline.py` saves them to `~/.cache/turzx/claude-limits.json`.
  A partial status line keeps the last reading for each missing window until that
  window expires. A fresh window reading replaces the cached one, including 0% usage.
  Every open Claude Code session runs the command and reports what it heard with its own
  last reply, so a session idle since last night redraws with last night's numbers. Each
  reading is dated by its session's last reply (the newest assistant entry in its
  transcript or its subagents'), and a reading older than the cached one for a window is
  dropped. A newer reading always wins, lower or not (a server-side or saved reset).
  The weekly window runs on a fixed schedule (Tuesday 18:00 local, seen 2026-12-08: the
  next window ended exactly a week on, though first used 3.5 hours later). So when a
  cached weekly reset passes, the card shows 0% and counts down to the same time next week;
  the 5-hour window starts with the first message, so it reads as not started.
  Claude's saved resets: Anthropic's API
  shows them only to a known app, so `scripts/claude_resets.py` asks claude.ai's usage page
  (`/api/organizations/<org>/usage?cedar_ember=1`) with the browser's cookies, decrypted with
  the browser's keyring key; it returns only counts and expiry times. (These replaced the
  `waybar-ai-usage` CLIs and their Python dependencies, removed 2026-12-04.) The **pace tick** marks how much of the window has
  elapsed, derived from the reset countdown. Quota labels fit in two digits.
  At 100% or above the label still reads `99%`, with red reserved for exhausted
  quotas. In the other layouts, ≥ 80% and more than 5 points ahead of pace each
  trigger a yellow warning while quota remains. In the stacked layout,
  Claude and Codex show one green tick per saved reset in the header's right
  column. The nearest credit expiry (`59m`, `5h`, or `2d`) appears to their
  left and turns amber within one day. The column reserves room for three ticks and
  a two-digit expiry at 18 px. The 3 px ticks have 4 px between them. The column
  leaves at least 8 px beside the saved-reset badge and 10 px beside the
  right-aligned bar timers.
  Codex refreshes its count each minute and asks for individual expiries every five minutes.
  Claude's helper runs every five minutes with a 20-second deadline. Expired credits
  disappear between polls. A failed refresh retains the last reset data for up to eleven
  minutes (two polls plus the slowest fetch), so one failure never blinks the ticks. If the expiry details age out first, a recent Codex count can still appear.
  In the stacked layout, Antigravity uses the same header and full-width bar
  alignment as Claude and Codex, showing three bars when both pools are present:
  Gemini `5h`, Gemini `7d`, and a sky-blue Argon `7d` bar (with Argon's 7d %
  right-aligned in the header's right column and each bar's reset timer
  right-aligned beside it). Both pools come from the same one-minute
  Antigravity fetch; Gemini Web has a separate quota. Failed fetches retain the
  last readings with a stale marker.
- **weather.** Open-Meteo, no key, one request for current, daily high/low and
  hourly data, every 10 min. It sometimes returns 503 "overloaded" or times out;
  `next_delay()` retries after 60 s on error. The hourly strip shows 5 hours,
  because 6 was too cramped at 420 px.
- **clock.** Updates every second so the minute flips on time, but the diffing
  means only a minute change actually sends pixels.
- **clock_weather.** Combines the two in one full-width card, because the clock
  alone left a lot of empty space. The left half is time and date
  (right-aligned to the center line). The right half has the icon,
  temperature and a high/low/humidity column on top, and 5 hourly columns
  below, each stacking hour, icon and temperature. Side-by-side icon and
  temperature was too cramped at 75 px per column. It
  reuses the `Clock` and `Weather` classes; when displaying a ticking clock it fetches weather on
  a background thread so HTTP never delays the second tick (`show = "weather"` polls synchronously
  on the worker pool at the weather interval). The hourly list
  has no divider line; spacing separates it.

- **agents.** Reads only new bytes from Claude Code and Codex session logs every 5 s
  (about 15 MB/day on the first read). The same Antigravity process scan discovers sessions
  and checks which still have an open store lock or annotated conversation database.
  "Burn" counts fresh tokens: input + output + cache writes, with Codex input minus
  its cached input. Cache reads are excluded because they are over 95 % of raw
  input and cheap. A session is active if its log changed in the last 30 min,
  and working if it changed in the last 60 s. A long tool call can therefore
  briefly show as idle.
- **Shared cards.** `[[card]]` entries are drawn into the background image.
  Widgets with `frame = false` start from that background (`render` crops it)
  and draw inside `theme.frameless()`, where `card()` skips its own fill. It's
  how the AI limits and agents share one bottom card without a new composite
  widget.
- **network.** Removed from the default layout; the code is kept.

- **agentlog.** Token accounting lives in `src/agentlog.rs` as one shared
  `TokenLog`. Both `agents` (session list) and `burn` (rate and total) read
  from it, and `refresh()` skips if another widget refreshed within 2 s, so each
  log is parsed once. The burn rate is a rolling average (tokens in the last
  `rate_minutes`, divided by that). Today's figure is a running sum since
  midnight, not an average.
- **Rolling means.** CPU total, per-core, temperature and power; GPU
  utilization, temperature and power; and RAM % are displayed as rolling means
  over `smooth` seconds (default 2), so readouts don't jitter every refresh.
  The history graphs are smoothed too (`graph_smooth`, default 2 s). They
  were raw at first so spikes would show, but that read as too jittery on the
  panel. Network rates have their own 2-sample mean. The token burn rate stays a
  5-minute window: tokens arrive in bursts, so a 2 s window would swing between 0
  and huge values.

## Rust architecture & memory discipline

The dashboard is implemented solely in Rust (`src/`). The original Python
implementation and `cubs` animation were retired once the Rust port reached
pixel parity (the last Python-only state is preserved on the `python-final` git
tag). `src/text.rs`, `src/draw.rs` and `src/img.rs` implement FreeType/raqm text
layout, shapes, and image operations directly, and `assets/*.png` are embedded
into the binary via `include_bytes!`.

System data comes directly from `/proc` and `/sys/class/hwmon` (`src/sys.rs`),
NVML is loaded at run time via `dlopen` (`src/widgets/gpu.rs`), and Antigravity
conversation databases are read via `rusqlite`. Every command goes through `util::run`: a deadline that also covers a stdout
pipe a descendant keeps open, 4 MB of output at most, and its own process group, so a
timeout kills the command's helpers as well. `codex app-server` needs its stdin open until it
answers, so it goes through `util::run_session` instead, with the same deadline and group kill.

The phone feed (`src/companion.rs`) serves from one accept thread. The TLS handshake and
the request read share a 3 s deadline that is checked before every socket read
(`read_before`): rustls' blocking read restarts the socket timeout on each byte, so a client
dribbling its handshake could otherwise hold the thread, and every phone request behind it,
indefinitely. `/v1/wait` long polls then move to their own threads, eight at most.

To prevent long-running memory growth:
- `src/app.rs` uses a fixed 4-thread `WorkerPool`, reusable per-slot `scratch`
  image buffers, and a reusable `crop_buf`.
- `src/driver.rs` reuses `pixel_buf`, `body_buf`, `chunk_buf`, and `msg_buf`
  across updates (bounded by one 800×480 frame).
- `src/text.rs` frees FreeType faces (`FT_Done_Face`) in `Drop for Font`.
- Font and icon caches in `src/theme.rs` are capped (128 fonts, 64 icons, 256
  faded icons), and `src/agentlog.rs` zeroes daily totals at local midnight while
  preserving active sessions, file offsets, and elapsed events.
- `src/app.rs` runs an hourly `malloc_trim(0)` and exits cleanly for systemd to
  restart if anonymous RSS ever exceeds 400 MB.

## Dense vertical alternative

The `dense-vertical` preset is an alternative to the `compact5`
layout. It divides the 480 px screen into 120 / 72 / 80 / 208 px rows. The top
row uses five vertical forecast entries so the date and clock can shrink while
weather remains readable. CPU, GPU, and RAM use small separate icons and put
their graphs or bars below the numbers. The two usage providers have separate
80 px cards. A full-width agent card combines token totals and session rows;
when no more than three sessions are active, it draws larger CPU/GPU histories
from the already sampled hardware widgets. The dense CPU, GPU and RAM readings
allow `100%` rather than the capped `99%` of the other styles.

## Retired layouts (recoverable from git)

Only `default`, `compact5` and `dense-vertical` remain in `layouts/`. The intermediate
`compact` to `compact4` grids (glyph-first hardware cards, a shared bottom card for `burn`,
`ai_usage` and `agents`, then one box per job) are at `git show 1fcea65:layouts/<name>.toml`,
and the Python-only `cubs` animation at `git show python-final:layouts/cubs.toml`.
