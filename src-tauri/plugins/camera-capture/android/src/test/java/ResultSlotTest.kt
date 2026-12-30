package com.checkflat.cameracapture

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ResultSlotTest {
    private val timers = mutableListOf<() -> Unit>()
    private val slot = ResultSlot(1500) { _, run -> timers.add(run) }
    private var lost = 0

    private fun graceOver() = timers.toList().also { timers.clear() }.forEach { it() }

    @Test
    fun aLostResultFreesTheCameraOnceTheAppIsBackInFront() {
        val call = slot.begin { lost++ }!!
        assertNull("one call at a time", slot.begin {})
        slot.paused()
        assertTrue(slot.busy)
        slot.resumed()
        assertTrue("a late result still has a moment", slot.busy)
        graceOver()
        assertEquals(1, lost)
        assertFalse(slot.busy)
        assertNotNull("the camera opens again", slot.begin {})
        assertFalse("the first call's result, arriving now, is ignored", slot.settle(call))
        assertTrue("and does not end the second call", slot.busy)
    }

    @Test
    fun aNormalResultIsNeverTakenForALostOne() {
        val call = slot.begin { lost++ }!!
        slot.paused()
        assertTrue(slot.settle(call)) // delivered before the resume
        slot.resumed()
        graceOver()
        val late = slot.begin { lost++ }!!
        slot.paused()
        slot.resumed()
        assertTrue("delivered within the grace", slot.settle(late))
        graceOver()
        assertEquals(0, lost)
    }

    @Test
    fun resumingBeforeTheCameraOpensOrGoingBackToItLosesNothing() {
        slot.begin { lost++ }
        slot.resumed()
        assertTrue("the app never left", timers.isEmpty())
        slot.paused()
        slot.resumed()
        slot.paused() // a second screen of the camera app
        graceOver()
        assertEquals(0, lost)
        assertTrue(slot.busy)
        slot.resumed()
        graceOver()
        assertEquals(1, lost)
    }

    @Test
    fun leavingAndReturningAgainStartsTheWaitAfresh() {
        val call = slot.begin { lost++ }!!
        slot.paused()
        slot.resumed()
        slot.paused()
        slot.resumed()
        assertEquals(2, timers.size)
        timers.removeAt(0)() // the first return's timer: the second return's wait is still running
        assertEquals(0, lost)
        assertTrue("a result can still arrive", slot.settle(call))
        graceOver()
        assertEquals(0, lost)
    }

    @Test
    fun theCallEndsWithTheActivityThatWaitedForIt() {
        val call = slot.begin { lost++ }!!
        slot.paused()
        slot.destroyed()
        assertEquals(1, lost)
        assertFalse(slot.busy)
        slot.destroyed()
        assertFalse(slot.settle(call))
        assertEquals(1, lost)
    }
}
