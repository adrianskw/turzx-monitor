package com.adrianskw.watch.launcher

import androidx.concurrent.futures.CallbackToFutureAdapter
import androidx.wear.protolayout.ActionBuilders
import androidx.wear.protolayout.LayoutElementBuilders
import androidx.wear.protolayout.ModifiersBuilders
import androidx.wear.protolayout.ResourceBuilders
import androidx.wear.protolayout.TimelineBuilders
import androidx.wear.protolayout.material3.MaterialScope
import androidx.wear.protolayout.material3.buttonGroup
import androidx.wear.protolayout.material3.materialScope
import androidx.wear.protolayout.material3.primaryLayout
import androidx.wear.protolayout.material3.text
import androidx.wear.protolayout.material3.textButton
import androidx.wear.protolayout.types.layoutString
import androidx.wear.tiles.RequestBuilders
import androidx.wear.tiles.TileBuilders
import androidx.wear.tiles.TileService
import com.google.common.util.concurrent.ListenableFuture
import java.util.concurrent.Executors

private const val RESOURCES_VERSION = "1"
private const val TILE_SLOTS = 4

/** Up to four favorite apps as one-tap buttons. Edit FAVORITES in Favorites.kt. */
class FavoritesTileService : TileService() {
    private val io = Executors.newSingleThreadExecutor()

    override fun onTileRequest(
        requestParams: RequestBuilders.TileRequest,
    ): ListenableFuture<TileBuilders.Tile> = CallbackToFutureAdapter.getFuture { completer ->
        io.execute {
            runCatching {
                val favorites = loadTileApps(this).filter { it.favorite }.take(TILE_SLOTS)
                val layout = materialScope(this, requestParams.deviceConfiguration) {
                    primaryLayout(
                        titleSlot = { text("Favorites".layoutString) },
                        mainSlot = {
                            if (favorites.isEmpty()) {
                                text("Add apps in Favorites.kt".layoutString)
                            } else {
                                buttonGroup {
                                    favorites.forEach { app ->
                                        buttonGroupItem { appButton(app) }
                                    }
                                }
                            }
                        },
                    )
                }
                TileBuilders.Tile.Builder()
                    .setResourcesVersion(RESOURCES_VERSION)
                    .setTileTimeline(TimelineBuilders.Timeline.fromLayoutElement(layout))
                    .build()
            }.onSuccess { completer.set(it) }
                .onFailure { completer.setException(it) }
        }
        "favorites tile"
    }

    override fun onTileResourcesRequest(
        requestParams: RequestBuilders.ResourcesRequest,
    ): ListenableFuture<ResourceBuilders.Resources> = CallbackToFutureAdapter.getFuture { completer ->
        completer.set(ResourceBuilders.Resources.Builder().setVersion(RESOURCES_VERSION).build())
        "favorites resources"
    }

    override fun onDestroy() {
        io.shutdown()
        super.onDestroy()
    }
}

private fun MaterialScope.appButton(app: TileApp): LayoutElementBuilders.LayoutElement {
    val launch = ActionBuilders.LaunchAction.Builder()
        .setAndroidActivity(
            ActionBuilders.AndroidActivity.Builder()
                .setPackageName(app.component.packageName)
                .setClassName(app.component.className)
                .build(),
        )
        .build()
    val clickable = ModifiersBuilders.Clickable.Builder()
        .setId(app.component.flattenToShortString())
        .setOnClick(launch)
        .build()
    return textButton(
        onClick = clickable,
        labelContent = { text(app.label.take(2).layoutString) },
    )
}
