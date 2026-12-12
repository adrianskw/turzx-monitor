# Documentation Index

Navigation index for project docs and generated layout previews in `docs/`.
Start with [STATUS.md](STATUS.md) and [MAP.md](MAP.md) when picking up work in this repository.

## Guides & Reference

| File | Purpose |
|---|---|
| [STATUS.md](STATUS.md) | Live device state (what runs on desktop, phone, watch), active work, open backlog |
| [HANDOFF.md](HANDOFF.md) | Session action log, changed files, checks run, and concrete next steps for agent handoffs |
| [LOGIC.md](LOGIC.md) | How readings are collected, interpreted, cached, ordered, displayed and recovered across devices |
| [MAP.md](MAP.md) | Data flow, task router, code map (files, lines, tests, roles), open engineering items |
| [DESIGN.md](DESIGN.md) | USB rev C protocol quirks, render pipeline, layout/typography visual rules |
| [TESTING.md](TESTING.md) | Full automated test commands, coverage map (Rust, Python, Gradle JVM), device checks |
| [AUDIT.md](AUDIT.md) | 2026-12-09 repository audit: baseline counts, fixed & tested bugs, open findings, roadmap |
| [PLAN-push.md](PLAN-push.md) | Desktop-driven `/v1/wait` companion push trial behavior and device validation checklist |
| [LOG.md](LOG.md) | Reverse-chronological changelog of completed changes and hardware checks |

## Layout Previews

Rendered with sample data (`turzx -l <name> --preview docs/<name>.png --once --sample-data`, refreshed 2026-12-09):

- [compact5.png](compact5.png) — Active daily layout (`layouts/compact5.toml`)
- [default.png](default.png) — Original word-labeled layout (`layouts/default.toml`)
- [dense-vertical.png](dense-vertical.png) — Dense alternative to `compact5`: forecast column, small icons, one card per provider (`layouts/dense-vertical.toml`)
