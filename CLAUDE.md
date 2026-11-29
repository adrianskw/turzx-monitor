# turzx: notes for agents

Read `README.md` for usage and `docs/DESIGN.md` for protocol quirks, architecture, and the visual rules (digit caps, right-alignment, exact-width bars) before changing anything.

- **Rust is the sole implementation (`src/`).** The old Python dashboard (`turzx/`), `pyproject.toml`, `tools/check_parity.py`, `src/probe.rs`, `scripts/colortest.py`, and the `cubs` preset have been removed (still available on the `python-final` git tag).
  - Active layout presets in `layouts/` are `default`, `compact5`, and `dense-vertical`. Retired presets (`compact`–`compact4`, `cubs`) and recent architectural changes are documented in `docs/DESIGN.md` and recoverable from git (`1fcea65` / `python-final`).
  - Brand logos live in `assets/` and are embedded into the binary via `include_bytes!`.
  - `scripts/reset_credits.py` is the only remaining Python helper (called via `/usr/bin/python3` for `waybar-ai-usage` cookie access); its tests are in `tests/test_reset_credits.py`.
- **Watch work lives in `pixel-watch/`** (moved in from its own folder on 2026-11-29; read `pixel-watch/CLAUDE.md` and `pixel-watch/HANDOFF.md` there). It is a separate Gradle build (AGP 9.5, Kotlin, via mise) from `android/` (the Turzx phone app and Wear companion). `~/Projects/github.com/adrianskw/pixel-watch` is a link to it. The retired Slate and Meridian faces, the early mockups, and `docs/AUDIT.md` (the 2026-11 review, since folded in) are on the `pixel-watch-import` tag. Its skills are in `pixel-watch/.claude/skills/`; the `mobile` MCP server is in the root `.mcp.json`.
- Build with `cargo build --release`, check with `cargo clippy --all-targets -- -D warnings` (keep at **0 warnings**), and test with `cargo test --release` (and `/usr/bin/python3 -m unittest tests/test_reset_credits.py`).
- Render previews with `python3 scripts/preview.py --show` (wraps `target/release/turzx`; supports `--live SECS` via `--duration`, `--crop`, `-z`, `--show`). The user watches a live `imv` window on `preview.png`; render the image they should see last.
- Iterate on layouts with `target/release/turzx -l <name> --preview <png> --once --sample-data` (or edit the active layout TOML while the service is running—`turzx` hot-reloads layout edits in place without restarting USB).
- The screen is driven by the `turzx` systemd user service. Apply code changes with `cargo build --release && systemctl --user restart turzx`; logs are in `journalctl --user -u turzx`.
- Stop a manual run with `pkill -x turzx`. `pkill -f` matches the invoking shell's own command line and kills it.
- Don't kill a hardware run mid-transfer (e.g. `timeout` on a live run): the screen can wedge or reset. If it stops answering HELLO, it may need a replug.
- The "screen dropped an update … resend full frame" warnings are expected; see `docs/DESIGN.md`.
- **Memory discipline:** `app.rs` uses a fixed 4-thread `WorkerPool`, reusable per-slot scratch `Image` buffers, and reusable USB transfer buffers in `driver.rs`; `text.rs` frees `FT_Face` on `Drop`; font/icon caches are capped; `agentlog.rs` shrinks buffers at midnight; and an hourly `malloc_trim(0)` + 400 MB RSS watchdog guards against leaks. Keep any new caches bounded.
