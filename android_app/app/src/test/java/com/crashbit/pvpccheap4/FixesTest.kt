package com.crashbit.pvpccheap4

import com.crashbit.pvpccheap4.alerts.cheapRanges
import com.crashbit.pvpccheap4.alerts.formatRanges
import com.crashbit.pvpccheap4.data.model.PriceData
import com.crashbit.pvpccheap4.data.model.ScheduledHour
import com.crashbit.pvpccheap4.ui.screens.devices.SavingsPeriod
import com.crashbit.pvpccheap4.ui.screens.rules.NextRun
import com.crashbit.pvpccheap4.ui.screens.rules.nextRun
import com.crashbit.pvpccheap4.widget.CheapOutlook
import com.crashbit.pvpccheap4.widget.cheapOutlook
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import java.time.LocalDate

class FixesTest {

    private fun hour(hour: Int, rule: Int = 1, status: String = "pending", action: String = "turn_on") =
        ScheduledHour(hour, 1, "plug", rule, "rule", action, status)

    @Test
    fun nextRunJoinsConsecutiveHours() {
        val today = listOf(hour(3, status = "completed_on"), hour(14), hour(15), hour(16), hour(20))
        assertEquals(NextRun(0, 14, 17, running = false), nextRun(1, today, emptyList(), nowHour = 10))
        assertEquals(NextRun(0, 14, 17, running = true), nextRun(1, today, emptyList(), nowHour = 14))
        // Half way through a stretch, it ends where the stretch ends
        assertEquals(NextRun(0, 15, 17, running = true), nextRun(1, today, emptyList(), nowHour = 15))
    }

    @Test
    fun nextRunGoesOnIntoTomorrow() {
        val today = listOf(hour(22), hour(23))
        val tomorrow = listOf(hour(0), hour(1), hour(9))
        assertEquals(NextRun(0, 22, 2, running = false), nextRun(1, today, tomorrow, nowHour = 12))
        assertEquals(NextRun(1, 9, 10, running = false), nextRun(1, emptyList(), listOf(hour(9)), nowHour = 23))
    }

    @Test
    fun nextRunSkipsOtherRulesAndHoursThatWillNotRun() {
        val today = listOf(hour(14, rule = 2), hour(15, status = "away"), hour(16, status = "missed"))
        assertNull(nextRun(1, today, emptyList(), nowHour = 10))
        assertNull(nextRun(1, listOf(hour(9)), emptyList(), nowHour = 10))
    }

    @Test
    fun cheapHoursAreGroupedInClockOrder() {
        val prices = (0..23).map { PriceData("", it, if (it in setOf(3, 4, 14, 15, 23)) 0.05 else 0.20, "") }
        val ranges = cheapRanges(prices)
        assertEquals(listOf(3 to 5, 14 to 16, 23 to 24), ranges)
        assertEquals("03:00–05:00, 14:00–16:00, 23:00–00:00", formatRanges(ranges))
    }

    @Test
    fun savingsPeriods() {
        val day = LocalDate.of(2027, 1, 3)
        assertEquals(LocalDate.of(2027, 1, 1) to day, SavingsPeriod.THIS_MONTH.range(day))
        assertEquals(LocalDate.of(2026, 12, 1) to LocalDate.of(2026, 12, 31), SavingsPeriod.LAST_MONTH.range(day))
        assertEquals(LocalDate.of(2027, 1, 1) to day, SavingsPeriod.THIS_YEAR.range(day))
        // The 31st has no same day in the month before
        assertEquals(
            LocalDate.of(2027, 2, 1) to LocalDate.of(2027, 2, 28),
            SavingsPeriod.LAST_MONTH.range(LocalDate.of(2027, 3, 31))
        )
    }
}

class WidgetTest {
    private val prices = (0..23).map { PriceData("", it, if (it in setOf(3, 4, 14, 15, 23)) 0.05 else 0.20, "") }

    @Test
    fun outlookFollowsTheClock() {
        assertEquals(CheapOutlook.Later(listOf(3 to 5, 14 to 16, 23 to 24)), cheapOutlook(prices, 1))
        assertEquals(CheapOutlook.Now(5), cheapOutlook(prices, 3))
        assertEquals(CheapOutlook.Now(16), cheapOutlook(prices, 15))
        assertEquals(CheapOutlook.Later(listOf(23 to 24)), cheapOutlook(prices, 16))
        assertEquals(CheapOutlook.Now(24), cheapOutlook(prices, 23))
        // After the last cheap hour of the day
        assertEquals(CheapOutlook.None, cheapOutlook(prices.filter { it.hour != 23 }, 20))
    }
}
