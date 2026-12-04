package com.adrianskw.watch.weather

import android.content.ComponentName
import androidx.concurrent.futures.CallbackToFutureAdapter
import androidx.wear.protolayout.ActionBuilders
import androidx.wear.protolayout.DimensionBuilders.dp
import androidx.wear.protolayout.DimensionBuilders.expand
import androidx.wear.protolayout.LayoutElementBuilders
import androidx.wear.protolayout.LayoutElementBuilders.LayoutElement
import androidx.wear.protolayout.ModifiersBuilders
import androidx.wear.protolayout.ResourceBuilders
import androidx.wear.protolayout.TimelineBuilders
import androidx.wear.protolayout.layout.column
import androidx.wear.protolayout.layout.row
import androidx.wear.protolayout.layout.spacer
import androidx.wear.protolayout.material3.MaterialScope
import androidx.wear.protolayout.material3.Typography
import androidx.wear.protolayout.material3.icon
import androidx.wear.protolayout.material3.materialScope
import androidx.wear.protolayout.material3.primaryLayout
import androidx.wear.protolayout.material3.text
import androidx.wear.protolayout.types.LayoutColor
import androidx.wear.protolayout.types.layoutString
import androidx.wear.tiles.RequestBuilders
import androidx.wear.tiles.TileBuilders
import androidx.wear.tiles.TileService
import com.google.common.util.concurrent.ListenableFuture
import java.util.concurrent.Executors

private const val RESOURCES_VERSION = "1"
private const val FRESHNESS_MS = 30 * 60_000L
private const val RETRY_FRESHNESS_MS = 5 * 60_000L

/**
 * Weather at a glance: now (icon, temperature, today's high/low), the next hours in
 * 2-hour steps, and the next three days. Tap for the full forecast app.
 */
class WeatherTileService : TileService() {
    private val io = Executors.newSingleThreadExecutor()

    override fun onTileRequest(requestParams: RequestBuilders.TileRequest): ListenableFuture<TileBuilders.Tile> =
        CallbackToFutureAdapter.getFuture { done ->
            io.execute {
                runCatching { done.set(tile(requestParams)) }.onFailure { done.setException(it) }
            }
            "weather tile"
        }

    private fun tile(requestParams: RequestBuilders.TileRequest): TileBuilders.Tile {
        val forecast = Weather.get(this)
        val open = launch(ComponentName(this, MainActivity::class.java))
        val layout = materialScope(this, requestParams.deviceConfiguration) {
            if (forecast == null) {
                primaryLayout(
                    titleSlot = { text("Weather".layoutString) },
                    mainSlot = {
                        text(
                            (if (Weather.hasLocation(this@WeatherTileService)) "No connection" else "Tap to set location").layoutString,
                            typography = Typography.BODY_MEDIUM,
                            maxLines = 2,
                        )
                    },
                    onClick = open,
                )
            } else {
                primaryLayout(
                    titleSlot = { text(label(forecast.code).layoutString) },
                    mainSlot = { body(forecast) },
                    onClick = open,
                )
            }
        }
        return TileBuilders.Tile.Builder()
            .setResourcesVersion(RESOURCES_VERSION)
            .setFreshnessIntervalMillis(if (forecast == null) RETRY_FRESHNESS_MS else FRESHNESS_MS)
            .setTileTimeline(TimelineBuilders.Timeline.fromLayoutElement(layout))
            .build()
    }

    private fun MaterialScope.body(f: Forecast): LayoutElement {
        val now = row(
            icon(icon(f.code, f.isDay), width = dp(32f), height = dp(32f), tintColor = LayoutColor(ACCENT)),
            spacer(width = dp(8f)),
            text(deg(f.temp).layoutString, typography = Typography.NUMERAL_SMALL, color = LayoutColor(WHITE)),
            spacer(width = dp(10f)),
            column(
                text("↑${f.high}".layoutString, typography = Typography.LABEL_MEDIUM, color = LayoutColor(WARM)),
                text("↓${f.low}".layoutString, typography = Typography.LABEL_MEDIUM, color = LayoutColor(COOL)),
                horizontalAlignment = LayoutElementBuilders.HORIZONTAL_ALIGN_START,
            ),
            verticalAlignment = LayoutElementBuilders.VERTICAL_ALIGN_CENTER,
        )
        val hours = f.hours.filterIndexed { i, _ -> i % 2 == 0 }.take(5).map {
            cell(hourLabel(it.time), icon(it.code, it.isDay), deg(it.temp))
        }
        val days = f.days.drop(1).take(3).map {
            cell(dayLabel(it.date), icon(it.code), deg(it.high), deg(it.low))
        }
        return column(
            now,
            spacer(height = dp(4f)),
            row(*hours.toTypedArray(), width = expand()),
            spacer(height = dp(4f)),
            row(*days.toTypedArray(), width = expand()),
            width = expand(),
        )
    }

    /** One forecast column: label, icon, temperature (days: high white, low grey). Equal widths, so columns line up. */
    private fun MaterialScope.cell(label: String, iconId: String, value: String, low: String? = null): LayoutElement =
        column(
            text(label.layoutString, typography = Typography.LABEL_SMALL, color = LayoutColor(MUTED)),
            icon(iconId, width = dp(18f), height = dp(18f), tintColor = LayoutColor(ACCENT)),
            if (low == null) {
                text(value.layoutString, typography = Typography.LABEL_SMALL, color = LayoutColor(WHITE))
            } else {
                row(
                    text(value.layoutString, typography = Typography.LABEL_SMALL, color = LayoutColor(WHITE)),
                    spacer(width = dp(4f)),
                    text(low.layoutString, typography = Typography.LABEL_SMALL, color = LayoutColor(MUTED)),
                )
            },
            width = expand(),
        )

    override fun onTileResourcesRequest(requestParams: RequestBuilders.ResourcesRequest): ListenableFuture<ResourceBuilders.Resources> =
        CallbackToFutureAdapter.getFuture { done ->
            val res = ResourceBuilders.Resources.Builder().setVersion(RESOURCES_VERSION)
            for ((name, id) in ICONS) {
                res.addIdToImageMapping(
                    name,
                    ResourceBuilders.ImageResource.Builder()
                        .setAndroidResourceByResId(ResourceBuilders.AndroidImageResourceByResId.Builder().setResourceId(id).build())
                        .build(),
                )
            }
            done.set(res.build())
            "weather resources"
        }

    override fun onDestroy() {
        io.shutdown()
        super.onDestroy()
    }
}

private const val WHITE = 0xFFFFFFFF.toInt()

private fun launch(component: ComponentName): ModifiersBuilders.Clickable =
    ModifiersBuilders.Clickable.Builder()
        .setId("open")
        .setOnClick(
            ActionBuilders.LaunchAction.Builder()
                .setAndroidActivity(
                    ActionBuilders.AndroidActivity.Builder()
                        .setPackageName(component.packageName)
                        .setClassName(component.className)
                        .build(),
                )
                .build(),
        )
        .build()
