package com.crashbit.pvpccheap4.presence

import android.content.Context
import androidx.work.BackoffPolicy
import androidx.work.Constraints
import androidx.work.CoroutineWorker
import androidx.work.ExistingPeriodicWorkPolicy
import androidx.work.ExistingWorkPolicy
import androidx.work.NetworkType
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.OutOfQuotaPolicy
import androidx.work.PeriodicWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.WorkerParameters
import androidx.work.workDataOf
import dagger.hilt.EntryPoint
import dagger.hilt.InstallIn
import dagger.hilt.android.EntryPointAccessors
import dagger.hilt.components.SingletonComponent
import java.util.concurrent.TimeUnit

@EntryPoint
@InstallIn(SingletonComponent::class)
interface PresenceDependencies {
    fun homePresence(): HomePresence
}

internal fun homePresence(context: Context): HomePresence =
    EntryPointAccessors.fromApplication(context, PresenceDependencies::class.java).homePresence()

/** Sends "home" or "away" to the server, as soon as there is network */
class PresenceReportWorker(context: Context, params: WorkerParameters) : CoroutineWorker(context, params) {

    override suspend fun doWork(): Result {
        val installationId = inputData.getString(INSTALLATION_ID) ?: return Result.success()
        return if (homePresence(applicationContext).report(installationId, inputData.getBoolean(AT_HOME, true))) Result.success()
        else Result.retry()
    }

    companion object {
        private const val WORK_NAME = "presence-report"
        private const val INSTALLATION_ID = "installation_id"
        private const val AT_HOME = "at_home"

        /** Only the last crossing of each home counts: it replaces one that could not be sent yet */
        fun enqueue(context: Context, installationId: String, atHome: Boolean) {
            val request = OneTimeWorkRequestBuilder<PresenceReportWorker>()
                .setInputData(workDataOf(INSTALLATION_ID to installationId, AT_HOME to atHome))
                .setConstraints(Constraints.Builder().setRequiredNetworkType(NetworkType.CONNECTED).build())
                .setExpedited(OutOfQuotaPolicy.RUN_AS_NON_EXPEDITED_WORK_REQUEST)
                .setBackoffCriteria(BackoffPolicy.LINEAR, 30, TimeUnit.SECONDS)
                .build()
            WorkManager.getInstance(context).enqueueUniqueWork("$WORK_NAME-$installationId", ExistingWorkPolicy.REPLACE, request)
        }

        /** A newer crossing reached the server: one still waiting is out of date */
        fun cancel(context: Context, installationId: String) {
            WorkManager.getInstance(context).cancelUniqueWork("$WORK_NAME-$installationId")
        }
    }
}

/** Every hour sets the geofences again, in case Android dropped them */
class PresenceRefreshWorker(context: Context, params: WorkerParameters) : CoroutineWorker(context, params) {

    override suspend fun doWork(): Result {
        homePresence(applicationContext).refresh()
        return Result.success()
    }

    companion object {
        private const val WORK_NAME = "presence-refresh"
        private const val WORK_NAME_NOW = "presence-refresh-now"

        fun schedule(context: Context) {
            // The first run would come right after setting the geofence
            val request = PeriodicWorkRequestBuilder<PresenceRefreshWorker>(1, TimeUnit.HOURS)
                .setInitialDelay(1, TimeUnit.HOURS)
                .build()
            WorkManager.getInstance(context)
                .enqueueUniquePeriodicWork(WORK_NAME, ExistingPeriodicWorkPolicy.UPDATE, request)
        }

        /** After a restart, an update or when the app opens */
        fun refreshNow(context: Context) {
            WorkManager.getInstance(context).enqueueUniqueWork(
                WORK_NAME_NOW,
                ExistingWorkPolicy.KEEP,
                OneTimeWorkRequestBuilder<PresenceRefreshWorker>().build()
            )
        }

        fun cancel(context: Context) {
            WorkManager.getInstance(context).cancelUniqueWork(WORK_NAME)
        }
    }
}
