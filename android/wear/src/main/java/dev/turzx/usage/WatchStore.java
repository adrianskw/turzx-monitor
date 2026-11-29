package dev.turzx.usage;

import android.content.Context;
import android.content.SharedPreferences;
import android.net.Uri;
import android.util.Log;

import com.google.android.gms.wearable.DataMap;
import com.google.android.gms.wearable.DataMapItem;
import com.google.android.gms.wearable.PutDataRequest;
import com.google.android.gms.wearable.Wearable;

import org.json.JSONException;

final class WatchStore {
    static final String PREFS = "watch_snapshot";
    private static final String TAG = "TurzxWatch";

    record Reading(UsageSnapshot snapshot, String state, boolean stale, long fetchedAt) {}

    static Reading read(Context context) {
        SharedPreferences store = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE);
        String state = store.getString(WatchLink.STATE, "");
        // The phone's clock may run slightly ahead; a reading up to a minute "from the future" is fresh.
        long now = System.currentTimeMillis();
        long fetchedAt = store.getLong(WatchLink.FETCHED_AT, 0);
        long age = now - fetchedAt;
        if (age < 0 && age > -RefreshCadence.MINUTE_MILLIS) {
            fetchedAt = now;
            age = 0;
        }
        boolean stale = store.getBoolean(WatchLink.FAILED, false) || age < 0
                || age >= store.getLong(WatchLink.MAX_AGE, RefreshCadence.DEFAULT_STALE_MILLIS);
        String body = store.getString(WatchLink.BODY, null);
        if (body != null && WatchLink.CONNECTED.equals(state)) {
            try {
                return new Reading(UsageSnapshot.parse(body), state, stale, fetchedAt);
            } catch (JSONException ignored) {
                // A phone with an unsupported snapshot can send a later, compatible reading.
            }
        }
        return new Reading(null, state, store.getBoolean(WatchLink.FAILED, false), 0);
    }

    static void put(Context context, DataMap data) {
        String state = data.getString(WatchLink.STATE, "");
        String body = data.getString(WatchLink.BODY);
        context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit()
                .putString(WatchLink.STATE, state)
                .putString(WatchLink.BODY, body != null && body.length() <= 32 * 1024 ? body : null)
                .putLong(WatchLink.FETCHED_AT, data.getLong(WatchLink.FETCHED_AT))
                .putLong(WatchLink.MAX_AGE, data.getLong(WatchLink.MAX_AGE, RefreshCadence.DEFAULT_STALE_MILLIS))
                .putBoolean(WatchLink.FAILED, data.getBoolean(WatchLink.FAILED))
                .apply();
    }

    static void clear(Context context) {
        context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit().clear().apply();
    }

    /**
     * Asks the phone for a reading. A tap ({@code tap}) makes the phone fetch from the desktop even
     * inside its polling interval; a background request only gets the phone's latest reading.
     */
    static void requestRefresh(Context context, boolean tap) {
        Context app = context.getApplicationContext();
        byte[] payload = tap ? new byte[] {WatchLink.REFRESH_TAP} : new byte[0];
        Wearable.getNodeClient(app).getConnectedNodes().addOnSuccessListener(nodes -> {
            EventLog.log(app, "watch", "refresh.request", "tap", tap, "phones", nodes.size());
            for (var node : nodes) {
                Wearable.getMessageClient(app).sendMessage(node.getId(), WatchLink.REFRESH_PATH, payload)
                        .addOnFailureListener(error -> Log.w(TAG, "refresh request failed", error));
            }
        }).addOnFailureListener(error -> {
            Log.w(TAG, "no connected phone", error);
            EventLog.log(app, "watch", "refresh.request.fail", "tap", tap, "error", error.getClass().getSimpleName());
        });
    }

    /**
     * Fills an empty store from the snapshot the Data Layer already replicated (after an install
     * or a cleared cache, no change event arrives until the phone's reading changes), then redraws.
     */
    static void hydrate(Context context) {
        Context app = context.getApplicationContext();
        if (app.getSharedPreferences(PREFS, Context.MODE_PRIVATE).contains(WatchLink.STATE)) {
            return;
        }
        Uri uri = new Uri.Builder().scheme(PutDataRequest.WEAR_URI_SCHEME).path(WatchLink.SNAPSHOT_PATH).build();
        Wearable.getDataClient(app).getDataItems(uri).addOnSuccessListener(items -> {
            boolean found = false;
            for (var item : items) {
                put(app, DataMapItem.fromDataItem(item).getDataMap());
                found = true;
            }
            items.release();
            if (found) {
                WatchSnapshotListener.redraw(app);
            }
        }).addOnFailureListener(error -> Log.w(TAG, "reading the replicated snapshot failed", error));
    }

    private WatchStore() {}
}
