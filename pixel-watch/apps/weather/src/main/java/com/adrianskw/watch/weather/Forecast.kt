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
        val prefs = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
        val cached = cached(context)
        val fresh = cached != null && System.currentTimeMillis() - cached.fetchedAt.toEpochMilli() < MAX_AGE_MS
        if (fresh && !force) return cached

        val loc = context.lastLocation()
        val (lat, lon) = when {
            loc != null -> loc.latitude to loc.longitude
            prefs.contains("lat") -> prefs.getFloat("lat", 0f).toDouble() to prefs.getFloat("lon", 0f).toDouble()
            else -> return cached.also { Log.i(TAG, "no location yet") }
        }
        return runCatching {
            val json = fetch(lat, lon, context.fahrenheit())
            cacheForecast(json) { valid ->
                prefs.edit { putString("json", valid).putFloat("lat", lat.toFloat()).putFloat("lon", lon.toFloat()) }
            }
        }.getOrElse {
            Log.w(TAG, "forecast fetch failed", it)
            cached
        }
    }

    /** Commit only an answer the tile can render. A bad response leaves the offline copy usable. */
    internal fun cacheForecast(json: String, save: (String) -> Unit): Forecast =
        parse(json).also { save(json) }

    fun cached(context: Context): Forecast? =
        context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
            .getString("json", null)?.let { runCatching { parse(it) }.getOrNull() }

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
    internal fun parse(text: String, now: Instant = Instant.now(), zone: ZoneId = ZoneId.systemDefault()): Forecast {
        val o = JSONObject(text)
        val cur = o.getJSONObject("current")
        val h = o.getJSONObject("hourly")
        val d = o.getJSONObject("daily")
        val hours = (0 until h.getJSONArray("time").length()).map { i ->
            Hour(
                time = Instant.ofEpochSecond(h.getJSONArray("time").getLong(i)),
                temp = h.getJSONArray("temperature_2m").optDouble(i).roundInt(),
                code = h.getJSONArray("weather_code").optInt(i),
                isDay = h.getJSONArray("is_day").optInt(i) == 1,
                rain = h.getJSONArray("precipitation_probability").optInt(i),
            )
        }.filter { it.time.isAfter(now) }
        val allDays = (0 until d.getJSONArray("time").length()).map { i ->
            Day(
                date = Instant.ofEpochSecond(d.getJSONArray("time").getLong(i)).atZone(zone).toLocalDate(),
                code = d.getJSONArray("weather_code").optInt(i),
                high = d.getJSONArray("temperature_2m_max").optDouble(i).roundInt(),
                low = d.getJSONArray("temperature_2m_min").optDouble(i).roundInt(),
                rain = d.getJSONArray("precipitation_probability_max").optInt(i),
            )
        }
        val days = allDays.filter { !it.date.isBefore(now.atZone(zone).toLocalDate()) }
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
