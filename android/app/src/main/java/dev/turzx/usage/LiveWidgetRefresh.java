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
import android.net.ConnectivityManager;
import android.net.Network;
import android.os.Build;
import android.os.Handler;
import android.os.IBinder;
import android.os.Looper;
import android.os.PowerManager;
import android.os.SystemClock;

/**
 * Polls the desktop at the chosen interval while it is under JobScheduler's 15-minute floor.
 * The next poll is an exact, allow-while-idle alarm rather than a Handler delay: a Handler's clock
 * stops while the CPU sleeps, so with the screen off a 1-minute poll used to slip to several
 * minutes. A short wake lock keeps the CPU up for the fetch itself.
 */
public final class LiveWidgetRefresh extends Service {
    private static final String CHANNEL = "widget_live_refresh";
    private static final String STOP = "dev.turzx.usage.STOP_LIVE_WIDGET";
    private static final String POLL = "dev.turzx.usage.POLL_DESKTOP";
    private static final int NOTIFICATION_ID = 1;
    /** Connect and read time out at 3.5 s each; this covers both with room to publish. */
    private static final long WAKE_MILLIS = 15_000;
    private final Handler handler = new Handler(Looper.getMainLooper());
    private final BroadcastReceiver screen = new BroadcastReceiver() {
        @Override
        public void onReceive(Context context, Intent intent) {
            pollSoon("screen_on");
        }
    };
    private final ConnectivityManager.NetworkCallback network = new ConnectivityManager.NetworkCallback() {
        @Override
        public void onAvailable(Network available) {
            handler.post(() -> pollSoon("network"));
        }
    };
    private boolean active;
    private boolean polling;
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

    private static boolean needed(Context context) {
        return WidgetRefresh.interval(context) < RefreshCadence.SLOW_MILLIS
                && WidgetRefresh.backgroundEnabled(context);
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int startId) {
        if (intent != null && POLL.equals(intent.getAction()) && active) {
            pollSoon("alarm");
            return START_STICKY;
        }
        if (intent != null && STOP.equals(intent.getAction())) {
            WidgetRefresh.setInterval(this, RefreshCadence.SLOW_MILLIS);
            stopSelf();
            return START_NOT_STICKY;
        }
        if (!active) {
            startForeground(NOTIFICATION_ID, notification());
            if (!needed(this)) {
                stopSelf();
                return START_NOT_STICKY;
            }
            active = true;
            IntentFilter wakes = new IntentFilter(Intent.ACTION_SCREEN_ON);
            if (Build.VERSION.SDK_INT >= 33) {
                registerReceiver(screen, wakes, Context.RECEIVER_NOT_EXPORTED);
            } else {
                registerReceiver(screen, wakes);
            }
            getSystemService(ConnectivityManager.class).registerDefaultNetworkCallback(network);
            wake = getSystemService(PowerManager.class)
                    .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "turzx:desktop-poll");
            wake.setReferenceCounted(false);
            EventLog.log(this, "phone", "live.start", "interval_ms", WidgetRefresh.interval(this));
            poll("start");
        } else {
            // The interval changed: show it, and re-time the next poll.
            getSystemService(NotificationManager.class).notify(NOTIFICATION_ID, notification());
            pollSoon("restart");
        }
        return START_STICKY;
    }

    private void pollSoon(String reason) {
        if (active && !polling) {
            poll(reason);
        }
    }

    private void poll(String reason) {
        if (!needed(this)) {
            stopSelf();
            return;
        }
        polling = true;
        wake.acquire(WAKE_MILLIS);
        Context context = getApplicationContext();
        WidgetRefresh.NETWORK.execute(() -> {
            DesktopData.refresh(context, false, "live." + reason);
            handler.post(() -> {
                polling = false;
                if (active) {
                    UsageWidget.redraw(context);
                    scheduleNext(DesktopData.timeUntilRefresh(context));
                }
                wake.release();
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

    private Notification notification() {
        NotificationManager manager = getSystemService(NotificationManager.class);
        manager.createNotificationChannel(new NotificationChannel(
                CHANNEL, getString(R.string.live_refresh_title), NotificationManager.IMPORTANCE_LOW));
        PendingIntent open = PendingIntent.getActivity(this, 0, new Intent(this, MainActivity.class),
                PendingIntent.FLAG_IMMUTABLE);
        PendingIntent stop = PendingIntent.getService(this, 0,
                new Intent(this, LiveWidgetRefresh.class).setAction(STOP), PendingIntent.FLAG_IMMUTABLE);
        return new Notification.Builder(this, CHANNEL)
                .setSmallIcon(R.drawable.ic_refresh)
                .setContentTitle(getString(R.string.live_refresh_title))
                .setContentText(getString(R.string.live_refresh_notification,
                        WidgetRefresh.intervalLabel(this, WidgetRefresh.interval(this))))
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
            unregisterReceiver(screen);
            getSystemService(ConnectivityManager.class).unregisterNetworkCallback(network);
            getSystemService(AlarmManager.class).cancel(alarmIntent());
            wake.release();
            EventLog.log(this, "phone", "live.stop");
        }
        super.onDestroy();
    }

    @Override
    public IBinder onBind(Intent intent) {
        return null;
    }
}
