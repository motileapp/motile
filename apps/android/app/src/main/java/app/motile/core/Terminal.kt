package app.motile.core

import android.view.KeyEvent
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import app.motile.panel.PanelTab
import app.motile.panel.PanelTarget
import app.motile.platform.Platform
import java.util.UUID

/** Text of one style from the column `col`, as the server sends a terminal's rows. A character two columns wide is a run of its own. */
data class TerminalRun(val col: Int, val text: String, val fg: Int?, val bg: Int?, val style: Int, val wide: Boolean) {
    /** How many columns it takes. */
    val width: Int get() = if (wide) 2 else text.codePointCount(0, text.length)

    companion object {
        const val BOLD = 1
        const val ITALIC = 2
        const val UNDERLINE = 4
        const val INVERSE = 8
        const val DIM = 16
        const val STRIKETHROUGH = 32
        /** Colours from this up are `0xRRGGBB` plus it; below, one of the palette's 256. */
        const val RGB = 1 shl 24

        fun of(json: JSON) = TerminalRun(
            col = json.int("col"), text = json.string("text"), fg = json.optionalInt("fg"), bg = json.optionalInt("bg"),
            style = json.int("style"), wide = json.bool("wide"),
        )
    }
}

/** A row of a terminal, without the blanks at its end. `wrapped` when it goes on in the next row. */
data class TerminalLine(val runs: List<TerminalRun> = emptyList(), val wrapped: Boolean = false) {
    /** Its text from column `from` up to `to`, with blanks where no run is. */
    fun text(from: Int = 0, to: Int = Int.MAX_VALUE): String {
        val text = StringBuilder()
        var col = 0
        for (run in runs) {
            if (run.col >= to) break
            while (col < run.col) {
                if (col >= from) text.append(' ')
                col += 1
            }
            if (run.wide || run.text.length == 1) {
                if (col >= from) text.append(run.text)
                col += run.width
                continue
            }
            var index = 0
            while (index < run.text.length && col < to) {
                val next = run.text.offsetByCodePoints(index, 1)
                if (col >= from) text.append(run.text, index, next)
                index = next
                col += 1
            }
        }
        return text.toString()
    }

    companion object {
        val empty = TerminalLine()

        fun of(json: JSON) = TerminalLine(json.objects("runs").map(TerminalRun::of), json.bool("wrapped"))
    }
}

data class TerminalCursor(val row: Int, val col: Int, val shape: Shape) {
    enum class Shape { Block, Beam, Underline, Hidden }

    companion object {
        fun of(json: JSON) = TerminalCursor(
            json.int("row"), json.int("col"),
            when (json.string("shape")) {
                "beam" -> Shape.Beam
                "underline" -> Shape.Underline
                "hidden" -> Shape.Hidden
                else -> Shape.Block
            },
        )
    }
}

/** What the program in the terminal does with the screen: a scroll goes to a full screen program or one that takes the pointer, not through the history. */
data class TerminalModes(val alternateScreen: Boolean = false, val mouse: Boolean = false) {
    val takesScrolls: Boolean get() = alternateScreen || mouse
}

/** What changed of a terminal since the last change, as the core's `terminal` event has it. The first has everything. */
data class TerminalChange(
    val size: Pair<Int, Int>? = null,
    val history: List<TerminalLine>? = null,
    val scrolled: List<TerminalLine> = emptyList(),
    val rows: List<Pair<Int, TerminalLine>> = emptyList(),
    val cursor: TerminalCursor? = null,
    val title: String? = null,
    val modes: TerminalModes? = null,
) {
    companion object {
        fun of(json: JSON): TerminalChange {
            val size = json.optionalInts("size")?.takeIf { it.size == 2 }
            return TerminalChange(
                size = size?.let { it[0] to it[1] },
                history = if (json["history"] != null) json.objects("history").map(TerminalLine::of) else null,
                scrolled = json.objects("scrolled").map(TerminalLine::of),
                rows = json.objects("rows").map { it.int("row") to TerminalLine.of(it.obj("line") ?: EmptyJSON) },
                cursor = json.obj("cursor")?.let(TerminalCursor::of),
                title = json.optionalString("title"),
                modes = json.obj("modes")?.let { TerminalModes(it.bool("alternate_screen"), it.bool("mouse")) },
            )
        }
    }
}

/** How a terminal stands, as the core's `terminal` event says, with what changed of it. */
data class TerminalEvent(val terminalID: String, val status: TerminalStatus, val message: String?, val change: TerminalChange?) {
    companion object {
        fun of(json: JSON) = TerminalEvent(
            terminalID = json.string("terminal_id"),
            status = TerminalStatus.of(json.string("status")),
            message = json.optionalString("message"),
            change = json.obj("change")?.let(TerminalChange::of),
        )
    }
}

enum class TerminalStatus(val raw: String) {
    Connecting("connecting"), Showing("showing"), Ended("ended"), Failed("failed");

    companion object {
        fun of(raw: String) = entries.firstOrNull { it.raw == raw } ?: Failed
    }
}

/** A terminal as the client keeps it: its history and its screen, which the server's changes are applied to. Used on the main thread. */
class TerminalScreen {
    var cols = 0
        private set
    var rows = 0
        private set
    val history = ArrayDeque<TerminalLine>()
    var screen: MutableList<TerminalLine> = mutableListOf()
        private set
    var cursor: TerminalCursor? = null
        private set
    var modes = TerminalModes()
        private set
    var title by mutableStateOf("")
        private set
    var status by mutableStateOf(TerminalStatus.Connecting)
    var message by mutableStateOf<String?>(null)
    /** Anything of it has arrived. */
    var shown by mutableStateOf(false)
        private set
    /** Goes up with every change, for the view to draw it again. */
    var version by mutableIntStateOf(0)
        private set
    /** Goes up whenever something is typed into it, which brings its view back to the bottom. */
    var typed by mutableIntStateOf(0)
    /** How many lines ever went into the history here, for a view scrolled up to stay where it is. */
    var scrolledIn = 0L
        private set

    /** The history's lines and then the screen's. */
    val lineCount: Int get() = history.size + screen.size

    fun line(index: Int): TerminalLine = if (index < history.size) history[index] else screen.getOrNull(index - history.size) ?: TerminalLine.empty

    fun apply(change: TerminalChange) {
        change.size?.let { (cols, rows) ->
            this.cols = cols
            this.rows = rows
            screen = MutableList(rows) { TerminalLine.empty }
        }
        change.history?.let {
            history.clear()
            history.addAll(it.takeLast(HISTORY_LINES))
        }
        history.addAll(change.scrolled)
        scrolledIn += change.scrolled.size
        while (history.size > HISTORY_LINES) history.removeFirst()
        for ((row, line) in change.rows) if (row in screen.indices) screen[row] = line
        change.cursor?.let { cursor = it }
        change.modes?.let { modes = it }
        change.title?.let { title = it }
        shown = true
        version += 1
    }

    companion object {
        const val HISTORY_LINES = 5000
    }
}

/** A terminal that runs a program, which closing it would end too. */
data class TerminalClosing(val terminalID: String, val serverID: String, val threadID: String, val program: String)

/**
 * The threads' terminals the panel shows: what the core says of each, which are watched and at what
 * size, which has the keys, and what goes to their servers. Used on the main thread.
 */
class TerminalModel {
    var store: AppStore? = null

    private val screens = mutableStateMapOf<String, TerminalScreen>()
    /** The terminals this client started and their thread doesn't list yet: only these are started when watched. */
    val created = mutableSetOf<String>()
    /** The terminals that were listed by a thread, so that one no longer listed was closed or ended. */
    val seen = mutableSetOf<String>()
    /** The terminals this client closed, whose threads may list them a moment longer. */
    val closed = mutableSetOf<String>()
    /** The terminal that takes the keys of a keyboard with keys, while its view has the focus. */
    var keys by mutableStateOf<String?>(null)
    /** The terminal whose closing waits for the user, as a program runs in it. */
    var closing by mutableStateOf<TerminalClosing?>(null)
    /** The size of the text, which a pinch changes, in sp. */
    var fontSize by mutableFloatStateOf(DEFAULT_FONT)

    private class Watch(val serverID: String, val threadID: String, val cols: Int, val rows: Int)

    private val watched = mutableMapOf<String, Watch>()

    fun screen(id: String): TerminalScreen = screens.getOrPut(id) { TerminalScreen() }

    /** What the terminal's tab is called: what the shell or its program calls it, or else "Terminal". */
    fun title(id: String): String = screens[id]?.title?.takeIf { it.isNotBlank() } ?: "Terminal"

    /** Starts a terminal in the thread the panel shows, or in the folder of the draft it shows, in a tab of its own. */
    fun start() {
        val id = UUID.randomUUID().toString().lowercase()
        created += id
        store?.rightPanel?.open(PanelTab.Terminal(id))
    }

    /** The threads list these terminals now. */
    fun listed(threads: Collection<ThreadInfo>) {
        for (thread in threads) {
            seen += thread.terminals
            created -= thread.terminals.toSet()
        }
    }

    /** A view shows the terminal, `cols` by `rows`. Asking again with another size only tells the server the new one. */
    fun watch(id: String, target: PanelTarget, cols: Int, rows: Int) {
        if (cols <= 0 || rows <= 0) return
        val last = watched[id]
        if (last != null && last.cols == cols && last.rows == rows) return
        watched[id] = Watch(target.serverID, target.terminalOwner, cols, rows)
        val fields = buildMap {
            put("server_id", target.serverID)
            put("thread_id", target.terminalOwner)
            put("terminal_id", id)
            put("on", true)
            put("cols", cols)
            put("rows", rows)
            put("create", id in created)
            if (target.threadID == null) put("project_id", target.projectID)
        }
        store?.core?.send("watch_terminal", fields)
    }

    fun watching(id: String): Boolean = id in watched

    fun unwatch(id: String) {
        val last = watched.remove(id) ?: return
        if (keys == id) keys = null
        store?.core?.send("watch_terminal", mapOf("server_id" to last.serverID, "thread_id" to last.threadID, "terminal_id" to id, "on" to false))
    }

    fun received(event: TerminalEvent) {
        val id = event.terminalID
        if (id !in watched) return
        val screen = screen(id)
        event.change?.let(screen::apply)
        screen.status = event.status
        screen.message = event.message
        // A shell that ended takes its tab with it; one that couldn't be shown says why where it was.
        if (event.status == TerminalStatus.Ended && event.message == null) forget(id)
    }

    /** Lets go of a terminal that is gone, and of its tabs. */
    private fun forget(id: String) {
        closed += id
        unwatch(id)
        screens.remove(id)
        created -= id
        store?.rightPanel?.dropTerminal(id)
    }

    /** What the user does to the terminal: a `TerminalInput`. */
    fun input(id: String, input: Map<String, Any?>) {
        if (id !in watched) return
        if (input["type"] != "scroll") screens[id]?.let { it.typed += 1 }
        store?.core?.send("terminal_input", mapOf("terminal_id" to id, "input" to input))
    }

    fun text(id: String, text: String) {
        if (text.isNotEmpty()) input(id, mapOf("type" to "text", "text" to text))
    }

    fun key(id: String, code: String, control: Boolean = false, alt: Boolean = false, shift: Boolean = false) {
        val modifiers = buildMap {
            if (control) put("control", true)
            if (alt) put("alt", true)
            if (shift) put("shift", true)
        }
        input(id, mapOf("type" to "key", "code" to code, "modifiers" to modifiers))
    }

    fun paste(id: String, text: String) {
        if (text.isNotEmpty()) input(id, mapOf("type" to "paste", "text" to text))
    }

    fun scroll(id: String, row: Int, col: Int, lines: Int) {
        if (lines != 0) input(id, mapOf("type" to "scroll", "row" to row, "col" to col, "lines" to lines))
    }

    /** Ends the terminal. One that runs a program is only ended once the user says so, unless `force`. */
    fun close(id: String, target: PanelTarget?, force: Boolean = false) {
        if (force) closed += id
        val store = store
        if (target == null || store == null) return forget(id)
        val threadID = target.terminalOwner
        val fields = mapOf("server_id" to target.serverID, "thread_id" to threadID, "terminal_id" to id, "force" to force)
        store.core.send("close_terminal", fields) { result ->
            val busy = result.getOrNull()?.optionalString("busy")
            when {
                result.isFailure -> store.alert(result)
                busy != null -> closing = TerminalClosing(id, target.serverID, threadID, busy)
                else -> forget(id)
            }
        }
    }

    /** Ends the terminals a draft opened, which its thread would have had. */
    fun closeAll(key: String, serverID: String) {
        val store = store ?: return
        for (id in store.rightPanel.terminals(key)) {
            store.core.send("close_terminal", mapOf("server_id" to serverID, "thread_id" to key, "terminal_id" to id, "force" to true))
        }
    }

    /** Closes the terminal that runs a program, as the user said. */
    fun closeAnyway(closing: TerminalClosing) {
        this.closing = null
        val store = store ?: return
        val fields = mapOf("server_id" to closing.serverID, "thread_id" to closing.threadID, "terminal_id" to closing.terminalID, "force" to true)
        store.core.send("close_terminal", fields) { result ->
            if (result.isFailure) store.alert(result) else forget(closing.terminalID)
        }
    }

    /** A key of a keyboard with keys, sent to the terminal that has the keys. False when none has them, or for a shortcut with the meta key, which the client keeps. */
    fun typed(event: KeyEvent): Boolean {
        val id = keys ?: return false
        if (event.isMetaPressed) return false
        val code = ScreenKeys.code(event.scanCode, event.keyCode) ?: return false
        if (event.action != KeyEvent.ACTION_DOWN) return true
        if (code in MODIFIER_KEYS) return true
        if (event.isCtrlPressed && event.isShiftPressed && code == "KeyV") {
            Platform.pasted()?.let { paste(id, it) }
            return true
        }
        val character = event.getUnicodeChar(event.metaState and (KeyEvent.META_CTRL_MASK or KeyEvent.META_ALT_MASK).inv())
        val printable = character >= 0x20 && character != 0x7f
        if (printable && !event.isCtrlPressed && !event.isAltPressed) {
            text(id, String(Character.toChars(character)))
            return true
        }
        key(id, code, event.isCtrlPressed, event.isAltPressed, event.isShiftPressed)
        return true
    }

    companion object {
        const val DEFAULT_FONT = 11f
        val FONT_RANGE = 8f..20f
        private val MODIFIER_KEYS = setOf(
            "ShiftLeft", "ShiftRight", "ControlLeft", "ControlRight", "AltLeft", "AltRight", "MetaLeft", "MetaRight", "CapsLock",
        )

        /** The key a character is on a US keyboard, and whether it takes shift, for a control or alt held on the key bar. */
        fun keyOf(character: Char): Pair<String, Boolean>? {
            if (character in 'a'..'z') return "Key${character.uppercaseChar()}" to false
            if (character in 'A'..'Z') return "Key$character" to true
            if (character in '0'..'9') return "Digit$character" to false
            if (character == ' ') return "Space" to false
            val plain = "-=[]\\;',./`"
            val shifted = "_+{}|:\"<>?~"
            val codes = listOf("Minus", "Equal", "BracketLeft", "BracketRight", "Backslash", "Semicolon", "Quote", "Comma", "Period", "Slash", "Backquote")
            plain.indexOf(character).takeIf { it >= 0 }?.let { return codes[it] to false }
            shifted.indexOf(character).takeIf { it >= 0 }?.let { return codes[it] to true }
            val digits = ")!@#$%^&*("
            digits.indexOf(character).takeIf { it >= 0 }?.let { return "Digit$it" to true }
            return null
        }
    }
}
