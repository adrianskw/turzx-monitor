package com.adrianskw.watch.health

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.os.SystemClock
import android.util.Log
import androidx.health.services.client.HealthServices
import androidx.health.services.client.PassiveListenerService
import androidx.health.services.client.data.DataPointAccuracy
import androidx.health.services.client.data.DataPointContainer
import androidx.health.services.client.data.DataType
import androidx.health.services.client.data.HeartRateAccuracy
import androidx.health.services.client.data.PassiveListenerConfig
import androidx.health.services.client.data.UserActivityInfo
import androidx.health.services.client.data.UserActivityState
import androidx.core.content.edit
import androidx.wear.tiles.TileService
import java.time.Instant

private const val TAG = "HealthRecorder"


internal fun isUsableHrAccuracy(accuracy: DataPointAccuracy?): Boolean = when (accuracy) {
    is HeartRateAccuracy -> accuracy.sensorStatus in setOf(
        HeartRateAccuracy.SensorStatus.ACCURACY_LOW,
        HeartRateAccuracy.SensorStatus.ACCURACY_MEDIUM,
        HeartRateAccuracy.SensorStatus.ACCURACY_HIGH,
    )
    else -> true
}

/**
 * Health Services passive monitoring: the system batches heart rate and step data and
 * delivers it here in the background, even while the app is closed. Registration doesn't
 * survive a reboot, so [BootReceiver] re-registers.
 */
fun Context.startRecording(onDone: () -> Unit = {}) {
    val app = applicationContext
    if (app.missingPermissions().isNotEmpty()) {
        onDone()
        return
    }
    val config = PassiveListenerConfig.Builder()
        .setDataTypes(setOf(DataType.HEART_RATE_BPM, DataType.STEPS))
        .setShouldUserActivityInfoBeRequested(true)
        .build()
    val future = HealthServices.getClient(app).passiveMonitoringClient
        .setPassiveListenerServiceAsync(PassiveDataService::class.java, config)
    future.addListener({
        runCatching { future.get() }
            .onSuccess {
                Log.i(TAG, "passive recording registered")
                app.flush()
            }
            .onFailure { Log.w(TAG, "passive registration failed", it) }
        onDone()
    }, app.mainExecutor)
}

/** Asks Health Services to deliver whatever it has batched, at most every 5 minutes. */
fun Context.flush() {
    val app = applicationContext
    val prefs = app.getSharedPreferences("log", Context.MODE_PRIVATE)
    val now = System.currentTimeMillis()
    val elapsed = now - prefs.getLong("flushedAt", 0)
    if (elapsed in 0 until 5 * 60_000L) return
    prefs.edit { putLong("flushedAt", now) }
    HealthServices.getClient(app).passiveMonitoringClient.flushAsync()
}

class PassiveDataService : PassiveListenerService() {
    override fun onNewDataPointsReceived(dataPoints: DataPointContainer) {
        val boot = Instant.ofEpochMilli(System.currentTimeMillis() - SystemClock.elapsedRealtime())
        val hr = dataPoints.getData(DataType.HEART_RATE_BPM)
        val steps = dataPoints.getData(DataType.STEPS)
        Log.d(TAG, "received ${hr.size} HR, ${steps.size} step points")
        HealthLog.update(this) { bucketOf ->
            fun recordSince(ms: Long) {
                if (since == 0L || ms < since) since = ms
            }
            for (p in hr) {
                if (!isUsableHrAccuracy(p.accuracy)) continue
                val bpm = Math.round(p.value).toInt()
                if (bpm <= 0) continue
                val at = p.getTimeInstant(boot)
                val b = bucketOf(at) ?: continue
                recordSince(at.toEpochMilli())
                hrMin[b] = if (hrN[b] == 0) bpm else minOf(hrMin[b], bpm)
                hrMax[b] = maxOf(hrMax[b], bpm)
                hrSum[b] += bpm
                hrN[b]++
            }
            for (p in steps) {
                val start = p.getStartInstant(boot)
                val end = p.getEndInstant(boot)
                if (addStepInterval(start, end, p.value.toInt())) {
                    val mark = if (bucketOf(start) != null) start.toEpochMilli() else end.toEpochMilli()
                    recordSince(mark)
                }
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
        runCatching {
            context.applicationContext.startRecording { pending.finish() }
        }.onFailure {
            Log.w(TAG, "boot recording failed", it)
            pending.finish()
        }
    }
}
