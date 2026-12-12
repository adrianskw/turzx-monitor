package com.adrianskw.watch.weather

import android.Manifest
import android.annotation.SuppressLint
import android.content.Context
import android.content.pm.PackageManager
import android.location.Location
import android.location.LocationManager
import androidx.core.content.edit
import androidx.core.text.util.LocalePreferences
import android.util.Log
import org.json.JSONObject
import java.net.HttpURLConnection
import java.net.URL
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import java.util.Locale

data class Hour(val time: Instant, val temp: Int, val code: Int, val isDay: Boolean, val rain: Int)
data class Day(val date: LocalDate, val code: Int, val high: Int, val low: Int, val rain: Int)

data class Forecast(
    val fetchedAt: Instant,
    val temp: Int,
    val code: Int,
    val isDay: Boolean,
    val high: Int,
    val low: Int,
    val hours: List<Hour>, // upcoming hours, starting with the next full hour
    val days: List<Day>, // today first
)

/** Open-Meteo forecast, cached in SharedPreferences so the tile always has something to show. */
object Weather {
    const val TAG = "Weather"
    private const val PREFS = "weather"
    private const val MAX_AGE_MS = 20 * 60_000L

    /** Cached forecast, refreshed from the network when older than 20 minutes (or when [force]). */
    @Synchronized
    fun get(context: Context, force: Boolean = false): Forecast? {
        val fahrenheit = context.fahrenheit()
        val unitKey = if (fahrenheit) "F" else "C"
        val prefs = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
        val cached = cached(context)
        val fresh = cached != null
            && prefs.getString("unit", null) == unitKey
            && isFresh(cached)
        if (fresh && !force) return cached

        val loc = context.lastLocation()
        val (lat, lon) = when {
            loc != null -> loc.latitude to loc.longitude
            prefs.contains("lat") -> prefs.getFloat("lat", 0f).toDouble() to prefs.getFloat("lon", 0f).toDouble()
            else -> return cached.also { Log.i(TAG, "no location yet") }
        }
        return runCatching {
            val json = fetch(lat, lon, fahrenheit)
            cacheForecast(json) { valid ->
                prefs.edit {
                    putString("json", valid)
                    putString("unit", unitKey)
                    putFloat("lat", lat.toFloat())
                    putFloat("lon", lon.toFloat())
                }
            }
        }.getOrElse {
            Log.w(TAG, "forecast fetch failed", it)
            cached
        }
    }

    /** Commit only an answer the tile can render. A bad response leaves the offline copy usable. */
    internal fun cacheForecast(json: String, save: (String) -> Unit): Forecast =
        parse(json).also { save(json) }

    fun isFresh(forecast: Forecast, nowMs: Long = System.currentTimeMillis()): Boolean {
        val at = forecast.fetchedAt.toEpochMilli()
        return at > 0 && nowMs - at in 0 until MAX_AGE_MS
    }

    fun isTileStale(forecast: Forecast, nowMs: Long = System.currentTimeMillis()): Boolean {
        val at = forecast.fetchedAt.toEpochMilli()
        return at <= 0 || at > nowMs || nowMs - at >= 24 * 3600_000L
    }

    fun cached(context: Context): Forecast? {
        val prefs = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
        val wantUnit = if (context.fahrenheit()) "F" else "C"
        val savedUnit = prefs.getString("unit", null)
        if (savedUnit != null && savedUnit != wantUnit) return null
        return prefs.getString("json", null)?.let { runCatching { parse(it) }.getOrNull() }
    }

    fun hasLocation(context: Context) =
        context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).contains("lat") || context.lastLocation() != null

    fun remember(context: Context, location: Location) {
        context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit {
            putFloat("lat", location.latitude.toFloat()).putFloat("lon", location.longitude.toFloat())
        }
    }

    private fun fetch(lat: Double, lon: Double, fahrenheit: Boolean): String {
        val url = String.format(
            Locale.US,
            "https://api.open-meteo.com/v1/forecast?latitude=%.2f&longitude=%.2f" +
                "&current=temperature_2m,weather_code,is_day" +
                "&hourly=temperature_2m,weather_code,is_day,precipitation_probability" +
                "&daily=weather_code,temperature_2m_max,temperature_2m_min,precipitation_probability_max" +
                "&timezone=auto&timeformat=unixtime&forecast_days=7&temperature_unit=%s",
            lat, lon, if (fahrenheit) "fahrenheit" else "celsius",
        )
        val conn = URL(url).openConnection() as HttpURLConnection
        conn.connectTimeout = 8_000
        conn.readTimeout = 8_000
        try {
            check(conn.responseCode == 200) { "Open-Meteo HTTP ${conn.responseCode}" }
            return conn.inputStream.bufferedReader().use { it.readText() }.let {
                JSONObject(it).put("fetched_at", System.currentTimeMillis()).toString()
            }
        } finally {
            conn.disconnect()
        }
    }

    /**
     * The saved Open-Meteo answer as of [now]: past hours and days drop off. A forecast whose
     * last day has passed keeps that day's high and low rather than showing 0°/0°.
     */
    internal fun parse(text: String, now: Instant = Instant.now(), zone: ZoneId? = null): Forecast {
        val o = JSONObject(text)
        val effectiveZone = zone
            ?: o.optString("timezone").takeIf { it.isNotEmpty() }
                ?.let { runCatching { ZoneId.of(it) }.getOrNull() }
            ?: ZoneId.systemDefault()
        val cur = o.getJSONObject("current")
        val h = o.getJSONObject("hourly")
        val d = o.getJSONObject("daily")
        val hTimes = h.getJSONArray("time")
        val hTemps = h.getJSONArray("temperature_2m")
        val hCodes = h.getJSONArray("weather_code")
        val hDays = h.getJSONArray("is_day")
        val hRains = h.getJSONArray("precipitation_probability")
        val hCount = minOf(hTimes.length(), hTemps.length(), hCodes.length(), hDays.length(), hRains.length())
        val hours = (0 until hCount).map { i ->
            Hour(
                time = Instant.ofEpochSecond(hTimes.getLong(i)),
                temp = hTemps.optDouble(i).roundInt(),
                code = hCodes.optInt(i),
                isDay = hDays.optInt(i) == 1,
                rain = hRains.optInt(i),
            )
        }.filter { it.time.isAfter(now) }
        val dTimes = d.getJSONArray("time")
        val dCodes = d.getJSONArray("weather_code")
        val dHighs = d.getJSONArray("temperature_2m_max")
        val dLows = d.getJSONArray("temperature_2m_min")
        val dRains = d.getJSONArray("precipitation_probability_max")
        val dCount = minOf(dTimes.length(), dCodes.length(), dHighs.length(), dLows.length(), dRains.length())
        val allDays = (0 until dCount).map { i ->
            Day(
                date = Instant.ofEpochSecond(dTimes.getLong(i)).atZone(effectiveZone).toLocalDate(),
                code = dCodes.optInt(i),
                high = dHighs.optDouble(i).roundInt(),
                low = dLows.optDouble(i).roundInt(),
                rain = dRains.optInt(i),
            )
        }
        val days = allDays.filter { !it.date.isBefore(now.atZone(effectiveZone).toLocalDate()) }
        val summaryDay = days.firstOrNull() ?: allDays.lastOrNull()
        return Forecast(
            fetchedAt = Instant.ofEpochMilli(o.optLong("fetched_at")),
            temp = cur.getDouble("temperature_2m").roundInt(),
            code = cur.getInt("weather_code"),
            isDay = cur.getInt("is_day") == 1,
            high = summaryDay?.high ?: 0,
            low = summaryDay?.low ?: 0,
            hours = hours,
            days = days,
        )
    }

    private fun Double.roundInt() = if (isNaN()) 0 else Math.round(this).toInt()
}

fun Context.hasLocationPermission() =
    checkSelfPermission(Manifest.permission.ACCESS_COARSE_LOCATION) == PackageManager.PERMISSION_GRANTED

@SuppressLint("MissingPermission")
fun Context.lastLocation(): Location? {
    if (!hasLocationPermission()) return null
    val lm = getSystemService(LocationManager::class.java) ?: return null
    return lm.getProviders(true)
        .mapNotNull { runCatching { lm.getLastKnownLocation(it) }.getOrNull() }
        .maxByOrNull { it.time }
}

private fun Context.fahrenheit(): Boolean =
    LocalePreferences.getTemperatureUnit() == LocalePreferences.TemperatureUnit.FAHRENHEIT

/** WMO weather code (Open-Meteo) -> icon drawable name and a short label. */
fun icon(code: Int, isDay: Boolean = true): String = when (code) {
    0, 1 -> if (isDay) "wx_sun" else "wx_moon"
    2 -> if (isDay) "wx_partly_day" else "wx_partly_night"
    3 -> "wx_cloud"
    45, 48 -> "wx_fog"
    51, 53, 55 -> "wx_drizzle"
    56, 57, 66, 67 -> "wx_sleet"
    61, 63, 80, 81 -> "wx_rain"
    65, 82 -> "wx_heavy_rain"
    71, 73, 75, 77, 85, 86 -> "wx_snow"
    95, 96, 99 -> "wx_thunder"
    else -> "wx_cloud"
}

fun label(code: Int): String = when (code) {
    0 -> "Clear"
    1 -> "Mostly clear"
    2 -> "Partly cloudy"
    3 -> "Cloudy"
    45, 48 -> "Fog"
    51, 53, 55 -> "Drizzle"
    56, 57 -> "Freezing drizzle"
    61, 80 -> "Light rain"
    63, 81 -> "Rain"
    65, 82 -> "Heavy rain"
    66, 67 -> "Freezing rain"
    71, 85 -> "Light snow"
    73, 77 -> "Snow"
    75, 86 -> "Heavy snow"
    95 -> "Thunderstorms"
    96, 99 -> "Hail storms"
    else -> "Weather"
}

/** The icon names [icon] returns (also the tile's resource ids) and their drawables. */
val ICONS = mapOf(
    "wx_sun" to R.drawable.wx_sun, "wx_moon" to R.drawable.wx_moon,
    "wx_partly_day" to R.drawable.wx_partly_day, "wx_partly_night" to R.drawable.wx_partly_night,
    "wx_cloud" to R.drawable.wx_cloud, "wx_fog" to R.drawable.wx_fog, "wx_drizzle" to R.drawable.wx_drizzle,
    "wx_rain" to R.drawable.wx_rain, "wx_heavy_rain" to R.drawable.wx_heavy_rain, "wx_snow" to R.drawable.wx_snow,
    "wx_sleet" to R.drawable.wx_sleet, "wx_thunder" to R.drawable.wx_thunder, "wx_wind" to R.drawable.wx_wind,
)
