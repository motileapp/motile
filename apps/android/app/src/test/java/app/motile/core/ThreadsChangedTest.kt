package app.motile.core

import android.app.Application
import app.motile.platform.Platform
import kotlin.random.Random
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** A server that comes back tells only what changed, which must leave the client as its whole list does. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [36], application = Application::class)
class ThreadsChangedTest {
    /** Two clients as they launch: the first is told whole lists, the second what changed. */
    private fun launch(lastOpen: String? = null): List<AppStore> {
        val context = RuntimeEnvironment.getApplication()
        Platform.start(context)
        Preferences.start(context)
        return List(2) {
            Preferences.remove("deletions")
            Preferences.set("selection", lastOpen)
            val store = AppStore(context)
            store.tell("type" to "servers", "servers" to listOf("studio", "spark").map { mapOf("id" to it, "name" to it, "state" to "connecting") })
            store
        }
    }

    private fun AppStore.tell(vararg event: Pair<String, Any?>) {
        decode(json(*event))?.invoke()
    }

    private fun thread(id: String, server: String = "studio", more: Map<String, Any?> = emptyMap()): Map<String, Any?> =
        mapOf("id" to id, "server_id" to server, "project_id" to "api", "title" to id, "agent" to "claude", "access" to "full", "section" to "active", "created_at" to 1.0) + more

    /** The server comes back with `after` where it had `before`. */
    private fun List<AppStore>.comeBack(before: Map<String, Map<String, Any?>>, after: Map<String, Map<String, Any?>>, server: String = "studio") {
        this[0].tell("type" to "threads", "server_id" to server, "threads" to after.values.toList())
        val changed = after.filter { (id, thread) -> before[id] != thread }.values.toList()
        this[1].tell("type" to "threads_changed", "server_id" to server, "threads" to changed, "gone" to (before.keys - after.keys).toList())
    }

    private fun opened(store: AppStore) = (store.selection as? Selection.Thread)?.id

    private fun assertAlike(stores: List<AppStore>, message: String = "") {
        val (whole, changed) = stores.map {
            listOf(it.activeThreads, it.workingThreads, it.snoozedThreads, it.archivedThreads, it.threads, it.startedThreads, it.selectedThread, it.parentThread, opened(it), it.revealedThreadID, it.workspaceVersion)
        }
        assertEquals(message, whole, changed)
    }

    @Test
    fun whatChangedLeavesTheListsAsTheWholeListDoes() {
        val stores = launch()
        val random = Random(7)
        val held = mapOf("studio" to mutableMapOf<String, Map<String, Any?>>(), "spark" to mutableMapOf())
        repeat(40) { round ->
            val server = if (random.nextBoolean()) "studio" else "spark"
            val threads = held.getValue(server)
            val before = threads.toMap()
            repeat(listOf(0, 1, 5, 150).random(random)) {
                val id = "$server-${random.nextInt(200)}"
                if (random.nextInt(4) == 0) {
                    threads.remove(id)
                    return@repeat
                }
                fun time() = random.nextInt(1, 50).toDouble()
                val more = buildMap<String, Any?> {
                    put("title", "$round")
                    put("section", listOf("active", "working", "snoozed", "archived").random(random))
                    for (key in listOf("position", "working_position", "done_at", "snoozed_until", "turn_ended_at")) put(key, time())
                    put("running", random.nextBoolean())
                    if (random.nextBoolean()) put("parent", mapOf("thread_id" to "$server-1"))
                }
                threads[id] = thread(id, server, more)
            }
            stores.comeBack(before, threads, server)
            assertAlike(stores, "round $round")
            // One is opened or deleted here in between, as the user does.
            val id = threads.keys.randomOrNull(random)?.takeIf { it in stores[0].threads } ?: return@repeat
            for (store in stores) {
                val thread = store.threads[id] ?: continue
                if (round % 3 == 0) store.delete(thread) else store.select(Selection.Thread(id))
                if (round % 6 == 0) store.performUndo()
            }
            assertAlike(stores, "round $round, changed here")
        }
    }

    @Test
    fun aSideChatThatWorksShowsBeforeOneThatOnlyMonitors() {
        val store = launch()[0]
        val beside = mapOf("thread_id" to "main", "side" to true)
        val watches = thread("watches", more = mapOf("parent" to beside, "monitoring" to true, "created_at" to 3.0))
        val works = thread("works", more = mapOf("parent" to beside, "running" to true, "created_at" to 2.0))
        store.tell("type" to "threads", "server_id" to "studio", "threads" to listOf(thread("main"), watches, works))
        assertEquals("works", store.sideChatToShow(store.threads.getValue("main"))?.id)
        store.tell("type" to "threads", "server_id" to "studio", "threads" to listOf(thread("main"), watches))
        assertEquals("watches", store.sideChatToShow(store.threads.getValue("main"))?.id)
    }

    @Test
    fun theThreadOpenAtTheLastLaunchOpensOnceItsServerHasIt() {
        val stores = launch(lastOpen = "late")
        val other = mapOf("other" to thread("other"))
        stores.comeBack(emptyMap(), other)
        assertEquals(listOf(null, null), stores.map(::opened))
        stores.comeBack(other, other + ("late" to thread("late")))
        assertEquals(listOf("late", "late"), stores.map(::opened))
    }

    @Test
    fun anOpenThreadThatIsGoneLeavesANewOne() {
        val stores = launch()
        val open = mapOf("open" to thread("open"))
        stores.comeBack(emptyMap(), open)
        stores.forEach { it.select(Selection.Thread("open")) }
        stores.comeBack(open, emptyMap())
        assertEquals(listOf(null, null), stores.map(::opened))
        assertAlike(stores)
    }

    @Test
    fun aDeletedThreadStaysHiddenUntilItsServerHasDeletedIt() {
        val stores = launch()
        val before = mapOf("a" to thread("a"), "b" to thread("b"))
        stores.comeBack(emptyMap(), before)
        stores.forEach { it.delete(it.threads.getValue("a")) }
        val renamed = before + ("a" to thread("a", more = mapOf("title" to "Renamed")))
        stores.comeBack(before, renamed)
        assertEquals(List(2) { listOf("b") }, stores.map { store -> store.activeThreads.map { it.id } })
        stores.forEach { it.performUndo() }
        assertEquals(List(2) { "Renamed" }, stores.map { it.threads["a"]?.title })
        assertAlike(stores)

        stores.forEach { it.delete(it.threads.getValue("a")) }
        stores.comeBack(renamed, renamed - "a")
        stores.forEach { it.performUndo() }
        assertEquals(List(2) { listOf("b") }, stores.map { store -> store.activeThreads.map { it.id } })
    }

    @Test
    fun aThreadAnotherServerHasByNowStays() {
        val stores = launch()
        val here = mapOf("moves" to thread("moves"))
        stores.comeBack(emptyMap(), here)
        stores.comeBack(emptyMap(), mapOf("moves" to thread("moves", "spark")), "spark")
        stores.comeBack(here, emptyMap())
        assertEquals(listOf("spark", "spark"), stores.map { it.threads["moves"]?.serverID })
    }
}
