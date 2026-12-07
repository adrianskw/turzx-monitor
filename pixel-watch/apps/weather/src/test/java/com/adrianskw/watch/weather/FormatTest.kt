package com.adrianskw.watch.weather

import org.junit.Assert.assertEquals
import org.junit.Test
import java.time.LocalDate
import java.util.Locale

class FormatTest {
    @Test
    fun formatHourCoversTwelveAndTwentyFourHourWatches() {
        assertEquals("12a", formatHour(0, is24Hour = false))
        assertEquals("7a", formatHour(7, is24Hour = false))
        assertEquals("12p", formatHour(12, is24Hour = false))
        assertEquals("7p", formatHour(19, is24Hour = false))
        assertEquals("00", formatHour(0, is24Hour = true))
        assertEquals("19", formatHour(19, is24Hour = true))
        assertEquals("23", formatHour(23, is24Hour = true))
    }

    @Test
    fun dayLabelFormatsTodayShortAndFullWeekdays() {
        val today = LocalDate.of(2026, 12, 6) // Sunday
        assertEquals("Today", dayLabel(today, short = true, today = today, locale = Locale.US))
        assertEquals("Mon", dayLabel(today.plusDays(1), short = true, today = today, locale = Locale.US))
        assertEquals("Monday", dayLabel(today.plusDays(1), short = false, today = today, locale = Locale.US))
    }

    @Test
    fun degreeStringAndPaletteConstantsMatchWatchStyle() {
        assertEquals("72°", deg(72))
        assertEquals("-4°", deg(-4))
        assertEquals(0xFFF6A38E.toInt(), WARM)
        assertEquals(0xFF8AB4F8.toInt(), COOL)
        assertEquals(0xFFFFB27A.toInt(), ACCENT)
    }
}
