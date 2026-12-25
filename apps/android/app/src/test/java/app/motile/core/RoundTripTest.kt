package app.motile.core

import android.app.Application
import app.motile.platform.Platform
import app.motile.sidebar.reach
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

/** What `server_path` does to the store, against a `servers` event that says the same. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36], application = Application::class)
class RoundTripTest {
    @Before
    fun start() {
        Platform.start(RuntimeEnvironment.getApplication())
        Preferences.start(RuntimeEnvironment.getApplication())
    }

    private fun server(id: String, state: String = "connected", path: String? = null, roundTrip: Int? = null, removed: Boolean = false): String {
        val error = if (state == "connected") "null" else "\"It stopped answering.\""
        return """{"id": "$id", "name": "$id", "short_name": "$id", "state": "$state", "removed": $removed, "error": $error,
            "path": ${path?.let { "\"$it\"" }}, "rtt_ms": $roundTrip}"""
    }

    private fun AppStore.tell(event: String) = decode(parseJSON(event)!!)!!.invoke()

    private fun AppStore.tellServers(vararg servers: String) = tell("""{"type": "servers", "servers": [${servers.joinToString()}]}""")

    private fun AppStore.tellPath(id: String, path: String?, roundTrip: Int?) =
        tell("""{"type": "server_path", "server_id": "$id", "path": ${path?.let { "\"$it\"" }}, "rtt_ms": $roundTrip}""")

    private fun store(vararg servers: String) = AppStore(RuntimeEnvironment.getApplication()).apply { tellServers(*servers) }

    private fun assertSame(store: AppStore, vararg servers: String) {
        val anew = store(*servers)
        assertEquals(anew.servers, store.servers)
        assertEquals(anew.removedServers, store.removedServers)
        assertEquals(anew.roundTrips, store.roundTrips)
    }

    @Test
    fun anotherPathLeavesTheServersAsAllOfThemToldAnewWould() {
        val vibe = server("vibe", path = "relay", roundTrip = 70)
        val gone = server("gone", "disconnected", removed = true)
        val store = store(server("studio", path = "relay", roundTrip = 80), vibe, gone)
        assertEquals("Relay · 80 ms", store.servers.reach(store.roundTrips))

        store.tellPath("studio", "direct", 12)
        assertSame(store, server("studio", path = "direct", roundTrip = 12), vibe, gone)
        assertEquals("Mixed · 70 ms", store.servers.reach(store.roundTrips))

        store.tellPath("studio", null, null)
        assertSame(store, server("studio"), vibe, gone)

        store.tellServers(server("studio", "off"), vibe, gone)
        assertSame(store, server("studio", "off"), vibe, gone)
    }

    @Test
    fun thePathOfAServerItDoesNotKnowChangesNothing() {
        val studio = server("studio", path = "direct", roundTrip = 12)
        val store = store(studio)
        store.tellPath("vibe", "relay", 80)
        assertSame(store, studio)
    }

    @Test
    fun anOutageAnotherToastHeldBackShowsWithTheNextPath() {
        val store = store(server("studio", path = "direct", roundTrip = 12), server("vibe", "disconnected"), server("lab", "disconnected"))
        assertEquals("vibe", store.toast?.serverID)
        store.dismissToast()
        assertNull(store.toast)

        store.tellPath("studio", "direct", 13)
        assertEquals("lab", store.toast?.serverID)
    }
}
