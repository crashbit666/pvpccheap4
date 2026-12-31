package com.crashbit.pvpccheap4.presence

import android.Manifest
import android.annotation.SuppressLint
import android.app.ActivityManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.location.Location
import android.content.pm.PackageManager
import android.net.ConnectivityManager
import android.os.Build
import android.provider.Settings
import android.util.Log
import androidx.annotation.StringRes
import androidx.core.content.ContextCompat
import com.crashbit.pvpccheap4.R
import com.crashbit.pvpccheap4.data.api.ApiService
import com.crashbit.pvpccheap4.data.api.FIRST_HOME
import com.crashbit.pvpccheap4.data.local.TokenManager
import com.crashbit.pvpccheap4.data.model.PhoneStateRequest
import com.crashbit.pvpccheap4.data.model.Presence
import com.crashbit.pvpccheap4.data.model.RegisterPhoneRequest
import com.crashbit.pvpccheap4.data.repository.Result
import com.google.android.gms.location.CurrentLocationRequest
import com.google.android.gms.location.Geofence
import com.google.android.gms.location.GeofencingRequest
import com.google.android.gms.location.LocationServices
import com.google.android.gms.location.Priority
import com.google.android.gms.tasks.Task
import dagger.hilt.android.qualifiers.ApplicationContext
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.suspendCancellableCoroutine
import java.util.UUID
import javax.inject.Inject
import javax.inject.Singleton
import kotlin.coroutines.resume
import kotlin.coroutines.resumeWithException

private suspend fun <T> Task<T>.await(): T = suspendCancellableCoroutine { cont ->
    addOnCompleteListener { task ->
        val error = task.exception
        when {
            error != null -> cont.resumeWithException(error)
            task.isCanceled -> cont.cancel()
            else -> cont.resume(task.result)
        }
    }
}

enum class SleepRisk {
    /** Battery use "Restricted": Android does not let the app work while it is closed */
    BATTERY,

    /** Background data off (or Data Saver on): away from Wi-Fi, a closed app cannot send anything */
    DATA,

    /** After months without opening the app, Android puts it to sleep and takes the location permission away */
    UNUSED
}

/**
 * Tells the server whether this phone is at home, in each home it was added to, for the rules that only run when
 * somebody is. Android watches a circle around home (a geofence) and wakes the app when
 * the phone crosses it; the server gets "home" or "away", never the position.
 */
@Singleton
class HomePresence @Inject constructor(
    @ApplicationContext private val context: Context,
    private val store: PresenceStore,
    private val apiService: ApiService,
    private val tokenManager: TokenManager
) {
    companion object {
        private const val TAG = "HomePresence"
        /** Whether the phone is in the circle; null when the position is too vague to tell */
        internal fun isInside(meters: Float, accuracy: Float): Boolean? = when {
            meters + accuracy <= RADIUS_METERS -> true
            meters - accuracy > RADIUS_METERS -> false
            else -> null
        }

        /** The only one until 1.5; now each home has its own */
        private const val OLD_GEOFENCE_ID = "home"
        /** Android does not tell smaller circles reliably (Wi-Fi positioning) */
        const val RADIUS_METERS = 150f
        /** Lets Android group the checks, to save battery */
        private const val RESPONSIVENESS_MS = 60_000

        private fun granted(context: Context, permission: String) =
            ContextCompat.checkSelfPermission(context, permission) == PackageManager.PERMISSION_GRANTED

        fun hasPreciseLocation(context: Context) = granted(context, Manifest.permission.ACCESS_FINE_LOCATION)

        /** "Allow all the time": without it Android does not watch the geofence */
        fun hasPermissions(context: Context) =
            hasPreciseLocation(context) && granted(context, Manifest.permission.ACCESS_BACKGROUND_LOCATION)

        /** What in the phone's settings could stop the reports, the worst first */
        fun sleepRisks(context: Context): List<SleepRisk> = buildList {
            if (context.getSystemService(ActivityManager::class.java).isBackgroundRestricted) add(SleepRisk.BATTERY)
            val dataStatus = context.getSystemService(ConnectivityManager::class.java).restrictBackgroundStatus
            if (dataStatus == ConnectivityManager.RESTRICT_BACKGROUND_STATUS_ENABLED) add(SleepRisk.DATA)
            if (!context.packageManager.isAutoRevokeWhitelisted) add(SleepRisk.UNUSED)
        }
    }

    private val geofencing by lazy { LocationServices.getGeofencingClient(context) }

    /** The homes this phone is registered in, and with which id */
    val homes: Flow<List<WatchedHome>> = store.homes

    private fun error(@StringRes id: Int, code: Int? = null) = Result.Error(context.getString(id), code)

    private fun phoneName(): String =
        Settings.Global.getString(context.contentResolver, Settings.Global.DEVICE_NAME)?.takeIf { it.isNotBlank() }
            ?: Build.MODEL

    /** The phones of the selected home */
    suspend fun getPresence(): Result<Presence> = try {
        val response = apiService.getPresence()
        val body = response.body()
        if (response.isSuccessful && body != null) Result.Success(body)
        else error(R.string.presence_error_load, response.code())
    } catch (e: CancellationException) {
        throw e
    } catch (e: Exception) {
        Result.fromException(e)
    }

    /** Where the phone is now: the point proposed for the home */
    @SuppressLint("MissingPermission") // checked by hasPermissions
    suspend fun locate(): Result<Location> {
        if (!hasPermissions(context)) return error(R.string.presence_error_permission)
        return try {
            val location = LocationServices.getFusedLocationProviderClient(context).getCurrentLocation(
                CurrentLocationRequest.Builder()
                    .setPriority(Priority.PRIORITY_HIGH_ACCURACY)
                    .setMaxUpdateAgeMillis(0)
                    .setDurationMillis(30_000)
                    .build(),
                null
            ).await()
            location?.let { Result.Success(it) } ?: error(R.string.presence_error_location)
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            Log.w(TAG, "Could not get the position", e)
            error(R.string.presence_error_location)
        }
    }

    /** Registers this phone in the home at that point */
    suspend fun enable(homeId: Int, latitude: Double, longitude: Double, atHome: Boolean): Result<Unit> {
        if (!hasPermissions(context)) return error(R.string.presence_error_permission)
        var added: WatchedHome? = null
        return try {
            val userName = tokenManager.userName.first() ?: return error(R.string.presence_error_save)
            val home = WatchedHome(homeId, UUID.randomUUID().toString(), latitude, longitude, userName)
            // One the server no longer has: it was removed from another phone
            store.all().filter { it.homeId == homeId }.forEach { stopWatching(it) }
            store.add(home)
            added = home
            val response = apiService.registerPhone(home.installationId, homeId, RegisterPhoneRequest(phoneName(), atHome))
            if (!response.isSuccessful) {
                store.remove(home.installationId)
                return error(R.string.presence_error_save, response.code())
            }
            watch(home)
            PresenceRefreshWorker.schedule(context)
            Result.Success(Unit)
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            // Half done: do not leave a phone on the server that will never report
            Log.w(TAG, "Could not watch home", e)
            added?.let { disable(it) }
            if (Result.isConnectionException(e)) Result.connectionError() else error(R.string.presence_error_geofence)
        }
    }

    /** Corrects where the home is for this phone */
    suspend fun move(home: WatchedHome, latitude: Double, longitude: Double): Result<Unit> {
        val moved = home.copy(latitude = latitude, longitude = longitude)
        return try {
            watch(moved) // same id: takes the place of the old one, and says at once on which side it is
            store.remove(home.installationId)
            store.add(moved)
            reportPosition()
            Result.Success(Unit)
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            Log.w(TAG, "Could not move the home", e)
            error(R.string.presence_error_geofence)
        }
    }

    /**
     * Stops watching every home and removes the phone from the server, so the rules do not
     * wait for it. [token] when the session has just been closed.
     */
    suspend fun disable(token: String? = null) = store.all().forEach { disable(it, token) }

    private suspend fun disable(home: WatchedHome, token: String? = null) {
        stopWatching(home)
        try {
            apiService.deletePhone(home.installationId, home.homeId, token?.let { "Bearer $it" })
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            Log.w(TAG, "Could not remove the phone from the server", e)
        }
    }

    /** Takes a phone out of the home: this one or another */
    suspend fun remove(homeId: Int, installationId: String): Result<Unit> = try {
        val response = apiService.deletePhone(installationId, homeId)
        if (response.isSuccessful) {
            store.find(installationId)?.let { stopWatching(it) }
            Result.Success(Unit)
        } else error(R.string.presence_error_save, response.code())
    } catch (e: CancellationException) {
        throw e
    } catch (e: Exception) {
        Result.fromException(e)
    }

    /**
     * Sets the geofences again: Android forgets them when the phone restarts or the location is
     * switched off. Then it tells the server where the phone is, in case a crossing was missed.
     */
    suspend fun refresh() {
        // Session closed (e.g. the password was changed on another phone): wait for the login
        if (tokenManager.getTokenSync() == null) return
        val userName = tokenManager.userName.first()
        store.all().forEach { home ->
            when {
                // Somebody else signed in on this phone
                userName != home.userName -> stopWatching(home)
                // Without the permission it would stay "home" or "away" for ever; offline, next time
                !hasPermissions(context) -> { remove(home.homeId, home.installationId) }
                else -> try {
                    if (home.homeId == FIRST_HOME) geofencing.removeGeofences(listOf(OLD_GEOFENCE_ID)).await()
                    watch(home)
                } catch (e: CancellationException) {
                    throw e
                } catch (e: Exception) {
                    Log.w(TAG, "Could not set the geofence again", e) // location off: next time
                }
            }
        }
        if (hasPermissions(context)) reportPosition()
    }

    @SuppressLint("MissingPermission") // the caller checks hasPermissions
    private suspend fun reportPosition() {
        val homes = store.all().ifEmpty { return }
        val location = try {
            LocationServices.getFusedLocationProviderClient(context).getCurrentLocation(
                CurrentLocationRequest.Builder()
                    .setPriority(Priority.PRIORITY_BALANCED_POWER_ACCURACY)
                    .setMaxUpdateAgeMillis(60_000)
                    .setDurationMillis(30_000)
                    .build(),
                null
            ).await()
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            Log.w(TAG, "Could not get the position", e)
            null
        } ?: return
        homes.forEach { home ->
            val meters = FloatArray(1)
            Location.distanceBetween(home.latitude, home.longitude, location.latitude, location.longitude, meters)
            isInside(meters[0], location.accuracy)?.let { report(home.installationId, it) }
        }
    }

    /** False when it has to be tried again */
    suspend fun report(installationId: String, atHome: Boolean): Boolean {
        val home = store.find(installationId) ?: return true
        if (tokenManager.getTokenSync() == null || tokenManager.userName.first() != home.userName) return true
        return try {
            val response = apiService.reportPhone(installationId, home.homeId, PhoneStateRequest(atHome))
            // Removed from another phone, or the home is no longer shared with this user
            if (response.code() == 404) stopWatching(home)
            response.isSuccessful || response.code() in 400..499
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            Log.w(TAG, "Could not report", e)
            false
        }
    }

    private suspend fun stopWatching(home: WatchedHome) {
        store.remove(home.installationId)
        if (store.all().isEmpty()) PresenceRefreshWorker.cancel(context)
        try {
            geofencing.removeGeofences(listOf(home.installationId)).await()
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            Log.w(TAG, "Could not remove the geofence", e)
        }
    }

    @SuppressLint("MissingPermission") // the callers check hasPermissions
    private suspend fun watch(home: WatchedHome) {
        val geofence = Geofence.Builder()
            .setRequestId(home.installationId)
            .setCircularRegion(home.latitude, home.longitude, RADIUS_METERS)
            .setExpirationDuration(Geofence.NEVER_EXPIRE)
            .setTransitionTypes(Geofence.GEOFENCE_TRANSITION_ENTER or Geofence.GEOFENCE_TRANSITION_EXIT)
            .setNotificationResponsiveness(RESPONSIVENESS_MS)
            .build()
        val request = GeofencingRequest.Builder()
            // Says at once on which side the phone is
            .setInitialTrigger(GeofencingRequest.INITIAL_TRIGGER_ENTER or GeofencingRequest.INITIAL_TRIGGER_EXIT)
            .addGeofence(geofence)
            .build()
        geofencing.addGeofences(request, geofenceIntent()).await()
    }

    /** Mutable: Google Play services adds the crossing to it */
    private fun geofenceIntent(): PendingIntent = PendingIntent.getBroadcast(
        context,
        0,
        Intent(context, GeofenceReceiver::class.java),
        PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_MUTABLE
    )
}
