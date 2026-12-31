package com.crashbit.pvpccheap4

import com.crashbit.pvpccheap4.ui.screens.prices.formatPower
import com.crashbit.pvpccheap4.ui.screens.prices.hourRanges
import com.crashbit.pvpccheap4.ui.screens.prices.parsePower
import com.crashbit.pvpccheap4.ui.screens.prices.parseYearly
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import java.util.Locale

class BillGuideTest {
    @Test
    fun hoursOfAPeriodJoinInRanges() {
        assertEquals("10–14 h, 18–22 h", hourRanges(listOf(18, 10, 11, 12, 13, 19, 20, 21)))
        assertEquals("0–8 h", hourRanges((0..7).toList()))
        assertEquals("", hourRanges(emptyList()))
    }

    @Test
    fun powerAcceptsCommaOrDot() {
        assertEquals(5.5, parsePower("5,5")!!, 1e-9)
        assertEquals(3.45, parsePower(" 3.45 ")!!, 1e-9)
        assertNull(parsePower("0"))
        assertNull(parsePower("20"))
        assertNull(parsePower("abc"))
    }

    @Test
    fun powerIsWrittenWithoutTrailingZeros() {
        assertEquals("5,5", formatPower(5.5, Locale.forLanguageTag("ca")))
        assertEquals("3.45", formatPower(3.45, Locale.ENGLISH))
        assertEquals("10", formatPower(10.0, Locale.ENGLISH))
    }

    @Test
    fun yearlyUseAcceptsThousandsSeparators() {
        assertEquals(8834.0, parseYearly("8834")!!, 1e-9)
        assertEquals(8834.0, parseYearly("8.834")!!, 1e-9)
        assertEquals(8834.5, parseYearly("8834,5")!!, 1e-9)
        assertEquals(12345.0, parseYearly("12,345")!!, 1e-9)
        assertNull(parseYearly("0"))
        assertNull(parseYearly("kWh"))
    }
}
