# Turzx Usage for Android

The app and widget show the desktop's Claude, Codex, and Antigravity quotas,
reset timers, saved reset credits, and agent activity. A Pixel Watch companion
adds the same readings as two tiles. Everything shows sample data until you
connect the phone to a desktop.

The widget defaults to a five-column by four-row footprint, with a four-row
minimum on the S26 Ultra's home-screen grid. Resize it taller for more agent
rows, or open the app for the full list.

The app, widget, and watch Usage tile show at most two digits for quota
percentages. At 100% usage the label reads red `99%`, and the bar is full.

`"5h"` and `"7d"` label the quota columns once at the top. Each provider takes one row:
its logo, with any saved-reset count in a small green disc at the logo's top right and
the next expiry centred beneath, then the 5-hour and weekly quotas side by side, each with
its reset time and bar. The app—and a widget with vertical room left after its agent
rows—uses taller provider rows, and Android 12+ widgets lay out per launcher-reported size.

Agent rows show the tool's logo, the session title or project name, the time
in the current state, and a status dot at the right edge that pulses while the
session is working or possibly waiting. When the context window is known, a
context-fill bar appears; it and the model text take the vendor's colour.
Sessions get a second line with the model and effort while they fit ("Opus 5.5 • high";
Antigravity's orchestrator mode adds a fork after the model: "4 Neon ⑂ • high"). With more
sessions, the widget switches to one-line rows so it can show more of them. The
summary counts working, possibly waiting, and idle sessions.

Tap an agent row in the app or widget to open it on your phone. Codex and
Claude open the selected conversation when a remote link is available.
Antigravity opens its dashboard. A Codex row opens Codex Web when the phone has
no handler for its thread link. Sample rows stay inactive.

## Build

These modules build in the repository's one Gradle build, which lives in
`pixel-watch/` (its toolchain comes from mise: JDK 21, Gradle 9.9, the Android SDK
in `~/Android/Sdk`). The modules are `:android:common`, `:android:app` and
`:android:wear`. From the repository root, run:

```sh
cd pixel-watch
mise exec -- ./gradlew lint test assembleDebug
scripts/watch install android/wear   # build and install the watch app
```

The phone APK is `android/app/build/outputs/apk/debug/app-debug.apk` and
supports Android 8.0 and later. The watch APK is
`android/wear/build/outputs/apk/debug/wear-debug.apk`. Build both on the same
machine: they share the package ID `dev.turzx.usage` and must be signed with
the same key for the watch to receive data from the phone.

## Install over Wi-Fi

Connect the computer and phone to the same Wi-Fi network. On Android 11 or later,
open **Developer options → Wireless debugging → Pair device with pairing code**.
From the repository root, run the following with the address and ports shown
on the phone:

```sh
adb pair PHONE_IP:PAIRING_PORT
adb connect PHONE_IP:DEBUG_PORT
adb -s PHONE_IP:DEBUG_PORT install -r android/app/build/outputs/apk/debug/app-debug.apk
```

Enter the six-digit pairing code when prompted. Use the port on the main
**Wireless debugging** screen for `adb connect` and `adb install`.

Open **Turzx Usage** and press **Add 5 × 4 widget**, or add **Turzx Usage** from
the launcher’s **Widgets** menu. Both paths request the same default size.
Tap the widget background to open the app, or tap an agent row to open that agent.

## Connect to the running desktop

The phone reaches the desktop over [Tailscale](https://tailscale.com), so the
widget keeps updating away from home. Install Tailscale on the desktop and
phone, and sign in to the same account. On the phone, turn on **Always-on VPN**
for Tailscale so background refreshes keep working. Then run this from the
repository root. The script needs OpenSSL.

```sh
cargo build --release
python scripts/phone_pair.py "$(tailscale ip -4)"
systemctl --user restart turzx
```

Without Tailscale, pass the desktop's Wi-Fi address from `ip -br -4 address`
instead; the phone then only updates on the same Wi-Fi. If the address isn't up
yet when Turzx starts, Turzx keeps retrying it every 10 seconds.

If you run Turzx manually, restart that process instead. The feed includes all
three providers and agent activity, whichever display layout is active. The
script prints a pairing code. Paste the full line into **Connect desktop** in
the app. The key authorizes read-only access and should be kept private.

The desktop listens on the selected interface on TCP port 8640 by default.
If you run a firewall, allow this port on the Tailscale interface (for ufw:
`sudo ufw allow in on tailscale0 to any port 8640 proto tcp`). The phone
verifies the desktop's HTTPS certificate using the pairing code. The desktop
sends quota and agent summaries, including session labels. Provider credentials,
full filesystem paths, and transcripts stay on the desktop.

The desktop checks all three providers' quotas about once a minute by default.
Saved reset inventory is checked separately every five minutes. The app and widget share a phone cache, and the watch receives updates from it.
In polling mode the default interval is one minute. Drag the
**Update every** slider in the phone app to choose 1, 2, 5, 10, 15 or 30
minutes, or an hour, for all three. Tap the refresh icon to request an
immediate update. Cached readings stay
visible when the desktop is unavailable. The desktop keeps collecting usage
and agent data while the USB monitor is blanked or unplugged.

With a pinned widget or watch sync enabled, Android uses a foreground service
for polling intervals under 15 minutes. An exact alarm schedules each poll when
available. A background job provides a fallback if Android declines a service
start. Opening the app can resume the faster cadence.

**Desktop push** is on by default. The phone holds one desktop request for up to
15 minutes and the desktop releases it when agent state changes warrant an update,
instead of the phone polling every minute. The saved interval remains the polling
fallback: turn the switch off to poll, and older desktop builds poll automatically.
Watch refresh requests still work on demand. Doze delivery and the battery saving
still need a day's measurement on the devices. [Push plan](../docs/PLAN-push.md)

While polling, a desktop that can't be reached slows the polls down: after two
failures in a row the phone waits 2, then 5, then 15 minutes. A network change,
the screen turning on, or a look at the watch still tries at once, and the first
success restores the chosen interval. The phone builds its TLS setup for the
paired desktop once and reuses it, so later requests resume the TLS session.

The service uses one silent status notification when notifications are allowed.
On Android 13 and later, it can also run with notifications off and appears
under **Active apps**. The notification's shortcut switches to polling every 15 minutes.

### Event log

The desktop feed, the phone app, and the watch app each keep a small rotating
log of timing events, so update delays can be traced hop by hop: each feed
request on the desktop (`$XDG_STATE_HOME/turzx/events.log`), each poll, fetch,
watch publish, and widget redraw on the phone, and each reading received, tile
render, complication request, and tap on the watch (`files/events.log` in the
app's private storage). Each file rotates at 1 MB, which is about four days on
the phone and watch. No token or snapshot content is logged. From the repository
root, `scripts/device_log.py` pulls the phone and watch logs over adb (debug
builds), merges all three by time, and summarizes them: gaps between fetches,
fetch time, phone-to-watch delivery, and how old the reading was whenever a tile
or complication was drawn. `--since 1d`, `--grep`, and `--save FILE` narrow or
keep the result.

Local pairing files live in the ignored `.turzx-phone/` directory. Remove that
directory and restart Turzx to turn the feed off. If the desktop's address
changes (Tailscale addresses don't), run pairing again and reconnect the app.

## Pixel Watch setup

The Wear OS companion adds two tiles to the watch carousel.
**Turzx Usage** shows 5-hour and weekly usage, reset countdowns, weekly pace, and
saved reset credits. **Turzx Agents** shows the highest-priority agent topics,
status, and elapsed time, with a "+N more" count when they don't all fit. Tap a
Claude, Codex, or Antigravity row for the detail card and **Open on phone**.

| Agent | Opens on the phone |
|---|---|
| Claude | The active remote session when a bridge ID is available, otherwise the Claude Code tab |
| Codex | The selected conversation in ChatGPT when its host is available through Codex Remote. A reading without a valid thread ID opens Codex Web. [Remote connections](https://learn.chatgpt.com/docs/remote-connections) |
| Antigravity | The browser dashboard. Sign in with the same Google account and select the connected instance. An interactive `agy` session can also print a direct conversation link when you enable its Remote Control. [Antigravity Remote Control](https://antigravity.google/docs/remote-control/) |

Tapping elsewhere on either tile asks the phone to fetch from the desktop right away (repeated taps
within 10 seconds share one fetch). (The full-screen agent list is
disabled for now: after it had been opened, the Agents tile could come back black.)

The watch app also provides two short-text complications for any watch face:
**Turzx waiting agent** shows "Codex waiting" (or "2 waiting") only while an agent
appears to be stopped on a prompt, and **Turzx agents** also shows "N working".
Both are empty when there's nothing to say or the reading is stale, and tapping
either asks for a fresh reading. Waiting complication data carries a bounded validity
window (25 minutes in push mode, renewed on each 15-minute hold) and clears immediately
when a fresh reading shows no waiting agent or goes stale. "Waiting" is the desktop's
heuristic (`possibly_waiting`), not a certainty.

The watch doesn't talk to the desktop. Turzx Usage on the paired phone relays
its cached snapshot through the Wear OS Data Layer, so the watch needs neither
Tailscale nor its own pairing.

Install the watch APK over the watch's own
[wireless debugging](https://developer.android.com/training/wearables/get-started/debug-wifi)
connection, which has separate pairing and connection ports. Use
`adb devices -l` to find its serial. From the repository root, run:

```sh
adb -s WATCH_SERIAL install -r android/wear/build/outputs/apk/debug/wear-debug.apk
```

1. Open **Turzx Usage** on the phone and connect it to your desktop.
2. **Watch sync** is on by default; its switch is under the update slider.
   Sync works with or without the home-screen widget.
3. On the watch, swipe from the watch face into the tiles, touch and hold a
   tile, then add **Turzx Usage** and **Turzx Agents** from the tile picker.
   You can also add them from **Tiles** in the Google Pixel Watch phone app.
