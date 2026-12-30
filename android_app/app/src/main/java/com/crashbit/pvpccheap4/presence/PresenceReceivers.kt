package com.crashbit.pvpccheap4.presence

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import com.google.android.gms.location.Geofence
import com.google.android.gms.location.GeofencingEvent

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
        event.triggeringGeofences.orEmpty().forEach {
            PresenceReportWorker.enqueue(context, it.requestId, atHome)
        }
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
