package dev.turzx.usage;

import android.content.Context;
import android.content.SharedPreferences;
import android.net.Uri;
import android.os.SystemClock;
import android.util.Log;

import com.google.android.gms.wearable.DataMap;
import com.google.android.gms.wearable.DataMapItem;
import com.google.android.gms.wearable.PutDataRequest;
import com.google.android.gms.wearable.Wearable;

import org.json.JSONException;

import java.util.Objects;

final class WatchStore {
    static final String PREFS = "watch_snapshot";
    private static final String TAG = "TurzxWatch";
    private static final long VIEW_COOLDOWN_MILLIS = 10_000;
    private static long lastViewRequest = -1;

    record Reading(UsageSnapshot snapshot, String state, boolean stale, boolean waitingStale,
                   long fetchedAt, long maxAge, long waitingMaxAge) {}

    record Change(boolean usage, boolean agents, boolean status) {}

    private static final Object STORE_LOCK = new Object();

    static Reading read(Context context) {
        synchronized (STORE_LOCK) {
            SharedPreferences store = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE);
            return evaluateReading(
                    store.getString(WatchLink.STATE, ""),
                    store.getString(WatchLink.BODY, null),
                    store.getLong(WatchLink.FETCHED_AT, 0),
                    store.getLong(WatchLink.MAX_AGE, RefreshCadence.DEFAULT_STALE_MILLIS),
                    store.getLong(WatchLink.WAITING_MAX_AGE, RefreshCadence.WAITING_EXPIRE_MILLIS),
                    store.getBoolean(WatchLink.FAILED, false),
                    System.currentTimeMillis());
        }
    }

    static Reading evaluateReading(String state, String body, long fetchedAt, long maxAge,
                                   long waitingMaxAge, boolean failed, long now) {
        // The phone's clock may run slightly ahead; a reading up to a minute "from the future" is fresh,
        // while keeping the raw fetchedAt timestamp intact.
        long age = now - fetchedAt;
        long effectiveAge = (age < 0 && age > -RefreshCadence.MINUTE_MILLIS) ? 0 : age;
        boolean stale = failed || effectiveAge < 0 || effectiveAge >= maxAge;
        boolean waitingStale = failed || effectiveAge < 0 || effectiveAge >= waitingMaxAge;
        if (body != null && WatchLink.CONNECTED.equals(state)) {
            try {
                return new Reading(UsageSnapshot.parse(body), state, stale, waitingStale,
                        fetchedAt, maxAge, waitingMaxAge);
            } catch (JSONException ignored) {
                // A phone with an unsupported snapshot can send a later, compatible reading.
            }
        }
        return new Reading(null, state, failed, failed, 0, maxAge, waitingMaxAge);
    }

    static Change put(Context context, DataMap data) {
        synchronized (STORE_LOCK) {
            return putLocked(context, data);
        }
    }

    private static Change putLocked(Context context, DataMap data) {
        Reading prev = read(context);
        String state = data.getString(WatchLink.STATE, "");
        String rawBody = data.getString(WatchLink.BODY);
        String body = rawBody != null && rawBody.length() <= 32 * 1024 ? rawBody : null;
        long fetchedAt = data.getLong(WatchLink.FETCHED_AT);
        long maxAge = data.getLong(WatchLink.MAX_AGE, RefreshCadence.DEFAULT_STALE_MILLIS);
        long waitingMaxAge = data.getLong(WatchLink.WAITING_MAX_AGE, RefreshCadence.WAITING_EXPIRE_MILLIS);
        long rev = data.getLong(WatchLink.REVISION, -1L);
        boolean userAck = data.getLong(WatchLink.ACK, 0L) != 0L;
        boolean failed = data.getBoolean(WatchLink.FAILED);
        context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit()
                .putString(WatchLink.STATE, state)
                .putString(WatchLink.BODY, body)
                .putLong(WatchLink.FETCHED_AT, fetchedAt)
                .putLong(WatchLink.MAX_AGE, maxAge)
                .putLong(WatchLink.WAITING_MAX_AGE, waitingMaxAge)
                .putLong(WatchLink.REVISION, rev)
                .putBoolean(WatchLink.FAILED, failed)
                .apply();
        return changesBetween(prev, read(context), userAck, System.currentTimeMillis() / 1000);
    }

    static Change changesBetween(Reading prev, Reading next, boolean userAck, long nowSec) {
        boolean statusChanged = userAck
                || !next.state().equals(prev.state())
                || prev.stale() != next.stale()
                || prev.maxAge() != next.maxAge()
                || prev.waitingMaxAge() != next.waitingMaxAge()
                || (prev.snapshot() == null) != (next.snapshot() == null);
        boolean usageChanged = statusChanged
                || (next.snapshot() != null && next.snapshot().usageChangedFrom(prev.snapshot(), nowSec));
        boolean waitingRenewed = next.snapshot() != null
                && next.snapshot().hasWaiting()
                && next.fetchedAt() != prev.fetchedAt();
        boolean agentsChanged = statusChanged
                || prev.waitingStale() != next.waitingStale()
                || waitingRenewed
                || (prev.snapshot() != null && next.snapshot() != null
                && !prev.snapshot().waitingSignature().equals(next.snapshot().waitingSignature()))
                || (next.snapshot() != null && prev.snapshot() != null
                && !Objects.equals(prev.snapshot().watchAgentsSignature(), next.snapshot().watchAgentsSignature()));
        return new Change(usageChanged, agentsChanged, statusChanged);
    }

    static void clear(Context context) {
        synchronized (STORE_LOCK) {
            context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit().clear().apply();
        }
    }

    /** Coalesced tile-enter refresh across UsageTile and AgentsTile. */
    static void requestViewRefresh(Context context) {
        long elapsed = SystemClock.elapsedRealtime();
        synchronized (WatchStore.class) {
            if (lastViewRequest >= 0 && elapsed - lastViewRequest < VIEW_COOLDOWN_MILLIS) {
                return;
            }
            lastViewRequest = elapsed;
        }
        requestRefresh(context, WatchLink.REFRESH_VIEW, null);
    }

    /**
     * Asks the phone for a reading. {@code tap} makes the phone fetch from the desktop even inside
     * its freshness window; a background request only gets the phone's latest reading.
     */
    static void requestRefresh(Context context, boolean tap) {
        requestRefresh(context, tap ? WatchLink.REFRESH_TAP : (byte) 0, null);
    }

    static void requestRefresh(Context context, boolean tap, Runnable onComplete) {
        requestRefresh(context, tap ? WatchLink.REFRESH_TAP : (byte) 0, onComplete);
    }

    private static void requestRefresh(Context context, byte mode, Runnable onComplete) {
        Context app = context.getApplicationContext();
        byte[] payload = mode != 0 ? new byte[] {mode} : new byte[0];
        boolean tap = mode == WatchLink.REFRESH_TAP;
        boolean view = mode == WatchLink.REFRESH_VIEW;
        Wearable.getNodeClient(app).getConnectedNodes().addOnSuccessListener(nodes -> {
            EventLog.log(app, "watch", "refresh.request", "tap", tap, "view", view, "phones", nodes.size());
            if (nodes.isEmpty()) {
                if (onComplete != null) {
                    onComplete.run();
                }
                return;
            }
            java.util.concurrent.atomic.AtomicInteger remaining = new java.util.concurrent.atomic.AtomicInteger(nodes.size());
            for (var node : nodes) {
                Wearable.getMessageClient(app).sendMessage(node.getId(), WatchLink.REFRESH_PATH, payload)
                        .addOnFailureListener(error -> {
                            Log.w(TAG, "refresh request failed", error);
                            EventLog.log(app, "watch", "refresh.request.fail", "tap", tap, "view", view,
                                    "error", error.getClass().getSimpleName());
                        })
                        .addOnCompleteListener(task -> {
                            if (remaining.decrementAndGet() == 0 && onComplete != null) {
                                onComplete.run();
                            }
                        });
            }
        }).addOnFailureListener(error -> {
            Log.w(TAG, "no connected phone", error);
            EventLog.log(app, "watch", "refresh.request.fail", "tap", tap, "view", view,
                    "error", error.getClass().getSimpleName());
            if (onComplete != null) {
                onComplete.run();
            }
        }).addOnCanceledListener(() -> {
            if (onComplete != null) {
                onComplete.run();
            }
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
            try {
                synchronized (STORE_LOCK) {
                    if (app.getSharedPreferences(PREFS, Context.MODE_PRIVATE).contains(WatchLink.STATE)) {
                        return;
                    }
                    for (var item : items) {
                        putLocked(app, DataMapItem.fromDataItem(item).getDataMap());
                        found = true;
                    }
                }
            } finally {
                items.release();
            }
            if (found) {
                WatchSnapshotListener.redraw(app);
            }
        }).addOnFailureListener(error -> Log.w(TAG, "reading the replicated snapshot failed", error));
    }

    private WatchStore() {}
}
