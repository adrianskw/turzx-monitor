package dev.turzx.usage;

import androidx.concurrent.futures.CallbackToFutureAdapter;
import androidx.wear.protolayout.LayoutElementBuilders.Layout;
import androidx.wear.protolayout.ResourceBuilders.AndroidImageResourceByResId;
import androidx.wear.protolayout.ResourceBuilders.ImageResource;
import androidx.wear.protolayout.ResourceBuilders.Resources;
import androidx.wear.protolayout.TimelineBuilders.Timeline;
import androidx.wear.protolayout.TimelineBuilders.TimelineEntry;
import androidx.wear.tiles.EventBuilders.TileAddEvent;
import androidx.wear.tiles.EventBuilders.TileEnterEvent;
import androidx.wear.tiles.RequestBuilders.ResourcesRequest;
import androidx.wear.tiles.RequestBuilders.TileRequest;
import androidx.wear.tiles.TileBuilders.Tile;
import androidx.wear.tiles.TileService;

import com.google.common.util.concurrent.ListenableFuture;

import org.jspecify.annotations.NonNull;

import dev.turzx.usage.common.R;

abstract class TurzxTile extends TileService {
    /**
     * Image resources are referenced by Android resource ID, which can change between builds. Tying
     * the version to the install time makes the renderer drop cached resources after an update
     * instead of drawing a blank tile.
     */
    /** The orchestrator-mode fork drawn after an Antigravity model. */
    static final String FORK = "fork";

    private volatile String cachedVersion;

    private String resourcesVersion() {
        String v = cachedVersion;
        if (v != null) {
            return v;
        }
        try {
            v = "turzx-" + getPackageManager().getPackageInfo(getPackageName(), 0).lastUpdateTime;
        } catch (android.content.pm.PackageManager.NameNotFoundException impossible) {
            v = "turzx";
        }
        cachedVersion = v;
        return v;
    }

    abstract boolean showsAgents();

    @NonNull @Override
    protected ListenableFuture<Tile> onTileRequest(@NonNull TileRequest request) {
        var device = request.getDeviceConfiguration();
        int width = device == null ? 192 : device.getScreenWidthDp();
        int height = device == null ? 192 : device.getScreenHeightDp();
        var state = request.getCurrentState();
        boolean tapped = WatchTileLayout.REFRESH.equals(state.getLastClickableId());
        if (tapped) {
            WatchStore.requestRefresh(this, true);
        }
        var reading = WatchStore.read(this);
        EventLog.log(this, "watch", "tile", "tile", showsAgents() ? "agents" : "usage", "tap", tapped,
                "age_ms", EventLog.age(reading.fetchedAt()), "stale", reading.stale());
        if (reading.state().isEmpty()) {
            WatchStore.hydrate(this);
        }
        var layout = new Layout.Builder()
                .setRoot(new WatchTileLayout(this, width, height).render(reading, showsAgents()))
                .build();
        var timeline = new Timeline.Builder().addTimelineEntry(
                new TimelineEntry.Builder().setLayout(layout).build()).build();
        var tile = new Tile.Builder().setResourcesVersion(resourcesVersion()).setTileTimeline(timeline)
                .setFreshnessIntervalMillis(5 * RefreshCadence.MINUTE_MILLIS).build();
        return CallbackToFutureAdapter.getFuture(completer -> {
            completer.set(tile);
            return "Turzx tile";
        });
    }

    @NonNull @Override
    protected ListenableFuture<Resources> onTileResourcesRequest(@NonNull ResourcesRequest request) {
        var resources = new Resources.Builder().setVersion(resourcesVersion())
                .addIdToImageMapping("claude", image(R.drawable.logo_claude))
                .addIdToImageMapping("codex", image(R.drawable.logo_codex))
                .addIdToImageMapping("agy", image(R.drawable.logo_agy))
                .addIdToImageMapping(FORK, image(R.drawable.ic_fork))
                .build();
        return CallbackToFutureAdapter.getFuture(completer -> {
            completer.set(resources);
            return "Turzx tile resources";
        });
    }

    @Override
    protected void onTileAddEvent(@NonNull TileAddEvent request) {
        WatchStore.hydrate(this);
        WatchStore.requestRefresh(this, false);
    }

    @Override
    protected void onTileEnterEvent(@NonNull TileEnterEvent request) {
        var reading = WatchStore.read(this);
        if (WatchLink.PAUSED.equals(reading.state()) || WatchLink.UNPAIRED.equals(reading.state())) {
            return;
        }
        long age = EventLog.age(reading.fetchedAt());
        boolean old = reading.snapshot() == null || reading.stale()
                || age < 0 || age >= RefreshCadence.ON_LOOK_FRESH_MILLIS;
        EventLog.log(this, "watch", "tile.enter", "tile", showsAgents() ? "agents" : "usage",
                "age_ms", age, "old", old);
        if (old) {
            WatchStore.requestViewRefresh(this);
        }
    }

    private static ImageResource image(int resource) {
        return new ImageResource.Builder().setAndroidResourceByResId(
                new AndroidImageResourceByResId.Builder().setResourceId(resource).build()).build();
    }
}
