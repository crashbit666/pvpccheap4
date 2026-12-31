package com.crashbit.pvpccheap4.presence

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class HomePresenceTest {
    @Test
    fun onlySaysWhatThePositionProves() {
        assertEquals(true, HomePresence.isInside(meters = 20f, accuracy = 15f))
        assertEquals(false, HomePresence.isInside(meters = 1981f, accuracy = 15f))
        // Near the edge, or a vague position: better nothing than pausing the rules by mistake
        assertNull(HomePresence.isInside(meters = 145f, accuracy = 15f))
        assertNull(HomePresence.isInside(meters = 600f, accuracy = 900f))
    }
}
