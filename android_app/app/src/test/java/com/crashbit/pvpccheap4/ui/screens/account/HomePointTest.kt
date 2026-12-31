package com.crashbit.pvpccheap4.ui.screens.account

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class HomePointTest {
    @Test
    fun pointFromTheMap() {
        assertEquals(41.5 to -1.25, parsePoint("[41.5,-1.25]"))
        assertNull(parsePoint("null"))
        assertNull(parsePoint(null))
    }
}
