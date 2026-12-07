package com.adrianskw.watch.health

import android.content.Context
import androidx.core.content.edit
import org.json.JSONArray
import org.json.JSONObject
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId

/** Buckets per day: 15 minutes each. The tile groups them into hours. */
const val BUCKETS = 96

/** Hours that count toward "active hours" (Fitbit's rule: 250+ steps in the hour). */
val WAKING_HOURS = 8 until 21
const val ACTIVE_HOUR_STEPS = 250

/** A 15-minute bucket counts as "moving" once it reaches this many steps. */
const val MOVE_STEPS = 40

/**
 * The 15-minute bucket of [date] that [t] falls in, by the local clock, or null on another day.
 * Local hours and minutes, not milliseconds since midnight: on a daylight-saving day the
 * buckets still line up with the clock (the skipped hour stays empty, the repeated one shares).
 */
fun bucketOf(t: Instant, date: LocalDate, zone: ZoneId): Int? {
    val zdt = t.atZone(zone)
    if (zdt.toLocalDate() != date) return null
    return (zdt.hour * 4 + zdt.minute / 15).takeIf { it in 0 until BUCKETS }
}

/** Today's heart rate and steps in 15-minute buckets, plus when you last moved. */
data class Day(
    val date: LocalDate,
    val steps: IntArray = IntArray(BUCKETS),
    val hrMin: IntArray = IntArray(BUCKETS),
    val hrMax: IntArray = IntArray(BUCKETS),
    val hrSum: IntArray = IntArray(BUCKETS),
    val hrN: IntArray = IntArray(BUCKETS),
    var lastMove: Long = 0, // epoch ms; 0 = not seen yet today
    var since: Long = 0, // first data today
    var asleep: Boolean = false,
) {
    /** Adds a step batch ending at [end] (epoch ms) to bucket [b]; a full bucket is moving. */
    fun addSteps(b: Int, n: Int, end: Long) {
        steps[b] += n
        if (steps[b] >= MOVE_STEPS) lastMove = maxOf(lastMove, end)
    }

    fun hourSteps(h: Int) = (h * 4 until h * 4 + 4).sumOf { steps[it] }
    fun hourHr(h: Int): IntRange? {
        val idx = (h * 4 until h * 4 + 4).filter { hrN[it] > 0 }
        if (idx.isEmpty()) return null
        return idx.minOf { hrMin[it] }..idx.maxOf { hrMax[it] }
    }
    /** First hour with recorded data; earlier hours are unknown, not idle. */
    fun firstHour(zone: ZoneId = ZoneId.systemDefault()): Int =
        if (since == 0L) 24 else Instant.ofEpochMilli(since).atZone(zone).hour

    fun hrRange(): IntRange? {
        val idx = (0 until BUCKETS).filter { hrN[it] > 0 }
        if (idx.isEmpty()) return null
        return idx.minOf { hrMin[it] }..idx.maxOf { hrMax[it] }
    }
}

object HealthLog {
    private const val PREFS = "log"
    private val zone get() = ZoneId.systemDefault()

    @Synchronized
    fun today(context: Context): Day {
        val today = LocalDate.now(zone)
        val json = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).getString("day", null)
        val day = json?.let { runCatching { decode(JSONObject(it)) }.getOrNull() }
        return if (day?.date == today) day else Day(today)
    }

    @Synchronized
    fun update(context: Context, block: Day.(bucketOf: (Instant) -> Int?) -> Unit) {
        val day = today(context)
        day.block { t -> bucketOf(t, day.date, zone) }
        context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit { putString("day", encode(day).toString()) }
    }

    internal fun encode(d: Day) = JSONObject()
        .put("date", d.date.toString())
        .put("steps", JSONArray(d.steps.toList())).put("hrMin", JSONArray(d.hrMin.toList()))
        .put("hrMax", JSONArray(d.hrMax.toList())).put("hrSum", JSONArray(d.hrSum.toList()))
        .put("hrN", JSONArray(d.hrN.toList()))
        .put("lastMove", d.lastMove).put("since", d.since).put("asleep", d.asleep)

    internal fun decode(o: JSONObject): Day {
        fun ints(key: String) = o.getJSONArray(key).let { a -> IntArray(BUCKETS) { a.optInt(it) } }
        return Day(
            date = LocalDate.parse(o.getString("date")),
            steps = ints("steps"), hrMin = ints("hrMin"), hrMax = ints("hrMax"),
            hrSum = ints("hrSum"), hrN = ints("hrN"),
            lastMove = o.optLong("lastMove"), since = o.optLong("since"), asleep = o.optBoolean("asleep"),
        )
    }
}
