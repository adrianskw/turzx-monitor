package dev.turzx.usage;

import android.app.job.JobInfo;
import android.app.job.JobParameters;
import android.app.job.JobScheduler;
import android.app.job.JobService;
import android.content.ComponentName;
import android.content.Context;
import android.os.Build;
import android.os.Handler;
import android.os.Looper;
import android.util.SparseArray;

import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;

public final class WidgetRefresh extends JobService {
    static final ExecutorService NETWORK = Executors.newSingleThreadExecutor();
    private static final String INTERVAL = "interval";
    private static final int REFRESH_JOB = 1;
    private static final int MANUAL_REFRESH_JOB = 2;
    private static final int INITIAL_REFRESH_JOB = 3;
    private static final int WATCH_VIEW_REFRESH_JOB = 4;
    private final SparseArray<JobParameters> running = new SparseArray<>();

    static long interval(Context context) {
        long saved = context.getSharedPreferences("refresh", MODE_PRIVATE)
                .getLong(INTERVAL, RefreshCadence.DEFAULT_MILLIS);
        return RefreshCadence.isStep(saved) ? saved : RefreshCadence.DEFAULT_MILLIS;
    }

    /** "5 min", or "hour" for the last stop, to follow "Update every". */
    static String intervalLabel(Context context, long interval) {
        long minutes = interval / RefreshCadence.MINUTE_MILLIS;
        return minutes == 60 ? context.getString(R.string.refresh_hour)
                : context.getString(R.string.refresh_minutes, (int) minutes);
    }

    static void setInterval(Context context, long interval) {
        context.getSharedPreferences("refresh", MODE_PRIVATE).edit().putLong(INTERVAL, interval).apply();
        DesktopData.publishWatch(context, false);
        syncSchedule(context);
    }

    static boolean backgroundEnabled(Context context) {
        return DesktopData.isPaired(context) && (UsageWidget.isPinned(context) || WatchSync.isEnabled(context));
    }

    private static JobInfo.Builder job(Context context, int id) {
        return new JobInfo.Builder(id, new ComponentName(context, WidgetRefresh.class))
                .setRequiredNetworkType(JobInfo.NETWORK_TYPE_ANY);
    }

    static void syncSchedule(Context context) {
        JobScheduler scheduler = context.getSystemService(JobScheduler.class);
        if (!backgroundEnabled(context)) {
            scheduler.cancel(REFRESH_JOB);
            scheduler.cancel(MANUAL_REFRESH_JOB);
            scheduler.cancel(INITIAL_REFRESH_JOB);
            scheduler.cancel(WATCH_VIEW_REFRESH_JOB);
        } else {
            // Recovery/fallback job when push or the foreground service is unavailable.
            long period = DesktopData.isPushEnabled(context)
                    ? RefreshCadence.SLOW_MILLIS
                    : Math.max(RefreshCadence.SLOW_MILLIS, interval(context));
            JobInfo pending = scheduler.getPendingJob(REFRESH_JOB);
            if (pending == null || pending.getIntervalMillis() != period) {
                EventLog.log(context, "phone", "schedule", "push", DesktopData.isPushEnabled(context),
                        "interval_ms", interval(context), "period_ms", period);
                scheduler.schedule(job(context, REFRESH_JOB)
                        .setPeriodic(period)
                        .setPersisted(true)
                        .build());
            }
        }
        LiveWidgetRefresh.sync(context);
    }

    static boolean refreshNow(Context context, boolean manual) {
        return refreshNow(context, manual, manual);
    }

    static boolean refreshNow(Context context, boolean manual, boolean userRequested) {
        JobScheduler scheduler = context.getSystemService(JobScheduler.class);
        int id = manual ? MANUAL_REFRESH_JOB
                : userRequested ? WATCH_VIEW_REFRESH_JOB
                : INITIAL_REFRESH_JOB;
        if (!DesktopData.isPaired(context)
                || (!manual && !userRequested && DesktopData.timeUntilRefresh(context) > 0)) {
            return false;
        }
        if (scheduler.getPendingJob(id) != null) {
            return true;
        }
        if (Build.VERSION.SDK_INT >= 31 && scheduler.schedule(
                job(context, id).setExpedited(true).build()) == JobScheduler.RESULT_SUCCESS) {
            EventLog.log(context, "phone", "refresh.now", "manual", manual,
                    "user", userRequested, "expedited", true);
            return true;
        }
        EventLog.log(context, "phone", "refresh.now", "manual", manual,
                "user", userRequested, "expedited", false);
        return scheduler.schedule(job(context, id).setOverrideDeadline(0).build())
                == JobScheduler.RESULT_SUCCESS;
    }

    @Override
    public boolean onStartJob(JobParameters parameters) {
        int id = parameters.getJobId();
        running.put(id, parameters);
        Context context = getApplicationContext();
        String source = switch (id) {
            case MANUAL_REFRESH_JOB -> "job.manual";
            case WATCH_VIEW_REFRESH_JOB -> "job.view";
            case INITIAL_REFRESH_JOB -> "job.now";
            default -> "job.periodic";
        };
        boolean manual = id == MANUAL_REFRESH_JOB;
        boolean userRequested = id == MANUAL_REFRESH_JOB || id == WATCH_VIEW_REFRESH_JOB;
        EventLog.log(context, "phone", "job.start", "job", source,
                "expedited", Build.VERSION.SDK_INT >= 31 && parameters.isExpeditedJob());
        if (id == REFRESH_JOB) {
            LiveWidgetRefresh.sync(context);
        }
        NETWORK.execute(() -> {
            DesktopData.refresh(context, manual, userRequested, source);
            new Handler(Looper.getMainLooper()).post(() -> {
                if (running.get(id) == parameters) {
                    UsageWidget.redraw(context);
                    running.remove(id);
                    jobFinished(parameters, false);
                }
            });
        });
        return true;
    }

    @Override
    public boolean onStopJob(JobParameters parameters) {
        EventLog.log(this, "phone", "job.stop", "job", parameters.getJobId(),
                "reason", Build.VERSION.SDK_INT >= 31 ? parameters.getStopReason() : -1);
        if (running.get(parameters.getJobId()) == parameters) {
            running.remove(parameters.getJobId());
        }
        return false;
    }
}
