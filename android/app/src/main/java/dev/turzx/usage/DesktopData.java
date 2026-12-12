package dev.turzx.usage;

import android.content.Context;
import android.content.SharedPreferences;
import android.net.Uri;
import android.os.SystemClock;

import com.google.android.gms.tasks.Task;
import com.google.android.gms.wearable.DataItem;

import org.json.JSONException;

import java.io.ByteArrayInputStream;
import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.net.MalformedURLException;
import java.net.Proxy;
import java.net.URI;
import java.net.URL;
import java.nio.charset.StandardCharsets;
import java.security.GeneralSecurityException;
import java.security.KeyStore;
import java.security.cert.Certificate;
import java.security.cert.CertificateFactory;
import java.util.Base64;
import java.util.Objects;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.atomic.AtomicReference;
import java.util.function.BooleanSupplier;
import java.util.function.Supplier;

import javax.net.ssl.HttpsURLConnection;
import javax.net.ssl.SSLContext;
import javax.net.ssl.SSLSocketFactory;
import javax.net.ssl.TrustManagerFactory;

final class DesktopData {
    private static final String PAIRING = "pairing";
    private static final String SNAPSHOT = "snapshot";
    private static final String UPDATED_AT = "updated_at";
    private static final String EPOCH = "epoch";
    private static final String REVISION = "rev";
    private static final String SAMPLE = "sample";
    private static final String FAILED = "failed";
    private static final String PUSH_PREF = "push_mode";
    private static final String WATCH_PUB_STATE = "watch_pub_state";
    private static final String WATCH_PUB_FAILED = "watch_pub_failed";
    private static final String WATCH_PUB_BODY = "watch_pub_body";
    private static final String WATCH_PUB_AT = "watch_pub_at";
    private static final String WATCH_PUB_WAITING_AT = "watch_pub_waiting_at";
    private static final String WATCH_PUB_MAX_AGE = "watch_pub_max_age";
    private static final String WATCH_PUB_WAITING_MAX_AGE = "watch_pub_waiting_max_age";
    private static final int MAX_SNAPSHOT_BYTES = 32 * 1024;
    private static final ExecutorService CALLBACK_EXECUTOR = Executors.newSingleThreadExecutor(task -> {
        Thread thread = new Thread(task, "turzx-watch-callback");
        thread.setDaemon(true);
        return thread;
    });
    private static final Object STORE_LOCK = new Object();
    private static long pairingGeneration;
    private static long lastAttempt = -1;
    private static long lastSuccessMono = -1;
    private static long lastAcceptedRequest = -1;
    private static long publishSequence;
    private static long confirmedPublishSequence;
    private static final WatchEnqueue WATCH_ENQUEUE = new WatchEnqueue();
    private static PendingWatch pendingWatch;
    /** Failed polls in a row; slows polling while the desktop can't be reached. */
    private static int pollFailures;
    /**
     * The TLS setup for the paired desktop's certificate, built once and reused. Reusing it also
     * keeps its session cache, so later connections resume the TLS session instead of repeating
     * the full handshake.
     */
    private static volatile TrustedDesktop trusted;

    private record TrustedDesktop(String certificate, SSLSocketFactory factory) {}

    record PendingWatch(String state, boolean failed, UsageSnapshot snapshot) {}

    record WatchPublishDecision(boolean publish, boolean urgent, String reason) {}

    /** All phone snapshots replace the same Wear data item. A sender can be
     * overtaken after it releases STORE_LOCK and before it calls putDataItem. */
    static final class WatchEnqueue {
        private long lastSequence;

        synchronized <T> T submit(long sequence, Supplier<T> enqueue) {
            if (sequence <= lastSequence) {
                return null;
            }
            lastSequence = sequence;
            return enqueue.get();
        }
    }
    private static volatile boolean pushUnsupported;

    record Reading(UsageSnapshot snapshot, boolean paired, boolean stale, long updatedAt) {}

    enum WaitKind {
        OK,
        SUPERSEDED,
        UNSUPPORTED
    }

    record WaitResult(WaitKind kind, String body) {}

    record Connection(URL endpoint, String token, SSLSocketFactory socketFactory) {}

    static Reading reading(Context context) {
        synchronized (STORE_LOCK) {
            SharedPreferences store = store(context);
            if (!store.contains(PAIRING)) {
                return new Reading(UsageSnapshot.sample(), false, false, 0);
            }
            long updatedAt = store.getLong(UPDATED_AT, 0);
            long age = System.currentTimeMillis() - updatedAt;
            boolean stale = store.getBoolean(FAILED, false)
                    || (updatedAt != 0 && (age < 0 || age >= maxAge(context)));
            String cached = store.getString(SNAPSHOT, null);
            if (cached != null) {
                try {
                    return new Reading(UsageSnapshot.parse(cached), true, stale, updatedAt);
                } catch (JSONException ignored) {
                    // Treat an unreadable cache as an empty first fetch.
                }
            }
            return new Reading(null, true, stale, 0);
        }
    }

    static boolean isPushEnabled(Context context) {
        return !pushUnsupported && isPushPreferred(context);
    }

    static void setPushEnabled(Context context, boolean enabled) {
        if (enabled) {
            pushUnsupported = false;
        }
        context.getSharedPreferences("refresh", Context.MODE_PRIVATE).edit().putBoolean(PUSH_PREF, enabled).apply();
    }

    static boolean markPushUnsupported(long generation) {
        synchronized (STORE_LOCK) {
            if (generation != pairingGeneration) {
                return false;
            }
            pushUnsupported = true;
            return true;
        }
    }

    static boolean isPushPreferred(Context context) {
        // On unless turned off: one held connection replaces a poll every minute. Polling remains
        // the fallback for a desktop without push and for "Slow down" in the notification.
        return context.getSharedPreferences("refresh", Context.MODE_PRIVATE).getBoolean(PUSH_PREF, true);
    }

    static long currentGeneration() {
        synchronized (STORE_LOCK) {
            return pairingGeneration;
        }
    }

    static void pair(Context context, String pairing)
            throws GeneralSecurityException, IOException {
        parse(pairing, "/v1/snapshot");
        synchronized (STORE_LOCK) {
            SharedPreferences store = store(context);
            if (!pairing.equals(store.getString(PAIRING, null))) {
                pairingGeneration++;
                lastAttempt = -1;
                lastSuccessMono = -1;
                lastAcceptedRequest = -1;
                pendingWatch = null;
                pollFailures = 0;
                pushUnsupported = false;
                store.edit().clear().putString(PAIRING, pairing).apply();
            }
        }
        publishWatch(context, false, false);
    }

    static void forget(Context context) {
        synchronized (STORE_LOCK) {
            pairingGeneration++;
            lastAttempt = -1;
            lastSuccessMono = -1;
            lastAcceptedRequest = -1;
            pendingWatch = null;
            pollFailures = 0;
            pushUnsupported = false;
            trusted = null;
            store(context).edit().clear().apply();
        }
        publishWatch(context, false, false);
    }

    static boolean isPaired(Context context) {
        return store(context).contains(PAIRING);
    }

    static long timeUntilRefresh(Context context) {
        synchronized (STORE_LOCK) {
            SharedPreferences store = store(context);
            long updatedAt = store.getLong(UPDATED_AT, 0);
            long age = System.currentTimeMillis() - updatedAt;
            if (updatedAt == 0 || age < 0 || store.getBoolean(FAILED, false)) {
                age = Long.MAX_VALUE;
            }
            long sinceAttempt = lastAttempt < 0 ? Long.MAX_VALUE : SystemClock.elapsedRealtime() - lastAttempt;
            long freshnessWindow = isPushEnabled(context)
                    ? RefreshCadence.ON_LOOK_FRESH_MILLIS
                    : WidgetRefresh.interval(context);
            return Math.max(0, freshnessWindow - Math.min(age, sinceAttempt));
        }
    }

    private static long onLookDelay(Context context) {
        Reading reading = reading(context);
        long age = System.currentTimeMillis() - reading.updatedAt();
        long freshWait = !reading.stale() && reading.updatedAt() > 0 && age >= 0
                ? Math.max(0, RefreshCadence.ON_LOOK_FRESH_MILLIS - age) : 0;
        long sinceAttempt = lastAttempt < 0 ? Long.MAX_VALUE : SystemClock.elapsedRealtime() - lastAttempt;
        long cooldown = sinceAttempt < 5_000 ? 5_000 - sinceAttempt : 0;
        return Math.max(freshWait, cooldown);
    }

    /** The least wait before the next background poll, longer while fetches keep failing. */
    static long retryDelay() {
        synchronized (STORE_LOCK) {
            return RefreshCadence.retryAfter(pollFailures);
        }
    }

    /** Remaining backoff delay relative to the last failed attempt. */
    static long remainingRetryDelay() {
        synchronized (STORE_LOCK) {
            long delay = RefreshCadence.retryAfter(pollFailures);
            if (delay <= 0 || lastAttempt < 0) {
                return delay;
            }
            return Math.max(0, delay - (SystemClock.elapsedRealtime() - lastAttempt));
        }
    }

    /** Whether this process tried the desktop within the last {@code millis}. */
    static boolean attemptedWithin(long millis) {
        synchronized (STORE_LOCK) {
            return lastAttempt >= 0 && SystemClock.elapsedRealtime() - lastAttempt < millis;
        }
    }

    static void refresh(Context context, boolean manual, String source) {
        refresh(context, manual, false, source);
    }

    /**
     * Called by the shared network executor. Automatic callers use the push on-look freshness window
     * (~2 min) or the selected cadence in polling mode.
     */
    static void refresh(Context context, boolean manual, boolean userRequested, String source) {
        SharedPreferences store = store(context);
        String pairing;
        long generation;
        long started = SystemClock.elapsedRealtime();
        synchronized (STORE_LOCK) {
            pairing = store.getString(PAIRING, null);
            if (pairing == null) {
                return;
            }
            boolean periodicInPush = !manual && isPushEnabled(context) && "job.periodic".equals(source);
            boolean immediateWake = store.getBoolean(FAILED, false)
                    && ("live.network".equals(source) || "live.screen_on".equals(source))
                    && (lastAttempt < 0 || started - lastAttempt >= 5_000);
            long wait;
            if (manual || immediateWake) {
                wait = 0;
            } else if (periodicInPush) {
                long updatedAt = store.getLong(UPDATED_AT, 0);
                long age = System.currentTimeMillis() - updatedAt;
                wait = (updatedAt > 0 && age >= 0 && !store.getBoolean(FAILED, false)
                        && age < RefreshCadence.PUSH_PHONE_MAX_AGE_MILLIS)
                        ? RefreshCadence.PUSH_PHONE_MAX_AGE_MILLIS - age : 0;
            } else {
                wait = userRequested && "job.view".equals(source)
                        ? onLookDelay(context)
                        : timeUntilRefresh(context);
            }
            if (wait > 0) {
                EventLog.log(context, "phone", "fetch.skip", "source", source, "due_in_ms", wait);
            } else {
                lastAttempt = started;
            }
            generation = pairingGeneration;
            if (wait > 0) {
                // Publish after leaving STORE_LOCK if a user tap bypassed fetch.
                pairing = null;
            }
        }
        if (pairing == null) {
            if (userRequested) {
                publishWatch(context, false, true);
            }
            return;
        }

        String body;
        UsageSnapshot snapshot;
        long received;
        try {
            body = fetch(parse(pairing, "/v1/snapshot"), 3500);
            received = SystemClock.elapsedRealtime();
            snapshot = UsageSnapshot.parse(body);
            boolean recovered = false;
            synchronized (STORE_LOCK) {
                // Any answer ends the backoff, even one older than the cached reading.
                if (generation == pairingGeneration) {
                    recovered = pollFailures > 0;
                    pollFailures = 0;
                }
            }
            if (recovered && isPushEnabled(context)) {
                LiveWidgetRefresh.reconnect(context);
            }
            EventLog.log(context, "phone", "fetch.ok", "source", source, "manual", manual,
                    "ms", received - started, "bytes", body.length(),
                    "epoch", snapshot.epoch, "rev", snapshot.rev,
                    "waiting", snapshot.agentCounts.waiting(), "working", snapshot.agentCounts.working(),
                    "agents_lag_ms", snapshot.agentObservedAt > 0
                            ? System.currentTimeMillis() - snapshot.agentObservedAt * 1000 : -1);
        } catch (GeneralSecurityException | IOException | IllegalArgumentException | JSONException error) {
            int failures;
            synchronized (STORE_LOCK) {
                if (generation == pairingGeneration) {
                    pollFailures++;
                }
                failures = pollFailures;
            }
            EventLog.log(context, "phone", "fetch.fail", "source", source, "manual", manual,
                    "ms", SystemClock.elapsedRealtime() - started, "failures", failures,
                    "error", error.getClass().getSimpleName() + ": " + error.getMessage());
            recordFailure(context, generation, started, userRequested);
            return;
        }
        applySnapshot(context, generation, started, received, body, snapshot, userRequested);
    }

    static WaitResult waitOnce(Context context, long generation, AtomicReference<HttpsURLConnection> activeConn,
                               BooleanSupplier cancelled)
            throws GeneralSecurityException, IOException {
        String pairing;
        String epoch;
        long rev;
        synchronized (STORE_LOCK) {
            if (generation != pairingGeneration) {
                return new WaitResult(WaitKind.SUPERSEDED, null);
            }
            SharedPreferences store = store(context);
            pairing = store.getString(PAIRING, null);
            if (pairing == null) {
                return new WaitResult(WaitKind.SUPERSEDED, null);
            }
            epoch = store.getString(EPOCH, "");
            rev = store.getLong(REVISION, -1L);
        }
        StringBuilder path = new StringBuilder("/v1/wait?hold=").append(RefreshCadence.WAIT_HOLD_SECONDS);
        if (!epoch.isEmpty()) {
            path.append("&epoch=").append(Uri.encode(epoch));
        }
        if (rev >= 0) {
            path.append("&rev=").append(rev);
        }
        Connection desktop = parse(pairing, path.toString());
        HttpsURLConnection conn = (HttpsURLConnection) desktop.endpoint().openConnection(Proxy.NO_PROXY);
        activeConn.set(conn);
        try {
            if (cancelled.getAsBoolean()) {
                return new WaitResult(WaitKind.SUPERSEDED, null);
            }
            if (desktop.socketFactory() != null) {
                conn.setSSLSocketFactory(desktop.socketFactory());
            }
            conn.setConnectTimeout(5000);
            conn.setReadTimeout((int) RefreshCadence.WAIT_READ_TIMEOUT_MILLIS);
            conn.setInstanceFollowRedirects(false);
            conn.setRequestProperty("Authorization", "Bearer " + desktop.token());
            int code = conn.getResponseCode();
            if (code == 204) {
                return new WaitResult(WaitKind.SUPERSEDED, null);
            }
            if (code == 404) {
                return new WaitResult(WaitKind.UNSUPPORTED, null);
            }
            if (code != 200) {
                throw new IOException("Desktop wait failed: HTTP " + code);
            }
            return new WaitResult(WaitKind.OK, readBody(conn));
        } finally {
            activeConn.compareAndSet(conn, null);
            conn.disconnect();
        }
    }

    static Task<DataItem> applyWaitResponse(Context context, long generation, long startedMono,
                                            long receivedMono, String body) throws JSONException {
        UsageSnapshot snapshot = UsageSnapshot.parse(body);
        synchronized (STORE_LOCK) {
            if (generation == pairingGeneration) {
                pollFailures = 0;
            }
        }
        EventLog.log(context, "phone", "wait.ok", "held_ms", receivedMono - startedMono, "bytes", body.length(),
                "epoch", snapshot.epoch, "rev", snapshot.rev,
                "waiting", snapshot.agentCounts.waiting(), "working", snapshot.agentCounts.working());
        return applySnapshot(context, generation, startedMono, receivedMono, body, snapshot, false);
    }

    static void recordWaitFailure(Context context, long generation, long startedMono, String error) {
        long failedAt = SystemClock.elapsedRealtime();
        EventLog.log(context, "phone", "wait.fail", "ms", failedAt - startedMono,
                "error", error);
        recordFailure(context, generation, failedAt, false);
    }

    private static void recordFailure(Context context, long generation, long failureMono, boolean userRequested) {
        boolean shouldPublish;
        synchronized (STORE_LOCK) {
            if (generation != pairingGeneration || failureMono < lastSuccessMono) {
                return;
            }
            SharedPreferences store = store(context);
            boolean changed = !store.getBoolean(FAILED, false);
            if (changed) {
                store.edit().putBoolean(FAILED, true).apply();
            }
            shouldPublish = changed || userRequested;
        }
        if (shouldPublish) {
            publishWatch(context, false, userRequested);
        }
    }

    private static Task<DataItem> applySnapshot(Context context, long generation, long startedMono,
                                                long responseOrder, String body, UsageSnapshot snapshot,
                                                boolean userRequested) {
        boolean shouldPublish;
        synchronized (STORE_LOCK) {
            if (generation != pairingGeneration) {
                return null;
            }
            SharedPreferences store = store(context);
            if (snapshot.isOlderThan(store.getString(EPOCH, ""), store.getLong(SAMPLE, -1L),
                    store.getLong(REVISION, -1L), startedMono < lastAcceptedRequest,
                    responseOrder < lastSuccessMono)) {
                shouldPublish = userRequested;
                if (!shouldPublish) {
                    return null;
                }
            } else {
                lastAcceptedRequest = Math.max(startedMono, lastAcceptedRequest);
                long now = System.currentTimeMillis();
                lastSuccessMono = Math.max(lastSuccessMono, responseOrder);
                SharedPreferences.Editor editor = store.edit()
                        .putString(SNAPSHOT, body)
                        .putLong(UPDATED_AT, now)
                        .putLong(REVISION, snapshot.rev)
                        .putLong(SAMPLE, snapshot.sample)
                        .remove(FAILED);
                if (!snapshot.epoch.isEmpty()) {
                    editor.putString(EPOCH, snapshot.epoch);
                } else {
                    editor.remove(EPOCH);
                }
                editor.apply();
                shouldPublish = true;
            }
        }
        return shouldPublish ? publishWatch(context, false, userRequested) : null;
    }

    static long maxAge(Context context) {
        return isPushEnabled(context)
                ? RefreshCadence.PUSH_PHONE_MAX_AGE_MILLIS
                : RefreshCadence.staleAfter(WidgetRefresh.interval(context));
    }

    static long watchMaxAge(Context context) {
        return isPushEnabled(context)
                ? RefreshCadence.PUSH_WATCH_MAX_AGE_MILLIS
                : maxAge(context);
    }

    static Task<DataItem> publishWatch(Context context, boolean force) {
        return publishWatch(context, force, false);
    }

    static WatchPublishDecision evaluateWatchPublish(
            String prevState, boolean prevFailed, String prevBody, long prevAt, long prevWaitingAt,
            long prevMaxAge, long prevWaitingMaxAge, PendingWatch pending,
            String state, boolean failed, String body, UsageSnapshot newSnap,
            long fetchedAt, long maxAge, long waitingMaxAge,
            boolean force, boolean userRequested, boolean quietHours, long nowSec) {
        UsageSnapshot prevSnap = parseQuietly(prevBody);
        boolean hasPrev = !prevState.isEmpty();
        boolean stateChanged = !hasPrev || !state.equals(prevState) || failed != prevFailed
                || maxAge != prevMaxAge || waitingMaxAge != prevWaitingMaxAge
                || (body == null) != (prevBody == null);
        boolean hadWaiting = prevSnap != null && prevSnap.hasWaiting();
        boolean hasWaiting = newSnap != null && newSnap.hasWaiting();
        boolean waitingChanged = (hadWaiting || hasWaiting) && !Objects.equals(
                prevSnap == null ? null : prevSnap.waitingSignature(),
                newSnap == null ? null : newSnap.waitingSignature());
        boolean agentsChanged = UsageSnapshot.agentsDiffer(prevSnap, newSnap);
        boolean usageChanged = UsageSnapshot.usageDiffers(prevSnap, newSnap, nowSec);
        boolean livenessNeeded = WatchLink.CONNECTED.equals(state) && body != null
                && RefreshCadence.republishDue(fetchedAt, prevAt, RefreshCadence.WATCH_LIVENESS_MILLIS);
        boolean waitingRenewal = hasWaiting && !failed
                && RefreshCadence.republishDue(fetchedAt, prevWaitingAt, RefreshCadence.WATCH_WAITING_RENEWAL_MILLIS);
        UsageSnapshot queued = pending == null ? null : pending.snapshot();
        boolean queuedHadWaiting = queued != null && queued.hasWaiting();
        boolean queuedWaitingChanged = pending != null && (queuedHadWaiting || hasWaiting)
                && !Objects.equals(queued == null ? null : queued.waitingSignature(),
                        newSnap == null ? null : newSnap.waitingSignature());
        // a push still in flight carries its own snapshot: compare against that one too
        boolean queuedAgentsChanged = pending != null && UsageSnapshot.agentsDiffer(queued, newSnap);
        boolean queuedUsageChanged = pending != null && UsageSnapshot.usageDiffers(queued, newSnap, nowSec);
        boolean queuedStateChanged = pending != null
                && (!state.equals(pending.state()) || failed != pending.failed());
        if (!force && !userRequested && !stateChanged && !waitingChanged && !agentsChanged
                && !usageChanged && !livenessNeeded && !waitingRenewal && !queuedWaitingChanged
                && !queuedAgentsChanged && !queuedUsageChanged && !queuedStateChanged) {
            return new WatchPublishDecision(false, false, "skip");
        }
        boolean urgent = userRequested
                || ((waitingChanged || queuedWaitingChanged || waitingRenewal) && !quietHours)
                || (failed && !prevFailed && (hadWaiting || queuedHadWaiting))
                || (stateChanged && !WatchLink.CONNECTED.equals(state));
        String reason = userRequested ? "user"
                : waitingChanged || queuedWaitingChanged ? "waiting"
                : waitingRenewal ? "waiting.renew"
                : agentsChanged || queuedAgentsChanged ? "agents"
                : usageChanged || queuedUsageChanged ? "usage"
                : stateChanged || queuedStateChanged ? "state"
                : livenessNeeded ? "liveness" : "force";
        return new WatchPublishDecision(true, urgent, reason);
    }

    static Task<DataItem> publishWatch(Context context, boolean force, boolean userRequested) {
        boolean quietHours = WatchSync.isQuietHours(context);
        String state;
        boolean failed;
        String body;
        long fetchedAt;
        String epoch;
        long rev;
        long maxAge;
        long waitingMaxAge;
        long generation;
        long now;
        long sequence;
        boolean hasWaiting;
        boolean waitingRenewal;
        WatchPublishDecision decision;
        synchronized (STORE_LOCK) {
            boolean enabled = WatchSync.isEnabled(context);
            if (!enabled && !force) {
                return null;
            }
            SharedPreferences store = store(context);
            boolean paired = store.contains(PAIRING);
            state = !enabled ? WatchLink.PAUSED : paired ? WatchLink.CONNECTED : WatchLink.UNPAIRED;
            failed = store.getBoolean(FAILED, false);
            body = enabled && paired ? store.getString(SNAPSHOT, null) : null;
            fetchedAt = enabled && paired ? store.getLong(UPDATED_AT, 0) : 0;
            epoch = store.getString(EPOCH, "");
            rev = store.getLong(REVISION, -1L);
            maxAge = watchMaxAge(context);
            waitingMaxAge = RefreshCadence.WAITING_EXPIRE_MILLIS;
            generation = pairingGeneration;
            String prevState = store.getString(WATCH_PUB_STATE, "");
            boolean prevFailed = store.getBoolean(WATCH_PUB_FAILED, false);
            String prevBody = store.getString(WATCH_PUB_BODY, null);
            long prevAt = store.getLong(WATCH_PUB_AT, 0);
            long prevWaitingAt = store.getLong(WATCH_PUB_WAITING_AT, 0);
            long prevMaxAge = store.getLong(WATCH_PUB_MAX_AGE, 0);
            long prevWaitingMaxAge = store.getLong(WATCH_PUB_WAITING_MAX_AGE, 0);

            UsageSnapshot newSnap = parseQuietly(body);
            hasWaiting = newSnap != null && newSnap.hasWaiting();
            now = System.currentTimeMillis();
            long nowSec = now / 1000;
            waitingRenewal = hasWaiting && !failed
                    && RefreshCadence.republishDue(fetchedAt, prevWaitingAt, RefreshCadence.WATCH_WAITING_RENEWAL_MILLIS);
            decision = evaluateWatchPublish(
                    prevState, prevFailed, prevBody, prevAt, prevWaitingAt,
                    prevMaxAge, prevWaitingMaxAge, pendingWatch,
                    state, failed, body, newSnap, fetchedAt, maxAge, waitingMaxAge,
                    force, userRequested, quietHours, nowSec);
            if (!decision.publish()) {
                EventLog.log(context, "phone", "watch.skip", "state", state, "rev", rev,
                        "age_ms", EventLog.age(fetchedAt), "failed", failed);
                return null;
            }
            sequence = ++publishSequence;
            pendingWatch = new PendingWatch(state, failed, newSnap);
        }
        Task<DataItem> task = WATCH_ENQUEUE.submit(sequence, () -> {
            EventLog.log(context, "phone", "watch.publish", "state", state, "urgent", decision.urgent(),
                    "reason", decision.reason(), "rev", rev, "age_ms", EventLog.age(fetchedAt), "failed", failed);
            return WatchSync.publish(context, state, body, fetchedAt, failed, decision.urgent(),
                    maxAge, waitingMaxAge, epoch, rev, userRequested ? now : 0L);
        });
        if (task == null) {
            return null;
        }
        Context app = context.getApplicationContext();
        task.addOnCompleteListener(CALLBACK_EXECUTOR, result -> {
            synchronized (STORE_LOCK) {
                if (generation != pairingGeneration) {
                    return;
                }
                if (sequence == publishSequence) {
                    pendingWatch = null;
                }
                if (!result.isSuccessful() || sequence <= confirmedPublishSequence) {
                    return;
                }
                confirmedPublishSequence = sequence;
                SharedPreferences.Editor editor = store(app).edit()
                        .putString(WATCH_PUB_STATE, state)
                        .putBoolean(WATCH_PUB_FAILED, failed)
                        .putLong(WATCH_PUB_AT, fetchedAt)
                        .putLong(WATCH_PUB_MAX_AGE, maxAge)
                        .putLong(WATCH_PUB_WAITING_MAX_AGE, waitingMaxAge);
                if (hasWaiting && !failed && (decision.urgent() || waitingRenewal)) {
                    editor.putLong(WATCH_PUB_WAITING_AT, fetchedAt);
                } else if (!hasWaiting || failed) {
                    editor.remove(WATCH_PUB_WAITING_AT);
                }
                if (body != null) {
                    editor.putString(WATCH_PUB_BODY, body);
                } else {
                    editor.remove(WATCH_PUB_BODY);
                }
                editor.apply();
            }
        });
        return task;
    }

    private static UsageSnapshot parseQuietly(String body) {
        if (body == null) {
            return null;
        }
        try {
            return UsageSnapshot.parse(body);
        } catch (JSONException ignored) {
            return null;
        }
    }

    private static SharedPreferences store(Context context) {
        return context.getSharedPreferences("desktop", Context.MODE_PRIVATE);
    }

    static Connection parse(String pairing, String file)
            throws GeneralSecurityException, IOException {
        if (pairing.length() > 8192) {
            throw new IllegalArgumentException("Pairing code too long");
        }
        URI uri = URI.create(pairing);
        String fragment = uri.getRawFragment();
        if (!"https".equals(uri.getScheme()) || uri.getHost() == null || fragment == null
                || uri.getUserInfo() != null || uri.getRawQuery() != null
                || !(uri.getPath().isEmpty() || "/".equals(uri.getPath()))) {
            throw new MalformedURLException("Invalid desktop pairing code");
        }
        String[] parts = fragment.split("\\.", 2);
        if (!parts[0].matches("[a-fA-F0-9]{64}")) {
            throw new IllegalArgumentException("Invalid desktop token");
        }
        URL endpoint = new URL("https", uri.getHost(), uri.getPort(), file);
        SSLSocketFactory factory;
        if (parts.length == 2) {
            factory = socketFactory(parts[1]);
        } else {
            clearTrusted();
            factory = null;
        }
        return new Connection(endpoint, parts[0], factory);
    }

    private static synchronized void clearTrusted() {
        trusted = null;
    }

    private static synchronized SSLSocketFactory socketFactory(String certificate)
            throws GeneralSecurityException, IOException {
        TrustedDesktop cached = trusted;
        if (cached != null && cached.certificate().equals(certificate)) {
            return cached.factory();
        }
        SSLSocketFactory factory = trustPairingCertificate(certificate);
        trusted = new TrustedDesktop(certificate, factory);
        return factory;
    }

    private static SSLSocketFactory trustPairingCertificate(String certificate)
            throws GeneralSecurityException, IOException {
        byte[] bytes = Base64.getUrlDecoder().decode(certificate);
        Certificate anchor = CertificateFactory.getInstance("X.509")
                .generateCertificate(new ByteArrayInputStream(bytes));
        KeyStore trusted = KeyStore.getInstance(KeyStore.getDefaultType());
        trusted.load(null, null);
        trusted.setCertificateEntry("desktop", anchor);
        TrustManagerFactory managers = TrustManagerFactory.getInstance(
                TrustManagerFactory.getDefaultAlgorithm());
        managers.init(trusted);
        SSLContext ssl = SSLContext.getInstance("TLS");
        ssl.init(null, managers.getTrustManagers(), null);
        return ssl.getSocketFactory();
    }

    private static String fetch(Connection desktop, int readTimeoutMillis) throws IOException {
        HttpsURLConnection conn = (HttpsURLConnection) desktop.endpoint().openConnection(Proxy.NO_PROXY);
        try {
            if (desktop.socketFactory() != null) {
                conn.setSSLSocketFactory(desktop.socketFactory());
            }
            conn.setConnectTimeout(3500);
            conn.setReadTimeout(readTimeoutMillis);
            conn.setInstanceFollowRedirects(false);
            conn.setRequestProperty("Authorization", "Bearer " + desktop.token());
            if (conn.getResponseCode() != 200) {
                throw new IOException("Desktop response failed");
            }
            return readBody(conn);
        } finally {
            conn.disconnect();
        }
    }

    private static String readBody(HttpsURLConnection conn) throws IOException {
        try (InputStream stream = conn.getInputStream();
             ByteArrayOutputStream out = new ByteArrayOutputStream()) {
            byte[] buffer = new byte[4096];
            int count;
            while ((count = stream.read(buffer)) != -1) {
                if (out.size() + count > MAX_SNAPSHOT_BYTES) {
                    throw new IOException("Desktop response too large");
                }
                out.write(buffer, 0, count);
            }
            return new String(out.toByteArray(), StandardCharsets.UTF_8);
        }
    }

    private DesktopData() {}
}
