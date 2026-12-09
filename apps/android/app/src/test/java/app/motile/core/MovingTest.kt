package app.motile.core

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class MovingTest {
    private val servers = listOf("a", "b", "c", "d")

    @Test
    fun anItemLandsAtItsPlaceAmongTheOthers() {
        assertEquals(listOf("b", "c", "a", "d"), servers.moving(2) { it == "a" })
        assertEquals(listOf("d", "a", "b", "c"), servers.moving(0) { it == "d" })
        assertEquals(listOf("a", "c", "d", "b"), servers.moving(3) { it == "b" })
        assertEquals(servers, servers.moving(1) { it == "b" })
    }

    @Test
    fun aPlacePastAnEndIsTheEnd() {
        assertEquals(listOf("b", "c", "d", "a"), servers.moving(9) { it == "a" })
        assertEquals(listOf("c", "a", "b", "d"), servers.moving(-1) { it == "c" })
    }

    @Test
    fun anItemThatIsNotThereMovesNothing() {
        assertNull(servers.moving(0) { it == "e" })
    }
}
