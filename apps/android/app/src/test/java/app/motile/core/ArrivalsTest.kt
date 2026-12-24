package app.motile.core

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class ArrivalsTest {
    private val arrivals = Arrivals()
    private val done = mutableListOf<String>()

    private fun take(now: Long, atOnce: Boolean = false): List<String> {
        done.clear()
        while (true) (arrivals.next(now, atOnce) ?: return done.toList())()
    }

    private fun Arrivals.Arrival.decoded(name: String) = arrivals.decoded(this) { done += name }

    @Test
    fun workIsDoneInTheOrderItsEventsCame() {
        val list = arrivals.arrived(0)
        val rows = arrivals.arrived(0)
        rows.decoded("rows")
        assertEquals(emptyList<String>(), take(10))
        list.decoded("list")
        assertEquals(listOf("list", "rows"), take(20))
    }

    @Test
    fun whatTakesLongToDecodeHoldsUpTheRestOnlyBriefly() {
        val list = arrivals.arrived(0)
        arrivals.arrived(1000).decoded("rows")
        arrivals.arrived(1000).decoded("activity")
        assertEquals(listOf("rows", "activity"), take(1000))
        assertNull(arrivals.wait(1000))
        list.decoded("list")
        assertEquals(listOf("list"), take(60_000))
    }

    @Test
    fun workSaysWhenItMayGoAheadOfWhatIsStillDecoded() {
        arrivals.arrived(0)
        arrivals.arrived(10).decoded("rows")
        assertEquals(Arrivals.PATIENCE - 20, arrivals.wait(20))
        assertEquals(listOf("rows"), take(Arrivals.PATIENCE))
    }

    @Test
    fun anOpeningThreadWaitsForNothingBeforeIt() {
        arrivals.arrived(0)
        arrivals.arrived(0).decoded("rows")
        assertEquals(listOf("rows"), take(0, atOnce = true))
    }

    @Test
    fun anEventWithNothingToDoHoldsUpNothing() {
        val dropped = arrivals.arrived(0)
        arrivals.arrived(0).decoded("rows")
        arrivals.decoded(dropped, null)
        assertEquals(listOf("rows"), take(0))
        assertEquals(0, arrivals.count)
    }
}
