package app.motile.core

import android.app.Application
import app.motile.platform.Platform
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** Previous Thread and Next Thread go through the threads as the sidebar lists them. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [36], application = Application::class)
class ThreadStepsTest {
    /** A client with the threads, listed in this order, and the first of them open. */
    private fun listing(vararg threads: Pair<String, String>): AppStore {
        val context = RuntimeEnvironment.getApplication()
        Platform.start(context)
        Preferences.start(context)
        Preferences.remove("selection")
        listOf(AppStore.WORKING_EXPANDED_KEY, AppStore.SNOOZED_EXPANDED_KEY, AppStore.ARCHIVED_EXPANDED_KEY).forEach(Preferences::remove)
        val store = AppStore(context)
        store.tell("type" to "servers", "servers" to listOf(mapOf("id" to "studio", "name" to "studio", "state" to "connecting")))
        val listed = threads.mapIndexed { index, (id, section) ->
            val place = 100.0 - index
            mapOf(
                "id" to id, "server_id" to "studio", "project_id" to "api", "title" to id, "agent" to "claude", "access" to "full",
                "section" to section, "running" to (section == "working"), "created_at" to 1.0, "position" to place, "working_position" to place,
            )
        }
        store.tell("type" to "threads", "server_id" to "studio", "threads" to listed)
        store.select(Selection.Thread(threads.first().first))
        return store
    }

    private fun AppStore.tell(vararg event: Pair<String, Any?>) {
        decode(json(*event))?.invoke()
    }

    /** What is open after each time the command runs. */
    private fun AppStore.steps(command: String, count: Int) = List(count) {
        perform(command)
        selection.id
    }

    @Test
    fun stepsGoRoundThroughTheWorkingThreads() {
        val store = listing("a" to "active", "b" to "active", "c" to "working", "d" to "working")
        assertEquals(listOf("b", "c", "d", "a"), store.steps("thread.next", 4))
        assertEquals(listOf("d", "c", "b", "a"), store.steps("thread.previous", 4))
    }

    @Test
    fun stepsAndJumpsGoThroughTheDrafts() {
        val store = listing("a" to "active", "b" to "active")
        store.newThread()
        store.draft = "Look into the sync"
        val draft = store.selection.id
        store.select(Selection.Thread("a"))
        assertEquals(listOf(draft, "b"), store.steps("thread.previous", 2))
        assertEquals(listOf(draft, "a"), store.steps("thread.next", 2))
        assertEquals(listOf(draft), store.steps("thread.jump.1", 1))
        assertEquals(listOf("b"), store.steps("thread.jump.3", 1))
    }

    @Test
    fun aShelfsThreadsAreSteppedThroughOnceItIsOpen() {
        val store = listing("a" to "active", "b" to "snoozed", "c" to "archived")
        assertEquals(listOf("a"), store.steps("thread.next", 1))
        assertFalse(store.perform("thread.jump.2"))
        Preferences.set(AppStore.SNOOZED_EXPANDED_KEY, true)
        Preferences.set(AppStore.ARCHIVED_EXPANDED_KEY, true)
        assertEquals(listOf("b", "c", "a"), store.steps("thread.next", 3))
        assertEquals(listOf("b"), store.steps("thread.jump.2", 1))
    }

    @Test
    fun theOpenThreadKeepsItsPlaceOnAClosedShelf() {
        val store = listing("a" to "active", "b" to "working", "c" to "working", "d" to "archived")
        Preferences.set(AppStore.WORKING_EXPANDED_KEY, false)
        Preferences.set(AppStore.ARCHIVED_EXPANDED_KEY, true)
        store.select(Selection.Thread("c"))
        assertEquals(listOf("d", "a"), store.steps("thread.next", 2))
        store.select(Selection.Thread("c"))
        assertEquals(listOf("a"), store.steps("thread.previous", 1))
        store.select(Selection.Thread("c"))
        assertEquals(listOf("d"), store.steps("thread.jump.2", 1))
    }

    @Test
    fun archivingGoesDownToTheWorkingThreadsAndNoFurther() {
        val store = listing("a" to "active", "b" to "active", "c" to "working", "d" to "snoozed", "e" to "archived")
        assertEquals(listOf("b", "c"), store.steps("thread.done", 2))
        assertEquals(listOf("b"), store.steps("thread.undo", 1))
        val last = listing("a" to "active", "d" to "snoozed", "e" to "archived")
        last.perform("thread.done")
        assertTrue(last.selection is Selection.Draft)
    }

    @Test
    fun archivingAThreadOpensTheBotBelowIt() {
        val store = listing("a" to "active", "b" to "working")
        val bot = mapOf(
            "id" to "scout", "chat_id" to "chat", "server_id" to "studio", "name" to "Scout", "created_at" to 1.0, "section" to "working",
            "running" to true, "working_position" to 200.0,
        )
        store.tell("type" to "bots", "server_id" to "studio", "bots" to listOf(bot))
        assertEquals(listOf("chat"), store.steps("thread.done", 1))
    }

    @Test
    fun aStepClosesTheSettingsOverTheThread() {
        val store = listing("a" to "active", "b" to "active")
        store.settings = SettingsSection.Keyboard
        assertEquals(listOf("b"), store.steps("thread.next", 1))
        assertNull(store.settings)
    }
}
