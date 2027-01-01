package com.crashbit.pvpccheap4

import com.crashbit.pvpccheap4.data.model.HistoryEvent
import com.crashbit.pvpccheap4.ui.screens.devices.FailureReason
import com.crashbit.pvpccheap4.ui.screens.devices.failureReason
import com.crashbit.pvpccheap4.ui.screens.devices.historyRows
import org.junit.Assert.assertEquals
import org.junit.Test

class HistoryRowsTest {
    private fun event(time: String, action: String, ok: Boolean) = HistoryEvent(
        at = "2027-01-01T$time:00", ruleName = "Estufa", action = action, success = ok,
        error = if (ok) null else "Connection error: MQTT operation timed out"
    )

    @Test
    fun `a failure fixed by the retry is counted on the run, not shown alone`() {
        val rows = historyRows(
            listOf(
                event("00:00", "turn_off", true),
                event("01:00", "turn_off", false),
                event("01:02", "turn_off", true),
                event("02:00", "turn_off", true),
                event("03:00", "turn_on", false),
                event("03:02", "turn_on", false),
                event("03:06", "turn_on", true),
                event("04:00", "turn_on", true)
            )
        )
        assertEquals(2, rows.size)
        assertEquals("2027-01-01T00:00:00" to "2027-01-01T02:00:00", rows[0].first.at to rows[0].last?.at)
        assertEquals(1, rows[0].recovered)
        assertEquals("2027-01-01T03:06:00" to "2027-01-01T04:00:00", rows[1].first.at to rows[1].last?.at)
        assertEquals(1, rows[1].recovered)
    }

    @Test
    fun `a failure nobody fixed stays as one line with its tries`() {
        val rows = historyRows(
            listOf(
                event("05:00", "turn_on", false),
                event("05:01", "turn_on", false),
                event("05:03", "turn_on", false),
                event("06:00", "turn_off", true)
            )
        )
        assertEquals(2, rows.size)
        assertEquals(false, rows[0].first.success)
        assertEquals(3, rows[0].tries)
        assertEquals(0, rows[1].recovered)
    }

    @Test
    fun `the reason is read from the server text`() {
        assertEquals(FailureReason.NO_ANSWER, failureReason("Connection error: MQTT operation timed out"))
        assertEquals(FailureReason.CONNECTION, failureReason("MQTT connection failed: closed"))
        assertEquals(FailureReason.ACCESS, failureReason("Authentication failed: NotAuthorized"))
        assertEquals(FailureReason.OTHER, failureReason("Device rejected SET"))
    }
}
