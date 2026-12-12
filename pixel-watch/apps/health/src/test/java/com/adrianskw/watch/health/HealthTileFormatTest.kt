package com.adrianskw.watch.health

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.time.LocalDate
import java.time.LocalDateTime
import java.time.ZoneOffset

class HealthTileFormatTest {
    private fun millis(hour: Int, minute: Int = 0): Long =
        LocalDateTime.of(2026, 12, 6, hour, minute).toInstant(ZoneOffset.UTC).toEpochMilli()

    @Test
    fun collectingAsleepAndMovingStatesFormatWithoutSedentaryWarning() {
        val date = LocalDate.of(2026, 12, 6)
        assertEquals(SedentarySummary("Collecting data…", warn = false),
            sedentarySummary(Day(date), millis(10), 10, ZoneOffset.UTC))

        val asleep = Day(date, since = millis(8), lastMove = millis(8), asleep = true)
        assertEquals(SedentarySummary("Asleep  ·  0 of 2 hrs active", warn = false),
            sedentarySummary(asleep, millis(10), 10, ZoneOffset.UTC))

        val midnightAsleep = Day(date, since = 0L, asleep = true)
        assertEquals(SedentarySummary("Asleep", warn = false),
            sedentarySummary(midnightAsleep, millis(0, 5), 0, ZoneOffset.UTC))

        val moving = Day(date, since = millis(8), lastMove = millis(10, 12))
        assertEquals(SedentarySummary("Moving  ·  0 of 2 hrs active", warn = false),
            sedentarySummary(moving, millis(10, 15), 10, ZoneOffset.UTC))
    }

    @Test
    fun stillDurationCountsActiveHoursAndWarnsAfterOneHourDuringWakingHours() {
        val date = LocalDate.of(2026, 12, 6)
        val day = Day(date, since = millis(8))
        day.steps[8 * 4] = 260 // hour 8 is active (>= 250)
        day.steps[9 * 4] = 80  // hour 9 is inactive
        // Before any MOVE_STEPS batch, lastMove == 0 -> uses `since` with '+' suffix and warns >= 60m in waking hours.
        val beforeFirstMove = sedentarySummary(day, millis(10, 5), 10, ZoneOffset.UTC)
        assertEquals("Still 2h 5m+  ·  1 of 2 hrs active", beforeFirstMove.text)
        assertTrue(beforeFirstMove.warn)

        // With lastMove 45 minutes ago, no warning yet; after waking hours (22:00), no warning either.
        day.lastMove = millis(9, 20)
        val underHour = sedentarySummary(day, millis(10, 5), 10, ZoneOffset.UTC)
        assertEquals("Still 45m  ·  1 of 2 hrs active", underHour.text)
        assertFalse(underHour.warn)

        val night = sedentarySummary(day, millis(22, 0), 22, ZoneOffset.UTC)
        assertFalse(night.warn)
    }
}
