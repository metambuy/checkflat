package com.checkflat.cameracapture

/**
 * The captures no observation form has stored yet, by file path, each with the form (the open
 * observation sheet) it was taken for (D-036). Written before the camera opens, and kept when the
 * camera returns with a photo: the page still has to process it, and the app can be closed meanwhile.
 * An entry goes when the page has stored the photo with its form, or the user gave it up ([forget]), or
 * when the camera was cancelled and left nothing in the file ([ended]). More than one can wait: a photo nobody has placed yet
 * and a later one. Kept in [Store], SharedPreferences in the app.
 */
internal class PendingCaptures(private val store: Store) {
    interface Store {
        fun all(): Map<String, String>
        fun put(key: String, value: String)
        fun remove(key: String)
    }

    data class Capture(val path: String, val form: String)

    fun add(path: String, form: String) = store.put(PREFIX + path, form)

    fun forget(path: String) {
        store.remove(PREFIX + path)
        if (store.all()[OLD_KEY] == path) store.remove(OLD_KEY)
    }

    enum class End {
        /** A photo for the form that asked: noted until the page has stored it. */
        TAKEN,
        /** The camera says there is a photo and the file is still empty: noted, for when it is there. */
        LATE,
        /** "Cancelled", but the file has content: Android says so too when the app is reopened from its icon while the camera saves. Noted for no form, so the user is asked. */
        ASK,
        /** Cancelled, and nothing was written. */
        CANCELLED,
    }

    /** The camera returned: `ok` as it says, with `bytes` in the file. */
    fun ended(path: String, ok: Boolean, bytes: Long): End = when {
        ok -> if (bytes > 0L) End.TAKEN else End.LATE
        bytes > 0L -> End.ASK.also { add(path, "") }
        else -> End.CANCELLED.also { forget(path) }
    }

    /** Every entry, oldest first (the file names carry the time), whether or not its photo exists. */
    fun all(): List<Capture> {
        val entries = store.all()
        val old = entries[OLD_KEY]?.let { listOf(Capture(it, "")) } ?: emptyList()
        return (old + entries.filterKeys { it.startsWith(PREFIX) }.map { (k, form) -> Capture(k.removePrefix(PREFIX), form) }).sortedBy { it.path }
    }

    private companion object {
        const val PREFIX = "pending:"
        /** Up to 0.2.0 build 133: one path, with no form. */
        const val OLD_KEY = "pending_capture"
    }
}
