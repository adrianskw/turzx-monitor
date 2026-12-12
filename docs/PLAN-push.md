# Desktop-driven companion updates

**Desktop push** is on by default and running: the phone has used it since the 2026-12-01
build (0.5.2 since 2026-12-06), and the desktop's event log shows `/v1/wait` holds, bumps and
releases every day since. The saved polling interval is the fallback, and turning the switch
off polls at that interval. Steps 2 and 3 below (Doze, and a day-by-day comparison with
polling) haven't been run yet.

## Goal

Reduce overnight phone and watch activity while keeping waiting-agent changes useful on
Still. The baseline desktop log showed 710 successful one-minute readings in a 12-hour
window, all reporting zero waiting agents. Those counts establish the request cadence.
Assess battery impact with device power data as well as transport logs.

Use the existing Tailscale or local HTTPS connection, certificate pin and bearer token.
The trial adds no cloud messaging service. Routine usage stays quiet in the background.
The desktop continues its existing collector cadence for quota and agent data.

## Behavior during the trial

| Surface | Trigger or limit |
|---|---|
| Phone settings | **Desktop push** is on by default. The slider retains the fallback interval, including 1 and 15 minutes. Turning the switch off restores polling at that interval. The notification shortcut selects 15-minute polling. |
| Background phone refresh | A dedicated thread holds one HTTPS request for up to 15 minutes with a 17-minute read timeout. The persisted job can recover the foreground service or fetch if the phone cache is stale at 25 minutes. A desktop that returns 404 to `/v1/wait` falls back to the saved polling interval. |
| Visible phone app and widget | In push mode, screen-on and app-open can refresh a reading older than 2 minutes. The visible app also checks every 2 minutes. Explicit refresh requests can fetch immediately. |
| Watch tiles | Show cached content immediately. Tile entry requests a reading when the cache is missing, stale or at least 2 minutes old. The phone checks its cache against the 2-minute window before fetching. The two tiles share a 10-second entry cooldown. |
| Watch snapshot age | In push mode, publish a liveness update once a fresh capture is at least 25 minutes newer than the last published one. With a quiet 15-minute wait loop, that normally means every 30 minutes. The watch's push stale threshold is 60 minutes. Non-urgent Wear OS delivery may take up to 30 minutes, and actual freshness under batching is part of the trial. |
| Still's waiting slot | Publish waiting-set changes and refresh a persistent wait on the next fresh snapshot after 14 minutes. That normally renews the slot on each 15-minute hold. Still's waiting data expires after 25 minutes. Waiting updates are urgent outside phone Do Not Disturb. Explicit watch refreshes stay urgent. |

Wear OS can batch non-urgent updates, including in quiet hours. Tile entry uses
`onTileEnterEvent` while this device path is verified. The newer batched interaction
callback lacks a delivery timing guarantee. Test regular entry and a tap independently.
[Wear Data Layer](https://developer.android.com/training/wearables/data/data-items) ·
[Tile callbacks](https://developer.android.com/reference/androidx/wear/tiles/TileService)

## Desktop and transport

- `/v1/snapshot` remains compatible with polling clients. It shares the response format
  with `/v1/wait?epoch=E&rev=N&hold=S`. An epoch identifies a running server. The revision
  identifies agent transitions. A separate capture sequence orders snapshots within one
  epoch, including quota updates at the same agent revision. The phone guards updates
  across pairing changes and rejects late readings.
- Waiting sessions are compared by local identity and released in both directions after
  a one-second debounce. This also covers a replacement with the same displayed title
  and count. The feed includes an opaque waiting-set key and keeps session paths local.
  Waiting detection operates across layouts. Routine agent state changes use a six-second
  debounce and are released when the desktop is dimmed, off, or configured to ignore
  session state. A normal snapshot or hold timeout can still return current routine data.
- The server answers an unknown epoch or a released revision immediately. A new waiter
  supersedes older held connections. Snapshot requests can complete during a hold. The
  desktop enables TCP keepalives and wakes its waiters on shutdown.
- The phone cancels outstanding holds on network changes, pairing changes and service
  shutdown. A short wake lock covers processing after receipt, including the Data Layer
  enqueue and widget redraw. A transient disconnect gets one quick retry before the
  service marks a reading stale and backs off.

[Desktop feed](../src/companion.rs) · [Agent collector](../src/widgets/agents.rs) ·
[Phone wait service](../android/app/src/main/java/dev/turzx/usage/LiveWidgetRefresh.java)

## Watch sync

The phone compares visible usage, agent state and connection status. Observation timestamps
and unrendered fields can change without syncing the watch. Quota reset timestamps have
a tolerance to avoid turning collector jitter into a publish. Watch tiles redraw their
affected data, and Still renews its waiting expiry when a fresh waiting snapshot arrives.
Agent durations use the current time when a view renders live data. Still no longer uses
a watch-side exact alarm for the old waiting linger, and its complication refresh interval
is 15 minutes.

The phone records the last successful Data Layer enqueue for deduplication. A slow enqueue
callback cannot move the recorded baseline backward. The phone also orders calls to enqueue the shared Wear data item, so a delayed sender cannot replace a newer unpair or fresh reading. Device receipt is measured separately.
[Phone cache and publisher](../android/app/src/main/java/dev/turzx/usage/DesktopData.java) ·
[Watch listener](../android/wear/src/main/java/dev/turzx/usage/WatchSnapshotListener.java)

## Device validation and rollout

1. Test matched phone and watch builds over the paired connection. With the trial off,
   verify an existing polling preference survives an upgrade, including a 15-minute setting.
   With the trial on, verify fallback with an older desktop and recovery after desktop restart
   or a denied foreground service start. Confirm the phone and watch work in either update order.
2. Run several complete 15-minute holds on the S26 Ultra in Doze with Turzx and Tailscale
   battery settings recorded. Exercise waiting enter and clear while at the desk, a wait
   lasting over 25 minutes, a lost clear while disconnected, a network handoff, and a
   reconnect during a held request. Verify Still actually removes expired complication data
   and shows its alarm again on the target watch. Confirm both tile entry and explicit refresh
   while the phone is idle. Restore the device's idle and battery test settings after the run.
   [Android Doze testing](https://developer.android.com/training/monitoring-device-state/doze-standby)
3. Compare a day of polling and a day of the trial under similar use. Record wake-up alarms,
   battery use, reconnects, missed waiting transitions, and time from desktop detection to
   watch receipt and complication redraw. The log summary joins the first successful watch
   receipt to the matching desktop epoch and revision. That statistic covers revisions
   actually seen on both devices, so count missed or coalesced transitions separately and
   account for clock skew.
   [Merged device log](../scripts/device_log.py)
4. Review the measurements and switch the default back to polling if push loses on battery or
   on missed waiting transitions. Keep the polling path available. Extending the hold to 25 minutes would require revisiting the waiting expiry and
   liveness timing. Routine quota thresholds remain outside the urgent path.

## Review notes

The checkout audit resolved the two handoff items concerning persistent waiting refresh and
latency matching across restarts. It also addressed overlapping snapshot responses,
cancellation across wait-loop restarts, watch refresh replies when the scheduler rejects a
job, and device-independent unit tests for `DesktopData.parse`, `WatchStore`, `AgentComplication`,
and `EventLog` rotation (`device_log.py` `-1` `fetch_age_ms` filtering). Antigravity title
parsing and CLI process-exit handling were checked separately.
