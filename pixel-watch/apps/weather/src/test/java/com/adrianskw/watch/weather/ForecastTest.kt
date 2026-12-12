package com.adrianskw.watch.weather

import org.json.JSONArray
import org.json.JSONException
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId

class ForecastTest {
    private val zone = ZoneId.of("America/Los_Angeles")
    private fun midnight(date: String) = LocalDate.parse(date).atStartOfDay(zone).toEpochSecond()

    /** Two days of Open-Meteo answer (unixtime), hourly at 18:00 and 19:00 of the first. */
    private val answer = JSONObject()
        .put("fetched_at", 1L)
        .put("current", JSONObject().put("temperature_2m", 55.6).put("weather_code", 3).put("is_day", 0))
        .put("hourly", JSONObject()
            .put("time", JSONArray(listOf(midnight("2026-12-05") + 18 * 3600, midnight("2026-12-05") + 19 * 3600)))
            .put("temperature_2m", JSONArray(listOf(54.0, 51.4)))
            .put("weather_code", JSONArray(listOf(0, 61)))
            .put("is_day", JSONArray(listOf(0, 0)))
            .put("precipitation_probability", JSONArray(listOf(0, 40))))
        .put("daily", JSONObject()
            .put("time", JSONArray(listOf(midnight("2026-12-05"), midnight("2026-12-06"))))
            .put("weather_code", JSONArray(listOf(2, 63)))
            .put("temperature_2m_max", JSONArray(listOf(64.4, 59.0)))
            .put("temperature_2m_min", JSONArray(listOf(47.0, 45.5)))
            .put("precipitation_probability_max", JSONArray(listOf(10, 80))))
        .toString()

    private fun at(date: String, hour: Int) = Instant.ofEpochSecond(midnight(date) + hour * 3600L)

    @Test
    fun cacheAgeHandlesClockRollbackAndBothRefreshBoundaries() {
        val now = at("2026-12-06", 8).toEpochMilli()
        val cached = Weather.parse(answer).copy(fetchedAt = Instant.ofEpochMilli(now))
        assertEquals(false, Weather.isFresh(cached, now - 1))
        assertEquals(true, Weather.isTileStale(cached, now - 1))
        assertEquals(true, Weather.isFresh(cached, now + 20 * 60_000L - 1))
        assertEquals(false, Weather.isFresh(cached, now + 20 * 60_000L))
        assertEquals(false, Weather.isTileStale(cached, now + 24 * 3600_000L - 1))
        assertEquals(true, Weather.isTileStale(cached, now + 24 * 3600_000L))
    }

    @Test
    fun anIncompleteRefreshKeepsTheLastRenderableForecastOnDisk() {
        var saved = ""
        Weather.cacheForecast(answer) { saved = it }
        val incomplete = JSONObject(answer).apply { remove("hourly") }.toString()
        assertThrows(JSONException::class.java) {
            Weather.cacheForecast(incomplete) { saved = it }
        }
        assertEquals(answer, saved)
        assertEquals(56, Weather.parse(saved).temp)
    }

    @Test
    fun pastHoursAndDaysDropOffAndTodayGivesTheHighAndLow() {
        val f = Weather.parse(answer, at("2026-12-05", 18), zone)
        assertEquals(56, f.temp)
        assertEquals("the hour that has started is gone", 1, f.hours.size)
        assertEquals(51, f.hours[0].temp)
        assertEquals(64 to 47, f.high to f.low)
        assertEquals(2, f.days.size)

        val tomorrow = Weather.parse(answer, at("2026-12-06", 8), zone)
        assertEquals(listOf(LocalDate.parse("2026-12-06")), tomorrow.days.map { it.date })
        assertEquals(59 to 46, tomorrow.high to tomorrow.low)
    }

    @Test
    fun aForecastPastItsLastDayKeepsThatDaysHighAndLow() {
        val stale = Weather.parse(answer, at("2026-12-08", 9), zone)
        assertTrue(stale.days.isEmpty())
        assertTrue(stale.hours.isEmpty())
        assertEquals("not 0°/0°", 59 to 46, stale.high to stale.low)
    }

    @Test
    fun everyWeatherCodeHasAnIconThatExists() {
        // The app and tile look icons up with ICONS.getValue: a name missing there crashes them.
        for (code in -1..100) for (day in listOf(true, false)) {
            assertTrue("code $code", icon(code, day) in ICONS)
        }
        assertEquals("wx_sun", icon(0, isDay = true))
        assertEquals("wx_moon", icon(0, isDay = false))
        assertEquals("wx_partly_day", icon(2, isDay = true))
        assertEquals("wx_partly_night", icon(2, isDay = false))
    }

    @Test
    fun nanTemperaturesAndEmptyDailyArraysDoNotCrashParse() {
        val weird = JSONObject()
            .put("fetched_at", 1234L)
            .put("current", JSONObject().put("temperature_2m", -3.6).put("weather_code", 95).put("is_day", 1))
            .put("hourly", JSONObject()
                .put("time", JSONArray(listOf(midnight("2026-12-05") + 20 * 3600)))
                .put("temperature_2m", JSONArray(listOf(JSONObject.NULL)))
                .put("weather_code", JSONArray(listOf(95)))
                .put("is_day", JSONArray(listOf(1)))
                .put("precipitation_probability", JSONArray(listOf(75))))
            .put("daily", JSONObject()
                .put("time", JSONArray())
                .put("weather_code", JSONArray())
                .put("temperature_2m_max", JSONArray())
                .put("temperature_2m_min", JSONArray())
                .put("precipitation_probability_max", JSONArray()))
            .toString()

        val f = Weather.parse(weird, at("2026-12-05", 18), zone)
        assertEquals(-4, f.temp)
        assertEquals(0, f.high)
        assertEquals(0, f.low)
        assertEquals(listOf(0), f.hours.map { it.temp })
        assertEquals("Thunderstorms", label(95))
    }

    @Test
    fun parseUsesLocationTimezoneAndSurvivesMismatchedArrayLengths() {
        val mismatched = JSONObject(answer)
            .put("timezone", "America/New_York")
        mismatched.getJSONObject("hourly").getJSONArray("temperature_2m").remove(1)
        mismatched.getJSONObject("daily").getJSONArray("temperature_2m_min").remove(1)
        val nyc = ZoneId.of("America/New_York")
        val f = Weather.parse(mismatched.toString(), at("2026-12-05", 17))
        assertEquals(1, f.hours.size)
        assertEquals(1, f.days.size)
        assertEquals(LocalDate.parse("2026-12-05"), f.days[0].date)
        assertEquals(nyc, ZoneId.of("America/New_York"))
    }
}
