package com.crashbit.pvpccheap4.ui.screens.devices

import com.crashbit.pvpccheap4.data.model.HistoryEvent
import java.time.Duration
import java.time.LocalDateTime

/** One line of "what the rules did" */
data class HistoryRow(
    val first: HistoryEvent,
    /** Last command of the run, or null when it is a single one */
    val last: HistoryEvent?,
    /** Failed row: how many times it was tried */
    val tries: Int = 1,
    /** Run of successes: commands that only worked when tried again */
    val recovered: Int = 0
)

/** Why a command failed, from the text the server stores */
enum class FailureReason { NO_ANSWER, CONNECTION, ACCESS, OTHER }

fun failureReason(error: String?): FailureReason {
    val text = error.orEmpty().lowercase()
    return when {
        "timed out" in text || "timeout" in text -> FailureReason.NO_ANSWER
        "authentication" in text || "token" in text || "notauthorized" in text -> FailureReason.ACCESS
        "connection" in text || "disconnected" in text || "mqtt" in text -> FailureReason.CONNECTION
        else -> FailureReason.OTHER
    }
}

/** A retry that works within this time belongs to the command that failed */
private val RETRY_WINDOW: Duration = Duration.ofMinutes(35)

private fun sameCommand(a: HistoryEvent, b: HistoryEvent) = a.action == b.action && a.ruleName == b.ruleName

/**
 * The engine repeats its command every hour, so a run of the same result is
 * one line. A failure that a retry fixed is not a line of its own: it is
 * counted on the run, which starts when the plug really changed.
 */
fun historyRows(events: List<HistoryEvent>): List<HistoryRow> {
    data class Run(val events: MutableList<HistoryEvent>, var recovered: Int)

    val rows = mutableListOf<Any>()
    val failures = mutableListOf<HistoryEvent>()
    fun flushFailures() {
        if (failures.isNotEmpty()) {
            rows += HistoryRow(failures.first(), null, tries = failures.size)
            failures.clear()
        }
    }

    for (e in events) {
        if (!e.success) {
            if (failures.isNotEmpty() && !sameCommand(failures.first(), e)) flushFailures()
            failures += e
            continue
        }
        var recovered = 0
        if (failures.isNotEmpty()) {
            val since = Duration.between(LocalDateTime.parse(failures.first().at), LocalDateTime.parse(e.at))
            if (sameCommand(failures.first(), e) && since <= RETRY_WINDOW) {
                recovered = 1
                failures.clear()
            } else {
                flushFailures()
            }
        }
        val run = (rows.lastOrNull() as? Run)?.takeIf { sameCommand(it.events.first(), e) }
        if (run != null) {
            run.events += e
            run.recovered += recovered
        } else {
            rows += Run(mutableListOf(e), recovered)
        }
    }
    flushFailures()

    return rows.map { row ->
        when (row) {
            is Run -> HistoryRow(row.events.first(), row.events.drop(1).lastOrNull(), recovered = row.recovered)
            else -> row as HistoryRow
        }
    }
}
