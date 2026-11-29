package dev.turzx.usage;

import android.content.Context;
import android.content.SharedPreferences;
import android.os.SystemClock;
import android.util.Base64;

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

import javax.net.ssl.HttpsURLConnection;
import javax.net.ssl.SSLContext;
import javax.net.ssl.SSLSocketFactory;
import javax.net.ssl.TrustManagerFactory;

final class DesktopData {
    private static final String PAIRING = "pairing";
    private static final String SNAPSHOT = "snapshot";
    private static final String UPDATED_AT = "updated_at";
    private static final String FAILED = "failed";
    private static final int MAX_SNAPSHOT_BYTES = 32 * 1024;
    private static final Object STORE_LOCK = new Object();
    private static long pairingGeneration;
    private static long lastAttempt = -1;

    record Reading(UsageSnapshot snapshot, boolean paired, boolean stale, long updatedAt) {}

    private record Connection(URL endpoint, String token, SSLSocketFactory socketFactory) {}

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

    static void pair(Context context, String pairing)
            throws GeneralSecurityException, IOException {
        parse(pairing);
        synchronized (STORE_LOCK) {
            SharedPreferences store = store(context);
            if (!pairing.equals(store.getString(PAIRING, null))) {
                pairingGeneration++;
                lastAttempt = -1;
                store.edit().clear().putString(PAIRING, pairing).apply();
            }
        }
        publishWatch(context, false);
    }

    static void forget(Context context) {
        synchronized (STORE_LOCK) {
            pairingGeneration++;
            lastAttempt = -1;
            store(context).edit().clear().apply();
        }
        publishWatch(context, false);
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
            return Math.max(0, WidgetRefresh.interval(context) - Math.min(age, sinceAttempt));
        }
    }

    /** Whether this process tried the desktop within the last {@code millis}. */
    static boolean attemptedWithin(long millis) {
        synchronized (STORE_LOCK) {
            return lastAttempt >= 0 && SystemClock.elapsedRealtime() - lastAttempt < millis;
        }
    }

    /**
     * Called by the shared network executor. Automatic callers use the same freshness window.
     * {@code source} names the caller in the event log ("live", "job.periodic", "app", ...).
     */
    static void refresh(Context context, boolean manual, String source) {
        SharedPreferences store = store(context);
        String pairing;
        long generation;
        synchronized (STORE_LOCK) {
            pairing = store.getString(PAIRING, null);
            if (pairing == null) {
                return;
            }
            long wait = manual ? 0 : timeUntilRefresh(context);
            if (wait > 0) {
                EventLog.log(context, "phone", "fetch.skip", "source", source, "due_in_ms", wait);
                return;
            }
            lastAttempt = SystemClock.elapsedRealtime();
            generation = pairingGeneration;
        }

        String body;
        long started = SystemClock.elapsedRealtime();
        try {
            body = fetch(parse(pairing));
            UsageSnapshot snapshot = UsageSnapshot.parse(body);
            EventLog.log(context, "phone", "fetch.ok", "source", source, "manual", manual,
                    "ms", SystemClock.elapsedRealtime() - started, "bytes", body.length(),
                    "waiting", snapshot.agentCounts.waiting(), "working", snapshot.agentCounts.working(),
                    "agents_lag_ms", snapshot.agentObservedAt > 0
                            ? System.currentTimeMillis() - snapshot.agentObservedAt * 1000 : -1);
        } catch (GeneralSecurityException | IOException | IllegalArgumentException | JSONException error) {
            EventLog.log(context, "phone", "fetch.fail", "source", source, "manual", manual,
                    "ms", SystemClock.elapsedRealtime() - started,
                    "error", error.getClass().getSimpleName() + ": " + error.getMessage());
            synchronized (STORE_LOCK) {
                if (generation == pairingGeneration && !store.getBoolean(FAILED, false)) {
                    store.edit().putBoolean(FAILED, true).apply();
                    publishWatch(context, false);
                }
            }
            return;
        }
        synchronized (STORE_LOCK) {
            if (generation != pairingGeneration) {
                return;
            }
            store.edit()
                    .putString(SNAPSHOT, body)
                    .putLong(UPDATED_AT, System.currentTimeMillis())
                    .remove(FAILED)
                    .apply();
            publishWatch(context, false);
        }
    }

    static long maxAge(Context context) {
        return RefreshCadence.staleAfter(WidgetRefresh.interval(context));
    }

    static void publishWatch(Context context, boolean force) {
        synchronized (STORE_LOCK) {
            boolean enabled = WatchSync.isEnabled(context);
            if (!enabled && !force) {
                return;
            }
            SharedPreferences store = store(context);
            boolean paired = store.contains(PAIRING);
            String state = !enabled ? WatchLink.PAUSED : paired ? WatchLink.CONNECTED : WatchLink.UNPAIRED;
            EventLog.log(context, "phone", "watch.publish", "state", state,
                    "age_ms", EventLog.age(store.getLong(UPDATED_AT, 0)), "failed", store.getBoolean(FAILED, false));
            WatchSync.publish(context, state, enabled && paired ? store.getString(SNAPSHOT, null) : null,
                    store.getLong(UPDATED_AT, 0), store.getBoolean(FAILED, false));
        }
    }

    private static SharedPreferences store(Context context) {
        return context.getSharedPreferences("desktop", Context.MODE_PRIVATE);
    }

    private static Connection parse(String pairing) throws GeneralSecurityException, IOException {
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
        URL endpoint = new URL("https", uri.getHost(), uri.getPort(), "/v1/snapshot");
        SSLSocketFactory factory = parts.length == 2 ? trustPairingCertificate(parts[1]) : null;
        return new Connection(endpoint, parts[0], factory);
    }

    private static SSLSocketFactory trustPairingCertificate(String certificate)
            throws GeneralSecurityException, IOException {
        byte[] bytes = Base64.decode(certificate, Base64.URL_SAFE);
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

    private static String fetch(Connection desktop) throws IOException {
        HttpsURLConnection conn = (HttpsURLConnection) desktop.endpoint().openConnection(Proxy.NO_PROXY);
        try {
            if (desktop.socketFactory() != null) {
                conn.setSSLSocketFactory(desktop.socketFactory());
            }
            conn.setConnectTimeout(3500);
            conn.setReadTimeout(3500);
            conn.setInstanceFollowRedirects(false);
            conn.setRequestProperty("Authorization", "Bearer " + desktop.token());
            if (conn.getResponseCode() != 200) {
                throw new IOException("Desktop response failed");
            }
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
        } finally {
            conn.disconnect();
        }
    }

    private DesktopData() {}
}
