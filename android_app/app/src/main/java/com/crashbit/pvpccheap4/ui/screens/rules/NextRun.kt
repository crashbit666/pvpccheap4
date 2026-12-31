package com.crashbit.pvpccheap4.ui.screens.rules

import com.crashbit.pvpccheap4.data.model.ScheduledHour

/**
 * The next stretch of hours in which a rule keeps its device on.
 * [dayOffset] is 0 for today and 1 for tomorrow; [to] is the hour it ends at.
 */
data class NextRun(val dayOffset: Int, val from: Int, val to: Int, val running: Boolean)

/** Hours that are still going to happen, or are happening */
private val LIVE = setOf("pending", "executing", "completed_on", "retrying")

fun nextRun(
    ruleId: Int,
    today: List<ScheduledHour>,
    tomorrow: List<ScheduledHour>,
    nowHour: Int
): NextRun? {
    fun hours(list: List<ScheduledHour>, shift: Int) = list
        .filter { it.ruleId == ruleId && it.action == "turn_on" && it.status in LIVE }
        .map { it.hour + shift }
    val all = (hours(today, 0).filter { it >= nowHour } + hours(tomorrow, 24)).toSortedSet()
    val first = all.firstOrNull() ?: return null
    var last = first
    while (last + 1 in all) last++
    return NextRun(
        dayOffset = first / 24,
        from = first % 24,
        to = (last + 1) % 24,
        running = first == nowHour
    )
}
