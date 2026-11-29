package dev.turzx.usage;

import android.annotation.SuppressLint;
import android.app.AlarmManager;
import android.app.PendingIntent;
import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.content.SharedPreferences;

import androidx.wear.watchface.complications.data.ComplicationData;
import androidx.wear.watchface.complications.data.ComplicationText;
import androidx.wear.watchface.complications.data.ComplicationType;
import androidx.wear.watchface.complications.data.NoDataComplicationData;
import androidx.wear.watchface.complications.data.PlainComplicationText;
import androidx.wear.watchface.complications.data.ShortTextComplicationData;
import androidx.wear.watchface.complications.data.TimeRange;
import androidx.wear.watchface.complications.datasource.ComplicationDataSourceService;
import androidx.wear.watchface.complications.datasource.ComplicationDataSourceUpdateRequester;
import androidx.wear.watchface.complications.datasource.ComplicationRequest;

import org.jspecify.annotations.NonNull;
import org.jspecify.annotations.Nullable;

import java.time.Instant;

import dev.turzx.usage.UsageSnapshot.AgentState;
import dev.turzx.usage.wear.R;

/**
 * Agent activity for any watch face slot, from the reading the tiles already cache. A stale or
 * missing reading, or nothing worth saying, is "no data", so a face can leave the slot empty.
 * Tapping asks the phone for a fresh reading.
 *
 * <p>A wait can end within one desktop poll, so a waiting agent stays on the face for
 * {@link #LINGER_MILLIS} after the last reading that showed it. The face doesn't act on the data's
 * valid time range, so an alarm asks for a redraw when the linger runs out.
 */
abstract class AgentComplication extends ComplicationDataSourceService {
    static final long LINGER_MILLIS = 60_000;
    private static final String PREFS = "complication_linger";

    /** Only a waiting agent is worth showing; working and idle sessions say nothing. */
    abstract boolean waitingOnly();

    @Override
    public void onComplicationRequest(@NonNull ComplicationRequest request,
                                      @NonNull ComplicationRequestListener listener) {
        try {
            var reading = WatchStore.read(this);
            var data = build(reading);
            EventLog.log(this, "watch", "complication", "source", waitingOnly() ? "waiting" : "agents",
                    "slot", request.getComplicationInstanceId(), "shown", data.getType() != ComplicationType.NO_DATA,
                    "age_ms", EventLog.age(reading.fetchedAt()), "stale", reading.stale(),
                    "waiting", reading.snapshot() == null ? -1 : reading.snapshot().agentCounts.waiting());
            listener.onComplicationData(data);
        } catch (android.os.RemoteException ignored) {
            // The face went away; it asks again when it needs the slot.
        }
    }

    @Override
    public @Nullable ComplicationData getPreviewData(@NonNull ComplicationType type) {
        return type == ComplicationType.SHORT_TEXT
                ? shortText(getString(R.string.complication_waiting_one, getString(dev.turzx.usage.common.R.string.codex)), null).build()
                : null;
    }

    private ComplicationData build(WatchStore.Reading reading) {
        var snapshot = reading.snapshot();
        if (snapshot == null || reading.stale() || snapshot.agentsStale || snapshot.agentObservedAt == 0) {
            return new NoDataComplicationData();
        }
        var counts = snapshot.agentCounts;
        SharedPreferences linger = getSharedPreferences(PREFS, Context.MODE_PRIVATE);
        long now = System.currentTimeMillis();
        if (counts.waiting() > 0) {
            // One waiting agent is named by its tool, with its topic as the title.
            var first = snapshot.agents.stream().filter(a -> a.state() == AgentState.WAITING).findFirst();
            String text = counts.waiting() == 1 && first.isPresent()
                    ? getString(R.string.complication_waiting_one, getString(first.get().toolLabel()))
                    : getString(R.string.watch_count_waiting, counts.waiting());
            String title = first.map(a -> WatchText.topic(this, a)).orElse(null);
            linger.edit().putString("text", text).putString("title", title).putLong("at", now).apply();
            return shortText(text, title).build();
        }
        long seen = linger.getLong("at", 0);
        String lingering = linger.getString("text", null);
        if (lingering != null && now - seen < LINGER_MILLIS) {
            expireAt(seen + LINGER_MILLIS);
            return shortText(lingering, linger.getString("title", null))
                    .setValidTimeRange(TimeRange.before(Instant.ofEpochMilli(seen + LINGER_MILLIS))).build();
        }
        if (!waitingOnly() && counts.working() > 0) {
            return shortText(getString(R.string.watch_count_working, counts.working()), null).build();
        }
        return new NoDataComplicationData();
    }

    private ShortTextComplicationData.Builder shortText(String text, @Nullable String title) {
        var builder = new ShortTextComplicationData.Builder(plain(text), plain(text)).setTapAction(refresh());
        if (title != null && !title.isEmpty()) {
            builder.setTitle(plain(title));
        }
        return builder;
    }

    /** Asks every face showing either complication to fetch it again. */
    static void updateAll(Context context) {
        for (var source : new Class<?>[] {AgentsComplication.class, WaitingComplication.class}) {
            ComplicationDataSourceUpdateRequester.create(context, new ComponentName(context, source))
                    .requestUpdateAll();
        }
    }

    // USE_EXACT_ALARM (granted at install) covers this; lint only knows SCHEDULE_EXACT_ALARM.
    @SuppressLint("MissingPermission")
    private void expireAt(long at) {
        var alarms = getSystemService(AlarmManager.class);
        var expire = PendingIntent.getBroadcast(this, 1,
                new Intent(this, RefreshReceiver.class).setAction(RefreshReceiver.EXPIRE),
                PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
        if (android.os.Build.VERSION.SDK_INT >= 31 && !alarms.canScheduleExactAlarms()) {
            alarms.setAndAllowWhileIdle(AlarmManager.RTC, at, expire); // Late, but still clears.
        } else {
            alarms.setExactAndAllowWhileIdle(AlarmManager.RTC, at, expire);
        }
    }

    private PendingIntent refresh() {
        return PendingIntent.getBroadcast(this, 0, new Intent(this, RefreshReceiver.class),
                PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
    }

    private static ComplicationText plain(String text) {
        return new PlainComplicationText.Builder(text).build();
    }
}
