package com.adrianskw.watch.launcher

import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.drawable.Drawable

/**
 * Package names pinned to the top of the drawer, in order. The first four also
 * appear on the Favorites tile. Run `watch apps` to list what's installed.
 */
val FAVORITES: List<String> = listOf(
    // e.g. "com.google.android.apps.fitness",
)

/** Packages hidden from the drawer entirely. */
val HIDDEN: Set<String> = setOf(
    "com.adrianskw.watch.launcher",
)

data class LauncherApp(
    val label: String,
    val component: ComponentName,
    val icon: Drawable,
    val favorite: Boolean,
)

fun loadApps(context: Context): List<LauncherApp> {
    val pm = context.packageManager
    val intent = Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER)
    val rank = FAVORITES.withIndex().associate { (i, pkg) -> pkg to i }
    return pm.queryIntentActivities(intent, PackageManager.ResolveInfoFlags.of(0))
        .asSequence()
        .filter { it.activityInfo.packageName !in HIDDEN }
        .map {
            LauncherApp(
                label = it.loadLabel(pm).toString(),
                component = ComponentName(it.activityInfo.packageName, it.activityInfo.name),
                icon = it.loadIcon(pm),
                favorite = it.activityInfo.packageName in rank,
            )
        }
        .distinctBy { it.component }
        .sortedWith(
            compareBy<LauncherApp>({ rank[it.component.packageName] ?: Int.MAX_VALUE })
                .thenBy(String.CASE_INSENSITIVE_ORDER) { it.label },
        )
        .toList()
}

fun Context.launch(component: ComponentName) {
    startActivity(
        Intent(Intent.ACTION_MAIN)
            .addCategory(Intent.CATEGORY_LAUNCHER)
            .setComponent(component)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
    )
}
