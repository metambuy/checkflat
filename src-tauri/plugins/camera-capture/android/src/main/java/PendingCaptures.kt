package com.checkflat.cameracapture

/**
 * The captures whose result has not reached the page, by file path, each with the form (the open
 * observation sheet) it was taken for (D-036). Written before the camera opens, so a photo taken while
 * Android had closed the app is found at the next start; an entry goes when its result arrives or when
 * the page has dealt with the photo ([forget]). More than one can wait: a photo nobody has placed yet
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
