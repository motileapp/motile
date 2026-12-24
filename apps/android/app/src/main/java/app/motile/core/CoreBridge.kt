package app.motile.core

import android.content.Context
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executor
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.asExecutor

/** Why a command failed. `offline`: the server couldn't be reached, rather than refusing. `install`: what to run on the server's machine for what it couldn't do itself. */
class CoreError(override val message: String, val offline: Boolean = false, val install: InstallCommand? = null) : Exception(message)

/**
 * The client's end of the Rust core: commands go in as JSON, events come out as JSON. Events are
 * decoded off the main thread, each lane's in the order they were sent, and handed to it as
 * `Arrivals` says.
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
    /** The events' work the main thread hasn't done yet. */
    private val arrivals = Arrivals()
    /** Where each lane's events are decoded, in order. Kept once made, for what a thread was sent while it was last open is still ahead of what it is sent now. */
    private val lanes = HashMap<Lane, Executor>()
    /** The lanes the commands' answers belong to that aren't the account's. */
    private val answerLanes = ConcurrentHashMap<Long, Lane>()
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
        followTranscript(type, fields)
        post(type, fields, nextID)
        return nextID
    }

    /** The answers to these follow what the commands have their thread's transcript show. */
    private fun followTranscript(type: String, fields: Map<String, Any?>) {
        if (type != "open_thread" && type != "load_earlier") return
        (fields["thread_id"] as? String)?.let { answerLanes[nextID] = Lane.Thread(it) }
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
        followTranscript("open_thread", fields)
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
        answerLanes[nextID] = Lane.Answers
        readReplies[nextID] = { result -> reply(result.map { it as R }) }
        post(type, fields, nextID)
        return nextID
    }

    private fun post(type: String, fields: Map<String, Any?>, id: Long) {
        val command = jsonOf(fields + mapOf("type" to type, "id" to id))
        Native.send(command.toString())
    }

    /** An event of the core's, as `Native.next` says it: decoded in its lane, and applied in the order the events came. */
    private fun received(text: String) {
        val threadEnd = text.indexOf('\n')
        val answersEnd = text.indexOf('\n', threadEnd + 1)
        if (threadEnd < 0 || answersEnd < 0) return
        val threadID = text.substring(0, threadEnd).ifEmpty { null }
        val command = text.substring(threadEnd + 1, answersEnd).toLongOrNull() ?: 0
        val arrival = synchronized(arrivals) { arrivals.arrived(SystemClock.uptimeMillis()) }
        val lane = lanes.getOrPut(laneOf(threadID, command)) { Dispatchers.Default.limitedParallelism(1).asExecutor() }
        lane.execute {
            val started = SystemClock.uptimeMillis()
            val event = parseJSON(text.substring(answersEnd + 1))
            val type = event?.string("type")
            hand(arrival, event?.let { work(it, type) })
            if (type == "reply") opening?.takeIf { it.command == command }?.ready?.countDown()
            if (type == "rows" && event?.bool("reset") == true) opening?.takeIf { it.threadID == threadID }?.ready?.countDown()
            val took = SystemClock.uptimeMillis() - started
            if (took >= SLOW_MILLIS) Native.log("decoding ${type ?: "an event"} took $took ms for ${text.length} characters")
        }
    }

    /** A thread's events wait for no others, and neither does anything for a large answer. What highlights an answer follows it. */
    private fun laneOf(threadID: String?, command: Long): Lane {
        if (threadID != null) return Lane.Thread(threadID)
        val lane = answerLanes[command] ?: return Lane.Account
        if (lane != Lane.Answers) answerLanes.remove(command)
        return lane
    }

    /** Reads the event into what the main thread does with it. */
    private fun work(event: JSON, type: String?): (() -> Unit)? {
        if (type != "reply") return decode?.invoke(event)
        val id = event.long("id")
        val ok = event.bool("ok")
        val value = event.obj("value") ?: EmptyJSON
        val reader = readers.remove(id)
        val read = if (ok) reader?.let { runCatching { it(value) }.getOrNull() } else null
        return { answer(id, ok, value, read) }
    }

    private fun hand(arrival: Arrivals.Arrival, work: (() -> Unit)?) {
        synchronized(arrivals) { arrivals.decoded(arrival, work) }
        takeNext()
    }

    /** Has the main thread do the next decoded work, once that may be done. */
    private fun takeNext() {
        val wait = synchronized(arrivals) { arrivals.wait(SystemClock.uptimeMillis()) } ?: return
        main.postDelayed(takeOne, wait)
    }

    /** Does the next decoded work, or `all` of it. */
    private fun take(all: Boolean) {
        var left = if (all) synchronized(arrivals) { arrivals.count } else 1
        taking = true
        try {
            while (left > 0) {
                val work = synchronized(arrivals) { arrivals.next(SystemClock.uptimeMillis(), atOnce = all) } ?: return
                work()
                left -= 1
            }
        } finally {
            taking = false
        }
        // It may have waited for what is done now.
        takeNext()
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

    private companion object {
        /** An event that takes this long to decode is logged. */
        const val SLOW_MILLIS = 500L
    }
}

/** The error of a failed result as the core said it. */
val Result<*>.coreError: CoreError?
    get() = exceptionOrNull()?.let { it as? CoreError ?: CoreError(it.message ?: "Something went wrong.") }
