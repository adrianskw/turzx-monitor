package com.adrianskw.watch.health

import android.content.ComponentName
import android.content.Context
import android.content.pm.PackageManager
import android.os.Build

internal fun tilePermissionsForSdk(sdkInt: Int): List<String> = listOf(
    "android.permission.ACTIVITY_RECOGNITION",
    if (sdkInt >= 36) "android.permission.health.READ_HEART_RATE" else "android.permission.BODY_SENSORS",
)

/** Steps need activity recognition; heart rate needs READ_HEART_RATE (BODY_SENSORS before API 36). */
val TILE_PERMISSIONS = tilePermissionsForSdk(Build.VERSION.SDK_INT)

internal fun backgroundPermissionForSdk(sdkInt: Int): String? = when {
    sdkInt >= 36 -> "android.permission.health.READ_HEALTH_DATA_IN_BACKGROUND"
    sdkInt >= 33 -> "android.permission.BODY_SENSORS_BACKGROUND"
    else -> null
}

/** Lets Health Services deliver heart rate while the app is closed. Asked for separately, after the others. */
val BACKGROUND_PERMISSION: String? = backgroundPermissionForSdk(Build.VERSION.SDK_INT)

fun Context.missingPermissions(): List<String> =
    TILE_PERMISSIONS.filter { checkSelfPermission(it) != PackageManager.PERMISSION_GRANTED }

fun Context.hasBackground(): Boolean {
    val perm = BACKGROUND_PERMISSION ?: return true
    return checkSelfPermission(perm) == PackageManager.PERMISSION_GRANTED
}

/** Fitbit's "Today" screen: the full breakdown, including sleep and readiness. */
val FITBIT_TODAY = ComponentName(
    "com.fitbit.FitbitMobile",
    "com.google.android.wearable.fitbit.mainapp.today.TodayMainActivity",
)
