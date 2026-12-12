# Agent handoff

Updated 2026-12-11. [Live deployment](STATUS.md) · [Implementation map](MAP.md) · [Test commands](TESTING.md)

## Watch conversation handoff

- The desktop exports a validated Claude bridge ID or Codex rollout UUID as `remote_id`. The watch derives a provider link from the selected row and sends it through Wear OS. Missing IDs use the provider dashboard. Unrecognized provider actions close the card.
- A physical Pixel Watch 5 tap opened the selected Codex conversation on the S26 Ultra. The installed companion APK matched the local artifact before the cleanup build. The phone was on version 0.5.2 with a different APK hash from the current local build.
- After any phone installation, look for `live.start` in the phone event log. Android skipped the package-replaced broadcast once and a reinstall restored live updates. [Phone setup and logs](../android/README.md) · [Remaining device checks](STATUS.md#not-yet-seen-on-the-device)

## Repository cleanup

- Grouped desktop agent parsing, runtime and drawing, provider limits, companion sync and display, standalone watch apps, tooling, and documentation into focused commits. See [audit findings](AUDIT.md) for the behavior changes.
- The Claude status-line tests cover malformed transcript entries and delayed callbacks after an unchanged newer reading. The parallel quota test exercises a fractional observation timestamp and checks whole-second deadlines in the feed.
- Keep pairing credentials, device endpoints, and device state out of Git. The watch helper's `.watch-mdns` file is ignored.
