package app.motile.core

import android.os.Handler
import android.view.KeyEvent
import android.os.Looper
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.unit.IntSize
import kotlinx.serialization.json.JsonObject
import kotlin.math.abs
import kotlin.math.max
import kotlin.math.min

/** How a watched server's screen stands, as the core's `screen` event says. */
data class ScreenShown(
    val serverID: String,
    val status: Status,
    /** The size of the frames, once they come. */
    val width: Int,
    val height: Int,
    /** The frames are of the Mac's lock screen. */
    val locked: Boolean,
    /** The user and password sent for the lock screen were wrong. */
    val refused: Boolean,
    val message: String?,
) {
    enum class Status(val raw: String) {
        Connecting("connecting"), Showing("showing"), NeedsUnlock("needs_unlock"), Failed("failed");

        companion object {
            fun of(raw: String) = entries.firstOrNull { it.raw == raw } ?: Failed
        }
    }

    val size: Size? get() = if (width > 0 && height > 0) Size(width.toFloat(), height.toFloat()) else null

    companion object {
        fun of(json: JSON) = ScreenShown(
            serverID = json.string("server_id"),
            status = Status.of(json.string("status")),
            width = json.int("width"),
            height = json.int("height"),
            locked = json.bool("locked"),
            refused = json.bool("refused"),
            message = json.optionalString("message"),
        )
    }
}

/** Where a server's screen is shown in the client. */
enum class ScreenPlace { Tab, Float, PictureInPicture }

/** A thread's floating box: whether it is open and where it was left, as a part of its room. */
data class ScreenFloatPlace(val open: Boolean = false, val frame: Rect? = null) {
    val json: Map<String, Any?>
        get() = mapOf("open" to open, "frame" to frame?.let { listOf(it.left, it.top, it.width, it.height) })

    companion object {
        fun of(json: JSON): ScreenFloatPlace {
            val frame = json.numbers("frame").takeIf { it.size == 4 }?.map { it.toFloat() }
            return ScreenFloatPlace(json.bool("open"), frame?.let { Rect(Offset(it[0], it[1]), Size(it[2], it[3])) })
        }
    }
}

/**
 * The servers' screens the views show: what the core says of each, which views watch them and at
 * what size, the floating boxes each thread has, which view has the keys, and what goes to the
 * servers. Used on the main thread.
 */
class ScreenModel {
    var store: AppStore? = null

    val shown = mutableStateMapOf<String, ScreenShown>()
    /** The servers whose lock screen is being unlocked with the kept user and password. */
    private val unlocking = mutableStateMapOf<String, Boolean>()
    /** The servers whose lock screen asks for the Mac's user and password, and whether the last ones were refused. */
    val lockAsks = mutableStateMapOf<String, Boolean>()
    /** The floating boxes of the threads, by the panel's key, kept where they were left. */
    var floats by mutableStateOf(loadFloats())
        private set
    /** The view that takes the keys, while one does: everything typed goes to its server. */
    var keys by mutableStateOf<Any?>(null)
    /** Where each server's pointer was last moved to, as parts of its screen, for every view of it to draw. */
    val pointers = mutableStateMapOf<String, Offset>()
    /** The server whose screen the system's picture in picture shows, while it does. */
    var pictureInPicture by mutableStateOf<String?>(null)

    private class Viewer(val serverID: String, val pixels: IntSize, val background: Boolean)

    private val viewers = mutableMapOf<Any, Viewer>()
    /** What each server was last told to show, by server. */
    private val watched = mutableMapOf<String, IntSize>()
    private var syncing = false
    private var inBackground = false
    private val main = Handler(Looper.getMainLooper())

    fun start() {
        ScreenStreams.askKeyframe = { serverID -> input(serverID, mapOf("type" to "keyframe")) }
        ScreenStreams.start()
    }

    // Watching

    /** A view shows the server's screen at most `pixels` large. One that keeps watching in the `background` is the system's picture in picture. */
    fun watch(viewer: Any, serverID: String, pixels: IntSize, background: Boolean = false) {
        viewers[viewer] = Viewer(serverID, pixels, background)
        sync()
    }

    fun unwatch(viewer: Any) {
        if (viewers.remove(viewer) == null) return
        if (keys == viewer) keys = null
        sync()
    }

    /** The client went to the back, or came to the front. Only picture in picture watches from the back. */
    fun background(on: Boolean) {
        inBackground = on
        sync()
    }

    /** Tells the core what is watched once the views have settled, so a view that moves from one place to another doesn't stop the screen meanwhile. */
    private fun sync() {
        if (syncing) return
        syncing = true
        main.post {
            syncing = false
            val wanted = mutableMapOf<String, IntSize>()
            for (viewer in viewers.values) {
                if (inBackground && !viewer.background) continue
                val size = wanted[viewer.serverID] ?: IntSize.Zero
                wanted[viewer.serverID] = IntSize(max(size.width, viewer.pixels.width), max(size.height, viewer.pixels.height))
            }
            for (serverID in watched.keys - wanted.keys) {
                watched.remove(serverID)
                forget(serverID)
                store?.core?.send("watch_screen", mapOf("server_id" to serverID, "on" to false))
            }
            for ((serverID, size) in wanted) {
                if (watched[serverID] == size) continue
                watched[serverID] = size
                store?.core?.send("watch_screen", mapOf("server_id" to serverID, "on" to true, "width" to size.width, "height" to size.height))
            }
        }
    }

    private fun forget(serverID: String) {
        shown.remove(serverID)
        lockAsks.remove(serverID)
        unlocking.remove(serverID)
        ScreenStreams.stream(serverID).reset()
    }

    /** Starts the screen again after it failed. */
    fun retry(serverID: String) {
        val size = watched[serverID] ?: return
        val core = store?.core ?: return
        core.send("watch_screen", mapOf("server_id" to serverID, "on" to false))
        forget(serverID)
        core.send("watch_screen", mapOf("server_id" to serverID, "on" to true, "width" to size.width, "height" to size.height))
    }

    // What the server says

    fun received(screen: ScreenShown) {
        val serverID = screen.serverID
        if (serverID !in watched) return
        if (screen.status == ScreenShown.Status.NeedsUnlock) {
            lockAsks[serverID] = screen.refused
            val kept = ScreenCredentials.load(serverID)
            if (screen.refused) {
                if (unlocking.remove(serverID) != null) ScreenCredentials.forgetPassword(serverID)
            } else if (serverID !in unlocking && kept != null && kept.password.isNotEmpty()) {
                unlocking[serverID] = true
                sendUnlock(serverID, kept)
            }
        } else if (!screen.locked || screen.status == ScreenShown.Status.Failed) {
            lockAsks.remove(serverID)
            unlocking.remove(serverID)
        }
        if (shown[serverID] != screen) shown[serverID] = screen
    }

    /** Unlocks the Mac's lock screen, and keeps the user and password for the next time. */
    fun unlock(serverID: String, user: String, password: String) {
        val credentials = ScreenCredentials.Kept(user, password)
        ScreenCredentials.save(serverID, credentials)
        unlocking[serverID] = true
        sendUnlock(serverID, credentials)
    }

    private fun sendUnlock(serverID: String, credentials: ScreenCredentials.Kept) =
        input(serverID, mapOf("type" to "unlock", "user" to credentials.user, "password" to credentials.password))

    /** The form to unlock the lock screen shows: the kept password was refused, or there is none. */
    fun asksToUnlock(serverID: String): Boolean {
        val refused = lockAsks[serverID] ?: return false
        return refused || serverID !in unlocking
    }

    /** What the user does to the screen: a `ScreenInput`. */
    fun input(serverID: String, input: Map<String, Any?>) {
        if (serverID !in watched) return
        store?.core?.send("screen_input", mapOf("server_id" to serverID, "input" to input))
    }

    /** A key of a keyboard with keys, shortcuts too, sent to the screen that has the keys. False when none has them or the key isn't one the screen takes, as Back. */
    fun typed(event: KeyEvent): Boolean {
        val serverID = keys?.let { viewers[it]?.serverID } ?: return false
        val down = when (event.action) {
            KeyEvent.ACTION_DOWN -> true
            KeyEvent.ACTION_UP -> false
            else -> return false
        }
        val code = ScreenKeys.code(event.scanCode, event.keyCode) ?: return false
        input(serverID, mapOf("type" to "key", "code" to code, "down" to down))
        return true
    }

    // Floating

    /** The floating box of the thread, while it has one open. */
    fun float(key: String?): ScreenFloatPlace? = key?.let { floats[it] }?.takeIf { it.open }

    fun openFloat(key: String) = changeFloat(key) { it.copy(open = true) }

    fun closeFloat(key: String) {
        if (floats[key]?.open != true) return
        changeFloat(key) { it.copy(open = false) }
    }

    /** Keeps where the box was moved to, as a part of the room it has. */
    fun place(key: String, frame: Rect, room: Rect) {
        if (room.width <= 0 || room.height <= 0) return
        changeFloat(key) { it.copy(frame = ScreenFloatGeometry.relative(frame, room)) }
    }

    private fun changeFloat(key: String, change: (ScreenFloatPlace) -> ScreenFloatPlace) {
        floats = floats + (key to change(floats[key] ?: ScreenFloatPlace()))
        Preferences.set(FLOATS, jsonOf(floats.mapValues { it.value.json }).toString())
    }

    private fun loadFloats(): Map<String, ScreenFloatPlace> {
        val saved = runCatching { Preferences.string(FLOATS) }.getOrNull()?.let(::parseJSON) ?: return emptyMap()
        return saved.mapNotNull { (key, value) -> (value as? JsonObject)?.let { key to ScreenFloatPlace.of(it) } }.toMap()
    }

    private companion object {
        const val FLOATS = "screen.floats"
    }
}

/** The maths of the floating box: kept inside its room, resized with the screen's shape. In dp. */
object ScreenFloatGeometry {
    val minimum = Size(240f, 150f)
    /** How far it keeps from the window's edges and the composer. */
    const val MARGIN = 12f
    /** How wide it starts, as a part of the room's width. */
    private const val START_SHARE = 0.4f

    /** The edges a drag resizes the box from. */
    data class Edges(val left: Boolean = false, val right: Boolean = false, val top: Boolean = false, val bottom: Boolean = false)

    /** The smallest width a box of the shape may have, at least `minimum` both ways. */
    fun minimumWidth(aspect: Float): Float = max(minimum.width, minimum.height * aspect)

    /** Where a box starts: in the room's bottom right corner. */
    fun start(room: Rect, aspect: Float): Rect {
        val width = max(minimumWidth(aspect), room.width * START_SHARE)
        val size = fitted(Size(width, width / aspect), room, aspect)
        return Rect(Offset(room.right - size.width, room.bottom - size.height), size)
    }

    /** The box `start` resized by dragging its `edges` by `drag`, with its shape kept and the edges across from them in place, then moved inside the room. */
    fun resized(start: Rect, edges: Edges, drag: Offset, aspect: Float, room: Rect): Rect {
        val grows = listOfNotNull(
            drag.x.takeIf { edges.right }, (-drag.x).takeIf { edges.left },
            (drag.y * aspect).takeIf { edges.bottom }, (-drag.y * aspect).takeIf { edges.top },
        )
        val grow = grows.maxByOrNull { abs(it) } ?: 0f
        val size = fitted(Size(start.width + grow, (start.width + grow) / aspect), room, aspect)
        val x = when {
            edges.left -> start.right - size.width
            edges.right -> start.left
            else -> start.center.x - size.width / 2
        }
        val y = when {
            edges.top -> start.bottom - size.height
            edges.bottom -> start.top
            else -> start.center.y - size.height / 2
        }
        return kept(Rect(Offset(x, y), size), room)
    }

    /** The box moved as little as it takes to be inside the room, and made smaller when it is larger than the room. */
    fun kept(frame: Rect, room: Rect): Rect {
        val aspect = if (frame.height > 0) frame.width / frame.height else 16f / 10f
        val size = fitted(frame.size, room, aspect)
        val x = min(max(frame.left, room.left), room.right - size.width)
        val y = min(max(frame.top, room.top), room.bottom - size.height)
        return Rect(Offset(x, y), size)
    }

    /** The size of the shape, at least the minimum and at most the room, as far as the room allows. */
    private fun fitted(size: Size, room: Rect, aspect: Float): Size {
        val widest = max(1f, min(room.width, room.height * aspect))
        val width = min(max(size.width, minimumWidth(aspect)), widest)
        return Size(width, width / aspect)
    }

    /** A frame as parts of the room, and back. */
    fun relative(frame: Rect, room: Rect) = Rect(
        Offset((frame.left - room.left) / room.width, (frame.top - room.top) / room.height),
        Size(frame.width / room.width, frame.height / room.height),
    )

    fun absolute(frame: Rect, room: Rect) = Rect(
        Offset(room.left + frame.left * room.width, room.top + frame.top * room.height),
        Size(frame.width * room.width, frame.height * room.height),
    )
}
