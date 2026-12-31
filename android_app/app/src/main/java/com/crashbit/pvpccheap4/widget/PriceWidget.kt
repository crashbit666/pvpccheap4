package com.crashbit.pvpccheap4.widget

import android.content.Context
import androidx.compose.runtime.Composable
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.glance.GlanceId
import androidx.glance.GlanceModifier
import androidx.glance.GlanceTheme
import androidx.glance.action.clickable
import androidx.glance.appwidget.GlanceAppWidget
import androidx.glance.appwidget.GlanceAppWidgetReceiver
import androidx.glance.action.actionStartActivity
import androidx.glance.appwidget.appWidgetBackground
import androidx.glance.appwidget.cornerRadius
import androidx.glance.appwidget.provideContent
import androidx.glance.background
import androidx.glance.layout.Alignment
import androidx.glance.layout.Column
import androidx.glance.layout.fillMaxSize
import androidx.glance.layout.padding
import androidx.glance.material3.ColorProviders
import androidx.glance.text.FontWeight
import androidx.glance.text.Text
import androidx.glance.text.TextStyle
import com.crashbit.pvpccheap4.MainActivity
import com.crashbit.pvpccheap4.R
import com.crashbit.pvpccheap4.alerts.cheapRanges
import com.crashbit.pvpccheap4.alerts.formatRanges
import com.crashbit.pvpccheap4.data.local.TokenManager
import com.crashbit.pvpccheap4.data.model.PriceData
import com.crashbit.pvpccheap4.data.repository.PriceRepository
import com.crashbit.pvpccheap4.data.repository.Result
import com.crashbit.pvpccheap4.ui.formatPrice
import com.crashbit.pvpccheap4.ui.theme.DarkColors
import com.crashbit.pvpccheap4.ui.theme.LightColors
import dagger.hilt.EntryPoint
import dagger.hilt.InstallIn
import dagger.hilt.android.EntryPointAccessors
import dagger.hilt.components.SingletonComponent
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.time.LocalTime

/** What the widget says about the cheap hours of today, seen from `nowHour` */
sealed interface CheapOutlook {
    /** This hour is cheap, and it stays so until [until] */
    data class Now(val until: Int) : CheapOutlook
    /** The stretches still to come */
    data class Later(val ranges: List<Pair<Int, Int>>) : CheapOutlook
    data object None : CheapOutlook
}

fun cheapOutlook(prices: List<PriceData>, nowHour: Int): CheapOutlook {
    val ranges = cheapRanges(prices)
    ranges.firstOrNull { (from, to) -> nowHour in from until to }?.let { return CheapOutlook.Now(it.second) }
    val later = ranges.filter { (from, _) -> from > nowHour }
    return if (later.isEmpty()) CheapOutlook.None else CheapOutlook.Later(later)
}

private fun hourLabel(hour: Int) = "%02d:00".format(hour % 24)

/** Home screen widget: the price of this hour and when the next cheap hours are. */
class PriceWidget : GlanceAppWidget() {

    @EntryPoint
    @InstallIn(SingletonComponent::class)
    interface Dependencies {
        fun priceRepository(): PriceRepository
        fun tokenManager(): TokenManager
    }

    override suspend fun provideGlance(context: Context, id: GlanceId) {
        val deps = EntryPointAccessors.fromApplication(context.applicationContext, Dependencies::class.java)
        val loggedIn = deps.tokenManager().getTokenSync() != null
        val prices = if (loggedIn) {
            withContext(Dispatchers.IO) {
                (deps.priceRepository().getPricesToday() as? Result.Success)?.data
            }
        } else null
        val hour = LocalTime.now().hour

        provideContent {
            GlanceTheme(colors = ColorProviders(light = LightColors, dark = DarkColors)) {
                Content(context, loggedIn, prices.orEmpty(), hour)
            }
        }
    }

    @Composable
    private fun Content(context: Context, loggedIn: Boolean, prices: List<PriceData>, hour: Int) {
        val current = prices.find { it.hour == hour }
        Column(
            modifier = GlanceModifier
                .fillMaxSize()
                .appWidgetBackground()
                .background(GlanceTheme.colors.widgetBackground)
                .cornerRadius(20.dp)
                .padding(horizontal = 16.dp, vertical = 10.dp)
                .clickable(actionStartActivity<MainActivity>()),
            verticalAlignment = Alignment.CenterVertically
        ) {
            if (current == null) {
                Text(
                    context.getString(if (loggedIn) R.string.widget_no_prices else R.string.widget_login),
                    style = TextStyle(color = GlanceTheme.colors.onSurface, fontSize = 14.sp)
                )
                return@Column
            }
            Text(
                context.getString(R.string.widget_now, "${hourLabel(hour)}–${hourLabel(hour + 1)}"),
                style = TextStyle(color = GlanceTheme.colors.onSurfaceVariant, fontSize = 12.sp),
                maxLines = 1
            )
            Text(
                formatPrice(current.price),
                style = TextStyle(
                    color = GlanceTheme.colors.onSurface,
                    fontSize = 22.sp,
                    fontWeight = FontWeight.Bold
                ),
                maxLines = 1
            )
            val outlook = cheapOutlook(prices, hour)
            Text(
                when (outlook) {
                    is CheapOutlook.Now -> context.getString(R.string.widget_cheap_now, hourLabel(outlook.until))
                    is CheapOutlook.Later -> context.getString(R.string.widget_next_cheap, formatRanges(outlook.ranges))
                    CheapOutlook.None -> context.getString(R.string.widget_no_cheap)
                },
                style = TextStyle(
                    color = if (outlook is CheapOutlook.None) GlanceTheme.colors.onSurfaceVariant
                    else GlanceTheme.colors.primary,
                    fontSize = 12.sp,
                    fontWeight = FontWeight.Medium
                ),
                maxLines = 2
            )
        }
    }
}

class PriceWidgetReceiver : GlanceAppWidgetReceiver() {
    override val glanceAppWidget: GlanceAppWidget = PriceWidget()
}
