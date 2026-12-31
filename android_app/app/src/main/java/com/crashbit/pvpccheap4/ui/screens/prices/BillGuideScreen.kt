package com.crashbit.pvpccheap4.ui.screens.prices

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.foundation.selection.selectable
import androidx.compose.ui.semantics.Role
import com.crashbit.pvpccheap4.data.model.BillSocial
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.hilt.lifecycle.viewmodel.compose.hiltViewModel
import androidx.lifecycle.ViewModel
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewModelScope
import com.crashbit.pvpccheap4.R
import com.crashbit.pvpccheap4.data.model.Bill
import com.crashbit.pvpccheap4.data.model.BillFixed
import com.crashbit.pvpccheap4.data.model.BillHour
import com.crashbit.pvpccheap4.data.model.BillTaxes
import com.crashbit.pvpccheap4.data.model.Tariff
import com.crashbit.pvpccheap4.data.repository.AuthRepository
import com.crashbit.pvpccheap4.data.repository.PriceRepository
import com.crashbit.pvpccheap4.data.repository.Result
import com.crashbit.pvpccheap4.ui.formatPrice
import dagger.hilt.android.lifecycle.HiltViewModel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import java.time.LocalDate
import java.time.LocalTime
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import java.util.Locale
import javax.inject.Inject

data class BillGuideUiState(
    val isLoading: Boolean = true,
    val error: String? = null,
    val bill: Bill? = null,
    /** Only the owner of the home sets its contracted power */
    val canEdit: Boolean = false,
    val isSaving: Boolean = false,
    val saveError: String? = null
)

@HiltViewModel
class BillGuideViewModel @Inject constructor(
    private val priceRepository: PriceRepository,
    private val authRepository: AuthRepository
) : ViewModel() {
    private val _uiState = MutableStateFlow(BillGuideUiState())
    val uiState: StateFlow<BillGuideUiState> = _uiState.asStateFlow()

    init {
        load()
    }

    fun load() {
        viewModelScope.launch {
            _uiState.value = _uiState.value.copy(isLoading = true, error = null)
            val canEdit = (authRepository.getAccount() as? Result.Success)?.data?.isHomeOwner == true
            _uiState.value = when (val result = priceRepository.getBill()) {
                is Result.Success -> _uiState.value.copy(isLoading = false, bill = result.data, canEdit = canEdit)
                is Result.Error -> _uiState.value.copy(isLoading = false, error = result.message)
                is Result.Loading -> _uiState.value
            }
        }
    }

    fun savePower(powerKw: Double) = save { priceRepository.changePower(powerKw) }

    fun saveSocial(level: String, limitKwh: Int?, yearlyKwh: Double?) =
        save { priceRepository.changeSocial(level, limitKwh, yearlyKwh) }

    /** Saves a setting of the bill and shows the bill worked out with it */
    private fun save(change: suspend () -> Result<Unit>) {
        viewModelScope.launch {
            _uiState.value = _uiState.value.copy(isSaving = true, saveError = null)
            when (val result = change()) {
                is Result.Success -> {
                    (priceRepository.getBill() as? Result.Success)?.let {
                        _uiState.value = _uiState.value.copy(bill = it.data)
                    }
                    _uiState.value = _uiState.value.copy(isSaving = false)
                }
                is Result.Error -> _uiState.value = _uiState.value.copy(isSaving = false, saveError = result.message)
                is Result.Loading -> {}
            }
        }
    }
}

/** "5,5" or "5.5" → 5.5; null when it is not a power a home can contract */
fun parsePower(text: String): Double? =
    text.trim().replace(',', '.').toDoubleOrNull()?.takeIf { it > 0.0 && it <= MAX_POWER_KW }

const val MAX_POWER_KW = 15.0

/** The parts of a price, in the order they are stacked from the bottom */
private enum class Part(val labelRes: Int, val light: Long, val dark: Long) {
    TOLLS(R.string.bill_part_tolls, 0xFFF47230, 0xFFE76624),
    MARKET(R.string.bill_part_market, 0xFF257DE0, 0xFF338CED),
    SYSTEM(R.string.bill_part_system, 0xFFEE7FAC, 0xFFE24D8B),
    MARGIN(R.string.bill_part_margin, 0xFFF2A600, 0xFFD28E05),
    TAXES(R.string.bill_part_taxes, 0xFF00B894, 0xFF00A888);

    fun of(hour: BillHour) = when (this) {
        TOLLS -> hour.tolls
        MARKET -> hour.market
        SYSTEM -> hour.system
        MARGIN -> hour.margin
        TAXES -> hour.taxes
    }
}

@Composable
private fun Part.color() = Color(if (isSystemInDarkTheme()) dark else light)

/** The parts worth showing: those some hour of the day has */
private fun partsOf(bill: Bill) = Part.entries.filter { part -> bill.hours.any { part.of(it) > 0.00005 } }

private fun euros(amount: Double) = String.format(Locale.getDefault(), "%.2f €", amount)

private fun percent(rate: Double): String {
    val text = String.format(Locale.getDefault(), "%.2f", rate * 100).trimEnd('0').trimEnd(',', '.')
    return "$text %"
}

private fun hourRange(hour: Int) = "%02d:00 – %02d:00".format(hour, (hour + 1) % 24)

/** Hours of a period joined in ranges: [10, 11, 12, 13, 18] → "10–14 h, 18–19 h" */
fun hourRanges(hours: List<Int>): String {
    val ranges = mutableListOf<Pair<Int, Int>>()
    for (h in hours.sorted()) {
        val last = ranges.lastOrNull()
        if (last != null && last.second == h) ranges[ranges.lastIndex] = last.first to h + 1
        else ranges += h to h + 1
    }
    return ranges.joinToString(", ") { (from, to) -> "$from–$to h" }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun BillGuideScreen(
    onNavigateBack: () -> Unit,
    viewModel: BillGuideViewModel = hiltViewModel()
) {
    val uiState by viewModel.uiState.collectAsStateWithLifecycle()

    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text(stringResource(R.string.bill_title)) },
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
            val bill = uiState.bill
            when {
                bill != null -> BillContent(bill, uiState, viewModel::savePower, viewModel::saveSocial)
                uiState.isLoading -> Box(Modifier.fillMaxWidth().padding(32.dp), Alignment.Center) {
                    CircularProgressIndicator()
                }
                else -> Column(horizontalAlignment = Alignment.CenterHorizontally, modifier = Modifier.fillMaxWidth()) {
                    Text(uiState.error.orEmpty(), color = MaterialTheme.colorScheme.error)
                    TextButton(onClick = viewModel::load) { Text(stringResource(R.string.history_retry)) }
                }
            }
        }
    }
}

@Composable
private fun BillContent(
    bill: Bill,
    uiState: BillGuideUiState,
    onSavePower: (Double) -> Unit,
    onSaveSocial: (String, Int?, Double?) -> Unit
) {
    val pvpc = Tariff.of(bill.tariff) == Tariff.PVPC
    Text(
        stringResource(R.string.bill_intro),
        style = MaterialTheme.typography.bodyLarge
    )
    if (bill.hours.isEmpty()) {
        GuideCard(stringResource(R.string.bill_hours_title)) {
            Text(stringResource(R.string.main_prices_none), style = MaterialTheme.typography.bodyMedium)
        }
    } else {
        HoursCard(bill)
    }
    if (bill.taxes == null) {
        // Outside Spain we only know the market price
        GuideCard(stringResource(R.string.bill_market_only_title)) {
            Text(stringResource(R.string.bill_market_only_text), style = MaterialTheme.typography.bodyMedium)
        }
        return
    }
    if (bill.hours.any { it.period != null }) PeriodsCard(bill, pvpc)
    TaxesCard(bill.taxes)
    bill.fixed?.let { FixedCard(it, pvpc, uiState, onSavePower) }
    // Only the PVPC can carry the social bonus
    if (pvpc && (uiState.canEdit || bill.social != null)) SocialCard(bill, uiState, onSaveSocial)
    GuideCard(stringResource(R.string.bill_save_title)) {
        Text(stringResource(R.string.bill_save_text), style = MaterialTheme.typography.bodyMedium)
    }
}

@Composable
private fun GuideCard(title: String, content: @Composable () -> Unit) {
    Card(Modifier.fillMaxWidth()) {
        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Text(title, style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
            content()
        }
    }
}

/** Every hour of the day as a bar of its parts; touching one shows its figures */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun HoursCard(bill: Bill) {
    val parts = partsOf(bill)
    val now = LocalTime.now().hour
    var selectedHour by rememberSaveable {
        mutableIntStateOf(bill.hours.firstOrNull { it.hour == now }?.hour ?: bill.hours.first().hour)
    }
    val selected = bill.hours.firstOrNull { it.hour == selectedHour } ?: bill.hours.first()

    GuideCard(stringResource(R.string.bill_hours_title)) {
        Text(
            stringResource(if (bill.taxes != null) R.string.bill_hours_text else R.string.bill_hours_text_market),
            style = MaterialTheme.typography.bodyMedium
        )
        HoursChart(bill.hours, parts, selected.hour) { selectedHour = it }
        FlowRow(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            parts.forEach { part ->
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Box(Modifier.size(10.dp).background(part.color(), RoundedCornerShape(2.dp)))
                    Spacer(Modifier.width(4.dp))
                    Text(stringResource(part.labelRes), style = MaterialTheme.typography.labelSmall)
                }
            }
        }
        HorizontalDivider()
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
            Text(hourRange(selected.hour), style = MaterialTheme.typography.titleSmall)
            Text(formatPrice(selected.total), style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.Bold)
        }
        // Same order as the bar, from the top down
        parts.reversed().forEach { part ->
            AmountRow(stringResource(part.labelRes), formatPrice(part.of(selected)), part.color())
        }
        Text(
            stringResource(R.string.bill_hours_hint),
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant
        )
        if (Part.SYSTEM in parts) {
            Text(
                stringResource(R.string.bill_system_note),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant
            )
        }
    }
}

@Composable
private fun AmountRow(label: String, amount: String, dot: Color? = null, bold: Boolean = false) {
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        if (dot != null) {
            Box(Modifier.size(10.dp).background(dot, RoundedCornerShape(2.dp)))
            Spacer(Modifier.width(8.dp))
        }
        Text(
            label,
            style = MaterialTheme.typography.bodyMedium,
            fontWeight = if (bold) FontWeight.Bold else FontWeight.Normal,
            modifier = Modifier.weight(1f)
        )
        Text(
            amount,
            style = MaterialTheme.typography.bodyMedium,
            fontWeight = if (bold) FontWeight.Bold else FontWeight.Normal
        )
    }
}

@Composable
private fun HoursChart(hours: List<BillHour>, parts: List<Part>, selectedHour: Int, onSelect: (Int) -> Unit) {
    val textMeasurer = rememberTextMeasurer()
    val axisColor = MaterialTheme.colorScheme.onSurfaceVariant
    val markColor = MaterialTheme.colorScheme.onSurface
    val colors = parts.map { it.color() }
    val max = hours.maxOf { it.total }.coerceAtLeast(0.0001)
    val description = stringResource(R.string.bill_chart_description)
    val leftDp = 4.dp
    // The hour under a touch
    fun hourAt(x: Float, width: Float, left: Float): Int {
        val slot = (width - left) / 24f
        return ((x - left) / slot).toInt().coerceIn(0, 23)
    }
    Canvas(
        Modifier
            .fillMaxWidth()
            .height(190.dp)
            .semantics { contentDescription = description }
            .pointerInput(hours) {
                detectTapGestures { onSelect(hourAt(it.x, size.width.toFloat(), leftDp.toPx())) }
            }
            .pointerInput(hours) {
                detectHorizontalDragGestures { change, _ ->
                    onSelect(hourAt(change.position.x, size.width.toFloat(), leftDp.toPx()))
                }
            }
    ) {
        val left = leftDp.toPx()
        val top = 16.sp.toPx()
        val bottom = size.height - 22.dp.toPx()
        val slot = (size.width - left) / 24f
        val gap = 2.dp.toPx()
        val scale = (bottom - top) / max.toFloat()
        val labelStyle = TextStyle(fontSize = 10.sp, color = axisColor)
        // The highest price of the day, as the only reference line
        drawLine(axisColor.copy(alpha = 0.3f), Offset(left, top), Offset(size.width, top))
        drawText(textMeasurer, formatPrice(max), Offset(left, 0f), labelStyle)
        drawLine(axisColor.copy(alpha = 0.3f), Offset(left, bottom), Offset(size.width, bottom))
        hours.forEach { h ->
            val x = left + h.hour * slot + gap / 2
            val width = slot - gap
            var y = bottom
            val alpha = if (h.hour == selectedHour) 1f else 0.6f
            parts.forEachIndexed { i, part ->
                val height = (part.of(h).coerceAtLeast(0.0) * scale).toFloat()
                if (height <= 0f) return@forEachIndexed
                // A line of the surface between the parts
                val drawn = (height - 1.dp.toPx()).coerceAtLeast(1f)
                drawRoundRect(
                    colors[i].copy(alpha = alpha),
                    Offset(x, y - height),
                    Size(width, drawn),
                    CornerRadius(1.5.dp.toPx())
                )
                y -= height
            }
            if (h.hour == selectedHour) {
                drawRoundRect(
                    markColor,
                    Offset(x, bottom + 2.dp.toPx()),
                    Size(width, 3.dp.toPx()),
                    CornerRadius(1.5.dp.toPx())
                )
            }
        }
        for (h in listOf(0, 6, 12, 18)) {
            drawText(textMeasurer, "%02d".format(h), Offset(left + h * slot, bottom + 6.dp.toPx()), labelStyle)
        }
    }
}

/** The three levels of the tolls, with today's hours and prices */
@Composable
private fun PeriodsCard(bill: Bill, pvpc: Boolean) {
    GuideCard(stringResource(R.string.bill_periods_title)) {
        Text(
            stringResource(if (pvpc) R.string.bill_periods_text_pvpc else R.string.bill_periods_text_indexed),
            style = MaterialTheme.typography.bodyMedium
        )
        val byPeriod = bill.hours.groupBy { it.period }
        if (byPeriod.keys.filterNotNull().size <= 1) {
            Text(stringResource(R.string.bill_periods_weekend), style = MaterialTheme.typography.bodyMedium)
        } else {
            listOf(
                "peak" to R.string.bill_period_peak,
                "flat" to R.string.bill_period_flat,
                "valley" to R.string.bill_period_valley
            ).forEach { (period, label) ->
                val hours = byPeriod[period] ?: return@forEach
                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                    Column(Modifier.weight(1f)) {
                        Text(stringResource(label), style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.SemiBold)
                        Text(
                            hourRanges(hours.map { it.hour }),
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant
                        )
                    }
                    Text(formatPrice(hours.first().tolls), style = MaterialTheme.typography.bodyMedium)
                }
            }
            Text(
                stringResource(R.string.bill_periods_note),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant
            )
        }
        val cheapest = bill.hours.minBy { it.total }
        val dearest = bill.hours.maxBy { it.total }
        Text(
            stringResource(
                R.string.bill_periods_today,
                cheapest.hour, formatPrice(cheapest.total),
                dearest.hour, formatPrice(dearest.total)
            ),
            style = MaterialTheme.typography.bodyMedium
        )
    }
}

@Composable
private fun TaxesCard(taxes: BillTaxes) {
    GuideCard(stringResource(R.string.bill_taxes_title)) {
        Text(stringResource(R.string.bill_taxes_text), style = MaterialTheme.typography.bodyMedium)
        AmountRow(stringResource(R.string.bill_tax_electricity), percent(taxes.electricity))
        val name = when (taxes.vatName) {
            "igic" -> "IGIC"
            "ipsi" -> "IPSI"
            else -> stringResource(R.string.bill_tax_vat)
        }
        AmountRow(name, percent(taxes.vat))
        val note = when (taxes.vatName) {
            "igic" -> R.string.bill_taxes_note_igic
            "ipsi" -> R.string.bill_taxes_note_ipsi
            else -> R.string.bill_taxes_note
        }
        Text(
            stringResource(note),
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant
        )
    }
}

/** What the home pays every month before using any energy */
@Composable
private fun FixedCard(fixed: BillFixed, pvpc: Boolean, uiState: BillGuideUiState, onSavePower: (Double) -> Unit) {
    val days = 30
    val c = fixed.perDay
    GuideCard(stringResource(R.string.bill_fixed_title)) {
        Text(stringResource(R.string.bill_fixed_text), style = MaterialTheme.typography.bodyMedium)
        if (uiState.canEdit) {
            var text by rememberSaveable(fixed.powerKw, fixed.powerSet) {
                mutableStateOf(if (fixed.powerSet) formatPower(fixed.powerKw) else "")
            }
            val power = parsePower(text)
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedTextField(
                    value = text,
                    onValueChange = { text = it },
                    label = { Text(stringResource(R.string.bill_power_label)) },
                    suffix = { Text("kW") },
                    singleLine = true,
                    isError = text.isNotBlank() && power == null,
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
                    modifier = Modifier.weight(1f)
                )
                Button(
                    onClick = { power?.let(onSavePower) },
                    enabled = power != null && !uiState.isSaving && !(fixed.powerSet && power == fixed.powerKw)
                ) { Text(stringResource(R.string.bill_power_save)) }
            }
            uiState.saveError?.let {
                Text(it, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall)
            }
        }
        Text(
            stringResource(
                if (fixed.powerSet) R.string.bill_fixed_with_power else R.string.bill_fixed_example,
                formatPower(fixed.powerKw)
            ),
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant
        )
        AmountRow(stringResource(R.string.bill_fixed_power), euros(c.power * days))
        if (c.retailMargin > 0) AmountRow(stringResource(R.string.bill_fixed_margin), euros(c.retailMargin * days))
        if (c.social > 0) AmountRow(stringResource(R.string.bill_fixed_social), euros(c.social * days))
        AmountRow(stringResource(R.string.bill_fixed_meter), euros(c.meter * days))
        if (c.discount > 0) AmountRow(stringResource(R.string.bill_fixed_discount), "−" + euros(c.discount * days))
        AmountRow(stringResource(R.string.bill_part_taxes), euros(c.taxes * days))
        HorizontalDivider()
        AmountRow(stringResource(R.string.bill_fixed_total), euros(c.total * days), bold = true)
        val since = runCatching {
            LocalDate.parse(fixed.validFrom).format(DateTimeFormatter.ofLocalizedDate(FormatStyle.LONG))
        }.getOrDefault(fixed.validFrom)
        Text(
            stringResource(if (pvpc) R.string.bill_fixed_note_pvpc else R.string.bill_fixed_note_indexed, since),
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant
        )
    }
}

/** Whether the home has the social bonus, and what the prices do with it */
@Composable
private fun SocialCard(bill: Bill, uiState: BillGuideUiState, onSave: (String, Int?, Double?) -> Unit) {
    val social = bill.social
    val limits = bill.socialLimitsKwh
    GuideCard(stringResource(R.string.bill_social_title)) {
        Text(stringResource(R.string.bill_social_text), style = MaterialTheme.typography.bodyMedium)
        if (uiState.canEdit) {
            var level by rememberSaveable(social) { mutableStateOf(social?.level ?: "none") }
            var limit by rememberSaveable(social) { mutableIntStateOf(social?.limitKwh ?: limits.firstOrNull() ?: 0) }
            var yearly by rememberSaveable(social) {
                mutableStateOf(social?.yearlyKwh?.let { formatPower(it) } ?: "")
            }
            listOf(
                "none" to R.string.bill_social_none,
                "vulnerable" to R.string.bill_social_vulnerable,
                "severe" to R.string.bill_social_severe
            ).forEach { (id, label) ->
                ChoiceRow(stringResource(label), selected = level == id) { level = id }
            }
            if (level != "none") {
                HorizontalDivider()
                Text(stringResource(R.string.bill_social_household), style = MaterialTheme.typography.titleSmall)
                val households = listOf(
                    R.string.bill_social_household_0,
                    R.string.bill_social_household_1,
                    R.string.bill_social_household_2,
                    R.string.bill_social_household_3
                )
                limits.forEachIndexed { i, kwh ->
                    val label = households.getOrNull(i)?.let { stringResource(it, kwh) } ?: "$kwh kWh"
                    ChoiceRow(label, selected = limit == kwh) { limit = kwh }
                }
                OutlinedTextField(
                    value = yearly,
                    onValueChange = { yearly = it },
                    label = { Text(stringResource(R.string.bill_social_yearly)) },
                    supportingText = { Text(stringResource(R.string.bill_social_yearly_help)) },
                    suffix = { Text("kWh") },
                    singleLine = true,
                    isError = yearly.isNotBlank() && parseYearly(yearly) == null,
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
                    modifier = Modifier.fillMaxWidth()
                )
            }
            val valid = level == "none" || yearly.isBlank() || parseYearly(yearly) != null
            Button(
                onClick = {
                    if (level == "none") onSave("none", null, null)
                    else onSave(level, limit, parseYearly(yearly))
                },
                enabled = valid && !uiState.isSaving
            ) { Text(stringResource(R.string.bill_power_save)) }
        }
        if (social != null) {
            HorizontalDivider()
            Text(
                stringResource(R.string.bill_social_applied, percent(social.rate), percent(social.share)),
                style = MaterialTheme.typography.bodyMedium,
                fontWeight = FontWeight.SemiBold
            )
            val detail = when {
                social.yearlyKwh == null -> R.string.bill_social_unknown_use
                social.share < 1.0 -> R.string.bill_social_over_limit
                else -> R.string.bill_social_within_limit
            }
            Text(stringResource(detail, social.limitKwh), style = MaterialTheme.typography.bodyMedium)
            Text(
                stringResource(R.string.bill_social_estimate),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant
            )
        }
    }
}

@Composable
private fun ChoiceRow(label: String, selected: Boolean, onSelect: () -> Unit) {
    Row(
        Modifier
            .fillMaxWidth()
            .selectable(selected = selected, role = Role.RadioButton, onClick = onSelect)
            .padding(vertical = 4.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        RadioButton(selected = selected, onClick = null)
        Spacer(Modifier.width(12.dp))
        Text(label, style = MaterialTheme.typography.bodyMedium)
    }
}

/** kWh a home uses in a year: "8834", "8.834" or "8834,5"; null when it is not one */
fun parseYearly(text: String): Double? {
    val clean = text.trim().replace(" ", "")
    // A dot or comma followed by exactly three digits groups thousands
    val number = if (Regex("^\\d{1,3}([.,]\\d{3})+$").matches(clean)) clean.replace(".", "").replace(",", "")
    else clean.replace(',', '.')
    return number.toDoubleOrNull()?.takeIf { it > 0.0 && it <= 100_000.0 }
}

/** 4.6 → "4,6", 5.5 → "5,5", 3.45 → "3,45" in the device's language */
fun formatPower(kw: Double, locale: Locale = Locale.getDefault()): String =
    String.format(locale, "%.3f", kw).trimEnd('0').trimEnd(',', '.')
