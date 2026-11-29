package dev.turzx.usage;

import android.content.Context;

import com.google.android.gms.wearable.PutDataMapRequest;
import com.google.android.gms.wearable.Wearable;

final class WatchSync {
    static boolean isEnabled(Context context) {
        return context.getSharedPreferences("watch", Context.MODE_PRIVATE).getBoolean("enabled", true);
    }

    static void setEnabled(Context context, boolean enabled) {
        context.getSharedPreferences("watch", Context.MODE_PRIVATE).edit().putBoolean("enabled", enabled).apply();
        DesktopData.publishWatch(context, true);
        WidgetRefresh.syncSchedule(context);
        if (enabled) {
            WidgetRefresh.refreshNow(context, false);
        }
    }

    static void publish(Context context, String state, String body, long fetchedAt, boolean failed) {
        PutDataMapRequest request = PutDataMapRequest.create(WatchLink.SNAPSHOT_PATH);
        request.getDataMap().putString(WatchLink.STATE, state);
        request.getDataMap().putBoolean(WatchLink.FAILED, failed);
        if (body != null) {
            request.getDataMap().putString(WatchLink.BODY, body);
            request.getDataMap().putLong(WatchLink.FETCHED_AT, fetchedAt);
        }
        request.getDataMap().putLong(WatchLink.MAX_AGE, DesktopData.maxAge(context));
        Wearable.getDataClient(context).putDataItem(request.asPutDataRequest().setUrgent());
    }

    private WatchSync() {}
}
