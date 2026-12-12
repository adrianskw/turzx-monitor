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

data class TileApp(
    val label: String,
    val component: ComponentName,
    val favorite: Boolean,
)

internal fun <T> orderApps(
    items: Sequence<T>,
    favorites: List<String>,
    hidden: Set<String>,
    pkg: (T) -> String,
    key: (T) -> Any,
    label: (T) -> String,
): List<T> {
    val rank = favorites.withIndex().associate { (i, p) -> p to i }
    return items
        .filter { pkg(it) !in hidden }
        .distinctBy(key)
        .sortedWith(
            compareBy<T>({ rank[pkg(it)] ?: Int.MAX_VALUE })
                .thenBy(String.CASE_INSENSITIVE_ORDER, label),
        )
        .toList()
}

fun loadApps(context: Context): List<LauncherApp> {
    val pm = context.packageManager
    val intent = Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER)
    val rank = FAVORITES.withIndex().associate { (i, pkg) -> pkg to i }
    val resolved = pm.queryIntentActivities(intent, PackageManager.ResolveInfoFlags.of(0))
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
    return orderApps(resolved, FAVORITES, HIDDEN, { it.component.packageName }, { it.component }, { it.label })
}

fun loadTileApps(context: Context): List<TileApp> {
    val pm = context.packageManager
    val intent = Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER)
    val rank = FAVORITES.withIndex().associate { (i, pkg) -> pkg to i }
    val resolved = pm.queryIntentActivities(intent, PackageManager.ResolveInfoFlags.of(0))
        .asSequence()
        .filter { it.activityInfo.packageName !in HIDDEN }
        .map {
            TileApp(
                label = it.loadLabel(pm).toString(),
                component = ComponentName(it.activityInfo.packageName, it.activityInfo.name),
                favorite = it.activityInfo.packageName in rank,
            )
        }
    return orderApps(resolved, FAVORITES, HIDDEN, { it.component.packageName }, { it.component }, { it.label })
}

fun Context.launch(component: ComponentName) {
    runCatching {
        startActivity(
            Intent(Intent.ACTION_MAIN)
                .addCategory(Intent.CATEGORY_LAUNCHER)
                .setComponent(component)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
        )
    }
}
