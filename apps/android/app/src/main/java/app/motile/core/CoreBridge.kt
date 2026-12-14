package app.motile.core

import android.content.Context
import android.os.Handler
import android.os.Looper
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.ConcurrentLinkedQueue
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread

/** Why a command failed. `offline`: the server couldn't be reached, rather than refusing. `install`: what to run on the server's machine for what it couldn't do itself. */
class CoreError(override val message: String, val offline: Boolean = false, val install: InstallCommand? = null) : Exception(message)

/**
 * The client's end of the Rust core: commands go in as JSON, events come out as JSON. Events are
 * decoded on a thread of their own, in the order they were sent, and handed to the main thread.
 */
class CoreBridge {
    /** Decodes an event off the main thread into the work to do on it. */
    var decode: ((JSON) -> (() -> Unit)?)? = null

    private val main = Handler(Looper.getMainLooper())
    private var nextID = 0L
    private val replies = HashMap<Long, (Result<JSON>) -> Unit>()
    /** What turns a large answer into what the client keeps, off the main thread, and where that goes. */
    private val readers = ConcurrentHashMap<Long, (JSON) -> Any>()
    private val readReplies = HashMap<Long, (Result<Any>) -> Unit>()
    private var listening = false
    /** The decoded events' work the main thread hasn't done yet, in order. */
    private val decoded = ConcurrentLinkedQueue<() -> Unit>()
    private val takeOne = Runnable { take(all = false) }
    /** The main thread is doing decoded work. */
    private var taking = false
    /** The thread whose opening rows the main thread waits for, and the command that opens it. */
    @Volatile private var opening: Opening? = null

    private class Opening(val threadID: String, val command: Long) {
        val ready = CountDownLatch(1)
    }

    fun start(context: Context, config: JSON): Boolean {
        val started = Native.start(context.applicationContext, config.toString())
        if (started && !listening) {
            listening = true
            thread(name = "motile-events", isDaemon = true) {
                while (true) received(Native.next())
            }
        }
        return started
    }

    /** Sends a command. `reply` is called on the main thread with the answer. Answers with the command's id, which the events that belong to it carry. */
    fun send(type: String, fields: Map<String, Any?> = emptyMap(), reply: ((Result<JSON>) -> Unit)? = null): Long {
        nextID += 1
        if (reply != null) replies[nextID] = reply
        post(type, fields, nextID)
        return nextID
    }

    /**
     * Opens the thread and waits, `waitMillis` at most, for the rows it opens with, which are shown before this returns: the screen switches to the thread with its own rows in one frame. The core reads them from its cache, so this takes milliseconds.
     */
    fun openThread(serverID: String, threadID: String, waitMillis: Long, reply: ((Result<JSON>) -> Unit)? = null): Long {
        val fields = mapOf("server_id" to serverID, "thread_id" to threadID)
        // Opened from an event's work, the rows would be applied before the work queued ahead of them.
        if (taking) return send("open_thread", fields, reply)
        nextID += 1
        if (reply != null) replies[nextID] = reply
        val waiting = Opening(threadID, nextID)
        opening = waiting
        post("open_thread", fields, nextID)
        val opened = waiting.ready.await(waitMillis, TimeUnit.MILLISECONDS)
        opening = null
        if (opened) take(all = true)
        return waiting.command
    }

    /** Sends a command whose answer is large: `read` turns it into what the client keeps, off the main thread, and `reply` gets that on the main thread. */
    @Suppress("UNCHECKED_CAST")
    fun <R : Any> send(type: String, fields: Map<String, Any?>, read: (JSON) -> R, reply: (Result<R>) -> Unit): Long {
        nextID += 1
        readers[nextID] = read
        readReplies[nextID] = { result -> reply(result.map { it as R }) }
        post(type, fields, nextID)
        return nextID
    }

    private fun post(type: String, fields: Map<String, Any?>, id: Long) {
        val command = jsonOf(fields + mapOf("type" to type, "id" to id))
        Native.send(command.toString())
    }

    private fun received(text: String) {
        val event = parseJSON(text) ?: return
        if (event.string("type") == "reply") {
            val id = event.long("id")
            val ok = event.bool("ok")
            val value = event.obj("value") ?: EmptyJSON
            val reader = readers.remove(id)
            val read = if (ok) reader?.let { runCatching { it(value) }.getOrNull() } else null
            hand { answer(id, ok, value, read) }
            opening?.takeIf { it.command == id }?.ready?.countDown()
            return
        }
        val apply = decode?.invoke(event) ?: return
        hand(apply)
        if (event.string("type") == "rows" && event.bool("reset")) {
            opening?.takeIf { it.threadID == event.string("thread_id") }?.ready?.countDown()
        }
    }

    private fun hand(work: () -> Unit) {
        decoded.add(work)
        main.post(takeOne)
    }

    /** Does the next decoded work, or `all` of it. */
    private fun take(all: Boolean) {
        taking = true
        try {
            do {
                val work = decoded.poll() ?: break
                work()
            } while (all)
        } finally {
            taking = false
        }
    }

    private fun answer(id: Long, ok: Boolean, value: JSON, read: Any?) {
        val failure = CoreError(
            value.optionalString("error") ?: "Something went wrong.",
            value.bool("offline"),
            value.obj("install")?.let(InstallCommand::of),
        )
        readReplies.remove(id)?.let { reply ->
            reply(if (read != null) Result.success(read) else Result.failure(failure))
            return
        }
        val reply = replies.remove(id) ?: return
        reply(if (ok) Result.success(value) else Result.failure(failure))
    }
}

/** The error of a failed result as the core said it. */
val Result<*>.coreError: CoreError?
    get() = exceptionOrNull()?.let { it as? CoreError ?: CoreError(it.message ?: "Something went wrong.") }
