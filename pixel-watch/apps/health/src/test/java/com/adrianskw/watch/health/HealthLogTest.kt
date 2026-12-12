package com.adrianskw.watch.health

import org.json.JSONObject
import org.junit.Assert.assertArrayEquals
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

    @Test
    fun heartRateRangesOnlyIncludeBucketsWithMeasurements() {
        val day = Day(LocalDate.parse("2026-12-05"))
        assertNull(day.hrRange())
        for ((bucket, low, high) in listOf(Triple(40, 62, 75), Triple(43, 58, 79), Triple(47, 65, 108))) {
            day.hrMin[bucket] = low
            day.hrMax[bucket] = high
            day.hrN[bucket] = 2
        }
        day.hrMin[41] = 30
        day.hrMax[41] = 200
        assertNull(day.hourHr(9))
        assertEquals(58..79, day.hourHr(10))
        assertEquals(65..108, day.hourHr(11))
        assertEquals(58..108, day.hrRange())
    }

    @Test
    fun encodeDecodeRoundTripAndFirstHourPreserveAllFields() {
        val date = LocalDate.parse("2026-12-06")
        val day = Day(date = date, lastMove = 1_764_600_500_000L, since = at("2026-12-06", "09:15", -8).toEpochMilli(), asleep = false)
        day.steps[37] = 120
        day.hrMin[37] = 55
        day.hrMax[37] = 92
        day.hrSum[37] = 147
        day.hrN[37] = 2

        val restored = HealthLog.decode(JSONObject(HealthLog.encode(day).toString()))
        assertEquals(date, restored.date)
        assertArrayEquals(day.steps, restored.steps)
        assertArrayEquals(day.hrMin, restored.hrMin)
        assertArrayEquals(day.hrMax, restored.hrMax)
        assertArrayEquals(day.hrSum, restored.hrSum)
        assertArrayEquals(day.hrN, restored.hrN)
        assertEquals(day.lastMove, restored.lastMove)
        assertEquals(day.since, restored.since)
        assertEquals(day.asleep, restored.asleep)
        assertEquals(9, restored.firstHour(la))
        assertEquals(24, Day(date).firstHour(la))
    }

    @Test
    fun tilePermissionsUseBodySensorsBeforeApi36AndReadHeartRateFromApi36() {
        assertEquals(
            listOf("android.permission.ACTIVITY_RECOGNITION", "android.permission.BODY_SENSORS"),
            tilePermissionsForSdk(35),
        )
        assertEquals(
            listOf("android.permission.ACTIVITY_RECOGNITION", "android.permission.health.READ_HEART_RATE"),
            tilePermissionsForSdk(36),
        )
        assertEquals(null, backgroundPermissionForSdk(32))
        assertEquals("android.permission.BODY_SENSORS_BACKGROUND", backgroundPermissionForSdk(34))
        assertEquals("android.permission.health.READ_HEALTH_DATA_IN_BACKGROUND", backgroundPermissionForSdk(36))
    }

    @Test
    fun resolveDayCarriesYesterdayAsleepAcrossMidnightAndSplitsStepIntervalsAcrossHours() {
        val yesterday = LocalDate.parse("2026-12-05")
        val today = LocalDate.parse("2026-12-06")
        val sleeping = Day(yesterday, asleep = true)
        val rolled = HealthLog.resolveDay(sleeping, today)
        assertEquals(today, rolled.date)
        assertEquals(true, rolled.asleep)

        val staleDay = Day(yesterday.minusDays(2), asleep = true)
        assertEquals(false, HealthLog.resolveDay(staleDay, today).asleep)

        val day = Day(today)
        day.addSteps(10, 0, 1_000L)
        day.addSteps(10, -5, 1_000L)
        assertEquals(0, day.steps[10])

        val touched = day.addStepInterval(
            at("2026-12-06", "09:45", -8),
            at("2026-12-06", "10:15", -8),
            200,
            la,
        )
        assertEquals(true, touched)
        assertEquals(100, day.hourSteps(9))
        assertEquals(100, day.hourSteps(10))
    }
}
