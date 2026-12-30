package com.checkflat.cameracapture

import com.checkflat.cameracapture.PendingCaptures.Capture
import com.checkflat.cameracapture.PendingCaptures.End
import org.junit.Assert.assertEquals
import org.junit.Test

class PendingCapturesTest {
    private val stored = mutableMapOf<String, String>()
    private val pending = PendingCaptures(object : PendingCaptures.Store {
        override fun all() = stored.toMap()
        override fun put(key: String, value: String) { stored[key] = value }
        override fun remove(key: String) { stored.remove(key) }
    })

    @Test
    fun eachCaptureKeepsTheFormItWasTakenFor() {
        pending.add("/c/IMG_2.jpg", "form-b")
        pending.add("/c/IMG_1.jpg", "form-a")
        assertEquals("a later capture does not replace one still waiting", listOf(Capture("/c/IMG_1.jpg", "form-a"), Capture("/c/IMG_2.jpg", "form-b")), pending.all())
        pending.forget("/c/IMG_1.jpg")
        pending.forget("/c/IMG_9.jpg")
        assertEquals(listOf(Capture("/c/IMG_2.jpg", "form-b")), pending.all())
    }

    @Test
    fun aPhotoStaysNotedWhenTheCameraReturnsUntilThePageHasStoredIt() {
        pending.add("/c/IMG_1.jpg", "form-a")
        assertEquals(End.TAKEN, pending.ended("/c/IMG_1.jpg", ok = true, bytes = 64_000))
        assertEquals("the app may be closed while the page processes it", listOf(Capture("/c/IMG_1.jpg", "form-a")), pending.all())
        pending.forget("/c/IMG_1.jpg")
        pending.add("/c/IMG_2.jpg", "form-a")
        assertEquals(End.CANCELLED, pending.ended("/c/IMG_2.jpg", ok = false, bytes = 0))
        assertEquals("closed without a photo", emptyList<Capture>(), pending.all())
    }

    @Test
    fun aFileStillEmptyAfterAnOkKeepsItsNoteAndItsForm() {
        pending.add("/c/IMG_1.jpg", "form-a")
        assertEquals(End.LATE, pending.ended("/c/IMG_1.jpg", ok = true, bytes = 0))
        assertEquals(listOf(Capture("/c/IMG_1.jpg", "form-a")), pending.all())
    }

    @Test
    fun aCancelledCaptureWithContentIsKeptAndOfferedToTheUserNotToItsForm() {
        pending.add("/c/IMG_1.jpg", "form-a")
        assertEquals(End.ASK, pending.ended("/c/IMG_1.jpg", ok = false, bytes = 30_000))
        assertEquals("no form: the page asks before adding it anywhere", listOf(Capture("/c/IMG_1.jpg", "")), pending.all())
    }

    @Test
    fun aCaptureNotedByAnEarlierVersionIsStillFoundWithNoForm() {
        stored["pending_capture"] = "/c/IMG_0.jpg"
        pending.add("/c/IMG_1.jpg", "form-a")
        assertEquals(listOf(Capture("/c/IMG_0.jpg", ""), Capture("/c/IMG_1.jpg", "form-a")), pending.all())
        pending.forget("/c/IMG_0.jpg")
        assertEquals(listOf(Capture("/c/IMG_1.jpg", "form-a")), pending.all())
    }
}
