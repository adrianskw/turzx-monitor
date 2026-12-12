# turzx: notes for agents

Start with `docs/STATUS.md` (what runs, what's open, what's unchecked) and `docs/MAP.md`
(repo map, data flow, task router and audit tracker), then `README.md` for usage and
`docs/DESIGN.md` for protocol quirks, architecture and the visual rules (digit caps,
right-alignment, exact-width bars). Check `docs/HANDOFF.md` for the latest session handoff.
When you finish something, rewrite the affected lines of `docs/STATUS.md`, add a line to
`docs/LOG.md`, and always write/update the concrete action log, changed files, checks run, and
next steps in `docs/HANDOFF.md` for handoff to another agent.

Add new automated tests for every bug fix and new feature. Regression tests should reproduce
the bug and pass with the fix. Feature tests should exercise the new behavior through its
normal entry point. Run the relevant suite before handing off the change.
See [docs/TESTING.md](docs/TESTING.md) for the coverage map and test commands.

## Desktop dashboard (`src/`, Rust)

- Build `cargo build --release`; check `cargo clippy --all-targets -- -D warnings` (keep at
  **0 warnings**); test `cargo test --release` and
  `/usr/bin/python3 -m unittest discover tests`.
- The `turzx` systemd user service drives the screen. Apply changes with
  `cargo build --release && systemctl --user restart turzx`; logs in `journalctl --user -u turzx`.
- Previews: `python3 scripts/preview.py -l compact5 --show` (the user watches an `imv` window on
  `preview.png`; render what they should see last), or
  `target/release/turzx -l <name> --preview <png> --once --sample-data`. Layout TOML edits
  hot-reload while the service runs.
- Layouts: `default`, `compact5` (active), `dense-vertical`. Retired ones and the old Python
  dashboard are in git (`1fcea65`, tag `python-final`).
- Usage sources: Codex from `codex app-server` (limits and saved resets, its own login);
  Claude from Claude Code's status line, `scripts/claude_statusline.py`, which writes
  `~/.cache/turzx/claude-limits.json`, and Claude's saved resets from claude.ai with the browser's
  login cookies (`scripts/claude_resets.py`; never print cookies or the keyring key);
  Antigravity from `agy -p /usage`.
  Logos in `assets/` are embedded with `include_bytes!`.
- Stop a manual run with `pkill -x turzx`, never `pkill -f` (it matches and kills your own
  shell). Don't kill a hardware run mid-transfer: the screen can wedge and need a replug.
  "Screen dropped an update … resend full frame" warnings are expected.
- **Memory discipline:** a fixed 4-thread `WorkerPool`, reusable scratch images and USB
  buffers, `FT_Face` freed on `Drop`, capped font/icon caches, `agentlog.rs` shrinking at
  midnight, an hourly `malloc_trim(0)` and a 400 MB RSS watchdog. Keep new caches bounded.

## Phone, watch and the Gradle build

- `pixel-watch/` (read its `CLAUDE.md`) holds the watch faces, tiles and apps, and the
  repository's one Gradle build (AGP 9.5 via mise). It also builds `android/` (the Turzx phone
  app and watch companion) as `:android:app`, `:android:common`, `:android:wear`:
  `cd pixel-watch && mise exec -- ./gradlew :android:wear:assembleDebug`, or
  `scripts/watch install android/wear`. Check everything with `./gradlew lint test
  assembleDebug` (lint has no errors). JVM tests live in all six code modules (`:android:common`, `:android:app`,
  `:android:wear`, `apps/health`, `apps/weather`, `apps/launcher`).
- Shared Android resources are in `android/common`; R classes are non-transitive, so code
  names `dev.turzx.usage.common.R` for them.
- `scripts/device_log.py` merges the desktop, phone and watch event logs into one timeline.
- Tile layout work: `scripts/tile_preview.py [-v] [scenario…]` renders the companion's tiles on a
  headless emulator sized like the watch, from fixture data (widest text, maxed, two providers),
  and reports how far ink reaches from the centre (keep it within 114 dp). Iterate there; use
  the real watch only for a final check. The emulator stays up between runs and shuts itself
  down after 10 idle minutes (`--idle MIN`; `--stop` right away); don't leave others running.
- Keep `.turzx-phone/` (pairing token) and signing keys private; never print the token.
- Retired watch faces, early mockups and the 2026-11 audit are on the `pixel-watch-import` tag.
