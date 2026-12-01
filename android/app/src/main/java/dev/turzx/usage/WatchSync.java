package dev.turzx.usage;

import android.app.NotificationManager;
import android.content.Context;

import com.google.android.gms.tasks.Task;
import com.google.android.gms.wearable.DataItem;
import com.google.android.gms.wearable.PutDataMapRequest;
import com.google.android.gms.wearable.PutDataRequest;
import com.google.android.gms.wearable.Wearable;

final class WatchSync {
    static boolean isEnabled(Context context) {
        return context.getSharedPreferences("watch", Context.MODE_PRIVATE).getBoolean("enabled", true);
    }

    static void setEnabled(Context context, boolean enabled) {
        context.getSharedPreferences("watch", Context.MODE_PRIVATE).edit().putBoolean("enabled", enabled).apply();
        DesktopData.publishWatch(context, true, true);
        WidgetRefresh.syncSchedule(context);
        if (enabled) {
            WidgetRefresh.refreshNow(context, false, true);
        }
    }

    static boolean isQuietHours(Context context) {
        NotificationManager manager = context.getSystemService(NotificationManager.class);
        if (manager == null) {
            return false;
        }
        int filter = manager.getCurrentInterruptionFilter();
        return filter != NotificationManager.INTERRUPTION_FILTER_ALL
                && filter != NotificationManager.INTERRUPTION_FILTER_UNKNOWN;
    }

    static Task<DataItem> publish(Context context, String state, String body, long fetchedAt,
                                  boolean failed, boolean urgent, long maxAge, long waitingMaxAge,
                                  String epoch, long rev, long ack) {
        PutDataMapRequest request = PutDataMapRequest.create(WatchLink.SNAPSHOT_PATH);
        request.getDataMap().putString(WatchLink.STATE, state);
        request.getDataMap().putBoolean(WatchLink.FAILED, failed);
        if (body != null) {
            request.getDataMap().putString(WatchLink.BODY, body);
            request.getDataMap().putLong(WatchLink.FETCHED_AT, fetchedAt);
        }
        request.getDataMap().putLong(WatchLink.MAX_AGE, maxAge);
        request.getDataMap().putLong(WatchLink.WAITING_MAX_AGE, waitingMaxAge);
        request.getDataMap().putString(WatchLink.EPOCH, epoch == null ? "" : epoch);
        request.getDataMap().putLong(WatchLink.REVISION, rev);
        request.getDataMap().putLong(WatchLink.ACK, ack);
        PutDataRequest put = request.asPutDataRequest();
        if (urgent) {
            put.setUrgent();
        }
        return Wearable.getDataClient(context).putDataItem(put);
    }

    private WatchSync() {}
}
