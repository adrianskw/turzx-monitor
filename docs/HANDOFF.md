# Agent handoff

Updated 2026-12-11. [Live deployment](STATUS.md) · [Implementation map](MAP.md) · [Test commands](TESTING.md)

## Watch conversation handoff

- The desktop exports a validated Claude bridge ID or Codex rollout UUID as `remote_id`. The watch derives a provider link from the selected row and sends it through Wear OS. Missing IDs use the provider dashboard. Unrecognized provider actions close the card.
- A physical Pixel Watch 5 tap opened the selected Codex conversation on the S26 Ultra. Both installed apps now match the current local builds (see Review and deployment).
- After any phone installation, look for `live.start` in the phone event log. Android skipped the package-replaced broadcast once and a reinstall restored live updates. [Phone setup and logs](../android/README.md) · [Remaining device checks](STATUS.md#not-yet-seen-on-the-device)

## Phone conversation taps

- The shared phone `UsagePanel` binds immutable actions to full and compact agent rows in paired readings. The action URI distinguishes same-title rows. Codex falls back to its dashboard when Android has no handler for the thread link.
- Installed the tested phone APK and verified the selected Codex thread opened from both the app and the S26 Ultra's home-screen widget. The build passed 78 JVM tests and Android lint.

## Repository cleanup

- Grouped desktop agent parsing, runtime and drawing, provider limits, companion sync and display, standalone watch apps, tooling, and documentation into focused commits. See [audit findings](AUDIT.md) for the behavior changes.
- The Claude status-line tests cover malformed transcript entries and delayed callbacks after an unchanged newer reading. The parallel quota test exercises a fractional observation timestamp and checks whole-second deadlines in the feed.
- Keep pairing credentials, device endpoints, and device state out of Git. The watch helper's `.watch-mdns` file is ignored.

## Review and deployment

- Reviewed the 14 commits from `3641b70` to `009778a` and the phone conversation taps. No bugs found, so no code changed in the review.
- Built and tested each code commit on its own: clippy and Rust for the desktop commits, Python for the two that touch scripts, Gradle JVM tests for the Android ones. All passed. Removing the inert `compact5` settings left the sample render pixel-identical.
- The full suite on the final tree passed: 133 Rust, 50 Python and 78 JVM tests, plus clippy and Android lint.
- Restarted the desktop service at 21:06 and reinstalled the watch companion at 21:07. The running binary and both installed APKs match the local builds by hash.
- Files changed with the phone taps: `UsagePanel.java`, its layout test, the two agent row layouts and the app manifest, plus the docs.

## Next steps

1. Tap a Claude row on the watch tile (then **Open on phone**), in the phone app and in the widget. The watch logs `agent.open_phone` with `.ok` or `.fail` in `files/events.log`. The phone doesn't log row taps.
2. Confirm the Health fixes after a day of wear. [Open items](STATUS.md#open-most-useful-first)
3. Get the user's pick for the ring-style usage card.
