package com.adrianskw.watch.weather

import android.Manifest
import android.annotation.SuppressLint
import android.content.Context
import android.location.LocationManager
import android.os.Bundle
import android.os.CancellationSignal
import androidx.activity.ComponentActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.wear.compose.foundation.lazy.TransformingLazyColumn
import androidx.wear.compose.foundation.lazy.rememberTransformingLazyColumnState
import androidx.wear.compose.material3.AppScaffold
import androidx.wear.compose.material3.Button
import androidx.wear.compose.material3.Icon
import androidx.wear.compose.material3.ListHeader
import androidx.wear.compose.material3.MaterialTheme
import androidx.wear.compose.material3.ScreenScaffold
import androidx.wear.compose.material3.Text
import androidx.wear.tiles.TileService
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicReference
import kotlin.concurrent.thread

/** Full forecast: now, the next 12 hours and 7 days. Also asks for location the first time. */
class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContent { ForecastScreen() }
    }
}

@Composable
fun ForecastScreen() {
    val context = LocalContext.current
    var forecast by remember { mutableStateOf<Forecast?>(null) }
    var status by remember { mutableStateOf("Loading…") }
    var permitted by remember { mutableStateOf(context.hasLocationPermission()) }
    val pendingLocation = remember { AtomicReference<CancellationSignal?>(null) }

    DisposableEffect(Unit) {
        onDispose { pendingLocation.getAndSet(null)?.cancel() }
    }

    fun refresh() = thread {
        status = "Loading…"
        context.seedLocation(onSignal = { pendingLocation.set(it) }) {
            pendingLocation.set(null)
            val f = Weather.get(context, force = true)
            forecast = f
            status = if (f == null) "Couldn't load the forecast" else ""
            TileService.getUpdater(context.applicationContext).requestUpdate(WeatherTileService::class.java)
        }
    }

    val askBackground = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { }
    val askLocation = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        permitted = granted
        if (granted) {
            refresh()
            askBackground.launch(Manifest.permission.ACCESS_BACKGROUND_LOCATION)
        }
    }
    LaunchedEffect(Unit) {
        thread {
            val cached = Weather.cached(context)
            if (forecast == null && cached != null) forecast = cached
            if (!permitted) {
                val f = Weather.get(context)
                if (f != null) forecast = f
            }
        }
        if (permitted) refresh()
    }

    val listState = rememberTransformingLazyColumnState()
    MaterialTheme {
        AppScaffold {
            ScreenScaffold(scrollState = listState) { contentPadding ->
                TransformingLazyColumn(state = listState, contentPadding = contentPadding) {
                    val f = forecast
                    if (!permitted) {
                        item { ListHeader { Text("Weather") } }
                        item {
                            Text(
                                "Uses your approximate location, rounded to about 1 km.",
                                textAlign = TextAlign.Center,
                                style = MaterialTheme.typography.bodyMedium,
                            )
                        }
                        item {
                            Button(
                                onClick = { askLocation.launch(Manifest.permission.ACCESS_COARSE_LOCATION) },
                                modifier = Modifier.fillMaxWidth(),
                                label = { Text("Allow location") },
                            )
                        }
                    } else if (f == null) {
                        item { ListHeader { Text("Weather") } }
                        item { Text(status, textAlign = TextAlign.Center) }
                        if (status.startsWith("Couldn't")) {
                            item {
                                Button(
                                    onClick = { refresh() },
                                    modifier = Modifier.fillMaxWidth(),
                                    label = { Text("Retry") },
                                )
                            }
                        }
                    } else {
                        item { ListHeader { Text(label(f.code)) } }
                        item {
                            Row(verticalAlignment = Alignment.CenterVertically) {
                                WxIcon(icon(f.code, f.isDay), 44)
                                Spacer(Modifier.width(8.dp))
                                Text(deg(f.temp), style = MaterialTheme.typography.displayMedium)
                                Spacer(Modifier.width(10.dp))
                                Text("↑${f.high}\n↓${f.low}", style = MaterialTheme.typography.labelMedium, color = Color(MUTED))
                            }
                        }
                        item { ListHeader { Text("Next hours") } }
                        f.hours.take(12).forEach { h ->
                            item { ForecastRow(context.hourLabel(h.time), icon(h.code, h.isDay), deg(h.temp), null, h.rain) }
                        }
                        item { ListHeader { Text("7 days") } }
                        f.days.forEach { d ->
                            item { ForecastRow(dayLabel(d.date), icon(d.code), deg(d.high), deg(d.low), d.rain) }
                        }
                    }
                }
            }
        }
    }
}

/** label | icon | rain % | high | low. Label takes the slack; number columns are fixed so rows line up. */
@Composable
private fun ForecastRow(label: String, iconName: String, high: String, low: String?, rain: Int) {
    val style = MaterialTheme.typography.labelMedium
    Row(
        modifier = Modifier.fillMaxWidth().padding(horizontal = 24.dp, vertical = 2.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        Text(label, modifier = Modifier.weight(1f), style = style, maxLines = 1, softWrap = false)
        WxIcon(iconName, 18)
        Text(
            if (rain >= 10) "$rain%" else "",
            modifier = Modifier.width(30.dp),
            textAlign = TextAlign.End,
            style = MaterialTheme.typography.labelSmall,
            color = Color(COOL),
        )
        Text(high, modifier = Modifier.width(28.dp), textAlign = TextAlign.End, style = style, color = Color.White)
        Text(low ?: "", modifier = Modifier.width(28.dp), textAlign = TextAlign.End, style = style, color = Color(MUTED))
    }
}

@Composable
private fun WxIcon(name: String, size: Int) {
    Icon(painterResource(ICONS.getValue(name)), contentDescription = null, tint = Color(ACCENT), modifier = Modifier.size(size.dp))
}

/** Gets a fresh coarse fix (the activity is in the foreground, so this is allowed), then runs [then]. */
@SuppressLint("MissingPermission")
private fun Context.seedLocation(
    onSignal: (CancellationSignal) -> Unit = {},
    then: () -> Unit,
) {
    val lm = getSystemService(LocationManager::class.java)
    val provider = listOf(LocationManager.FUSED_PROVIDER, LocationManager.NETWORK_PROVIDER, LocationManager.GPS_PROVIDER)
        .firstOrNull { lm?.isProviderEnabled(it) == true }
    if (lm == null || provider == null || !hasLocationPermission()) return then()
    val app = applicationContext
    val done = AtomicBoolean(false)
    val signal = CancellationSignal()
    onSignal(signal)
    val exec = Executors.newSingleThreadExecutor()
    val finish = {
        if (done.compareAndSet(false, true)) {
            signal.cancel()
            exec.shutdown()
            then()
        }
    }
    lm.getCurrentLocation(provider, signal, exec) { loc ->
        if (loc != null) Weather.remember(app, loc)
        finish()
    }
    thread { Thread.sleep(10_000); finish() } // don't wait forever for a fix
}
