package com.adrianskw.watch.health

import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.style.TextAlign
import androidx.wear.compose.foundation.lazy.TransformingLazyColumn
import androidx.wear.compose.foundation.lazy.rememberTransformingLazyColumnState
import androidx.wear.compose.material3.AppScaffold
import androidx.wear.compose.material3.Button
import androidx.wear.compose.material3.ListHeader
import androidx.wear.compose.material3.MaterialTheme
import androidx.wear.compose.material3.ScreenScaffold
import androidx.wear.compose.material3.Text
import androidx.wear.tiles.TileService

/** Setup screen: grants permissions, starts background recording, links to Fitbit for details. */
class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        startRecording() // idempotent; re-registers after updates
        setContent { SetupScreen() }
    }
}

@Composable
fun SetupScreen() {
    val context = LocalContext.current
    var missing by remember { mutableStateOf(context.missingPermissions()) }
    var background by remember { mutableStateOf(context.hasBackground()) }
    val askBackground = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) {
        background = context.hasBackground()
        context.startRecording()
    }
    val ask = rememberLauncherForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) {
        missing = context.missingPermissions()
        context.startRecording()
        TileService.getUpdater(context.applicationContext).requestUpdate(HealthTileService::class.java)
        if (missing.isEmpty() && !background) BACKGROUND_PERMISSION?.let { askBackground.launch(it) }
    }
    val day = remember { HealthLog.today(context) }
    val listState = rememberTransformingLazyColumnState()

    MaterialTheme {
        AppScaffold {
            ScreenScaffold(scrollState = listState) { contentPadding ->
                TransformingLazyColumn(state = listState, contentPadding = contentPadding) {
                    item { ListHeader { Text("Health") } }
                    item {
                        Text(
                            when {
                                missing.isNotEmpty() -> "The tile needs access to activity and heart rate."
                                !background -> "Allow background access so heart rate is recorded while the app is closed."
                                day.since == 0L -> "Recording. The charts fill in as data arrives."
                                else -> "Recording since " + java.time.Instant.ofEpochMilli(day.since)
                                    .atZone(java.time.ZoneId.systemDefault()).toLocalTime().withNano(0).withSecond(0) + "."
                            },
                            textAlign = TextAlign.Center,
                            style = MaterialTheme.typography.bodyMedium,
                        )
                    }
                    if (missing.isNotEmpty() || !background) {
                        item {
                            Button(
                                onClick = {
                                    if (missing.isNotEmpty()) {
                                        ask.launch(missing.toTypedArray())
                                    } else {
                                        BACKGROUND_PERMISSION?.let { askBackground.launch(it) }
                                    }
                                },
                                modifier = Modifier.fillMaxWidth(),
                                label = { Text("Allow") },
                            )
                        }
                    }
                    item {
                        Button(
                            onClick = {
                                runCatching {
                                    context.startActivity(Intent().setComponent(FITBIT_TODAY).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
                                }
                            },
                            modifier = Modifier.fillMaxWidth(),
                            label = { Text("Open Fitbit Today") },
                        )
                    }
                }
            }
        }
    }
}
