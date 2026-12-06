package com.adrianskw.watch.health

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import java.time.LocalDate
import java.time.LocalDateTime
import java.time.ZoneId
import java.time.ZoneOffset

class HealthLogTest {
    private val la = ZoneId.of("America/Los_Angeles")

    private fun at(date: String, time: String, offset: Int) =
        LocalDateTime.parse("${date}T$time").toInstant(ZoneOffset.ofHours(offset))

    @Test
    fun bucketsFollowTheLocalClockOnDaylightSavingDays() {
        // 2026-03-08: 02:00 PST jumps to 03:00 PDT. Milliseconds since midnight would put 03:00
        // in bucket 8 (the 02:00 slot); the clock says bucket 12.
        val spring = LocalDate.parse("2026-03-08")
        assertEquals(4, bucketOf(at("2026-03-08", "01:00", -8), spring, la))
        assertEquals(12, bucketOf(at("2026-03-08", "03:00", -7), spring, la))
        assertEquals(95, bucketOf(at("2026-03-08", "23:59", -7), spring, la))
        // 2026-11-01: 01:00-02:00 happens twice; both share the 01:00 buckets, 02:00 stays 8.
        val fall = LocalDate.parse("2026-11-01")
        assertEquals(4, bucketOf(at("2026-11-01", "01:00", -7), fall, la))
        assertEquals(4, bucketOf(at("2026-11-01", "01:00", -8), fall, la))
        assertEquals(8, bucketOf(at("2026-11-01", "02:00", -8), fall, la))
        assertEquals(95, bucketOf(at("2026-11-01", "23:59", -8), fall, la))
    }

    @Test
    fun anotherDayHasNoBucket() {
        val day = LocalDate.parse("2026-12-05")
        assertEquals(0, bucketOf(at("2026-12-05", "00:00", -8), day, la))
        assertNull("yesterday's late batch", bucketOf(at("2026-12-04", "23:59", -8), day, la))
        assertNull("tomorrow", bucketOf(at("2026-12-06", "00:00", -8), day, la))
    }

    @Test
    fun aBucketCountsAsMovingOnceItReachesFortySteps() {
        val day = Day(LocalDate.parse("2026-12-05"))
        day.addSteps(40, 25, 1_000)
        assertEquals("25 steps is shuffling", 0, day.lastMove)
        day.addSteps(40, 15, 2_000)
        assertEquals("the batch that fills the bucket", 2_000, day.lastMove)
        day.addSteps(41, 39, 3_000)
        assertEquals(2_000, day.lastMove)
        day.addSteps(40, 5, 1_500)
        assertEquals("a late batch never moves it back", 2_000, day.lastMove)
        assertEquals(84, day.hourSteps(10))
    }
}
