package app.motile.core

import android.app.Application
import app.motile.platform.Platform
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [36], application = Application::class)
class SideChatsTest {
    private fun AppStore.tell(vararg event: Pair<String, Any?>) {
        decode(json(*event))?.invoke()
    }

    private fun thread(id: String, more: Map<String, Any?> = emptyMap()): Map<String, Any?> =
        mapOf("id" to id, "server_id" to "studio", "project_id" to "api", "title" to id, "agent" to "claude", "access" to "full", "section" to "active", "created_at" to 1.0) + more

    /** A connected store with the side chat `side` of the open thread in its panel. */
    private fun besideASideChat(): AppStore {
        val context = RuntimeEnvironment.getApplication()
        Platform.start(context)
        Preferences.start(context)
        val store = AppStore(context)
        store.tell("type" to "servers", "servers" to listOf(mapOf("id" to "studio", "name" to "studio", "state" to "connected")))
        val side = thread("side", mapOf("parent" to mapOf("thread_id" to "main", "side" to true)))
        store.tell("type" to "threads", "server_id" to "studio", "threads" to listOf(thread("main"), side))
        store.select(Selection.Thread("main"))
        store.sideChats.show("side")
        return store
    }

    @Test
    fun aLaterMessageShowsItsAgentAtWorkUntilItIsGivenBack() {
        val store = besideASideChat()
        val transcript = store.sideChats.transcript
        store.setText("And then?", "side")
        store.send(ComposerScope.SideChat("side"))
        assertTrue(transcript.pending.isNotEmpty())
        assertTrue(transcript.activity.running)

        val message = mapOf("id" to "m", "server_id" to "studio", "thread_id" to "side", "text" to "And then?", "attachments" to emptyList<String>(), "sent_at" to 5.0)
        store.tell("type" to "unsent", "message" to message, "error" to "That thread is no longer on your server.")
        assertTrue(transcript.pending.isEmpty())
        assertEquals(Activity(), transcript.activity)
    }
}
