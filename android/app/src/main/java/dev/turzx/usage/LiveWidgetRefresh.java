package dev.turzx.usage;

import android.annotation.SuppressLint;
import android.app.AlarmManager;
import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.content.pm.ServiceInfo;
import android.net.ConnectivityManager;
import android.net.Network;
import android.os.Build;
import android.os.Handler;
import android.os.IBinder;
import android.os.Looper;
import android.os.PowerManager;
import android.os.SystemClock;

import com.google.android.gms.tasks.Task;
import com.google.android.gms.tasks.Tasks;
import com.google.android.gms.wearable.DataItem;

import org.json.JSONException;

import java.io.IOException;
import java.security.GeneralSecurityException;
import java.util.concurrent.ExecutionException;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.TimeoutException;
import java.util.concurrent.atomic.AtomicReference;

import javax.net.ssl.HttpsURLConnection;

/**
 * Keeps desktop readings fresh in the background: either via a long-lived {@code /v1/wait}
 * connection (desktop push, on by default), or exact-alarm polling.
 */
public final class LiveWidgetRefresh extends Service {
    private static final String CHANNEL = "widget_live_refresh";
    private static final String STOP = "dev.turzx.usage.STOP_LIVE_WIDGET";
    private static final String POLL = "dev.turzx.usage.POLL_DESKTOP";
    private static final String RECONNECT = "dev.turzx.usage.RECONNECT_LIVE_WIDGET";
    private static final int NOTIFICATION_ID = 1;
    /** Covers post-receipt parsing, cache write, widget redraw, and Wear Data Layer send in Doze. */
    private static final long WAKE_MILLIS = 15_000;
    private static final long TRANSIENT_RETRY_MILLIS = 2_000;
    private static final long[] BACKOFF_MILLIS = {30_000, 60_000, 120_000, 300_000, 900_000};
    private static final ExecutorService CANCEL = Executors.newSingleThreadExecutor(task -> {
        Thread thread = new Thread(task, "turzx-cancel");
        thread.setDaemon(true);
        return thread;
    });

    private final Handler handler = new Handler(Looper.getMainLooper());
    private final Object waitLock = new Object();
    private AtomicReference<HttpsURLConnection> waitConnection;
    private final BroadcastReceiver screen = new BroadcastReceiver() {
        @Override
        public void onReceive(Context context, Intent intent) {
            onScreenOn();
        }
    };
    private final ConnectivityManager.NetworkCallback network = new ConnectivityManager.NetworkCallback() {
        @Override
        public void onAvailable(Network available) {
            handler.post(() -> {
                if (!active) {
                    return;
                }
                if (available.equals(currentNetwork)) {
                    return;
                }
                currentNetwork = available;
                if (runningPush) {
                    cancelActiveWait();
                } else {
                    pollSoon("network");
                }
            });
        }

        @Override
        public void onLost(Network lost) {
            handler.post(() -> {
                if (lost.equals(currentNetwork)) {
                    currentNetwork = null;
                }
            });
        }
    };

    private Network currentNetwork;
    private volatile boolean active;
    private volatile boolean runningPush;
    private volatile long waitCancellation;
    private boolean polling;
    private Thread waitThread;
    private PowerManager.WakeLock wake;

    static void sync(Context context) {
        Intent service = new Intent(context, LiveWidgetRefresh.class);
        if (!needed(context)) {
            context.stopService(service);
            return;
        }
        try {
            context.startForegroundService(service);
        } catch (IllegalStateException | SecurityException unavailable) {
            // The retained JobScheduler job covers starts Android disallows in the background.
        }
    }

    static void reconnect(Context context) {
        if (!needed(context)) {
            sync(context);
            return;
        }
        try {
            context.startForegroundService(new Intent(context, LiveWidgetRefresh.class).setAction(RECONNECT));
        } catch (IllegalStateException | SecurityException unavailable) {
            // Covered on next JobScheduler recovery or start.
        }
    }

    private static boolean needed(Context context) {
        return WidgetRefresh.backgroundEnabled(context)
                && (DesktopData.isPushEnabled(context)
                || WidgetRefresh.interval(context) < RefreshCadence.SLOW_MILLIS);
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int startId) {
        if (intent != null && RECONNECT.equals(intent.getAction()) && active) {
            if (runningPush) {
                cancelActiveWait();
            }
            return START_STICKY;
        }
        if (intent != null && POLL.equals(intent.getAction()) && active) {
            if (!runningPush) {
                pollSoon("alarm");
            }
            return START_STICKY;
        }
        if (intent != null && STOP.equals(intent.getAction())) {
            DesktopData.setPushEnabled(this, false);
            WidgetRefresh.setInterval(this, RefreshCadence.SLOW_MILLIS);
            stopSelf();
            return START_NOT_STICKY;
        }
        boolean wantPush = DesktopData.isPushEnabled(this);
        if (!active) {
            try {
                if (Build.VERSION.SDK_INT >= 29) {
                    startForeground(NOTIFICATION_ID, notification(wantPush),
                            ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE);
                } else {
                    startForeground(NOTIFICATION_ID, notification(wantPush));
                }
            } catch (RuntimeException unavailable) {
                stopSelf();
                return START_NOT_STICKY;
            }
            if (!needed(this)) {
                stopSelf();
                return START_NOT_STICKY;
            }
            wake = getSystemService(PowerManager.class)
                    .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "turzx:desktop-poll");
            wake.setReferenceCounted(false);
            active = true;
            runningPush = wantPush;
            IntentFilter wakes = new IntentFilter(Intent.ACTION_SCREEN_ON);
            if (Build.VERSION.SDK_INT >= 33) {
                registerReceiver(screen, wakes, Context.RECEIVER_NOT_EXPORTED);
            } else {
                registerReceiver(screen, wakes);
            }
            ConnectivityManager cm = getSystemService(ConnectivityManager.class);
            currentNetwork = cm.getActiveNetwork();
            cm.registerDefaultNetworkCallback(network);
            EventLog.log(this, "phone", "live.start", "push", wantPush,
                    "interval_ms", WidgetRefresh.interval(this));
            if (wantPush) {
                startWaitLoop();
            } else {
                poll("start");
            }
        } else {
            getSystemService(NotificationManager.class).notify(NOTIFICATION_ID, notification(wantPush));
            if (wantPush != runningPush) {
                if (runningPush) {
                    stopWaitLoop();
                } else {
                    getSystemService(AlarmManager.class).cancel(alarmIntent());
                }
                runningPush = wantPush;
                if (wantPush) {
                    startWaitLoop();
                } else {
                    pollSoon("fallback");
                }
            } else if (!runningPush) {
                pollSoon("restart");
            }
        }
        return START_STICKY;
    }

    private void onScreenOn() {
        if (!active) {
            return;
        }
        if (!runningPush) {
            pollSoon("screen_on");
            return;
        }
        Context context = getApplicationContext();
        WidgetRefresh.NETWORK.execute(() -> {
            DesktopData.refresh(context, false, false, "live.screen_on");
            handler.post(() -> UsageWidget.redraw(context));
        });
    }

    private void startWaitLoop() {
        AtomicReference<HttpsURLConnection> connection = new AtomicReference<>();
        Thread thread = new Thread(() -> waitLoop(connection), "turzx-wait");
        thread.setDaemon(true);
        synchronized (waitLock) {
            waitConnection = connection;
            waitThread = thread;
        }
        thread.start();
    }

    private void stopWaitLoop() {
        synchronized (waitLock) {
            cancelActiveWait();
            waitThread = null;
            waitConnection = null;
        }
    }

    private void cancelActiveWait() {
        HttpsURLConnection conn;
        synchronized (waitLock) {
            waitCancellation++;
            waitLock.notifyAll();
            conn = waitConnection == null ? null : waitConnection.get();
        }
        if (conn != null) {
            CANCEL.execute(conn::disconnect);
        }
    }

    private boolean isCurrentWaitThread() {
        synchronized (waitLock) {
            return active && runningPush && waitThread == Thread.currentThread();
        }
    }

    private void waitLoop(AtomicReference<HttpsURLConnection> connection) {
        Context context = getApplicationContext();
        int consecutiveFailures = 0;
        while (isCurrentWaitThread() && !Thread.currentThread().isInterrupted()) {
            long cancellation = waitCancellation;
            long generation = DesktopData.currentGeneration();
            long started = SystemClock.elapsedRealtime();
            try {
                DesktopData.WaitResult result = DesktopData.waitOnce(context, generation, connection,
                        () -> cancellation != waitCancellation);
                if (!isCurrentWaitThread()) {
                    return;
                }
                if (cancellation != waitCancellation) {
                    consecutiveFailures = 0;
                    continue;
                }
                switch (result.kind()) {
                    case OK -> {
                        handleWaitBody(context, generation, started, SystemClock.elapsedRealtime(), result.body());
                        consecutiveFailures = 0;
                    }
                    case SUPERSEDED -> {
                        consecutiveFailures = 0;
                        sleepWait(1000, cancellation);
                    }
                    case UNSUPPORTED -> {
                        handler.post(() -> {
                            if (!active || !runningPush || waitConnection != connection) {
                                return;
                            }
                            boolean current = cancellation == waitCancellation;
                            stopWaitLoop();
                            if (current && DesktopData.markPushUnsupported(generation)) {
                                EventLog.log(context, "phone", "wait.unsupported");
                            }
                            if (DesktopData.isPushEnabled(context)) {
                                startWaitLoop();
                            } else {
                                runningPush = false;
                                getSystemService(NotificationManager.class)
                                        .notify(NOTIFICATION_ID, notification(false));
                                WidgetRefresh.syncSchedule(context);
                                DesktopData.publishWatch(context, false);
                                pollSoon("fallback");
                            }
                        });
                        return;
                    }
                }
            } catch (IOException | GeneralSecurityException | JSONException | IllegalArgumentException error) {
                if (!isCurrentWaitThread()) {
                    return;
                }
                if (cancellation != waitCancellation) {
                    consecutiveFailures = 0;
                    continue;
                }
                consecutiveFailures++;
                String detail = error.getClass().getSimpleName() + ": " + error.getMessage();
                if (consecutiveFailures == 1) {
                    EventLog.log(context, "phone", "wait.retry", "error", detail);
                    sleepWait(TRANSIENT_RETRY_MILLIS, cancellation);
                } else {
                    DesktopData.recordWaitFailure(context, generation, started, detail);
                    handler.post(() -> UsageWidget.redraw(context));
                    int idx = Math.min(BACKOFF_MILLIS.length - 1, consecutiveFailures - 2);
                    sleepWait(BACKOFF_MILLIS[idx], cancellation);
                }
            }
        }
    }

    private void handleWaitBody(Context context, long generation, long started, long received, String body)
            throws JSONException {
        PowerManager.WakeLock receipt = getSystemService(PowerManager.class)
                .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "turzx:desktop-receipt");
        receipt.setReferenceCounted(false);
        receipt.acquire(WAKE_MILLIS);
        try {
            Task<DataItem> publishTask = DesktopData.applyWaitResponse(context, generation, started, received, body);
            if (publishTask != null) {
                try {
                    Tasks.await(publishTask, 8, TimeUnit.SECONDS);
                } catch (ExecutionException | InterruptedException | TimeoutException error) {
                    if (error instanceof InterruptedException) {
                        Thread.currentThread().interrupt();
                    }
                }
            }
            UsageWidget.redraw(context);
        } finally {
            if (receipt.isHeld()) {
                receipt.release();
            }
        }
    }

    private void sleepWait(long millis, long cancellation) {
        long deadline = SystemClock.elapsedRealtime() + millis;
        synchronized (waitLock) {
            while (isCurrentWaitThread() && cancellation == waitCancellation) {
                long remaining = deadline - SystemClock.elapsedRealtime();
                if (remaining <= 0) {
                    return;
                }
                try {
                    waitLock.wait(remaining);
                } catch (InterruptedException ignored) {
                    Thread.currentThread().interrupt();
                    return;
                }
            }
        }
    }

    private void pollSoon(String reason) {
        if (active && !runningPush && !polling) {
            poll(reason);
        }
    }

    private void poll(String reason) {
        if (!needed(this)) {
            stopSelf();
            return;
        }
        polling = true;
        if (wake != null) {
            wake.acquire(WAKE_MILLIS);
        }
        Context context = getApplicationContext();
        WidgetRefresh.NETWORK.execute(() -> {
            DesktopData.refresh(context, false, false, "live." + reason);
            handler.post(() -> {
                polling = false;
                if (active && !runningPush) {
                    UsageWidget.redraw(context);
                    scheduleNext(Math.max(DesktopData.timeUntilRefresh(context), DesktopData.remainingRetryDelay()));
                }
                if (wake != null && wake.isHeld()) {
                    wake.release();
                }
            });
        });
    }

    private PendingIntent alarmIntent() {
        return PendingIntent.getForegroundService(this, 1,
                new Intent(this, LiveWidgetRefresh.class).setAction(POLL),
                PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
    }

    /** USE_EXACT_ALARM (API 33+, granted at install) or SCHEDULE_EXACT_ALARM (API 31-32) covers this. */
    @SuppressLint("MissingPermission")
    private void scheduleNext(long delay) {
        AlarmManager alarms = getSystemService(AlarmManager.class);
        long at = SystemClock.elapsedRealtime() + Math.max(1_000, delay);
        if (Build.VERSION.SDK_INT >= 31 && !alarms.canScheduleExactAlarms()) {
            alarms.setAndAllowWhileIdle(AlarmManager.ELAPSED_REALTIME_WAKEUP, at, alarmIntent());
        } else {
            alarms.setExactAndAllowWhileIdle(AlarmManager.ELAPSED_REALTIME_WAKEUP, at, alarmIntent());
        }
    }

    private Notification notification(boolean pushMode) {
        NotificationManager manager = getSystemService(NotificationManager.class);
        manager.createNotificationChannel(new NotificationChannel(
                CHANNEL, getString(R.string.live_refresh_title), NotificationManager.IMPORTANCE_LOW));
        PendingIntent open = PendingIntent.getActivity(this, 0, new Intent(this, MainActivity.class),
                PendingIntent.FLAG_IMMUTABLE);
        PendingIntent stop = PendingIntent.getService(this, 0,
                new Intent(this, LiveWidgetRefresh.class).setAction(STOP), PendingIntent.FLAG_IMMUTABLE);
        String body = pushMode ? getString(R.string.live_refresh_push)
                : getString(R.string.live_refresh_notification,
                        WidgetRefresh.intervalLabel(this, WidgetRefresh.interval(this)));
        return new Notification.Builder(this, CHANNEL)
                .setSmallIcon(R.drawable.ic_refresh)
                .setContentTitle(getString(R.string.live_refresh_title))
                .setContentText(body)
                .setContentIntent(open)
                .setOngoing(true)
                .setOnlyAlertOnce(true)
                .addAction(new Notification.Action.Builder(null, getString(R.string.live_refresh_slow_down), stop).build())
                .build();
    }

    @Override
    public void onDestroy() {
        if (active) {
            active = false;
            runningPush = false;
            stopWaitLoop();
            unregisterReceiver(screen);
            getSystemService(ConnectivityManager.class).unregisterNetworkCallback(network);
            getSystemService(AlarmManager.class).cancel(alarmIntent());
            if (wake != null && wake.isHeld()) {
                wake.release();
            }
            EventLog.log(this, "phone", "live.stop");
        }
        super.onDestroy();
    }

    @Override
    public IBinder onBind(Intent intent) {
        return null;
    }
}
