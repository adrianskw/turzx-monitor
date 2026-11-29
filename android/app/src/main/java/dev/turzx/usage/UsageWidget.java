package dev.turzx.usage;

import android.app.PendingIntent;
import android.appwidget.AppWidgetManager;
import android.appwidget.AppWidgetProvider;
import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.os.Bundle;
import android.widget.RemoteViews;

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
            show(context, manager, widgetIds);
        }
    }

    private static void show(Context context, AppWidgetManager manager, int[] widgetIds) {
        DesktopData.Reading reading = DesktopData.reading(context);
        Intent openApp = new Intent(context, MainActivity.class)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_CLEAR_TOP);
        PendingIntent open = PendingIntent.getActivity(context, 0, openApp, PendingIntent.FLAG_IMMUTABLE);
        Intent refresh = new Intent(context, UsageWidget.class).setAction(REFRESH);
        PendingIntent refreshTap = PendingIntent.getBroadcast(context, 0, refresh, PendingIntent.FLAG_IMMUTABLE);
        for (int id : widgetIds) {
            Bundle options = manager.getAppWidgetOptions(id);
            int height = options.getInt(AppWidgetManager.OPTION_APPWIDGET_MIN_HEIGHT);
            int width = options.getInt(AppWidgetManager.OPTION_APPWIDGET_MIN_WIDTH);
            RemoteViews panel = UsagePanel.widget(context, reading,
                    width > 0 ? width : dp(context, R.dimen.widget_default_width),
                    height > 0 ? height : dp(context, R.dimen.widget_default_height));
            panel.setOnClickPendingIntent(R.id.usage_panel, open);
            panel.setOnClickPendingIntent(R.id.widget_refresh, refreshTap);
            manager.updateAppWidget(id, panel);
        }
    }
}
