package app.motile.core

import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.util.Log
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import app.motile.transcript.canvas.CanvasScene
import app.motile.transcript.canvas.CanvasText
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean

/**
 * One links canvas: the core's engine (`Native.serverMap`) driven on a thread of its own, in the
 * order the ops come, its frames read and their scenes prepared there, and shown on the main thread.
 * What a frame says once (a haptic, a menu, changes, a server to open) is handed on as it comes.
 */
class LinksCanvas(private val text: CanvasText) {
    var frame by mutableStateOf<LinksFrame?>(null)
        private set
    var scene by mutableStateOf<CanvasScene?>(null)
        private set
    /** The menu to show, until it is closed. */
    var menu by mutableStateOf<LinksFrame.Menu?>(null)
    /** The group whose name and icon are asked for, until the sheet closes. */
    var editingGroup by mutableStateOf<LinksFrame.EditGroup?>(null)
    /** The toast shown, until its time is up or the canvas takes it away. */
    var toast by mutableStateOf<LinksFrame.Toast?>(null)
        private set
    private var shownFull by mutableStateOf(false)
    /** The canvas is shown over the whole screen, and only there; its preview fits every card and link again once it closes. */
    var fullScreen: Boolean
        get() = shownFull
        set(full) {
            val closing = shownFull && !full
            shownFull = full
            if (closing && opened) op("shown", emptyMap())
        }

    var onHaptic: (String) -> Unit = {}
    var onChanges: (LinksFrame.Changes) -> Unit = {}
    var onOpenServer: (String) -> Unit = {}

    private val main = Handler(Looper.getMainLooper())
    /** The id the core gave the canvas, known only on the engine's thread. */
    private var id: Long? = null
    @Volatile
    private var closed = false
    private val ticking = AtomicBoolean(false)
    private var lastToast: Long? = null
    /** The keys pressed on the canvas that haven't been released. */
    private val held = mutableSetOf<String>()

    /** The view's size and the edges its own controls cover, in points, which `open` takes too. */
    private var shape: Map<String, Any?> = mapOf("width" to 360f, "height" to 360f)
    private var opened = false

    /** Gives the canvas what it shows: the servers, the links, the map, the activity, the appearance. The first time opens it. */
    fun show(fields: Map<String, Any?>) {
        if (opened) return update(fields)
        opened = true
        run { _ ->
            val answer = ask(clock() + shape + fields + ("op" to "open")) ?: return@run null
            id = answer.optionalLong("id")
            answer
        }
    }

    /** The view is `width` by `height` points, its own controls over `top` and `bottom` of it. */
    fun resize(width: Float, height: Float, top: Float = 0f, bottom: Float = 0f) {
        val new = mapOf("width" to width, "height" to height, "insets" to mapOf("top" to top, "right" to 0f, "bottom" to bottom, "left" to 0f))
        if (new == shape || width <= 0f || height <= 0f) return
        shape = new
        if (opened) update(new)
    }

    private fun update(fields: Map<String, Any?>) = op("update", fields)

    /** The mouse button a press is of: the wheel pressed pans the canvas from anywhere. */
    enum class Button(val json: String) { Primary("primary"), Secondary("secondary"), Middle("middle") }

    fun pointer(phase: String, x: Float, y: Float, touch: Boolean, time: Double, button: Button = Button.Primary, modifiers: Modifiers = Modifiers()) =
        op("pointer", mapOf("phase" to phase, "x" to x, "y" to y, "touch" to touch, "button" to button.json, "modifiers" to modifiers.json, "time" to time))

    fun pinch(x: Float, y: Float, scale: Float, dx: Float, dy: Float) =
        op("pinch", mapOf("x" to x, "y" to y, "scale" to scale, "dx" to dx, "dy" to dy))

    /** A scroll about (x, y), which pans the canvas, or zooms it with Ctrl or ⌘ or when [zoom] says. */
    fun scroll(x: Float, y: Float, dx: Float, dy: Float, modifiers: Modifiers, zoom: Boolean = false) =
        op("scroll", mapOf("x" to x, "y" to y, "dx" to dx, "dy" to dy, "modifiers" to modifiers.json, "zoom" to zoom))

    fun command(command: JSON) = op("command", mapOf("command" to command))

    /** Sends a key the canvas takes, as `takes` decides, and says whether it was one, without waiting for the canvas. */
    fun key(key: String, modifiers: Modifiers, down: Boolean): Boolean {
        // A key's release goes where its press went, whatever the canvas shows by then.
        if (!down) {
            if (!held.remove(key)) return false
            if (key == "space") op("key", mapOf("key" to key, "modifiers" to modifiers.json, "down" to false))
            return true
        }
        if (!takes(key, modifiers, frame)) return false
        held += key
        op("key", mapOf("key" to key, "modifiers" to modifiers.json, "down" to true))
        return true
    }

    /** Steps the animations to now, unless the last tick hasn't been answered yet. */
    fun tick() {
        if (!ticking.compareAndSet(false, true)) return
        engine.execute {
            try {
                val id = id ?: return@execute
                val json = ask(clock() + mapOf("op" to "tick", "id" to id)) ?: return@execute
                val frame = LinksFrame.of(json) ?: return@execute
                val prepared = CanvasScene(frame.scene, text)
                main.post { present(frame, prepared) }
            } finally {
                ticking.set(false)
            }
        }
    }

    fun close() {
        closed = true
        engine.execute {
            val id = id ?: return@execute
            Native.serverMap(jsonOf(mapOf("op" to "close", "id" to id)).toString())
            this.id = null
        }
    }

    /** Takes the toast away once its time is up, and tells the canvas. */
    fun toastEnded(id: Long) {
        if (toast?.id != id) return
        toast = null
        command(json("name" to "dismiss_toast"))
    }

    private fun op(name: String, fields: Map<String, Any?>) = run { id ->
        ask(clock() + fields + mapOf("op" to name, "id" to id))
    }

    /** Runs `ask` on the engine's thread once the canvas is open, and shows the frame it answers. */
    private fun run(ask: (Long?) -> JSON?) {
        engine.execute {
            if (closed && id == null) return@execute
            val json = ask(id) ?: return@execute
            val frame = LinksFrame.of(json) ?: return@execute
            val prepared = CanvasScene(frame.scene, text)
            main.post { present(frame, prepared) }
        }
    }

    private fun ask(fields: Map<String, Any?>): JSON? {
        if (fields["op"] != "open" && fields["id"] == null) return null
        val text = Native.serverMap(jsonOf(fields).toString())
        val answer = parseJSON(text)
        val error = answer?.optionalString("error")
        if (answer == null || error != null) {
            Log.w("MotileLinks", "The links canvas's answer to ${fields["op"]} can't be used: ${error ?: text.take(1000)}")
            return null
        }
        return answer
    }

    private fun present(frame: LinksFrame, prepared: CanvasScene) {
        if (closed) return
        this.frame = frame
        scene = prepared
        frame.haptic?.let(onHaptic)
        frame.changes?.let(onChanges)
        frame.menu?.let { menu = it }
        frame.openServer?.let(onOpenServer)
        frame.editGroup?.let { editingGroup = it }
        val shown = frame.toast
        when {
            shown == null -> toast = null
            shown.id != lastToast -> {
                lastToast = shown.id
                toast = shown
            }
        }
    }

    /** The keys held with an op, `cmd` the system's command key: Ctrl or Meta on Android. */
    data class Modifiers(val shift: Boolean = false, val alt: Boolean = false, val ctrl: Boolean = false, val cmd: Boolean = false) {
        val json: Map<String, Any?> get() = mapOf("shift" to shift, "alt" to alt, "ctrl" to ctrl, "cmd" to cmd)
    }

    companion object {
        /** Every canvas's engine thread: its ops run in order, never on the main thread. */
        private val engine = Executors.newSingleThreadExecutor { Thread(it, "motile-links").apply { isDaemon = true } }

        /**
         * Whether the canvas uses the key, as crates/core's server map does: undo and redo, select all,
         * removing, focus and keyboard links, fitting and zooming, and space to pan. Escape only while
         * there is a tool or a selection to put away, so that otherwise it closes what the canvas is in.
         */
        fun takes(key: String, modifiers: Modifiers, frame: LinksFrame?): Boolean = when (key) {
            "z", "a", "0", "=", "+", "-" -> modifiers.cmd
            "f" -> !modifiers.cmd
            "delete", "backspace", "tab", "left", "right", "up", "down", "return", "enter", "space" -> true
            "escape" -> frame != null && (frame.tool != "pointer" || frame.selectedCards.isNotEmpty() || frame.selectedLink != null)
            else -> false
        }

        /** The clock every op carries: the same as the touches' timestamps. */
        fun now(): Double = SystemClock.uptimeMillis() / 1000.0

        private fun clock(): Map<String, Any?> = mapOf("time" to now())
    }
}
