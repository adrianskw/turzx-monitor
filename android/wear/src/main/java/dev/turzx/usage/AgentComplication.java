package dev.turzx.usage;

import android.app.PendingIntent;
import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;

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
 */
abstract class AgentComplication extends ComplicationDataSourceService {
    /** Only a waiting agent is worth showing; working and idle sessions say nothing. */
    abstract boolean waitingOnly();

    @Override
    public void onComplicationRequest(@NonNull ComplicationRequest request,
                                      @NonNull ComplicationRequestListener listener) {
        try {
            var reading = WatchStore.read(this);
            if (reading.state().isEmpty()) {
                WatchStore.hydrate(this);
            }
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
        if (counts.waiting() > 0 && !reading.waitingStale()) {
            // One waiting agent is named by its tool, with its topic as the title.
            var first = snapshot.agents.stream().filter(a -> a.state() == AgentState.WAITING).findFirst();
            boolean single = counts.waiting() == 1 && first.isPresent();
            String text = single
                    ? getString(R.string.complication_waiting_one, getString(first.get().toolLabel()))
                    : getString(R.string.watch_count_waiting, counts.waiting());
            String title = single ? WatchText.topic(this, first.get()) : null;
            return shortText(text, title)
                    .setValidTimeRange(TimeRange.before(
                            Instant.ofEpochMilli(reading.fetchedAt() + reading.waitingMaxAge())))
                    .build();
        }
        if (!waitingOnly() && counts.working() > 0) {
            return shortText(getString(R.string.watch_count_working, counts.working()), null)
                    .setValidTimeRange(TimeRange.before(
                            Instant.ofEpochMilli(reading.fetchedAt() + reading.maxAge())))
                    .build();
        }
        return new NoDataComplicationData();
    }

    private ShortTextComplicationData.Builder shortText(String text, @Nullable String title) {
        String description = (title != null && !title.isEmpty()) ? text + ", " + title : text;
        var builder = new ShortTextComplicationData.Builder(plain(text), plain(description)).setTapAction(refresh());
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

    private PendingIntent refresh() {
        return PendingIntent.getBroadcast(this, 0, new Intent(this, RefreshReceiver.class),
                PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
    }

    private static ComplicationText plain(String text) {
        return new PlainComplicationText.Builder(text).build();
    }
}
