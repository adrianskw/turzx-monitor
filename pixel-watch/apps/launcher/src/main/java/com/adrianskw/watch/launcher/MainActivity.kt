package com.adrianskw.watch.launcher

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.core.graphics.drawable.toBitmap
import androidx.wear.compose.foundation.lazy.TransformingLazyColumn
import androidx.wear.compose.foundation.lazy.items
import androidx.wear.compose.foundation.lazy.rememberTransformingLazyColumnState
import androidx.wear.compose.material3.AppScaffold
import androidx.wear.compose.material3.Button
import androidx.wear.compose.material3.ButtonDefaults
import androidx.wear.compose.material3.ListHeader
import androidx.wear.compose.material3.MaterialTheme
import androidx.wear.compose.material3.ScreenScaffold
import androidx.wear.compose.material3.Text
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContent { DrawerApp() }
    }
}

@Composable
fun DrawerApp() {
    val context = LocalContext.current
    val apps by produceState(emptyList<LauncherApp>()) {
        value = withContext(Dispatchers.Default) { loadApps(context) }
    }
    val listState = rememberTransformingLazyColumnState()

    MaterialTheme {
        AppScaffold {
            ScreenScaffold(scrollState = listState) { contentPadding ->
                TransformingLazyColumn(state = listState, contentPadding = contentPadding) {
                    item { ListHeader { Text("Apps") } }
                    items(apps, key = { it.component.flattenToString() }) { app ->
                        val bitmap = remember(app.component) {
                            app.icon.toBitmap(96, 96).asImageBitmap()
                        }
                        Button(
                            onClick = { context.launch(app.component) },
                            modifier = Modifier.fillMaxWidth(),
                            colors = if (app.favorite) {
                                ButtonDefaults.filledTonalButtonColors()
                            } else {
                                ButtonDefaults.childButtonColors()
                            },
                            icon = {
                                Image(bitmap, contentDescription = null, modifier = Modifier.size(32.dp))
                            },
                            label = { Text(app.label, maxLines = 1) },
                        )
                    }
                }
            }
        }
    }
}
