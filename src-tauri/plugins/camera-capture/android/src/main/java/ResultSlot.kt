package com.checkflat.cameracapture

/**
 * The one camera or picker call that may be open, and how it ends (D-036). It ends once: with its
 * result ([settle]), or as lost ([Call.onLost]) when the app has been back in front for [graceMs]
 * without one, or when the activity that waited for it is destroyed. Either way the slot is free
 * again, so a result that never comes cannot block the camera until a restart. Results are normally
 * delivered before the activity resumes; the grace only covers a late one.
 *
 * No Android types here, so the rules are unit-tested. All calls come on the main thread.
 */
internal class ResultSlot(private val graceMs: Long, private val later: (Long, () -> Unit) -> Unit) {
    class Call internal constructor(internal val onLost: () -> Unit) {
        /** The camera or picker is in front of the app. */
        internal var away = false
    }

    private var open: Call? = null
    /** Counts the returns to the front: only the last one's timer may end the call. */
    private var returns = 0

    val busy: Boolean get() = open != null

    /** Opens a call; null while another is open. */
    fun begin(onLost: () -> Unit): Call? = if (busy) null else Call(onLost).also { open = it }

    /** The call has its result (or could not start). False when it had already ended: the result is ignored. */
    fun settle(call: Call): Boolean {
        if (open !== call) return false
        open = null
        return true
    }

    fun paused() {
        open?.away = true
    }

    fun resumed() {
        val call = open ?: return
        if (!call.away) return
        call.away = false
        // Gone again within the grace (a permission question between two screens of the camera app): still open.
        // Left and back within it: the wait starts again, the earlier timer no longer counts.
        val mine = ++returns
        later(graceMs) { if (mine == returns && !call.away) lose(call) }
    }

    fun destroyed() {
        open?.let(::lose)
    }

    private fun lose(call: Call) {
        if (settle(call)) call.onLost()
    }
}
