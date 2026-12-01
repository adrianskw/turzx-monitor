package dev.turzx.usage;

import androidx.annotation.NonNull;

import com.google.android.gms.wearable.MessageEvent;
import com.google.android.gms.wearable.WearableListenerService;

public final class WatchRequests extends WearableListenerService {
    /** Repeated taps within this window share one desktop fetch. */
    private static final long TAP_COOLDOWN_MILLIS = 10_000;

    @Override
    public void onMessageReceived(@NonNull MessageEvent event) {
        if (WatchLink.REFRESH_PATH.equals(event.getPath()) && WatchSync.isEnabled(this)) {
            byte[] data = event.getData();
            byte mode = data != null && data.length > 0 ? data[0] : 0;
            boolean tap = mode == WatchLink.REFRESH_TAP;
            boolean view = mode == WatchLink.REFRESH_VIEW;
            boolean userRequested = tap || view;
            // A tap inside the cooldown shares one desktop fetch; opening an old tile uses the
            // ~2-min on-look freshness window; background requests just reply if already fresh.
            boolean fetch = tap && !DesktopData.attemptedWithin(TAP_COOLDOWN_MILLIS);
            EventLog.log(this, "phone", "watch.request", "tap", tap, "view", view,
                    "forced_fetch", fetch, "due_in_ms", DesktopData.timeUntilRefresh(this));
            if (!WidgetRefresh.refreshNow(this, fetch, userRequested)) {
                DesktopData.publishWatch(this, false, userRequested);
            }
        }
    }
}
