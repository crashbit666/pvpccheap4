package com.crashbit.pvpccheap4.alerts

import com.crashbit.pvpccheap4.data.model.PriceData

/** How many hours of the day count as cheap, as in the prices screen */
const val CHEAP_HOURS = 5

/**
 * The cheapest hours of a day as stretches, in the order of the clock:
 * hours 3, 4 and 14 give (3, 5) and (14, 15). The end is the hour it stops at.
 */
fun cheapRanges(prices: List<PriceData>, count: Int = CHEAP_HOURS): List<Pair<Int, Int>> {
    val hours = prices.sortedBy { it.price }.take(count).map { it.hour }.sorted()
    val ranges = mutableListOf<Pair<Int, Int>>()
    for (hour in hours) {
        val last = ranges.lastOrNull()
        if (last != null && last.second == hour) ranges[ranges.lastIndex] = last.first to hour + 1
        else ranges += hour to hour + 1
    }
    return ranges
}

/** "03:00–05:00, 14:00–15:00" */
fun formatRanges(ranges: List<Pair<Int, Int>>): String =
    ranges.joinToString(", ") { (from, to) -> "%02d:00–%02d:00".format(from, to % 24) }
