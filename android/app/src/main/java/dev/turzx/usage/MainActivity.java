package dev.turzx.usage;

import android.app.Activity;
import android.app.AlertDialog;
import android.appwidget.AppWidgetManager;
import android.content.Context;
import android.content.SharedPreferences;
import android.graphics.Insets;
import android.os.Build;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.text.InputType;
import android.view.View;
import android.view.ViewGroup;
import android.view.WindowInsets;
import android.widget.Button;
import android.widget.EditText;
import android.widget.FrameLayout;
import android.widget.SeekBar;
import android.widget.Switch;
import android.widget.TextView;

import java.io.IOException;
import java.security.GeneralSecurityException;

public final class MainActivity extends Activity {
    private final Handler handler = new Handler(Looper.getMainLooper());
    private final Runnable poll = () -> refresh(false);
    private final SharedPreferences.OnSharedPreferenceChangeListener storeListener =
            (prefs, key) -> handler.post(this::redraw);
    private boolean visible;
    private boolean refreshing;
    private boolean manualRefreshPending;
    private boolean updatingSettings;
    private AlertDialog pairingDialog;

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        setContentView(R.layout.activity_main);

        if (Build.VERSION.SDK_INT >= 35) {
            View screen = findViewById(R.id.main_screen);
            screen.setOnApplyWindowInsetsListener((view, insets) -> {
                Insets safeArea = insets.getInsets(
                        WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout());
                // A top margin keeps scrolled content out from under the transparent status bar;
                // the bottom stays padding so the last button can scroll above the navigation bar.
                ViewGroup.MarginLayoutParams params = (ViewGroup.MarginLayoutParams) view.getLayoutParams();
                if (params.topMargin != safeArea.top) {
                    params.topMargin = safeArea.top;
                    view.setLayoutParams(params);
                }
                view.setPadding(safeArea.left, 0, safeArea.right, safeArea.bottom);
                return insets;
            });
            screen.requestApplyInsets();
        }

        AppWidgetManager widgetManager = AppWidgetManager.getInstance(this);
        Button pinButton = findViewById(R.id.pin_widget);
        pinButton.setText(getString(R.string.pin_widget,
                getResources().getInteger(R.integer.widget_columns),
                getResources().getInteger(R.integer.widget_rows)));
        View instructions = findViewById(R.id.pin_instructions);
        if (widgetManager.isRequestPinAppWidgetSupported()) {
            pinButton.setOnClickListener(button -> {
                if (!UsageWidget.requestPin(this)) {
                    instructions.setVisibility(View.VISIBLE);
                }
            });
        } else {
            pinButton.setVisibility(View.GONE);
            instructions.setVisibility(View.VISIBLE);
        }

        findViewById(R.id.connect_desktop).setOnClickListener(button -> showPairing());
        findViewById(R.id.refresh).setOnClickListener(button -> refresh(true));
        SeekBar interval = findViewById(R.id.refresh_interval);
        interval.setMax(RefreshCadence.STEPS_MINUTES.length - 1);
        interval.setOnSeekBarChangeListener(new SeekBar.OnSeekBarChangeListener() {
            @Override
            public void onProgressChanged(SeekBar bar, int step, boolean fromUser) {
                showInterval(stepMillis(step));
            }

            @Override
            public void onStartTrackingTouch(SeekBar bar) {}

            @Override
            public void onStopTrackingTouch(SeekBar bar) {
                long chosen = stepMillis(bar.getProgress());
                if (chosen != WidgetRefresh.interval(MainActivity.this)) {
                    WidgetRefresh.setInterval(MainActivity.this, chosen);
                    redraw();
                    refresh(false);
                }
            }
        });
        Switch pushTrial = findViewById(R.id.push_trial);
        pushTrial.setOnCheckedChangeListener((toggle, checked) -> {
            if (updatingSettings) {
                return;
            }
            DesktopData.setPushEnabled(this, checked);
            WidgetRefresh.syncSchedule(this);
            DesktopData.publishWatch(this, false);
            redraw();
            refresh(false);
        });
        Switch watchSync = findViewById(R.id.watch_sync);
        watchSync.setOnCheckedChangeListener((toggle, checked) -> {
            if (!updatingSettings) {
                WatchSync.setEnabled(this, checked);
            }
        });
    }

    private static long stepMillis(int step) {
        return RefreshCadence.STEPS_MINUTES[step] * RefreshCadence.MINUTE_MILLIS;
    }

    private void showInterval(long interval) {
        String text = getString(DesktopData.isPushEnabled(this) ? R.string.refresh_fallback : R.string.refresh_every,
                WidgetRefresh.intervalLabel(this, interval));
        ((TextView) findViewById(R.id.refresh_label)).setText(text);
        findViewById(R.id.refresh_interval).setContentDescription(text);
    }

    /** The slider and switch only matter once a desktop is paired. */
    private void updateSettings() {
        updatingSettings = true;
        try {
            findViewById(R.id.settings).setVisibility(DesktopData.isPaired(this) ? View.VISIBLE : View.GONE);
            long current = WidgetRefresh.interval(this);
            ((Switch) findViewById(R.id.push_trial)).setChecked(DesktopData.isPushPreferred(this));
            SeekBar interval = findViewById(R.id.refresh_interval);
            if (!interval.isPressed()) { // A redraw while dragging would snap the thumb back.
                for (int step = 0; step < RefreshCadence.STEPS_MINUTES.length; step++) {
                    if (stepMillis(step) == current) {
                        interval.setProgress(step);
                    }
                }
                showInterval(current);
            }
            ((Switch) findViewById(R.id.watch_sync)).setChecked(WatchSync.isEnabled(this));
        } finally {
            updatingSettings = false;
        }
    }

    @Override
    protected void onStart() {
        super.onStart();
        visible = true;
        getSharedPreferences("desktop", MODE_PRIVATE).registerOnSharedPreferenceChangeListener(storeListener);
        getSharedPreferences("refresh", MODE_PRIVATE).registerOnSharedPreferenceChangeListener(storeListener);
        redraw();
        refresh(false);
    }

    @Override
    protected void onResume() {
        super.onResume();
        WidgetRefresh.syncSchedule(this);
        DesktopData.publishWatch(this, false);
        updateSettings();
    }

    @Override
    protected void onStop() {
        visible = false;
        getSharedPreferences("desktop", MODE_PRIVATE).unregisterOnSharedPreferenceChangeListener(storeListener);
        getSharedPreferences("refresh", MODE_PRIVATE).unregisterOnSharedPreferenceChangeListener(storeListener);
        handler.removeCallbacks(poll);
        super.onStop();
    }

    @Override
    protected void onDestroy() {
        if (pairingDialog != null) {
            pairingDialog.dismiss();
            pairingDialog = null;
        }
        super.onDestroy();
    }

    private void showPairing() {
        if (pairingDialog != null && pairingDialog.isShowing()) {
            return;
        }
        EditText code = new EditText(this);
        code.setSingleLine(true);
        code.setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_PASSWORD);
        code.setImportantForAutofill(View.IMPORTANT_FOR_AUTOFILL_NO);
        code.setSaveEnabled(false);
        code.setHint(R.string.pairing_code);
        AlertDialog dialog = new AlertDialog.Builder(this)
                .setTitle(R.string.connect_desktop)
                .setView(code)
                .setPositiveButton(R.string.connect, null)
                .setNegativeButton(android.R.string.cancel, null)
                .setNeutralButton(DesktopData.isPaired(this) ? getString(R.string.disconnect) : null,
                        (dismiss, which) -> {
                            DesktopData.forget(this);
                            WidgetRefresh.syncSchedule(this);
                            LiveWidgetRefresh.reconnect(this);
                            UsageWidget.redraw(this);
                            redraw();
                        })
                .create();
        pairingDialog = dialog;
        dialog.setOnDismissListener(d -> {
            if (pairingDialog == dialog) {
                pairingDialog = null;
            }
        });
        dialog.show();
        dialog.getButton(AlertDialog.BUTTON_POSITIVE).setOnClickListener(button -> {
            boolean wasPaired = DesktopData.isPaired(this);
            try {
                DesktopData.pair(this, code.getText().toString().trim());
            } catch (IllegalArgumentException | IOException | GeneralSecurityException error) {
                code.setError(getString(R.string.invalid_pairing_code));
                return;
            }
            dialog.dismiss();
            WidgetRefresh.syncSchedule(this);
            if (wasPaired) {
                LiveWidgetRefresh.reconnect(this);
            }
            UsageWidget.redraw(this);
            redraw();
            refresh(true);
        });
    }

    private void refresh(boolean manual) {
        handler.removeCallbacks(poll);
        if (!visible || !DesktopData.isPaired(this)) {
            return;
        }
        if (refreshing) {
            manualRefreshPending |= manual;
            return;
        }
        refreshing = true;
        findViewById(R.id.refresh).setEnabled(false);
        Context context = getApplicationContext();
        WidgetRefresh.NETWORK.execute(() -> {
            DesktopData.refresh(context, manual, manual, manual ? "app.manual" : "app");
            handler.post(() -> {
                refreshing = false;
                UsageWidget.redraw(context);
                boolean pending = manualRefreshPending;
                manualRefreshPending = false;
                if (visible) {
                    redraw();
                    if (pending) {
                        refresh(true);
                    } else if (DesktopData.isPaired(context)) {
                        long nextPoll = Math.max(1_000L, DesktopData.timeUntilRefresh(context));
                        handler.postDelayed(poll, nextPoll);
                    }
                }
            });
        });
    }

    private void redraw() {
        DesktopData.Reading reading = DesktopData.reading(this);
        FrameLayout preview = findViewById(R.id.panel_preview);
        preview.removeAllViews();
        preview.addView(UsagePanel.create(this, reading).apply(this, preview),
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        Button connect = findViewById(R.id.connect_desktop);
        connect.setText(reading.paired() ? R.string.desktop_settings : R.string.connect_desktop);
        View refresh = findViewById(R.id.refresh);
        refresh.setVisibility(reading.paired() ? View.VISIBLE : View.GONE);
        refresh.setEnabled(!refreshing);
        updateSettings();
    }
}
