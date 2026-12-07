package com.adrianskw.watch.health

import android.annotation.SuppressLint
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
import androidx.wear.protolayout.TypeBuilders.StringLayoutConstraint
import androidx.wear.protolayout.expression.DynamicBuilders.DynamicInt32
import androidx.wear.protolayout.expression.DynamicBuilders.DynamicString
import androidx.wear.protolayout.expression.PlatformHealthSources
import androidx.wear.protolayout.layout.box
import androidx.wear.protolayout.layout.column
import androidx.wear.protolayout.layout.row
import androidx.wear.protolayout.layout.spacer
import androidx.wear.protolayout.material3.MaterialScope
import androidx.wear.protolayout.material3.Typography
import androidx.wear.protolayout.material3.materialScope
import androidx.wear.protolayout.material3.primaryLayout
import androidx.wear.protolayout.material3.text
import androidx.wear.protolayout.modifiers.LayoutModifier
import androidx.wear.protolayout.modifiers.background
import androidx.wear.protolayout.modifiers.clip
import java.time.Instant
import java.time.ZoneId
import androidx.wear.protolayout.types.LayoutColor
import androidx.wear.protolayout.types.LayoutString
import androidx.wear.protolayout.types.layoutString
import androidx.wear.tiles.RequestBuilders
import androidx.wear.tiles.TileBuilders
import androidx.wear.tiles.TileService
import com.google.common.util.concurrent.ListenableFuture
import java.time.LocalTime

private const val RESOURCES_VERSION = "1"
private const val FRESHNESS_MS = 15 * 60_000L

// One fixed color per metric (the turzx rule); grey marks sedentary hours.
private val HR = LayoutColor(0xFFF28B82.toInt())
private val STEPS = LayoutColor(0xFF81C995.toInt())
private val SITTING = LayoutColor(0xFF5F6368.toInt())
private val TRACK = LayoutColor(0xFF2A2C2E.toInt())
private val MUTED = LayoutColor(0xFF9AA0A6.toInt())
private val WARN = LayoutColor(0xFFFDD663.toInt())

private const val BAR_W = 5f
private const val BAR_GAP = 2f
private const val CHART_W = 24 * BAR_W + 23 * BAR_GAP
private const val CHART_H = 22f

/**
 * Today's heart rate and steps: live numbers on the left, an hour-by-hour chart on the right
 * (heart rate as min-max range bars, steps as totals with sitting hours greyed), and a
 * sedentary line underneath. Charts come from [HealthLog]; the big numbers are live bindings.
 */
class HealthTileService : TileService() {

    // The live heart rate and steps are read only when missingPermissions() is empty;
    // lint can't see through that check.
    @SuppressLint("MissingPermission")
    override fun onTileRequest(requestParams: RequestBuilders.TileRequest): ListenableFuture<TileBuilders.Tile> =
        CallbackToFutureAdapter.getFuture { done ->
            val open = launch(ComponentName(this, MainActivity::class.java), "open")
            val needsSetup = missingPermissions().isNotEmpty()
            val day = HealthLog.today(this)
            if (!needsSetup) flush() // new data triggers another tile update
            val layout = materialScope(this, requestParams.deviceConfiguration) {
                primaryLayout(
                    titleSlot = { text("Today".layoutString) },
                    mainSlot = {
                        if (needsSetup) {
                            text("Tap to allow heart rate and activity".layoutString, typography = Typography.BODY_MEDIUM, maxLines = 3)
                        } else {
                            column(
                                metric(
                                    value = live(PlatformHealthSources.heartRateBpm().asInt().format(), "000"),
                                    unit = "bpm",
                                    note = day.hrRange()?.let { "${it.first}–${it.last}" } ?: "",
                                    color = HR,
                                    chart = hrChart(day),
                                ),
                                spacer(height = dp(6f)),
                                metric(
                                    value = live(PlatformHealthSources.dailySteps().format(DynamicInt32.IntFormatter.Builder().setGroupingUsed(true).build()), "00,000"),
                                    unit = "steps",
                                    note = "",
                                    color = STEPS,
                                    chart = stepsChart(day),
                                ),
                                spacer(height = dp(6f)),
                                sedentary(day),
                                width = expand(),
                            )
                        }
                    },
                    onClick = open,
                )
            }
            done.set(
                TileBuilders.Tile.Builder()
                    .setResourcesVersion(RESOURCES_VERSION)
                    .setFreshnessIntervalMillis(FRESHNESS_MS)
                    .setTileTimeline(TimelineBuilders.Timeline.fromLayoutElement(layout))
                    .build(),
            )
            "health tile"
        }

    override fun onTileResourcesRequest(requestParams: RequestBuilders.ResourcesRequest): ListenableFuture<ResourceBuilders.Resources> =
        CallbackToFutureAdapter.getFuture { done ->
            done.set(ResourceBuilders.Resources.Builder().setVersion(RESOURCES_VERSION).build())
            "health resources"
        }
}

/** "96 ........ bpm  58–131" over a full-width hourly chart (live value left, labels right-aligned). */
private fun MaterialScope.metric(value: LayoutString, unit: String, note: String, color: LayoutColor, chart: LayoutElement) =
    column(
        row(
            text(value, typography = Typography.NUMERAL_EXTRA_SMALL, color = color),
            spacer(width = expand()),
            text((if (note.isEmpty()) unit else "$unit  $note").layoutString, typography = Typography.LABEL_SMALL, color = MUTED),
            width = dp(CHART_W),
            verticalAlignment = LayoutElementBuilders.VERTICAL_ALIGN_BOTTOM,
        ),
        spacer(height = dp(3f)),
        chart,
    )

/** Hourly min-max bars, scaled to the day's own range (with a little padding). */
private fun hrChart(day: Day): LayoutElement {
    val range = day.hrRange()
    val lo = ((range?.first ?: 60) - 5).coerceAtMost(55)
    val hi = ((range?.last ?: 100) + 5).coerceAtLeast(105)
    return chart { h ->
        val r = day.hourHr(h) ?: return@chart null
        val bottom = (r.first - lo).toFloat() / (hi - lo)
        val top = (r.last - lo).toFloat() / (hi - lo)
        Bar(bottom, top, HR)
    }
}

/** Hourly step totals; finished waking hours under 250 steps are grey (only hours we recorded). */
private fun stepsChart(day: Day): LayoutElement {
    val now = LocalTime.now().hour
    val first = day.firstHour()
    val max = (0 until 24).maxOf { day.hourSteps(it) }.coerceAtLeast(1000)
    return chart { h ->
        if (h > now) return@chart null
        val n = day.hourSteps(h)
        val sitting = h in WAKING_HOURS && h in first until now && n < ACTIVE_HOUR_STEPS
        if (n == 0 && !sitting) return@chart null
        Bar(0f, n.toFloat() / max, if (sitting) SITTING else STEPS)
    }
}

private class Bar(val bottom: Float, val top: Float, val color: LayoutColor)

/** 24 columns, one per hour from midnight; empty hours show a faint dot on the baseline. */
private fun chart(bar: (Int) -> Bar?): LayoutElement {
    val cols = (0 until 24).flatMap { h ->
        val b = bar(h)
        val col = if (b == null) {
            dot(if (h % 6 == 0) SITTING else TRACK) // brighter dots at 12a, 6a, 12p, 6p
        } else {
            val bottom = (b.bottom * CHART_H).coerceIn(0f, CHART_H - 3f)
            val height = ((b.top - b.bottom) * CHART_H).coerceIn(3f, CHART_H - bottom)
            column(
                spacer(width = dp(BAR_W), height = dp(height), modifier = LayoutModifier.background(b.color).clip(BAR_W / 2)),
                spacer(height = dp(bottom)),
            )
        }
        listOfNotNull(
            box(col, width = dp(BAR_W), height = dp(CHART_H), verticalAlignment = LayoutElementBuilders.VERTICAL_ALIGN_BOTTOM),
            if (h < 23) spacer(width = dp(BAR_GAP)) else null,
        )
    }
    return row(*cols.toTypedArray())
}

private fun dot(color: LayoutColor) =
    spacer(width = dp(BAR_W), height = dp(BAR_W), modifier = LayoutModifier.background(color).clip(BAR_W / 2))

/** "Still 42m · 6 of 9 hrs active" — amber after an hour without moving. */
internal data class SedentarySummary(val text: String, val warn: Boolean)

internal fun sedentarySummary(
    day: Day,
    nowMillis: Long,
    nowHour: Int,
    zone: ZoneId = ZoneId.systemDefault(),
): SedentarySummary {
    val first = day.firstHour(zone)
    val doneHours = WAKING_HOURS.filter { it in first until nowHour }
    val active = doneHours.count { day.hourSteps(it) >= ACTIVE_HOUR_STEPS }
    // Without a walk since recording began, the streak is "at least" since then.
    val from = if (day.lastMove > 0) day.lastMove else day.since
    val plus = if (day.lastMove > 0) "" else "+"
    val stillMin = maxOf(0, ((nowMillis - from) / 60_000).toInt())
    val still = when {
        day.since == 0L -> "Collecting data…"
        day.asleep -> "Asleep"
        stillMin < 5 && plus.isEmpty() -> "Moving"
        stillMin < 60 -> "Still ${stillMin}m$plus"
        else -> "Still ${stillMin / 60}h ${stillMin % 60}m$plus"
    }
    val hours = if (doneHours.isEmpty()) "" else "  ·  $active of ${doneHours.size} hrs active"
    val warn = day.since > 0L && stillMin >= 60 && !day.asleep && nowHour in WAKING_HOURS
    return SedentarySummary("$still$hours", warn)
}

/** "Still 42m · 6 of 9 hrs active" — amber after an hour without moving. */
private fun MaterialScope.sedentary(day: Day): LayoutElement {
    val now = LocalTime.now()
    val summary = sedentarySummary(day, System.currentTimeMillis(), now.hour)
    return text(summary.text.layoutString, typography = Typography.LABEL_SMALL, color = if (summary.warn) WARN else MUTED)
}

private fun live(value: DynamicString, widest: String) =
    LayoutString(
        "--",
        value,
        StringLayoutConstraint.Builder(widest).setAlignment(LayoutElementBuilders.TEXT_ALIGN_START).build(),
    )

private fun launch(component: ComponentName, id: String): ModifiersBuilders.Clickable =
    ModifiersBuilders.Clickable.Builder()
        .setId(id)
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
