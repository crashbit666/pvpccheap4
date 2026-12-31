package com.crashbit.pvpccheap4.alerts

import android.Manifest
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat
import androidx.work.Constraints
import androidx.work.CoroutineWorker
import androidx.work.ExistingPeriodicWorkPolicy
import androidx.work.NetworkType
import androidx.work.PeriodicWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.WorkerParameters
import com.crashbit.pvpccheap4.MainActivity
import com.crashbit.pvpccheap4.R
import com.crashbit.pvpccheap4.data.local.TokenManager
import com.crashbit.pvpccheap4.data.model.Alert
import com.crashbit.pvpccheap4.data.repository.DeviceRepository
import com.crashbit.pvpccheap4.data.repository.HomeRepository
import com.crashbit.pvpccheap4.data.repository.PriceRepository
import com.crashbit.pvpccheap4.ui.formatPrice
import com.crashbit.pvpccheap4.widget.PriceWidget
import androidx.glance.appwidget.updateAll
import java.time.LocalDateTime
import com.crashbit.pvpccheap4.data.repository.Result as DataResult
import dagger.hilt.EntryPoint
import dagger.hilt.InstallIn
import dagger.hilt.android.EntryPointAccessors
import dagger.hilt.components.SingletonComponent
import java.util.concurrent.TimeUnit

/** "No s'ha pogut apagar Enchufe caldera" */
fun Alert.title(context: Context): String = context.getString(
    if (action == "turn_on") R.string.devices_alert_title_on else R.string.devices_alert_title_off,
    deviceName
)

/** "A les 01:00 del 23/10/2026 · regla patinet" */
fun Alert.detail(context: Context): String = context.getString(
    R.string.devices_alert_detail,
    failedAt.substringAfter('T').take(5),
    failedAt.take(10).split('-').reversed().joinToString("/"),
    ruleName
)

/**
 * Every 15 minutes asks the server for device actions that failed after the
 * retries (e.g. a plug that could not be turned off) and shows each new one
 * as a notification.
 */
class AlertsWorker(
    context: Context,
    params: WorkerParameters
) : CoroutineWorker(context, params) {

    @EntryPoint
    @InstallIn(SingletonComponent::class)
    interface Dependencies {
        fun deviceRepository(): DeviceRepository
        fun homeRepository(): HomeRepository
        fun tokenManager(): TokenManager
        fun priceRepository(): PriceRepository
    }

    override suspend fun doWork(): Result {
        val deps = EntryPointAccessors.fromApplication(applicationContext, Dependencies::class.java)
        val tokenManager = deps.tokenManager()
        // The widget shows the price of the hour: this keeps it moving
        runCatching { PriceWidget().updateAll(applicationContext) }
        if (tokenManager.getTokenSync() == null) {
            // Without a session nothing is watched any more: say it, once
            if (canNotify(applicationContext) && tokenManager.takeExpiryNotice()) {
                ensureChannel(applicationContext)
                notify(
                    applicationContext,
                    SESSION_NOTIFICATION,
                    applicationContext.getString(R.string.account_session_expired_title),
                    applicationContext.getString(R.string.account_session_expired_text)
                )
            }
            return Result.success()
        }

        announceCheapHours(deps)

        // Of every home, not only the one the app is showing
        val homes = when (val result = deps.homeRepository().refresh()) {
            is DataResult.Success -> result.data
            else -> return Result.retry()
        }
        val alerts = homes.flatMap { home ->
            when (val result = deps.deviceRepository().getAlerts(homeId = home.id)) {
                is DataResult.Success -> result.data
                else -> return Result.retry()
            }
        }
        val lastShown = tokenManager.lastNotifiedAlert()
        val fresh = alerts.filter { it.executionId > lastShown }
        if (fresh.isEmpty()) return Result.success()

        if (canNotify(applicationContext)) {
            ensureChannel(applicationContext)
            fresh.forEach { alert ->
                notify(applicationContext, alert.executionId, alert.title(applicationContext), alert.detail(applicationContext))
            }
        }
        tokenManager.setLastNotifiedAlert(fresh.maxOf { it.executionId })
        return Result.success()
    }

    /**
     * Once tomorrow's prices are out (in the evening), says when the cheap
     * hours are, so the user can plan what no rule runs for them.
     */
    private suspend fun announceCheapHours(deps: Dependencies) {
        val now = LocalDateTime.now()
        if (now.hour < FIRST_ANNOUNCE_HOUR || !canNotify(applicationContext)) return
        val tomorrow = now.toLocalDate().plusDays(1).toString()
        val tokenManager = deps.tokenManager()
        if (tokenManager.cheapHoursDay() == tomorrow) return
        val prices = (deps.priceRepository().getPricesTomorrow() as? DataResult.Success)?.data
        if (prices.isNullOrEmpty()) return

        val cheapest = prices.minOf { it.price }
        createChannel(
            applicationContext, PRICES_CHANNEL_ID, NotificationManager.IMPORTANCE_DEFAULT,
            R.string.main_cheap_channel_name, R.string.main_cheap_channel_description
        )
        notify(
            applicationContext,
            CHEAP_NOTIFICATION,
            applicationContext.getString(R.string.main_cheap_title),
            applicationContext.getString(
                R.string.main_cheap_text, formatRanges(cheapRanges(prices)), formatPrice(cheapest)
            ),
            channel = PRICES_CHANNEL_ID,
            icon = R.drawable.ic_euro
        )
        tokenManager.setCheapHoursDay(tomorrow)
    }

    companion object {
        private const val PRICES_CHANNEL_ID = "daily_prices"
        private const val CHEAP_NOTIFICATION = Int.MAX_VALUE - 1
        /** Tomorrow's prices are published in the evening */
        private const val FIRST_ANNOUNCE_HOUR = 20
        private const val WORK_NAME = "device-alerts"
        private const val CHANNEL_ID = "device_alerts"
        private const val SESSION_NOTIFICATION = Int.MAX_VALUE

        fun schedule(context: Context) {
            val request = PeriodicWorkRequestBuilder<AlertsWorker>(15, TimeUnit.MINUTES)
                .setConstraints(
                    Constraints.Builder().setRequiredNetworkType(NetworkType.CONNECTED).build()
                )
                .build()
            WorkManager.getInstance(context)
                .enqueueUniquePeriodicWork(WORK_NAME, ExistingPeriodicWorkPolicy.KEEP, request)
        }

        fun cancel(context: Context) {
            WorkManager.getInstance(context).cancelUniqueWork(WORK_NAME)
        }

        fun canNotify(context: Context): Boolean =
            ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) ==
                PackageManager.PERMISSION_GRANTED

        private fun ensureChannel(context: Context) = createChannel(
            context, CHANNEL_ID, NotificationManager.IMPORTANCE_HIGH,
            R.string.devices_alerts_channel_name, R.string.devices_alerts_channel_description
        )

        private fun createChannel(context: Context, id: String, importance: Int, name: Int, description: Int) {
            val channel = NotificationChannel(id, context.getString(name), importance).apply {
                this.description = context.getString(description)
            }
            context.getSystemService(NotificationManager::class.java).createNotificationChannel(channel)
        }

        @Suppress("MissingPermission") // checked by canNotify()
        private fun notify(
            context: Context,
            id: Int,
            title: String,
            text: String,
            channel: String = CHANNEL_ID,
            icon: Int = R.drawable.ic_warning
        ) {
            val open = PendingIntent.getActivity(
                context,
                0,
                Intent(context, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
                PendingIntent.FLAG_IMMUTABLE
            )
            val notification = NotificationCompat.Builder(context, channel)
                .setSmallIcon(icon)
                .setContentTitle(title)
                .setContentText(text)
                .setStyle(NotificationCompat.BigTextStyle().bigText(text))
                .setContentIntent(open)
                .setAutoCancel(true)
                .build()
            NotificationManagerCompat.from(context).notify(id, notification)
        }
    }
}
