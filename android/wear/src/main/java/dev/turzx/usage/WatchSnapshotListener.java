package dev.turzx.usage;

import android.content.Context;

import androidx.annotation.NonNull;
import androidx.wear.tiles.TileService;

import com.google.android.gms.wearable.DataEvent;
import com.google.android.gms.wearable.DataEventBuffer;
import com.google.android.gms.wearable.DataMapItem;
import com.google.android.gms.wearable.WearableListenerService;

public final class WatchSnapshotListener extends WearableListenerService {
    @Override
    public void onDataChanged(@NonNull DataEventBuffer events) {
        boolean changed = false;
        for (DataEvent event : events) {
            if (!WatchLink.SNAPSHOT_PATH.equals(event.getDataItem().getUri().getPath())) {
                continue;
            }
            if (event.getType() == DataEvent.TYPE_CHANGED) {
                var data = DataMapItem.fromDataItem(event.getDataItem()).getDataMap();
                // fetch_age_ms: how long after the phone's fetch the reading reached the watch.
                EventLog.log(this, "watch", "snapshot", "state", data.getString(WatchLink.STATE, ""),
                        "failed", data.getBoolean(WatchLink.FAILED),
                        "fetch_age_ms", EventLog.age(data.getLong(WatchLink.FETCHED_AT)),
                        "bytes", data.getString(WatchLink.BODY, "").length());
                WatchStore.put(this, data);
                changed = true;
            } else if (event.getType() == DataEvent.TYPE_DELETED) {
                EventLog.log(this, "watch", "snapshot.deleted");
                WatchStore.clear(this);
                changed = true;
            }
        }
        if (changed) {
            redraw(this);
        }
    }

    /** Redraws everything that shows the cached reading: both tiles and both complications. */
    static void redraw(Context context) {
        TileService.getUpdater(context).requestUpdate(UsageTile.class);
        TileService.getUpdater(context).requestUpdate(AgentsTile.class);
        AgentComplication.updateAll(context);
    }
}
