package com.adrianskw.watch.health

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.os.SystemClock
import android.util.Log
import androidx.health.services.client.HealthServices
import androidx.health.services.client.PassiveListenerService
import androidx.health.services.client.data.DataPointContainer
import androidx.health.services.client.data.DataType
import androidx.health.services.client.data.PassiveListenerConfig
import androidx.health.services.client.data.UserActivityInfo
import androidx.health.services.client.data.UserActivityState
import androidx.core.content.edit
import androidx.wear.tiles.TileService
import java.time.Instant

private const val TAG = "HealthRecorder"

/** A 15-minute bucket counts as "moving" once it reaches >= 40 steps. */
private const val MOVE_STEPS = 40

/**
 * Health Services passive monitoring: the system batches heart rate and step data and
 * delivers it here in the background, even while the app is closed. Registration doesn't
 * survive a reboot, so [BootReceiver] re-registers.
 */
fun Context.startRecording(onDone: () -> Unit = {}) {
    if (missingPermissions().isNotEmpty()) {
        onDone()
        return
    }
    val config = PassiveListenerConfig.Builder()
        .setDataTypes(setOf(DataType.HEART_RATE_BPM, DataType.STEPS))
        .setShouldUserActivityInfoBeRequested(true)
        .build()
    val future = HealthServices.getClient(this).passiveMonitoringClient
        .setPassiveListenerServiceAsync(PassiveDataService::class.java, config)
    future.addListener({
        runCatching { future.get() }
            .onSuccess {
                Log.i(TAG, "passive recording registered")
                flush()
            }
            .onFailure { Log.w(TAG, "passive registration failed", it) }
        onDone()
    }, mainExecutor)
}

/** Asks Health Services to deliver whatever it has batched, at most every 5 minutes. */
fun Context.flush() {
    val prefs = getSharedPreferences("log", Context.MODE_PRIVATE)
    val now = System.currentTimeMillis()
    if (now - prefs.getLong("flushedAt", 0) < 5 * 60_000) return
    prefs.edit { putLong("flushedAt", now) }
    HealthServices.getClient(this).passiveMonitoringClient.flushAsync()
}

class PassiveDataService : PassiveListenerService() {
    override fun onNewDataPointsReceived(dataPoints: DataPointContainer) {
        val boot = Instant.ofEpochMilli(System.currentTimeMillis() - SystemClock.elapsedRealtime())
        val hr = dataPoints.getData(DataType.HEART_RATE_BPM)
        val steps = dataPoints.getData(DataType.STEPS)
        Log.d(TAG, "received ${hr.size} HR, ${steps.size} step points")
        HealthLog.update(this) { bucketOf ->
            if (since == 0L) since = System.currentTimeMillis()
            for (p in hr) {
                val bpm = p.value.toInt()
                if (bpm <= 0) continue
                val b = bucketOf(p.getTimeInstant(boot)) ?: continue
                hrMin[b] = if (hrN[b] == 0) bpm else minOf(hrMin[b], bpm)
                hrMax[b] = maxOf(hrMax[b], bpm)
                hrSum[b] += bpm
                hrN[b]++
            }
            for (p in steps) {
                val end = p.getEndInstant(boot)
                val b = bucketOf(end) ?: continue
                this.steps[b] += p.value.toInt()
                if (this.steps[b] >= MOVE_STEPS) lastMove = maxOf(lastMove, end.toEpochMilli())
            }
        }
        // The updater binds to SysUI with the context it is given; this service is destroyed soon
        // after, which drops the binding, and the library's later unbind then crashes the app.
        TileService.getUpdater(applicationContext).requestUpdate(HealthTileService::class.java)
    }

    override fun onUserActivityInfoReceived(info: UserActivityInfo) {
        Log.d(TAG, "activity state ${info.userActivityState}")
        HealthLog.update(this) {
            val nowAsleep = info.userActivityState == UserActivityState.USER_ACTIVITY_ASLEEP
            if ((asleep && !nowAsleep) || info.userActivityState == UserActivityState.USER_ACTIVITY_EXERCISE) {
                lastMove = maxOf(lastMove, System.currentTimeMillis())
            }
            asleep = nowAsleep
        }
        TileService.getUpdater(applicationContext).requestUpdate(HealthTileService::class.java)
    }

    override fun onPermissionLost() {
        Log.w(TAG, "permission lost; recording stopped")
    }
}

class BootReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        // Exported for the system's broadcasts; ignore anything else sent to it.
        if (intent.action != Intent.ACTION_BOOT_COMPLETED && intent.action != Intent.ACTION_MY_PACKAGE_REPLACED) return
        val pending = goAsync()
        context.startRecording { pending.finish() }
    }
}
