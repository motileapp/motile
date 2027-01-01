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
import app.motile.platform.Platform
import kotlin.math.max
import kotlin.math.min

/** A screen a client watches: its server's, named by the server, or a bot's own, `<server>/<bot>`. */
object ScreenID {
    fun of(server: String, bot: String?): String = if (bot == null) server else "$server/$bot"

    fun server(screenID: String): String = screenID.substringBefore('/')

    fun bot(screenID: String): String? = screenID.substringAfter('/', "").ifEmpty { null }

    /** A request to the core about the screen, with `fields`. */
    fun request(screenID: String, fields: Map<String, Any?>): Map<String, Any?> = buildMap {
        putAll(fields)
        put("server_id", server(screenID))
        bot(screenID)?.let { put("bot_id", it) }
    }
}

/** How a watched screen stands, as the core's `screen` event says. Its `serverID` is the screen's id. */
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
    /** No app is open on it: it is the screen computer use gives the agents. */
    val empty: Boolean,
    /** Where the server's pointer is, as parts of the screen, once it says. */
    val pointer: Offset?,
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
            serverID = json.optionalString("screen_id") ?: json.string("server_id"),
            status = Status.of(json.string("status")),
            width = json.int("width"),
            height = json.int("height"),
            locked = json.bool("locked"),
            refused = json.bool("refused"),
            empty = json.bool("empty"),
            pointer = json.numbers("pointer").takeIf { it.size == 2 }?.let { Offset(it[0].toFloat(), it[1].toFloat()) },
            message = json.optionalString("message"),
        )
    }
}

/** A part of a screen to zoom in on. Asked again, the same part is a new focus. */
class ScreenFocus(val area: ScreenArea)

/** Where a server's screen is shown in the client. */
enum class ScreenPlace { Tab, PictureInPicture, FullScreen }

/** The pointer a finger moves over a server's screen as on a trackpad, in parts of the screen. */
object ScreenPointer {
    /** How far past the part shown still counts as on its edge, where the pointer rests at the screen's. */
    private const val SLACK = 0.001f

    /** `pointer` moved by `travel`, from `reach` inside the part `seen` when it was out of sight. */
    fun moved(pointer: Offset, travel: Offset, seen: Rect, reach: Offset): Offset {
        val start = inSight(pointer, seen, reach)
        return Offset((start.x + travel.x).coerceIn(0f, 1f), (start.y + travel.y).coerceIn(0f, 1f))
    }

    private fun inSight(pointer: Offset, seen: Rect, reach: Offset): Offset {
        val edges = seen.inflate(SLACK)
        if (pointer.x in edges.left..edges.right && pointer.y in edges.top..edges.bottom) return pointer
        val (x, y) = Offset(min(reach.x, seen.width / 2), min(reach.y, seen.height / 2))
        return Offset(pointer.x.coerceIn(seen.left + x, seen.right - x), pointer.y.coerceIn(seen.top + y, seen.bottom - y))
    }
}

/**
 * The servers' screens the views show: what the core says of each, which views watch them and at
 * what size, which view has the keys, and what goes to the servers. Used on the main thread.
 */
class ScreenModel {
    var store: AppStore? = null

    val shown = mutableStateMapOf<String, ScreenShown>()
    /** The servers whose lock screen is being unlocked with the kept user and password. */
    private val unlocking = mutableStateMapOf<String, Boolean>()
    /** The servers whose lock screen asks for the Mac's user and password, and whether the last ones were refused. */
    val lockAsks = mutableStateMapOf<String, Boolean>()
    /** The view that takes the keys, while one does: everything typed goes to its server. */
    var keys by mutableStateOf<Any?>(null)
    /** Where each server's pointer was last moved to, as parts of its screen, for every view of it to draw. */
    val pointers = mutableStateMapOf<String, Offset>()
    /** The server whose screen the system's picture in picture shows, while it does. */
    var pictureInPicture by mutableStateOf<String?>(null)
    /** The server whose screen covers the whole screen, while it does. */
    var fullScreen by mutableStateOf<String?>(null)
    /** Where on each server's screen its picture zooms in next, once: a dialog to answer. */
    val focus = mutableStateMapOf<String, ScreenFocus>()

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
                store?.core?.send("watch_screen", ScreenID.request(serverID, mapOf("on" to false)))
            }
            for ((serverID, size) in wanted) {
                if (watched[serverID] == size) continue
                watched[serverID] = size
                store?.core?.send("watch_screen", ScreenID.request(serverID, mapOf("on" to true, "width" to size.width, "height" to size.height)))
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
        core.send("watch_screen", ScreenID.request(serverID, mapOf("on" to false)))
        forget(serverID)
        core.send("watch_screen", ScreenID.request(serverID, mapOf("on" to true, "width" to size.width, "height" to size.height)))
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

    /** Types the text copied on this device on the screen, each line break as Return, and copies it there too. */
    fun paste(serverID: String) {
        val text = Platform.pasted() ?: return
        input(serverID, mapOf("type" to "clipboard", "text" to text))
        for ((index, line) in text.replace("\r\n", "\n").split('\n').withIndex()) {
            if (index > 0) {
                input(serverID, mapOf("type" to "key", "code" to "Enter", "down" to true))
                input(serverID, mapOf("type" to "key", "code" to "Enter", "down" to false))
            }
            if (line.isNotEmpty()) input(serverID, mapOf("type" to "text", "text" to line))
        }
    }

    /** Copies on this device what was copied on a screen's server. */
    fun copied(serverID: String, text: String) {
        if (serverID in watched) Platform.copy(text)
    }

    /** What the user does to the screen: a `ScreenInput`. */
    fun input(serverID: String, input: Map<String, Any?>) {
        if (serverID !in watched) return
        store?.core?.send("screen_input", ScreenID.request(serverID, mapOf("input" to input)))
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
}
