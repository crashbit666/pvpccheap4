package com.crashbit.pvpccheap4.ui.screens.devices

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.TextMeasurer
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.hilt.lifecycle.viewmodel.compose.hiltViewModel
import androidx.lifecycle.ViewModel
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewModelScope
import com.crashbit.pvpccheap4.R
import com.crashbit.pvpccheap4.data.model.DeviceHistory
import com.crashbit.pvpccheap4.data.model.HistoryEvent
import com.crashbit.pvpccheap4.data.model.HistoryHour
import com.crashbit.pvpccheap4.data.repository.DeviceRepository
import com.crashbit.pvpccheap4.data.repository.Result
import com.crashbit.pvpccheap4.ui.formatDayTitle
import com.crashbit.pvpccheap4.ui.formatPrice
import dagger.assisted.Assisted
import dagger.assisted.AssistedFactory
import dagger.assisted.AssistedInject
import dagger.hilt.android.lifecycle.HiltViewModel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import java.time.LocalDate
import java.time.LocalDateTime
import java.util.Locale

/** Readings are kept this long on the server */
private const val MAX_DAYS_BACK = 400L

private val OnGreen = Color(0xFF4CAF50)

data class DeviceHistoryUiState(
    val date: LocalDate = LocalDate.now(),
    val history: DeviceHistory? = null,
    val isLoading: Boolean = true,
    val error: String? = null
)

@HiltViewModel(assistedFactory = DeviceHistoryViewModel.Factory::class)
class DeviceHistoryViewModel @AssistedInject constructor(
    @Assisted private val deviceId: Int,
    private val deviceRepository: DeviceRepository
) : ViewModel() {

    @AssistedFactory
    interface Factory {
        fun create(deviceId: Int): DeviceHistoryViewModel
    }

    private val _uiState = MutableStateFlow(DeviceHistoryUiState())
    val uiState: StateFlow<DeviceHistoryUiState> = _uiState.asStateFlow()

    init {
        load(LocalDate.now())
    }

    fun load(date: LocalDate) {
        _uiState.value = _uiState.value.copy(date = date, isLoading = true, error = null)
        viewModelScope.launch {
            _uiState.value = when (val result = deviceRepository.getDeviceHistory(deviceId, date.toString())) {
                is Result.Success -> _uiState.value.copy(history = result.data, isLoading = false)
                is Result.Error -> _uiState.value.copy(history = null, error = result.message, isLoading = false)
                is Result.Loading -> _uiState.value
            }
        }
    }

    fun previousDay() {
        val date = _uiState.value.date.minusDays(1)
        if (date >= LocalDate.now().minusDays(MAX_DAYS_BACK)) load(date)
    }

    /** Up to tomorrow, whose planned hours are known once its prices are */
    fun nextDay() {
        val date = _uiState.value.date.plusDays(1)
        if (date <= LocalDate.now().plusDays(1)) load(date)
    }
}

/** A day of one device in charts: price and hours on, power measured, cost, and what the rules did */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun DeviceHistoryScreen(
    deviceId: Int,
    deviceName: String,
    onNavigateBack: () -> Unit,
    viewModel: DeviceHistoryViewModel = hiltViewModel<DeviceHistoryViewModel, DeviceHistoryViewModel.Factory>(
        key = "history-$deviceId",
        creationCallback = { factory -> factory.create(deviceId) }
    )
) {
    val uiState by viewModel.uiState.collectAsStateWithLifecycle()

    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text(deviceName) },
                navigationIcon = {
                    IconButton(onClick = onNavigateBack) {
                        Icon(painterResource(R.drawable.ic_arrow_back), contentDescription = stringResource(R.string.history_back))
                    }
                }
            )
        }
    ) { padding ->
        Column(
            modifier = Modifier
                .fillMaxSize()
                .padding(padding)
                .verticalScroll(rememberScrollState())
                .padding(horizontal = 16.dp, vertical = 8.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp)
        ) {
            DaySelector(uiState.date, onPrevious = viewModel::previousDay, onNext = viewModel::nextDay)
            val history = uiState.history
            when {
                uiState.isLoading && history == null -> Box(Modifier.fillMaxWidth().padding(32.dp), Alignment.Center) {
                    CircularProgressIndicator()
                }
                uiState.error != null -> Column(horizontalAlignment = Alignment.CenterHorizontally, modifier = Modifier.fillMaxWidth()) {
                    Text(uiState.error!!, color = MaterialTheme.colorScheme.error)
                    TextButton(onClick = { viewModel.load(uiState.date) }) { Text(stringResource(R.string.history_retry)) }
                }
                history != null -> HistoryContent(history, uiState.date)
            }
        }
    }
}

@Composable
private fun DaySelector(date: LocalDate, onPrevious: () -> Unit, onNext: () -> Unit) {
    val today = LocalDate.now()
    val title = when (date) {
        today -> stringResource(R.string.history_today)
        today.minusDays(1) -> stringResource(R.string.history_yesterday)
        today.plusDays(1) -> stringResource(R.string.history_tomorrow)
        else -> formatDayTitle(date)
    }
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        IconButton(onClick = onPrevious) {
            Icon(painterResource(R.drawable.ic_chevron_left), contentDescription = stringResource(R.string.history_previous_day))
        }
        Text(
            capitalized(title),
            style = MaterialTheme.typography.titleMedium,
            modifier = Modifier.weight(1f),
            textAlign = TextAlign.Center
        )
        IconButton(onClick = onNext, enabled = date < today.plusDays(1)) {
            Icon(painterResource(R.drawable.ic_chevron_right), contentDescription = stringResource(R.string.history_next_day))
        }
    }
}

@Composable
private fun HistoryContent(history: DeviceHistory, date: LocalDate) {
    SummaryCard(history)

    ChartCard(stringResource(R.string.history_price_title)) {
        val prices = history.hours.map { it.price }
        if (prices.all { it == null }) {
            Text(stringResource(R.string.history_no_prices), style = MaterialTheme.typography.bodyMedium)
        } else {
            val now = LocalDateTime.now().takeIf { date == LocalDate.now() }
            HourBars(
                hours = history.hours,
                values = prices,
                label = { String.format(Locale.getDefault(), "%.3f", it) },
                unit = "€/kWh",
                now = now
            )
            StateLegend(history.hours)
        }
    }

    ChartCard(stringResource(R.string.history_power_title)) {
        if (history.readings.isEmpty()) {
            Text(
                stringResource(
                    if (history.hoursOn > 0) R.string.history_no_readings else R.string.history_no_readings_off
                ),
                style = MaterialTheme.typography.bodyMedium
            )
        } else {
            PowerChart(history)
        }
    }

    val costs = history.hours.map { it.costEur?.takeIf { c -> c > 0 } }
    if (costs.any { it != null }) {
        ChartCard(stringResource(R.string.history_cost_title)) {
            HourBars(
                hours = history.hours,
                values = costs,
                label = { eurosText(it) },
                unit = null,
                now = null
            )
        }
    }

    if (history.events.isNotEmpty()) {
        ChartCard(stringResource(R.string.history_events_title)) {
            historyRows(history.events).forEach { row ->
                val e = row.first
                val last = row.last
                Row(Modifier.fillMaxWidth().padding(vertical = 2.dp)) {
                    val from = e.at.substring(11, 16)
                    Text(
                        // A run lasts until the end of the hour of its last command
                        if (last == null) from else "$from–%02d:00".format((LocalDateTime.parse(last.at).hour + 1) % 24),
                        style = MaterialTheme.typography.bodyMedium,
                        fontWeight = FontWeight.Medium,
                        modifier = Modifier.width(104.dp)
                    )
                    Column(Modifier.weight(1f)) {
                        val on = e.action == "turn_on"
                        Text(
                            stringResource(
                                when {
                                    !e.success && on -> R.string.history_failed_on
                                    !e.success -> R.string.history_failed_off
                                    on -> R.string.history_event_on
                                    else -> R.string.history_event_off
                                },
                                e.ruleName
                            ),
                            style = MaterialTheme.typography.bodyMedium,
                            color = if (e.success) MaterialTheme.colorScheme.onSurface else MaterialTheme.colorScheme.error
                        )
                        if (!e.success) {
                            val reason = when (failureReason(e.error)) {
                                FailureReason.NO_ANSWER -> stringResource(R.string.history_reason_no_answer)
                                FailureReason.CONNECTION -> stringResource(R.string.history_reason_connection)
                                FailureReason.ACCESS -> stringResource(R.string.history_reason_access)
                                FailureReason.OTHER -> e.error?.let { stringResource(R.string.history_reason_other, it) }
                            }
                            val tries = if (row.tries > 1) {
                                pluralStringResource(R.plurals.history_tries, row.tries, row.tries)
                            } else {
                                null
                            }
                            listOfNotNull(reason, tries).joinToString(" ").takeIf { it.isNotEmpty() }?.let {
                                Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
                            }
                        } else if (row.recovered > 0) {
                            Text(
                                pluralStringResource(R.plurals.history_recovered, row.recovered, row.recovered),
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant
                            )
                        }
                    }
                }
            }
        }
    }
    Spacer(Modifier.height(16.dp))
}

@Composable
private fun SummaryCard(history: DeviceHistory) {
    Card(
        modifier = Modifier.fillMaxWidth(),
        colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.secondaryContainer)
    ) {
        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            val onColor = MaterialTheme.colorScheme.onSecondaryContainer
            Text(
                pluralStringResource(R.plurals.history_hours_on, history.hoursOn, history.hoursOn),
                style = MaterialTheme.typography.titleLarge,
                fontWeight = FontWeight.Bold,
                color = onColor
            )
            if (history.energyKwh != null && history.costEur != null) {
                Text(
                    stringResource(
                        R.string.history_energy_cost,
                        kwhText(history.energyKwh),
                        eurosText(history.costEur)
                    ),
                    style = MaterialTheme.typography.bodyLarge,
                    color = onColor
                )
            }
            if (history.avgPricePaid != null && history.avgPriceDay != null) {
                Text(
                    stringResource(R.string.history_avg_prices, formatPrice(history.avgPricePaid), formatPrice(history.avgPriceDay)),
                    style = MaterialTheme.typography.bodyMedium,
                    color = onColor
                )
            } else if (history.avgPriceDay != null) {
                Text(
                    stringResource(R.string.history_avg_day, formatPrice(history.avgPriceDay)),
                    style = MaterialTheme.typography.bodyMedium,
                    color = onColor
                )
            }
            history.savedEur?.let {
                Text(
                    stringResource(
                        if (it >= 0) R.string.history_saved else R.string.history_overpaid,
                        eurosText(kotlin.math.abs(it))
                    ),
                    style = MaterialTheme.typography.bodyMedium,
                    fontWeight = FontWeight.Medium,
                    color = onColor
                )
            }
            if (history.hoursOn > 0 && history.energyKwh == null) {
                Text(
                    stringResource(R.string.history_set_power),
                    style = MaterialTheme.typography.bodySmall,
                    color = onColor.copy(alpha = 0.8f)
                )
            }
        }
    }
}

@Composable
private fun ChartCard(title: String, content: @Composable () -> Unit) {
    Card(
        modifier = Modifier.fillMaxWidth(),
        colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceVariant.copy(alpha = 0.5f))
    ) {
        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Text(title, style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.Medium)
            content()
        }
    }
}

private fun capitalized(text: String) = text.replaceFirstChar { it.titlecase(Locale.getDefault()) }

private fun eurosText(value: Double) = String.format(Locale.getDefault(), "%.2f €", value)

private fun kwhText(value: Double) = String.format(Locale.getDefault(), "%.2f kWh", value)

/** Hour of the day with its fraction, from "2026-11-30T14:05:00" */
private fun hourOfDay(timestamp: String): Float {
    val t = LocalDateTime.parse(timestamp)
    return t.hour + t.minute / 60f
}

@Composable
private fun stateColor(state: String): Color = when (state) {
    "on" -> OnGreen
    "planned" -> OnGreen.copy(alpha = 0.45f)
    "failed" -> MaterialTheme.colorScheme.error
    "done" -> MaterialTheme.colorScheme.tertiary
    "away" -> MaterialTheme.colorScheme.secondary
    else -> MaterialTheme.colorScheme.onSurfaceVariant.copy(alpha = 0.35f)
}

private const val CHART_LEFT = 44f
private const val CHART_BOTTOM = 18f

/** Bars per hour coloured by what the rules did, with the scale on the left and the hours below */
@Composable
private fun HourBars(
    hours: List<HistoryHour>,
    values: List<Double?>,
    label: (Double) -> String,
    unit: String?,
    now: LocalDateTime?
) {
    val colors = hours.map { stateColor(it.state) }
    val textMeasurer = rememberTextMeasurer()
    val axisColor = MaterialTheme.colorScheme.onSurfaceVariant
    val nowColor = MaterialTheme.colorScheme.primary
    val max = values.filterNotNull().maxOrNull() ?: return
    val min = values.filterNotNull().minOrNull() ?: 0.0
    Canvas(Modifier.fillMaxWidth().height(160.dp)) {
        val left = CHART_LEFT.dp.toPx()
        val bottom = size.height - CHART_BOTTOM.dp.toPx()
        val slot = (size.width - left) / 24f
        val scale = if (max > 0) bottom / max.toFloat() else 0f
        hours.forEachIndexed { i, h ->
            val v = values.getOrNull(i) ?: return@forEachIndexed
            val x = left + hourOfDay(h.hour) * slot
            val height = (v.toFloat() * scale).coerceAtLeast(2f)
            drawRect(colors[i], Offset(x + slot * 0.12f, bottom - height), Size(slot * 0.76f, height))
        }
        now?.let {
            val x = left + (it.hour + it.minute / 60f) * slot
            drawLine(nowColor, Offset(x, 0f), Offset(x, bottom), strokeWidth = 2.dp.toPx())
        }
        drawYLabels(textMeasurer, axisColor, label(max), label(min), max, min, scale, bottom)
        drawHourAxis(textMeasurer, axisColor, left, slot, bottom)
    }
    unit?.let {
        Text(it, style = MaterialTheme.typography.labelSmall, color = axisColor)
    }
}

/** The power the plug measured, as an area over the hours a rule had it on */
@Composable
private fun PowerChart(history: DeviceHistory) {
    val textMeasurer = rememberTextMeasurer()
    val axisColor = MaterialTheme.colorScheme.onSurfaceVariant
    val lineColor = MaterialTheme.colorScheme.primary
    val bandColors = history.hours.map { stateColor(it.state) }
    val points = remember(history) { history.readings.map { hourOfDay(it.at) to it.watts } }
    val max = (points.maxOfOrNull { it.second } ?: 0f).coerceAtLeast(1f)
    Canvas(Modifier.fillMaxWidth().height(160.dp)) {
        val left = CHART_LEFT.dp.toPx()
        val band = 6.dp.toPx()
        val bottom = size.height - CHART_BOTTOM.dp.toPx() - band - 2.dp.toPx()
        val slot = (size.width - left) / 24f
        val scale = bottom / max
        // Readings come every few minutes while the plug is on: a gap longer
        // than this means it was off in between
        val gap = 0.25f
        var path: Path? = null
        var area: Path? = null
        var last: Pair<Float, Float>? = null
        val strokes = mutableListOf<Pair<Path, Path>>()
        for ((h, w) in points) {
            val x = left + h * slot
            val y = bottom - w * scale
            if (last == null || h - last.first > gap) {
                if (path != null && area != null && last != null) {
                    area.lineTo(left + last.first * slot, bottom)
                    area.close()
                    strokes += path to area
                }
                path = Path().apply { moveTo(x, y) }
                area = Path().apply { moveTo(x, bottom); lineTo(x, y) }
            } else {
                path?.lineTo(x, y)
                area?.lineTo(x, y)
            }
            last = h to w
        }
        if (path != null && area != null && last != null) {
            area.lineTo(left + last.first * slot, bottom)
            area.close()
            strokes += path to area
        }
        strokes.forEach { (p, a) ->
            drawPath(a, lineColor.copy(alpha = 0.18f))
            drawPath(p, lineColor, style = Stroke(width = 2.dp.toPx()))
        }
        // What the rules did, as a strip under the power
        history.hours.forEachIndexed { i, h ->
            if (h.state == "off") return@forEachIndexed
            val x = left + hourOfDay(h.hour) * slot
            drawRect(bandColors[i], Offset(x, bottom + 2.dp.toPx()), Size(slot, band))
        }
        val maxLabel = "${max.toInt()} W"
        drawYLabels(textMeasurer, axisColor, maxLabel, "0 W", max.toDouble(), 0.0, scale, bottom)
        drawHourAxis(textMeasurer, axisColor, left, slot, bottom + band + 2.dp.toPx())
    }
}

private fun DrawScope.drawYLabels(
    textMeasurer: TextMeasurer,
    color: Color,
    maxLabel: String,
    minLabel: String,
    max: Double,
    min: Double,
    scale: Float,
    bottom: Float
) {
    val style = TextStyle(fontSize = 10.sp, color = color)
    drawText(textMeasurer, maxLabel, Offset(0f, 0f), style)
    if (min != max) {
        val y = (bottom - min.toFloat() * scale - 12.sp.toPx()).coerceAtLeast(14.sp.toPx())
        drawText(textMeasurer, minLabel, Offset(0f, y), style)
    }
    drawLine(color.copy(alpha = 0.3f), Offset(CHART_LEFT.dp.toPx(), bottom), Offset(size.width, bottom))
}

private fun DrawScope.drawHourAxis(textMeasurer: TextMeasurer, color: Color, left: Float, slot: Float, top: Float) {
    val style = TextStyle(fontSize = 10.sp, color = color)
    for (h in listOf(0, 6, 12, 18)) {
        drawText(textMeasurer, "%02d".format(h), Offset(left + h * slot, top + 2.dp.toPx()), style)
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun StateLegend(hours: List<HistoryHour>) {
    val states = listOf(
        "on" to R.string.history_state_on,
        "planned" to R.string.history_state_planned,
        "failed" to R.string.history_state_failed,
        "done" to R.string.history_state_done,
        "away" to R.string.history_state_away,
        "off" to R.string.history_state_off
    ).filter { (s, _) -> hours.any { it.state == s } }
    FlowRow(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        states.forEach { (state, label) ->
            Row(verticalAlignment = Alignment.CenterVertically) {
                Box(Modifier.size(10.dp).background(stateColor(state), CircleShape))
                Spacer(Modifier.width(4.dp))
                Text(stringResource(label), style = MaterialTheme.typography.labelSmall)
            }
        }
    }
}
