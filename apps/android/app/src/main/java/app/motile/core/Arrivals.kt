package app.motile.core

/** Where an event is decoded: the events of a lane one after another, those of different lanes side by side. */
sealed interface Lane {
    /** The account, its servers and the lists. */
    data object Account : Lane

    /** One thread's events. */
    data class Thread(val id: String) : Lane

    /** The answers read into what the client keeps, and their highlighting. */
    data object Answers : Lane
}

/**
 * What the core's events have the main thread do, in the order the events came. One that takes long
 * to decode holds up what came after it in the other lanes for `PATIENCE` at most, so that nothing
 * the client waits for keeps an open thread from showing.
 */
class Arrivals {
    class Arrival(val at: Long) {
        /** Null until it is decoded. */
        var work: (() -> Unit)? = null
            internal set
    }

    private val arrivals = ArrayList<Arrival>()

    val count: Int get() = arrivals.size

    /** An event came, which `decoded` follows once it is. */
    fun arrived(now: Long): Arrival = Arrival(now).also(arrivals::add)

    /** What the event has the main thread do, null for nothing. */
    fun decoded(arrival: Arrival, work: (() -> Unit)?) {
        if (work == null) arrivals.remove(arrival) else arrival.work = work
    }

    /** How many milliseconds until the next work may be done, null while none is decoded. */
    fun wait(now: Long): Long? {
        val next = arrivals.indexOfFirst { it.work != null }
        if (next < 0) return null
        if (next == 0) return 0
        return maxOf(0, arrivals[next - 1].at + PATIENCE - now)
    }

    /** Takes the next work. `atOnce` it doesn't wait for what came before it. */
    fun next(now: Long, atOnce: Boolean = false): (() -> Unit)? {
        val wait = wait(now) ?: return null
        if (wait > 0 && !atOnce) return null
        return arrivals.removeAt(arrivals.indexOfFirst { it.work != null }).work
    }

    companion object {
        /** In milliseconds. */
        const val PATIENCE = 50L
    }
}
