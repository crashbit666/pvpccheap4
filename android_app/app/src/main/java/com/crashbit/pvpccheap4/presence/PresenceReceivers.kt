package com.crashbit.pvpccheap4.presence

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import com.google.android.gms.location.Geofence
import com.google.android.gms.location.GeofencingEvent
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.joinAll
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull

/** The phone crossed the circle around a home (or Android says on which side it is) */
class GeofenceReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val event = GeofencingEvent.fromIntent(intent) ?: return
        // On an error (location switched off) the hourly refresh sets the geofence again
        if (event.hasError()) return
        val atHome = when (event.geofenceTransition) {
            Geofence.GEOFENCE_TRANSITION_ENTER -> true
            Geofence.GEOFENCE_TRANSITION_EXIT -> false
            else -> return
        }
        // Each home has its geofence, with the id of this phone in that home
        val installationIds = event.triggeringGeofences.orEmpty().map { it.requestId }
        val pending = goAsync()
        CoroutineScope(SupervisorJob() + Dispatchers.IO).launch {
            try {
                installationIds.map { id -> launch { report(context, id, atHome) } }.joinAll()
            } finally {
                pending.finish()
            }
        }
    }

    /**
     * Straight away: Android lets the app use the network for some seconds after a crossing,
     * but a job would wait for hours while the phone sleeps. The job is for when this fails.
     */
    private suspend fun report(context: Context, installationId: String, atHome: Boolean) {
        val sent = withTimeoutOrNull(SEND_TIMEOUT_MS) { homePresence(context).report(installationId, atHome) } ?: false
        if (sent) PresenceReportWorker.cancel(context, installationId)
        else PresenceReportWorker.enqueue(context, installationId, atHome)
    }

    private companion object {
        /** Android gives a receiver 10 s */
        const val SEND_TIMEOUT_MS = 8_000L
    }
}

/** Android drops the geofences when the phone restarts */
class PresenceBootReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action == Intent.ACTION_BOOT_COMPLETED || intent.action == Intent.ACTION_MY_PACKAGE_REPLACED) {
            PresenceRefreshWorker.refreshNow(context)
        }
    }
}
