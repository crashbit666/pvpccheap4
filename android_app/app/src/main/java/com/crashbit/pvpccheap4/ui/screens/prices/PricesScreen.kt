package com.crashbit.pvpccheap4.ui.screens.prices

import com.crashbit.pvpccheap4.ui.screens.homes.HomeTitle
import com.crashbit.pvpccheap4.R
import com.crashbit.pvpccheap4.ui.theme.statusColors
import com.crashbit.pvpccheap4.ui.LoadErrorMessage
import com.crashbit.pvpccheap4.ui.formatPrice
import androidx.compose.ui.res.stringResource
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Tab
import androidx.compose.material3.PrimaryTabRow
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.hilt.lifecycle.viewmodel.compose.hiltViewModel
import com.crashbit.pvpccheap4.data.model.PriceData
import java.time.LocalTime

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun PricesScreen(
    onOpenBill: () -> Unit = {},
    viewModel: PricesViewModel = hiltViewModel()
) {
    val uiState by viewModel.uiState.collectAsStateWithLifecycle()
    var selectedTabIndex by remember { mutableIntStateOf(0) }
    val tabs = listOf(
        stringResource(R.string.main_prices_tab_today),
        stringResource(R.string.main_prices_tab_tomorrow)
    )

    Scaffold(
        topBar = {
            TopAppBar(
                title = { HomeTitle(stringResource(R.string.main_prices_title)) },
                actions = {
                    IconButton(onClick = onOpenBill) {
                        Icon(painterResource(R.drawable.ic_info), contentDescription = stringResource(R.string.bill_title))
                    }
                },
                colors = TopAppBarDefaults.topAppBarColors(
                    containerColor = Color.Transparent
                )
            )
        }
    ) { padding ->
        Column(
            modifier = Modifier
                .fillMaxSize()
                .padding(padding)
        ) {
            // Tab selector
            PrimaryTabRow(
                selectedTabIndex = selectedTabIndex,
                containerColor = Color.Transparent,
                contentColor = MaterialTheme.colorScheme.primary
            ) {
                tabs.forEachIndexed { index, title ->
                    Tab(
                        selected = selectedTabIndex == index,
                        onClick = {
                            selectedTabIndex = index
                            if (index == 0) viewModel.loadTodayPrices()
                            else viewModel.loadTomorrowPrices()
                        },
                        text = { Text(title) }
                    )
                }
            }

            // Current price summary (only for today)
            if (selectedTabIndex == 0 && uiState.currentPrice != null) {
                CurrentPriceSummary(
                    currentPrice = uiState.currentPrice!!,
                    cheapestHours = uiState.todayCheapestHours
                )
            }

            // What the prices include, and the way to the explanation of the bill
            uiState.taxesIncluded?.let { included ->
                TextButton(
                    onClick = onOpenBill,
                    modifier = Modifier.fillMaxWidth().padding(horizontal = 8.dp)
                ) {
                    Text(
                        stringResource(if (included) R.string.main_prices_with_taxes else R.string.main_prices_without_taxes),
                        textAlign = TextAlign.Center
                    )
                }
            }

            Box(
                modifier = Modifier
                    .fillMaxSize()
                    .padding(top = 0.dp)
            ) {
                if (uiState.isLoading) {
                    CircularProgressIndicator(
                        modifier = Modifier.align(Alignment.Center)
                    )
                } else {
                    val prices = if (selectedTabIndex == 0) uiState.todayPrices else uiState.tomorrowPrices

                    val error = if (selectedTabIndex == 0) uiState.error else uiState.tomorrowError

                    if (prices.isEmpty() && error != null) {
                        LoadErrorMessage(
                            onRetry = {
                                if (selectedTabIndex == 0) viewModel.loadTodayPrices() else viewModel.loadTomorrowPrices()
                            }
                        )
                    } else if (prices.isEmpty()) {
                        EmptyPricesMessage(
                            modifier = Modifier.align(Alignment.Center),
                            isTomorrow = selectedTabIndex == 1
                        )
                    } else {
                        val cheapestHours = if (selectedTabIndex == 0) {
                            uiState.todayCheapestHours
                        } else {
                            uiState.tomorrowCheapestHours
                        }

                        val sortedPrices = prices.sortedBy { it.hour }
                        val highest = prices.maxOf { it.price }.takeIf { it > 0 } ?: 1.0
                        val listState = rememberLazyListState()

                        // Today starts at the current hour (past hours are above), tomorrow at 00:00
                        LaunchedEffect(selectedTabIndex, sortedPrices.size) {
                            val index = if (selectedTabIndex == 0) {
                                sortedPrices.indexOfFirst { it.hour == LocalTime.now().hour }.coerceAtLeast(0)
                            } else 0
                            listState.scrollToItem(index)
                        }

                        LazyColumn(
                            state = listState,
                            contentPadding = PaddingValues(16.dp),
                            verticalArrangement = Arrangement.spacedBy(8.dp)
                        ) {
                            items(sortedPrices) { price ->
                                PriceItem(
                                    price = price,
                                    share = (price.price / highest).toFloat().coerceIn(0.02f, 1f),
                                    isCheap = price.hour in cheapestHours,
                                    isCurrentHour = selectedTabIndex == 0 && price.hour == LocalTime.now().hour
                                )
                            }
                        }
                    }
                }

            }
        }
    }
}

@Composable
fun CurrentPriceSummary(
    currentPrice: PriceData,
    cheapestHours: Set<Int>
) {
    val isCheap = currentPrice.hour in cheapestHours

    Card(
        modifier = Modifier
            .fillMaxWidth()
            .padding(16.dp),
        colors = CardDefaults.cardColors(
            containerColor = if (isCheap) {
                MaterialTheme.statusColors.good.copy(alpha = 0.15f)
            } else {
                MaterialTheme.colorScheme.surfaceVariant.copy(alpha = 0.5f)
            }
        )
    ) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(20.dp),
            horizontalAlignment = Alignment.CenterHorizontally
        ) {
            Text(
                text = stringResource(R.string.main_prices_current),
                style = MaterialTheme.typography.labelLarge,
                color = MaterialTheme.colorScheme.onSurfaceVariant
            )
            Spacer(modifier = Modifier.height(8.dp))
            Text(
                text = formatPrice(currentPrice.price),
                style = MaterialTheme.typography.headlineLarge,
                fontWeight = FontWeight.Bold,
                color = if (isCheap) MaterialTheme.statusColors.good else MaterialTheme.colorScheme.onSurface
            )
            Spacer(modifier = Modifier.height(4.dp))
            Text(
                text = "%02d:00 - %02d:00".format(currentPrice.hour, (currentPrice.hour + 1) % 24),
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant
            )
        }
    }
}

@Composable
fun PriceItem(
    price: PriceData,
    /** This hour's price against the dearest of the day, for the bar */
    share: Float,
    isCheap: Boolean,
    isCurrentHour: Boolean
) {
    Card(
        modifier = Modifier.fillMaxWidth(),
        colors = CardDefaults.cardColors(
            containerColor = when {
                isCurrentHour -> MaterialTheme.colorScheme.primaryContainer.copy(alpha = 0.3f)
                isCheap -> MaterialTheme.statusColors.good.copy(alpha = 0.1f)
                else -> MaterialTheme.colorScheme.surfaceVariant.copy(alpha = 0.3f)
            }
        )
    ) {
        Column {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(start = 16.dp, end = 16.dp, top = 12.dp, bottom = 8.dp),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically
            ) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(
                        text = String.format("%02d:00", price.hour),
                        style = MaterialTheme.typography.titleMedium,
                        fontWeight = if (isCurrentHour) FontWeight.Bold else FontWeight.Normal
                    )
                    Spacer(modifier = Modifier.width(8.dp))
                    Text(
                        text = "-",
                        color = MaterialTheme.colorScheme.onSurfaceVariant
                    )
                    Spacer(modifier = Modifier.width(8.dp))
                    Text(
                        text = String.format("%02d:00", (price.hour + 1) % 24),
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant
                    )
                }

                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(
                        text = formatPrice(price.price),
                        style = MaterialTheme.typography.titleMedium,
                        fontWeight = FontWeight.Medium,
                        color = when {
                            isCheap -> MaterialTheme.statusColors.good
                            else -> MaterialTheme.colorScheme.onSurface
                        }
                    )

                    if (isCheap) {
                        Spacer(modifier = Modifier.width(8.dp))
                        Box(
                            modifier = Modifier
                                .clip(RoundedCornerShape(4.dp))
                                .background(MaterialTheme.statusColors.good.copy(alpha = 0.2f))
                                .padding(horizontal = 6.dp, vertical = 2.dp)
                        ) {
                            Text(
                                text = stringResource(R.string.main_prices_cheap),
                                style = MaterialTheme.typography.labelSmall,
                                color = MaterialTheme.statusColors.good
                            )
                        }
                    }
                }
            }
            // How dear the hour is next to the others, at a glance
            Box(
                modifier = Modifier
                    .padding(start = 16.dp, end = 16.dp, bottom = 10.dp)
                    .fillMaxWidth(share)
                    .height(4.dp)
                    .clip(RoundedCornerShape(2.dp))
                    .background(
                        if (isCheap) MaterialTheme.statusColors.good
                        else MaterialTheme.colorScheme.onSurfaceVariant.copy(alpha = 0.35f)
                    )
            )
        }
    }
}

@Composable
fun EmptyPricesMessage(
    modifier: Modifier = Modifier,
    isTomorrow: Boolean
) {
    Column(
        modifier = modifier.padding(32.dp),
        horizontalAlignment = Alignment.CenterHorizontally
    ) {
        Text(
            text = if (isTomorrow) {
                stringResource(R.string.main_prices_tomorrow_unavailable)
            } else {
                stringResource(R.string.main_prices_none)
            },
            style = MaterialTheme.typography.titleMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant
        )
        Spacer(modifier = Modifier.height(8.dp))
        Text(
            text = if (isTomorrow) {
                stringResource(R.string.main_prices_tomorrow_published)
            } else {
                stringResource(R.string.main_prices_auto_load)
            },
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant.copy(alpha = 0.7f)
        )
    }
}
