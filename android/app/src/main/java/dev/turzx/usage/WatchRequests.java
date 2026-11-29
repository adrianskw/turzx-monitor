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
            boolean tap = data != null && data.length > 0 && data[0] == WatchLink.REFRESH_TAP;
            // A tap inside the polling interval would otherwise republish the same reading, which
            // the Data Layer drops as unchanged, so the watch would see nothing happen.
            boolean fetch = tap && !DesktopData.attemptedWithin(TAP_COOLDOWN_MILLIS);
            EventLog.log(this, "phone", "watch.request", "tap", tap, "forced_fetch", fetch,
                    "due_in_ms", DesktopData.timeUntilRefresh(this));
            DesktopData.publishWatch(this, false);
            WidgetRefresh.refreshNow(this, fetch);
        }
    }
}
