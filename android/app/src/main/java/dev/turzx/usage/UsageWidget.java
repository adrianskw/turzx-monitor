package dev.turzx.usage;

import android.app.PendingIntent;
import android.appwidget.AppWidgetManager;
import android.appwidget.AppWidgetProvider;
import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.content.res.Configuration;
import android.os.Build;
import android.os.Bundle;
import android.util.ArrayMap;
import android.util.SizeF;
import android.widget.RemoteViews;

import androidx.annotation.RequiresApi;

import java.util.ArrayList;
import java.util.Map;

public final class UsageWidget extends AppWidgetProvider {
    private static final String REFRESH = "dev.turzx.usage.REFRESH_WIDGET";
    private static final String PINNED = "dev.turzx.usage.WIDGET_PINNED";

    @Override
    public void onReceive(Context context, Intent intent) {
        String action = intent.getAction();
        if (REFRESH.equals(action) || PINNED.equals(action)) {
            EventLog.log(context, "widget", REFRESH.equals(action) ? "tap" : "pinned");
            WidgetRefresh.syncSchedule(context);
            WidgetRefresh.refreshNow(context, REFRESH.equals(action));
        } else if (Intent.ACTION_BOOT_COMPLETED.equals(action)
                || Intent.ACTION_MY_PACKAGE_REPLACED.equals(action)) {
            WidgetRefresh.syncSchedule(context);
            if (Intent.ACTION_MY_PACKAGE_REPLACED.equals(action)) {
                redraw(context);
            }
        } else {
            super.onReceive(context, intent);
        }
    }

    @Override
    public void onUpdate(Context context, AppWidgetManager manager, int[] widgetIds) {
        show(context, manager, widgetIds);
        WidgetRefresh.syncSchedule(context);
        WidgetRefresh.refreshNow(context, false);
    }

    @Override
    public void onAppWidgetOptionsChanged(Context context, AppWidgetManager manager, int widgetId,
                                         Bundle options) {
        show(context, manager, new int[]{widgetId});
    }

    @Override
    public void onDisabled(Context context) {
        WidgetRefresh.syncSchedule(context);
    }

    static boolean isPinned(Context context) {
        ComponentName provider = new ComponentName(context, UsageWidget.class);
        return AppWidgetManager.getInstance(context).getAppWidgetIds(provider).length > 0;
    }

    static boolean requestPin(Context context) {
        Bundle extras = new Bundle();
        DesktopData.Reading sample = new DesktopData.Reading(UsageSnapshot.sample(), false, false, 0);
        extras.putParcelable(AppWidgetManager.EXTRA_APPWIDGET_PREVIEW,
                UsagePanel.widget(context, sample, dp(context, R.dimen.widget_default_width),
                        dp(context, R.dimen.widget_default_height)));
        PendingIntent pinned = PendingIntent.getBroadcast(context, 0,
                new Intent(context, UsageWidget.class).setAction(PINNED), PendingIntent.FLAG_IMMUTABLE);
        return AppWidgetManager.getInstance(context).requestPinAppWidget(
                new ComponentName(context, UsageWidget.class), extras, pinned);
    }

    private static int dp(Context context, int dimension) {
        return Math.round(context.getResources().getDimension(dimension)
                / context.getResources().getDisplayMetrics().density);
    }

    static void redraw(Context context) {
        AppWidgetManager manager = AppWidgetManager.getInstance(context);
        ComponentName provider = new ComponentName(context, UsageWidget.class);
        int[] widgetIds = manager.getAppWidgetIds(provider);
        if (widgetIds.length > 0) {
            DesktopData.Reading reading = DesktopData.reading(context);
            EventLog.log(context, "widget", "redraw", "widgets", widgetIds.length,
                    "age_ms", EventLog.age(reading.updatedAt()), "stale", reading.stale());
            show(context, manager, widgetIds, reading);
        }
    }

    private static void show(Context context, AppWidgetManager manager, int[] widgetIds) {
        show(context, manager, widgetIds, DesktopData.reading(context));
    }

    private static void show(Context context, AppWidgetManager manager, int[] widgetIds,
                             DesktopData.Reading reading) {
        Intent openApp = new Intent(context, MainActivity.class)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_CLEAR_TOP);
        PendingIntent open = PendingIntent.getActivity(context, 0, openApp, PendingIntent.FLAG_IMMUTABLE);
        Intent refresh = new Intent(context, UsageWidget.class).setAction(REFRESH);
        PendingIntent refreshTap = PendingIntent.getBroadcast(context, 0, refresh, PendingIntent.FLAG_IMMUTABLE);
        for (int id : widgetIds) {
            Bundle options = manager.getAppWidgetOptions(id);
            RemoteViews panel = null;
            if (Build.VERSION.SDK_INT >= 31) {
                // One layout per size the launcher may show (portrait, landscape, foldables); it
                // picks the one that fits.
                ArrayList<SizeF> sizes = sizes(options);
                if (sizes != null && !sizes.isEmpty()) {
                    Map<SizeF, RemoteViews> layouts = new ArrayMap<>();
                    for (SizeF size : sizes) {
                        RemoteViews layout = UsagePanel.widget(context, reading,
                                Math.round(size.getWidth()), Math.round(size.getHeight()));
                        layout.setOnClickPendingIntent(R.id.usage_panel, open);
                        layout.setOnClickPendingIntent(R.id.widget_refresh, refreshTap);
                        layouts.put(size, layout);
                    }
                    panel = new RemoteViews(layouts);
                }
            }
            if (panel == null) {
                // Launchers report portrait as min width × max height and landscape as max width ×
                // min height; size for the orientation the phone is in now.
                boolean portrait = context.getResources().getConfiguration().orientation
                        != Configuration.ORIENTATION_LANDSCAPE;
                int height = options.getInt(portrait ? AppWidgetManager.OPTION_APPWIDGET_MAX_HEIGHT
                        : AppWidgetManager.OPTION_APPWIDGET_MIN_HEIGHT);
                int width = options.getInt(portrait ? AppWidgetManager.OPTION_APPWIDGET_MIN_WIDTH
                        : AppWidgetManager.OPTION_APPWIDGET_MAX_WIDTH);
                panel = UsagePanel.widget(context, reading,
                        width > 0 ? width : dp(context, R.dimen.widget_default_width),
                        height > 0 ? height : dp(context, R.dimen.widget_default_height));
                panel.setOnClickPendingIntent(R.id.usage_panel, open);
                panel.setOnClickPendingIntent(R.id.widget_refresh, refreshTap);
            }
            manager.updateAppWidget(id, panel);
        }
    }

    /** The sizes the launcher may show the widget at (Android 12+). */
    // The typed overload arrived in Android 13 but is used from 14, as androidx's BundleCompat
    // does: 13's version has a bug.
    @SuppressWarnings("deprecation")
    @RequiresApi(31)
    private static ArrayList<SizeF> sizes(Bundle options) {
        return Build.VERSION.SDK_INT >= 34
                ? options.getParcelableArrayList(AppWidgetManager.OPTION_APPWIDGET_SIZES, SizeF.class)
                : options.getParcelableArrayList(AppWidgetManager.OPTION_APPWIDGET_SIZES);
    }
}
