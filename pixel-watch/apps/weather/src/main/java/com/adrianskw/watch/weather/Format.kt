package com.adrianskw.watch.weather

import android.content.Context
import android.text.format.DateFormat
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import java.time.format.TextStyle
import java.util.Locale

internal fun formatHour(hour: Int, is24Hour: Boolean): String {
    if (is24Hour) return "%02d".format(hour)
    val h12 = if (hour % 12 == 0) 12 else hour % 12
    return "$h12${if (hour < 12) "a" else "p"}"
}

/** "7p" / "12a", or "19" on a 24-hour watch. */
fun Context.hourLabel(t: Instant): String =
    formatHour(t.atZone(ZoneId.systemDefault()).hour, DateFormat.is24HourFormat(this))

fun dayLabel(
    date: LocalDate,
    short: Boolean = true,
    today: LocalDate = LocalDate.now(),
    locale: Locale = Locale.getDefault(),
): String = when (date) {
    today -> "Today"
    else -> date.dayOfWeek.getDisplayName(if (short) TextStyle.SHORT else TextStyle.FULL, locale)
}

fun deg(t: Int) = "$t°"

// One fixed color per meaning, shared by tile and app.
const val WARM = 0xFFF6A38E.toInt() // highs
const val COOL = 0xFF8AB4F8.toInt() // lows, rain chance
const val ACCENT = 0xFFFFB27A.toInt() // icons (matches the Slate face's Ember accent)
const val MUTED = 0xFF9AA0A6.toInt()
