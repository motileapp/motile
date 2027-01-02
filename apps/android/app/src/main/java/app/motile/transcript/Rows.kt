package app.motile.transcript

import android.text.format.Formatter
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.unit.sp
import androidx.compose.ui.text.buildAnnotatedString
import app.motile.core.Agent
import app.motile.core.AgentState
import app.motile.core.AttachedFile
import app.motile.core.AttachmentMarks
import app.motile.core.ChipKind
import app.motile.core.FoundMarks
import app.motile.core.FoundSpan
import app.motile.composer.SkillChip
import app.motile.core.JSON
import app.motile.core.MovedThread
import app.motile.core.SkillSpan
import app.motile.core.Time
import app.motile.core.ViewedMedia
import app.motile.core.bool
import app.motile.core.double
import app.motile.core.int
import app.motile.core.intLists
import app.motile.core.ints
import app.motile.core.long
import app.motile.core.obj
import app.motile.core.objects
import app.motile.core.optionalDouble
import app.motile.core.optionalInt
import app.motile.core.optionalInts
import app.motile.core.optionalString
import app.motile.core.string
import app.motile.platform.Platform
import app.motile.platform.Symbol
import app.motile.theme.Palette
import app.motile.theme.Theme
import app.motile.transcript.openui.UiContent
import app.motile.ui.proxied
import java.util.concurrent.Executors
import android.os.Handler
import android.os.Looper
import app.motile.core.GroupFace
import app.motile.core.HandoffEnd

/**
 * One row of the transcript, decoded from the core's JSON on the event thread. Its text is typeset
 * there too, in the palette in effect, so that showing a row costs the main thread nothing but
 * laying it out; a row typesets itself again only when the appearance changes.
 */
class RowModel(
    val id: String,
    val itemID: String,
    /** The row belongs to the group above it, which is open. */
    val nested: Boolean,
    val kind: Kind,
    /** The space it keeps from the row above it. */
    val above: Float = 0f,
    /** In a chat, the part of a reply's bubble it is. */
    val bubble: ChatBubble? = null,
    /** In a chat it is right under the time or a line across the chat, whose own room stands in for the gap above it. */
    val underLine: Boolean = false,
    /** In a chat it is the work of the open fold under an answer, and starts where the fold's words do. */
    val inFold: Boolean = false,
    /** In a chat it ends a turn's work and keeps the speaker's gap under its words itself. */
    val gapBelow: Boolean = false,
    /** In a chat it is a line across, which stands further apart from the rows around it. */
    val apart: Boolean = false,
    /** In a chat it is a fold right under its answer's bubble, which stands closer to it. */
    val underBubble: Boolean = false,
    /** In a group chat it is on the line of a member's name: the member's own row, or its turn's fold, which stands beside the name. What the fold shows has it too. */
    val atName: Boolean = false,
) {
    /** A message the user wrote, rather than an agent or a bot, sent or queued. */
    val isUsersOwn: Boolean
        get() {
            if (kind is Kind.Queued) return true
            val user = kind as? Kind.User ?: return false
            return user.avatar == MessageAvatar.None && user.sender.threadID.isEmpty() && user.senderBot == null
        }

    /** Whether it shows the picture of the image or the video [media], as itself or as a message's tile. */
    fun showsPicture(media: String): Boolean = when (kind) {
        is Kind.Media -> kind.content.id == media
        is Kind.User -> kind.attachments.any { it.pictured && it.media == media }
        else -> false
    }

    /** The fold of a chat's running turn, its working line. */
    val isLiveFold: Boolean get() = (kind as? Kind.Fold)?.content?.live != null

    /** In a chat, whether what comes under it keeps no gap of its own: the time, a line across, or the end of a turn's work. */
    val keepsRoomBelow: Boolean
        get() = gapBelow || kind is Kind.TimeLine || kind is Kind.Compaction || kind is Kind.Routine || kind is Kind.ServerNote

    sealed interface Kind {
        /** `collapsible` when it is long enough to be shown cut, with a button that shows the rest. */
        class User(
            val text: MessageText, val attachments: List<AttachedFile>, val at: Double, val collapsible: Boolean,
            val avatar: MessageAvatar = MessageAvatar.None, val sender: MessageSender = MessageSender(),
            /** The bot that asked it of the thread's bot, whose face is its avatar and opens its card. */
            val senderBot: GroupFace? = null,
            /** In a chat the reply under it starts with work, which keeps no room above it, so the message keeps a speaker's gap under it. */
            val workBelow: Boolean = false,
            /** In a chat it is right under another message of its sender's, and keeps a run's gap above it. */
            val afterOwn: Boolean = false,
        ) : Kind
        class Prose(val content: ProseContent) : Kind
        class Code(val content: CodeContent) : Kind
        /** A program the core runs, drawn from the tree it resolves. */
        class Ui(val content: UiContent) : Kind
        class Tool(val content: ToolContent) : Kind
        class Thinking(val content: ProseContent) : Kind
        class Media(val content: MediaContent) : Kind
        class File(val content: SentFile) : Kind
        class Group(val content: GroupContent) : Kind
        class Fold(val content: FoldContent) : Kind
        /** The line under what an open fold, server's note or quiet routine shows, over what follows. */
        object FoldEnd : Kind
        /** `signIn` is the account whose sign-in stopped working, which the row signs in again. */
        class Error(val message: String, val signIn: String?) : Kind
        class Changes(val content: ChangesContent) : Kind
        class TurnEnd(val content: TurnEndContent) : Kind
        class Handoff(val content: HandoffContent) : Kind
        /** Where the agent summarized its conversation, and how far that shrank its context. */
        class Compaction(val label: String) : Kind
        /** The thread was forked from another one, or a fork of it was [merged] back: a line that opens the other one by its [url]. */
        class Fork(val label: String, val url: String, val merged: Boolean) : Kind
        /** A run of one of a bot's routines, first in its run's turn. A quiet one folds the rest under it. */
        class Routine(val run: RoutineRun) : Kind
        /** A page the bot saved, as a card that opens it. */
        class Page(val card: PageCard) : Kind
        /** A member of a group chat answers from here; [working] while it works and nothing of its turn shows yet, [quiet] once it had nothing to add. */
        class Member(val member: GroupFace, val working: Boolean = false, val quiet: Boolean = false) : Kind
        /** When a chat's messages go on after a while or on another day. */
        class TimeLine(val label: String) : Kind
        /** A message the server sent the agent by itself, which opens onto what the agent read. */
        class ServerNote(val note: app.motile.transcript.ServerNote) : Kind
        /** The button at the top of an open note of the server's screen, which shows the screen. */
        object ShowScreen : Kind
        /** An agent the thread's agent started, or what it was told of one. */
        class Agent(val content: AgentContent) : Kind
        /** Agents started one after the other, as one row that opens into a card of them. */
        class Agents(val content: AgentsContent) : Kind
        class Queued(val content: QueuedContent) : Kind
        /** The thread moved to another server, at its end, or came from one, where it arrived: a line that opens it there. */
        class Moved(val moved: MovedThread) : Kind
        /** Turns this client doesn't have yet, between the rows above and below it. */
        object Gap : Kind
        /** A row this client doesn't know how to show, which takes no room. */
        object Unknown : Kind
    }

    val isUser: Boolean get() = kind is Kind.User
    /** The row is a message's bubble, or a part of one. */
    val isBubble: Boolean get() = isUser || bubble != null

    /** What a message says, as it was written. */
    val messageText: String?
        get() = when (val kind = kind) {
            is Kind.User -> kind.text.text
            is Kind.Queued -> kind.content.text.text
            else -> null
        }

    val isQueued: Boolean get() = kind is Kind.Queued

    /** The row is a message the server has: one in the transcript, or one that waits for the agent. */
    val isSentMessage: Boolean get() = isUser || isQueued

    /** What kind of view draws it, for the list to reuse views between rows of one kind. */
    val contentType: String get() = kind::class.simpleName ?: ""

    /** The row has code that came without highlighting. */
    val needsHighlight: Boolean
        get() = when (kind) {
            is Kind.Code -> kind.content.spans == null
            is Kind.Prose -> kind.content.uncoloured
            is Kind.Thinking -> kind.content.uncoloured
            else -> false
        }

    /** The plain text of the row, for copying a whole reply. */
    val plainText: String?
        get() = when (kind) {
            is Kind.Prose -> kind.content.plain
            is Kind.Code -> "```${kind.content.language}\n${kind.content.code}\n```"
            is Kind.Ui -> "```${kind.content.code.language}\n${kind.content.code.code}\n```"
            else -> null
        }

    /** The image or the video the row shows, for the viewer. */
    val mediaShown: ViewedMedia?
        get() {
            val media = (kind as? Kind.Media)?.content ?: return null
            return ViewedMedia(media.name, media.video, ViewedMedia.Source.Media(media.id), drawnSize = media.svgSize, pixels = media.pixels)
        }

    fun applySpans(spans: IntArray) {
        (kind as? Kind.Code)?.content?.applySpans(spans)
    }

    companion object {
        const val pendingID = "pending"

        /** Between a row's id and a part's in what is open. */
        const val PART = "/part/"

        fun parse(json: JSON): RowModel? {
            val underLine = json.bool("under_line")
            val bubble = json.obj("bubble")?.let { ChatBubble.of(it, underLine) }
            val kind = when (json.string("kind")) {
                "user" -> Kind.User(
                    MessageText(json, muted = false, botID = bubble?.member?.botID), attached(json), json.double("at"),
                    json.bool("collapsible"), MessageAvatar.of(json.optionalString("avatar")),
                    MessageSender(json.obj("sender")), json.obj("sender_bot")?.let(GroupFace::of), json.bool("work_below"),
                    json.bool("after_own"),
                )
                "prose" -> Kind.Prose(ProseContent(json, if (bubble != null) ProseLook.Bubble else ProseLook.Reply, botID = bubble?.member?.botID))
                "code" -> Kind.Code(CodeContent(json.string("language"), json.string("code"), json.optionalInts("spans")))
                "ui" -> Kind.Ui(UiContent(json))
                "tool" -> Kind.Tool(ToolContent(json))
                "thinking" -> Kind.Thinking(ProseContent(json, ProseLook.Thought))
                "media" -> Kind.Media(MediaContent(json))
                "file" -> Kind.File(SentFile(json))
                "group" -> Kind.Group(GroupContent(json))
                "fold" -> Kind.Fold(FoldContent(json))
                "fold_end" -> Kind.FoldEnd
                "error" -> Kind.Error(json.string("message"), json.optionalString("sign_in"))
                "changes" -> Kind.Changes(ChangesContent(json))
                "turn_end" -> Kind.TurnEnd(TurnEndContent(json))
                "handoff" -> Kind.Handoff(HandoffContent(json))
                "compaction" -> Kind.Compaction(json.string("label"))
                "fork" -> Kind.Fork(json.string("label"), json.string("url"), json.bool("merged"))
                "routine" -> Kind.Routine(RoutineRun.of(json))
                "page" -> Kind.Page(PageCard(json.string("slug"), json.string("title"), json.string("text"), json.optionalString("bot_id")))
                "member" -> Kind.Member(GroupFace.of(json), json.bool("working"), json.bool("quiet"))
                "time" -> Kind.TimeLine(json.string("label"))
                "server_note" -> Kind.ServerNote(ServerNote(json))
                "show_screen" -> Kind.ShowScreen
                "agent" -> Kind.Agent(AgentContent(json))
                "agents" -> Kind.Agents(AgentsContent(json))
                "queued" -> Kind.Queued(
                    QueuedContent(
                        MessageText(json, muted = true, botID = bubble?.member?.botID), attached(json), json.string("status"),
                        json.obj("switches_to")?.let(::HandoffEnd), json.optionalString("sends"), json.bool("after_own"),
                    ),
                )
                "moved" -> MovedThread.of(json)?.let(Kind::Moved) ?: Kind.Unknown
                "gap" -> Kind.Gap
                else -> Kind.Unknown
            }
            val fold = kind is Kind.Fold
            val underBubble = json.bool("under_bubble")
            val above = bubble?.above ?: if (underBubble && !fold) ChatBubble.runGap else Typesetter.spaceAbove(json)
            return RowModel(
                json.string("id"), json.string("item"), json.bool("nested"), kind, above, bubble, underLine, json.bool("in_fold"),
                json.bool("gap_below"), json.bool("apart"), underBubble && fold, json.optionalString("at_name") != null,
            )
        }

        private fun attached(json: JSON): List<AttachedFile> = json.objects("attachments").map(::AttachedFile)

        /** A message on its way to the server. One sent while the agent works will wait for it, so it shows as it will once the server has it. */
        fun pending(
            text: String, attachments: List<AttachedFile>, queued: Boolean, skills: List<SkillSpan> = emptyList(), collapsible: Boolean = false,
            at: Double = Time.now(), underLine: Boolean = false, afterOwn: Boolean = false, switchesTo: HandoffEnd? = null,
        ): RowModel {
            val marks = AttachmentMarks.spans(text, attachments.map { it.name })
            val message = MessageText(text, emptyList(), skills.filter { !it.kind.marksAttachment } + marks, muted = queued)
            val kind = if (queued) {
                Kind.Queued(QueuedContent.pending(message, attachments, switchesTo, afterOwn))
            } else {
                Kind.User(message, attachments, at, collapsible, afterOwn = afterOwn)
            }
            return RowModel(pendingID, pendingID, false, kind, underLine = underLine)
        }

        /** The time above a chat's message on its way, as the core puts it above the message once the server has it. */
        fun pendingTime(at: Double): RowModel = RowModel("$pendingID/time", pendingID, false, Kind.TimeLine("Today ${Time.clock(at)}"))
    }
}

/** What stands beside a message the user didn't write: the logo of the agent that sent it, or the server's. */
enum class MessageAvatar(val raw: String?, val agent: Agent?) {
    None(null, null), Claude("claude", Agent.Claude), Codex("codex", Agent.Codex), Antigravity("antigravity", Agent.Antigravity),
    OpenCode("opencode", Agent.OpenCode);

    companion object {
        fun of(raw: String?): MessageAvatar = entries.firstOrNull { it.raw == raw } ?: None
    }
}

/** Who sent a message the user didn't write, as the card its avatar opens says: the thread whose agent sent it, with the account and model it ran on then. */
class MessageSender(
    val threadID: String = "", val account: String = "", val model: String? = null,
    /** "" for the model's default; null where it wasn't recorded. */
    val effort: String? = null,
    val note: String = "",
    /** The other server the sending agent's thread is on, and its name, for an agent of another server. */
    val serverID: String = "",
    val server: String = "",
) {
    constructor(json: JSON?) : this(
        json?.string("thread_id") ?: "", json?.string("account") ?: "", json?.optionalString("model"), json?.optionalString("effort"),
        json?.string("note") ?: "", json?.string("server_id") ?: "", json?.string("server") ?: "",
    )
}

/** A line for a message the server sent the agent: "Server restarted". [tone] is work the server set going again ("success"), what may have held the agent up, a restart or a dialog ("warning"), or news. */
class ServerNote(val label: String, val icon: String, val tone: String, val open: Boolean) {
    constructor(json: JSON) : this(json.string("label"), json.string("icon"), json.string("tone"), json.bool("open"))

    val symbol: Symbol
        get() = when (icon) {
            "restart" -> Symbol.RefreshCw
            "limit" -> Symbol.Gauge
            "pull_request" -> Symbol.GitPullRequest
            "dialog" -> Symbol.AppWindow
            "continue" -> Symbol.Play
            else -> Symbol.Server
        }
}

/** Text typeset for one palette, and again for another when the appearance changes. */
class Typeset<T>(private val build: (Palette) -> T) {
    @Volatile
    private var made: Pair<Palette, T>? = null

    fun get(palette: Palette): T {
        made?.let { if (it.first === palette) return it.second }
        return build(palette).also { made = palette to it }
    }

    /** Typesets it now, in the palette in effect, off the main thread. */
    fun warm(): Typeset<T> = apply { get(Theme.palette) }
}

/** A link in a row's text, by its place in UTF-16 units. */
class TextLink(val start: Int, val length: Int, val url: String) {
    constructor(json: JSON) : this(json.int("start"), json.int("len"), json.string("url"))
}

/** Words of a row's text that lie in the highlight `id`. */
class HighlightSpan(val start: Int, val end: Int, val id: String) {
    companion object {
        fun of(json: JSON): List<HighlightSpan> = json.objects("highlights")
            .map { HighlightSpan(it.int("start"), it.int("start") + it.int("len"), it.string("id")) }
            .filter { it.start >= 0 && it.end > it.start }
    }
}

/** A message's text, its links and the skills it starts, which show as chips; in a group chat, `botID` is the member that wrote it. */
class MessageText(
    val text: String, val links: List<TextLink>, val skills: List<SkillSpan>, muted: Boolean, val botID: String? = null,
    val highlights: List<HighlightSpan> = emptyList(),
) {
    constructor(json: JSON, muted: Boolean, botID: String? = null) : this(
        json.string("text"), json.objects("links").map(::TextLink), json.objects("skills").map(::SkillSpan), muted, botID, HighlightSpan.of(json),
    )

    /** Opens the attached file at a place among the message's, as the row that shows it does. */
    var openAttachment: (Int) -> Unit = {}

    /** Finding's matches in the message, where they are in its text as it shows: past every chip before them, which is longer than its `$name`. */
    fun found(marks: FoundMarks?): List<FoundSpan> {
        marks ?: return emptyList()
        val moves = chips().map { chip -> chip.end to (SkillChip.shown(chip, text).length - chip.length) }
        fun moved(index: Int) = index + moves.filter { it.first <= index }.sumOf { it.second }
        return marks.ranges.mapIndexed { index, range -> FoundSpan(moved(range.first), moved(range.last + 1), index == marks.current) }
    }

    /** Where a place in the text as it shows is in its text, as `found` turned round. A place in a chip is the chip's start. */
    fun sentOffset(shown: Int): Int {
        var shift = 0
        for (chip in chips()) {
            val start = chip.start + shift
            if (shown < start) break
            if (shown < start + SkillChip.shown(chip, text).length) return chip.start
            shift += SkillChip.shown(chip, text).length - chip.length
        }
        return shown - shift
    }

    /** The skills that show as chips, in order, none inside another. */
    private fun chips(): List<SkillSpan> {
        var at = 0
        return skills.filter { it.start >= 0 && it.length > 0 && it.end <= text.length }.sortedBy { it.start }.filter { chip ->
            (chip.start >= at).also { if (it) at = chip.end }
        }
    }

    val styled = Typeset { palette ->
        Typesetter.message(this, if (muted) palette.mutedForeground else palette.foreground, palette)
    }.warm()
}

/** A reply's prose or a thought. In a group chat, `botID` is the member that wrote it. */
class ProseContent(json: JSON, look: ProseLook = ProseLook.Reply, botID: String? = null) {
    val source = ProseSource(json)
    /** Code inside it still waits for highlighting. */
    val uncoloured: Boolean = source.paras.any { it.kind == "pre" && it.spans == null }
    /** The text as it is copied: what a table stands for instead of its cells one under another. */
    val plain: String = source.plain()
    val blocks = Typeset { palette ->
        Typesetter.prose(source, palette, look, botID)
    }.warm()
}

/** A paragraph of a prose row, as the core sets it. */
class Para(private val json: JSON, val start: Int = json.int("start"), val length: Int = json.int("len")) {
    val kind = json.string("kind")
    val level = json.int("level")
    val depth = json.int("depth")
    val marker = json.bool("marker")
    /** For each quote it is in, how many lists that quote is in. */
    val quotes: List<Int> = if (kind == "quote") List(depth) { 0 } else json.ints("quotes").toList()
    val language = json.string("language")
    val spans = json.optionalInts("spans")
    val table = json.int("table")
    val row = json.int("row")
    val column = json.int("column")
    val header = json.bool("header")
    val align = json.int("align")
    val end: Int get() = start + length

    /** The paragraph from `start` to `end` instead. */
    fun moved(start: Int, end: Int) = Para(json, start, end - start)
}

/**
 * A prose row's text as it shows: each thread it links to as its chip in place of its link's text, which is longer, the room
 * between code and the letters it touches, and every place in it moved to match.
 */
class ProseSource(json: JSON) {
    /** Lines broken inside a paragraph are joined by line separators, which become line breaks here. */
    private val written: String = json.string("text").replace(' ', '\n')
    private val places: ShownPlaces
    val text: String
    /** The threads it links to, where their chips are in [text]. */
    val chips: List<SkillSpan>

    init {
        val found = json.objects("chips").map(::SkillSpan).filter { it.start >= 0 && it.length > 0 && it.end <= written.length }.sortedBy { it.start }
        val kept = mutableListOf<SkillSpan>()
        for (chip in found) if (chip.start >= (kept.lastOrNull()?.end ?: 0)) kept += chip
        val code = json.intLists("runs").filter { it.size == 3 && it[2] and 4 != 0 && it[0] >= 0 && it[1] > 0 }.map { it[0] to it[0] + it[1] }
        val rooms = CodeRooms.marks(written, code).filter { room -> kept.none { it.start < room.start && room.start < it.end } }
        val shownChips = kept.map { Shown(it.start, it.length, SkillChip.shown(it, written)) }
        places = ShownPlaces((rooms + shownChips).sortedBy { it.start })
        text = places.shown(written)
        chips = kept.zip(shownChips) { chip, shown ->
            chip.copy(start = places.start(chip.start), length = shown.text.length, written = chip.written ?: written.substring(chip.start, chip.end))
        }
    }

    private val writtenParas: List<Para> = json.objects("paras").map(::Para)
    val paras: List<Para> = if (places.isEmpty) writtenParas else writtenParas.map { it.moved(places.start(it.start), places.end(it.end)) }
    /** Code from its first letter to its last, and other text with the room beside it. */
    val runs: List<IntArray> = json.intLists("runs").map { run ->
        if (run.size != 3 || places.isEmpty) return@map run
        val code = run[2] and 4 != 0
        val start = if (code) places.start(run[0]) else places.end(run[0])
        val end = (run[0] + run[1]).let { if (code) places.end(it) else places.start(it) }
        intArrayOf(start, end - start, run[2])
    }
    val links: List<TextLink> = json.objects("links").map(::TextLink).map { link ->
        if (places.isEmpty) return@map link
        val start = places.start(link.start)
        TextLink(start, places.end(link.start + link.length) - start, link.url)
    }

    val highlights: List<HighlightSpan> = HighlightSpan.of(json).map { HighlightSpan(places.start(it.start), places.end(it.end), it.id) }

    /** The threads' and files' chips where they are in the core's text, which copying gives as they are written. */
    private val writtenChips: List<SkillSpan> = json.objects("chips").map(::SkillSpan)
        .filter { it.written != null && it.start >= 0 && it.length > 0 && it.end <= written.length }
        .sortedBy { it.start }

    /** Where a place in [text] is in the core's text. A place in a chip is the chip's start. */
    fun written(at: Int): Int = places.written(at)

    /** Finding's matches in the core's text, where they are in [text]. */
    fun shown(marks: FoundMarks?): FoundMarks? {
        if (marks == null || places.isEmpty) return marks
        return marks.copy(ranges = marks.ranges.map { places.start(it.first) until places.end(it.last + 1) })
    }

    /** The text as it is copied: each chip as its link's text, and what a table stands for instead of its cells one under another. */
    fun plain(): String {
        val out = StringBuilder()
        var index = 0
        while (index < writtenParas.size) {
            val para = writtenParas[index]
            if (para.kind != "cell") {
                out.append(writtenSlice(para.start, para.end))
                index += 1
                continue
            }
            val cells = writtenParas.drop(index).takeWhile { it.kind == "cell" && it.table == para.table }
            val rows = cells.groupBy { it.row }.toSortedMap().values
            out.append(rows.joinToString("\n") { row -> row.sortedBy { it.column }.joinToString("\t") { writtenSlice(it.start, it.end).trimEnd('\n') } })
            if (writtenSlice(cells.last().start, cells.last().end).endsWith("\n")) out.append('\n')
            index += cells.size
        }
        return out.toString()
    }

    /** The text from `start` to `end`, without the room beside code. */
    fun slice(start: Int, end: Int): String =
        places.withoutRooms(text, start.coerceIn(0, text.length), end.coerceIn(0, text.length))

    /** The core's text from `start` to `end`, each chip in it as it is written. */
    private fun writtenSlice(start: Int, end: Int): String {
        val from = start.coerceIn(0, written.length)
        val to = end.coerceIn(from, written.length)
        val out = StringBuilder()
        var at = from
        for (chip in writtenChips) {
            if (chip.start < at || chip.end > to) continue
            out.append(written, at, chip.start).append(chip.written)
            at = chip.end
        }
        return out.append(written, at, to).toString()
    }
}

/** A code row: its highlighting arrives after it, and is typeset off the main thread. */
class CodeContent(val language: String, val code: String, spans: IntArray?) {
    val lineCount: Int = if (code.isEmpty()) 1 else code.count { it == '\n' } + 1
    /** The highlighting, as `[start, length, palette index]`; null until it has arrived. */
    var spans by mutableStateOf(spans)
        private set
    var text by mutableStateOf(typeset(spans).warm())
        private set

    private fun typeset(spans: IntArray?) = Typeset { palette -> Typesetter.code(code, spans ?: IntArray(0), palette) }

    /** The length of the longest line in columns, counting what is wider than a letter as two. */
    val columns: Int = run {
        var widest = 0
        var current = 0
        for (unit in code) {
            when {
                unit == '\n' -> {
                    widest = maxOf(widest, current)
                    current = 0
                }
                unit == '\t' -> current += 4
                unit.code < 0x2e80 -> current += 1
                else -> current += 2
            }
        }
        maxOf(widest, current)
    }

    fun applySpans(new: IntArray) {
        Typesetting.run({ typeset(new).warm() }) { coloured ->
            spans = new
            text = coloured
        }
    }
}

/** Typesets off the main thread and hands what it made to the main thread. */
object Typesetting {
    private val worker = Executors.newSingleThreadExecutor { Thread(it, "motile-typeset").apply { isDaemon = true } }
    private val main = Handler(Looper.getMainLooper())

    fun <T> run(work: () -> T, done: (T) -> Unit) {
        worker.execute {
            val made = work()
            main.post { done(made) }
        }
    }
}

class ToolContent(json: JSON) {
    enum class Status { Running, Succeeded, Failed }

    val name = json.string("name")
    val icon = json.string("icon")
    val verb = json.string("verb")
    val target = json.string("target")
    val status = when (json.string("status")) {
        "running" -> Status.Running
        "failed" -> Status.Failed
        else -> Status.Succeeded
    }
    /** What opening the row shows, but for the questions and the images. */
    val parts = json.objects("parts").map(::ToolPart).onEach { it.text.warm() }
    /** When it started, while it runs. */
    val startedAt = json.optionalDouble("started_at")
    /** The questions it asked the user, each with its answer: null until there is one, or when it was skipped. */
    val asked = json.objects("asked").map { Asked(it.string("question"), it.optionalString("answer")) }
    /** The images its result showed the agent. */
    val images = json.objects("images").map(::MediaContent)
    /** The parts are only their start; opening the row fetches the rest. */
    val cut = json.bool("cut")

    class Asked(val question: String, val answer: String?)

    val symbol: Symbol get() = symbol(icon)
    val hasDetail: Boolean get() = parts.isNotEmpty() || asked.isNotEmpty() || images.isNotEmpty()

    companion object {
        fun symbol(icon: String): Symbol = when (icon) {
            "terminal" -> Symbol.SquareTerminal
            "file" -> Symbol.FileText
            "edit" -> Symbol.Pencil
            "search" -> Symbol.Search
            "web" -> Symbol.Globe
            "agent" -> Symbol.Bot
            "watch" -> Symbol.Eye
            "screen" -> Symbol.Monitor
            "question" -> Symbol.MessageCircleQuestionMark
            "todo" -> Symbol.ListChecks
            else -> Symbol.Wrench
        }
    }
}

/** Tool calls that followed one another, as one row that opens into them. */
class GroupContent(json: JSON) {
    val title = json.string("title")
    val target = json.string("target")
    val icon = json.string("icon")
    val running = json.bool("running")
    val failed = json.bool("failed")
    val open = json.bool("open")
    /** When the latest of them that still runs started. */
    val startedAt = json.optionalDouble("started_at")
}

/** Stands for what a finished turn did before its last message, and opens into it. */
class FoldContent(json: JSON) {
    val label = run {
        val (stopped, durationMs) = json.bool("stopped") to json.optionalInt("duration_ms")
        // A turn cut off before its end was known may have failed, so its fold doesn't say that it is done.
        if (!stopped && durationMs == null) "Worked" else TurnEndContent.label(stopped, durationMs)
    }
    val open = json.bool("open")
    /** The turn still runs: the row is the chat's working line. */
    val live = json.obj("live")?.let(::LiveTurn)
}

/** What the working line of a chat's running turn says, in the core's words. */
class LiveTurn(json: JSON) {
    private val words = json.string("words")
    private val since = json.optionalDouble("since")
    /** It waits for the user, so nothing on it moves. */
    val waits = json.bool("waits")
    /** The call it is at, "Running report.py", or empty. */
    private val call = json.string("now")

    /** "Working for 12s · Running report.py". */
    fun label(now: Double): String {
        if (waits) return words
        val time = since?.let { "$words for ${Time.elapsed(it, now)}" } ?: "$words…"
        return if (call.isEmpty()) time else "$time · $call"
    }
}

/** What a finished turn changed in the thread's folder: its files under their folders. The row's item is the one that ends the turn. */
class ChangesContent(json: JSON) {
    class Entry(json: JSON) {
        /** What opens and closes a folder. */
        val id = json.string("id")
        val name = json.string("name")
        val path = json.string("path")
        val depth = json.int("depth")
        val folder = json.bool("folder")
        val open = json.bool("open")
        val added = json.int("added")
        val removed = json.int("removed")
        /** How a file changed: "added", "modified", "deleted" or "renamed". */
        val change = json.string("change")
    }

    val files = json.int("files")
    val added = json.int("added")
    val removed = json.int("removed")
    val at = json.double("at")
    val entries = json.objects("entries").map(::Entry)

    val title: String get() = if (files == 1) "1 changed file" else "$files changed files"
}

/** A message that waits to be given to the agent. The row's item is the message. */
class QueuedContent(
    val text: MessageText,
    val attachments: List<AttachedFile>,
    /** How it waits: queued or held, or until the turn ends as it switches the model. */
    val status: String,
    /** The model it switches the thread to. */
    val switchesTo: HandoffEnd?,
    /** What the button that gives it to the agent now says, unless it has to wait for the turn. */
    val sends: String?,
    /** In a chat it is right under another message of the user's, and keeps a run's gap above it. */
    val afterOwn: Boolean = false,
) {
    companion object {
        /** One on its way to the server, which waits there behind the turn that runs. */
        fun pending(text: MessageText, attachments: List<AttachedFile>, switchesTo: HandoffEnd?, afterOwn: Boolean): QueuedContent {
            if (switchesTo == null) return QueuedContent(text, attachments, "Queued", null, "Steer", afterOwn)
            return QueuedContent(text, attachments, "Switches when this turn ends", switchesTo, null, afterOwn)
        }
    }
}

class TurnEndContent(json: JSON) {
    val durationMs = json.optionalInt("duration_ms")
    val costUSD = json.optionalDouble("cost_usd")
    val isError = json.bool("is_error")
    val stopped = json.bool("stopped")
    /** The turn's fold says how long it took, so the end of the turn doesn't. */
    val folded = json.bool("folded")
    val at = json.double("at")

    /** When the turn ended and, unless its fold says so, how long it took. */
    val stamp: String
        get() {
            if (folded || (!stopped && durationMs == null)) return Time.stamp(at)
            return "${Time.stamp(at)} · ${label(stopped, durationMs)}"
        }

    companion object {
        fun label(stopped: Boolean, durationMs: Int?): String {
            val duration = durationMs?.let { Time.duration(it) }
            return when {
                stopped && duration != null -> "You stopped after $duration"
                stopped -> "You stopped this response"
                duration != null -> "Worked for $duration"
                else -> "Done"
            }
        }
    }
}

/** An agent as its row shows it: its avatar, its title and word, what it does or said and what it runs on, and how long it worked. */
data class AgentContent(
    val title: String,
    val role: String?,
    val state: AgentState,
    val label: String,
    /** The label is shown beside the title, as what the user is to look at. */
    val flagged: Boolean,
    val detail: String,
    val agent: Agent?,
    /** "Opus 5.5 · work". */
    val runsOn: String,
    /** It runs through the account's gateway, which the gateway's symbol after the model says. */
    val gateway: Boolean,
    /** It is pinned to the gateway's account it names, which a pin after the gateway's symbol says. */
    val pinned: Boolean,
    val startedAt: Double,
    val durationMs: Int?,
    /** When the thread's agent was told, for what it was told. */
    val at: Double?,
    /** The thread it works in, which the row opens. Without one the row shows what it did. */
    val thread: String?,
    /** It has a thread or something it did to open. */
    val opens: Boolean,
    /** Where the row is in the card of an open group. */
    val card: Card?,
    /** The name of the other server its thread is on. */
    val server: String? = null,
    /** The other server its thread is on. */
    val serverID: String? = null,
    /** The bot that answered what it was asked, whose face it shows and whose chat it opens. */
    val bot: GroupFace? = null,
) {
    enum class Card { First, Middle, Last }

    constructor(json: JSON) : this(
        title = json.string("title"),
        role = json.optionalString("role"),
        state = AgentState.of(json.string("state")),
        label = json.string("label"),
        flagged = json.bool("flagged"),
        detail = json.string("detail"),
        agent = Agent.of(json.optionalString("agent")),
        runsOn = json.string("runs_on"),
        gateway = json.bool("gateway"),
        pinned = json.bool("pinned"),
        startedAt = json.double("started_at"),
        durationMs = json.optionalInt("duration_ms"),
        at = json.optionalDouble("at"),
        thread = json.optionalString("thread"),
        opens = json.bool("opens"),
        card = Card.entries.firstOrNull { it.name.lowercase() == json.optionalString("card") },
        server = json.optionalString("server"),
        serverID = json.optionalString("server_id"),
        bot = json.obj("bot")?.let(GroupFace::of),
    )

    /** What the second line says after what it runs on: what it does or said. */
    val said: String get() = if (detail.isEmpty() && runsOn.isEmpty()) label else detail

    /** The second line: what it runs on, with the gateway's symbol after the model where it runs through the gateway, and the other server it is on, then what it does or said. */
    val line: AnnotatedString
        get() = buildAnnotatedString {
            append(AnnotatedString(runsOn).proxied(gateway, pinned))
            val parts = listOfNotNull(server?.let { "On $it" }, said.takeIf { it.isNotEmpty() }).joinToString(" · ")
            if (parts.isNotEmpty()) append(if (runsOn.isEmpty() && !gateway) parts else " · $parts")
        }
}

/** Agents started one after the other: their avatars, how many, and how they are doing. */
data class AgentsContent(
    val title: String,
    val summary: List<Pair<String, AgentState>>,
    val avatars: List<Pair<Agent?, AgentState>>,
    val more: Int,
    val startedAt: Double?,
    val durationMs: Int?,
    val open: Boolean,
) {
    constructor(json: JSON) : this(
        title = json.string("title"),
        summary = json.objects("summary").map { it.string("text") to AgentState.of(it.string("state")) },
        avatars = json.objects("avatars").map { Agent.of(it.optionalString("agent")) to AgentState.of(it.string("state")) },
        more = json.int("more"),
        startedAt = json.optionalDouble("started_at"),
        durationMs = json.optionalInt("duration_ms"),
        open = json.bool("open"),
    )
}

/** The thread went on with another agent or account: the model before and the one after. */
class HandoffContent(json: JSON) {
    val from = HandoffEnd(json.obj("from"))
    val to = HandoffEnd(json.obj("to"))
}

/** An image or a video a reply shows. The core says how large it is, so the row has its place before the file is on this device. */
class MediaContent(json: JSON) {
    val id = json.string("media")
    val video = json.bool("video")
    /** Unknown for a video. */
    val pixels: Pair<Float, Float>? = run {
        val width = json.double("width").toFloat()
        val height = json.double("height").toFloat()
        if (width > 0 && height > 0) width to height else null
    }
    val bytes = json.long("size")
    val alt = json.string("alt")
    val name = json.string("name")
    /** The image that stands for a video until it plays. */
    val poster = json.optionalString("poster")

    /** An SVG's size in its row, which it opens at in the viewer. */
    val svgSize: Pair<Float, Float>? get() = pixels.takeIf { id.lowercase().endsWith(".svg") }

    /** The image the box shows: the image itself, or a video's poster. */
    val picture: String? get() = if (video) poster else id

    /**
     * The box it is shown in, in a column `width` wide, in dp: the picture's size, and at least
     * `SMALLEST_BOX`, so that a small picture lies on a tile that can be made out and pressed.
     */
    fun box(width: Float): Pair<Float, Float> {
        val (pictureWidth, pictureHeight) = drawn(width) ?: run {
            val boxWidth = minOf(width, 640f)
            return boxWidth to Math.round(boxWidth * 9 / 16).toFloat()
        }
        return minOf(width, maxOf(pictureWidth, SMALLEST_BOX)) to maxOf(pictureHeight, SMALLEST_BOX)
    }

    /** How large the picture is drawn in a column `width` wide, in dp: its own size, or smaller to fit. */
    fun drawn(width: Float): Pair<Float, Float>? {
        val pixels = pixels ?: return null
        val scale = minOf(1f, width / pixels.first, MAX_HEIGHT / pixels.second)
        return maxOf(1f, Math.round(pixels.first * scale).toFloat()) to maxOf(1f, Math.round(pixels.second * scale).toFloat())
    }

    companion object {
        const val MAX_HEIGHT = 480f
        const val SMALLEST_BOX = 96f
    }
}

/**
 * The part of a chat's reply bubble a row is, as the core's `bubble` says: a reply's text, code, programs, pictures and files are
 * one bubble, each row a part of it, joined to the part above and below it. In a group chat the `member`'s name tops the first
 * bubble of its run and its face stands beside the last.
 */
class ChatBubble(
    val member: GroupFace?,
    val first: Boolean,
    val last: Boolean,
    val underLine: Boolean,
    val afterWork: Boolean,
    val joinsAbove: Boolean,
    val joinsBelow: Boolean,
    /** It holds more than one row, or something other than text, so it takes the whole column instead of hugging its text. */
    val wide: Boolean,
    /** When the message was sent, which the last part of its bubble shows at its bottom end. */
    val at: Double?,
) {
    val showsName: Boolean get() = first && member != null
    /** The time it was sent, on the bubble's last part. */
    val stamp: String? get() = at?.takeIf { !joinsBelow }?.let(Time::clock)
    val showsFace: Boolean get() = last && member != null

    /** The room above it: none within a bubble or under a line, which keeps its own room, a little within a run of one speaker's or under its work, and more where another speaks. */
    val above: Float get() = when {
        joinsAbove || underLine -> 0f
        first && !afterWork -> speakerGap
        else -> runGap
    }

    companion object {
        fun of(json: JSON, underLine: Boolean) = ChatBubble(
            json.obj("member")?.let(GroupFace::of), json.bool("first"), json.bool("last"), underLine, json.bool("after_work"),
            json.bool("joins_above"), json.bool("joins_below"), json.bool("wide"), json.optionalDouble("at"),
        )

        /** The room above a chat's bubble: a little within a run of one speaker's, more where another speaks. */
        val runGap = app.motile.platform.scaled(6f)
        val speakerGap = app.motile.platform.scaled(18f)
        /** How much closer a chat's fold stands to its answer's bubble right above it. A closed fold keeps it under its words instead. */
        const val foldCloser = 4f
    }
}

/** A routine's run as its line in the chat shows it. */
class RoutineRun(
    val name: String,
    val at: Double,
    /** "done", "nothing_new", "failed" or "skipped"; none while it runs. */
    val outcome: String?,
    /** "1m 40s", "No change", "Failed", "Skipped", or empty while it runs. */
    val detail: String,
    val folds: Boolean,
    val open: Boolean,
) {
    /** "Check the deploys · 9:00 · 1m 40s": its name, when it started, and how it went. */
    val label: String get() = listOf(name, Time.stamp(at), if (outcome == null) "Running" else detail).filter { it.isNotEmpty() }.joinToString(" · ")

    companion object {
        fun of(json: JSON) = RoutineRun(
            json.string("name"), json.double("at"), json.optionalString("outcome"), json.string("detail"), json.bool("folds"), json.bool("open"),
        )
    }
}

/** A page a bot saved, which its card opens: of the chat's bot, or in a group chat of the member `botID`. */
class PageCard(val slug: String, val title: String, val text: String, val botID: String?)

/** A file a reply sends, other than an image or a video, for the user to download. */
class SentFile(val id: String, val bytes: Long, val alt: String, val name: String) {
    constructor(json: JSON) : this(json.string("media"), json.long("size"), json.string("alt"), json.string("name"))

    val size: String get() = byteCount(bytes)

    private val extension: String get() = if ('.' in name) name.substringAfterLast('.') else ""

    /** What kind of file it is and how large, as "PDF · 2.4 MB". */
    val detail: String
        get() {
            val kind = extension.uppercase()
            if (bytes <= 0) return kind
            return if (kind.isEmpty()) size else "$kind · $size"
        }

    val symbol: Symbol
        get() = when (extension.lowercase()) {
            "pdf", "md", "markdown", "txt", "rst", "csv", "tsv", "doc", "docx", "rtf", "pages", "odt", "log" -> Symbol.FileText
            else -> Symbol.File
        }
}

/** A size in bytes as files are given, "2.4 MB". */
fun byteCount(bytes: Long): String = Formatter.formatShortFileSize(Platform.context, bytes)

/** The parts of a typeset text that the text system can't draw, by tag. */
object TextMarks {
    const val code = "motile.code"
    const val skill = "motile.skill"
    const val thread = "motile.thread"
    const val file = "motile.file"
    const val quote = "motile.quote"
    const val reply = "motile.reply"
    const val model = "motile.model"
    const val server = "motile.server"
    const val member = "motile.member"
    const val attachedImage = "motile.attachedImage"
    const val attachedVideo = "motile.attachedVideo"
    const val attachedFile = "motile.attachedFile"
    val all = listOf(code, skill, thread, file, quote, reply, model, server, member, attachedImage, attachedVideo, attachedFile)
    /** The marks of mentions, which open their cards. */
    val mentions = listOf(model, server, member)
    /** Highlighted words, with the highlight's id. */
    const val highlight = "motile.highlight"
    /** A chip's text as it is written, which copying gives instead of the chip. */
    const val written = "motile.written"

    /** What copying the selected pieces gives: each chip as it is written, and the pieces joined by `separator`. */
    fun copied(pieces: List<AnnotatedString>, separator: String): String = pieces.filter { it.isNotEmpty() }.joinToString(separator) { piece ->
        val out = StringBuilder()
        var at = 0
        for (chip in piece.getStringAnnotations(written, 0, piece.length).sortedBy { it.start }) {
            if (chip.start < at) continue
            out.append(piece, at, chip.start)
            if (SkillChip.isSeen(piece.text.substring(chip.start, chip.end))) out.append(chip.item)
            at = chip.end
        }
        out.append(piece, at, piece.length).toString()
    }

    /** The mark a chip of the kind is drawn by. */
    fun of(kind: ChipKind): String = when (kind) {
        ChipKind.Thread -> thread
        ChipKind.File -> file
        ChipKind.Quote -> quote
        ChipKind.Reply -> reply
        ChipKind.Model -> model
        ChipKind.Server -> server
        ChipKind.Member -> member
        ChipKind.AttachedImage -> attachedImage
        ChipKind.AttachedVideo -> attachedVideo
        ChipKind.AttachedFile -> attachedFile
        else -> skill
    }

    /** How far inline code's box reaches past its glyphs, and the room the text beside it keeps. */
    val codeRoom = 4.sp

    /** Keeps the text beside each `code` of `text` [codeRoom] away from it, by the space there or the mark of [CodeRooms]. */
    fun makeRoomAroundCode(builder: AnnotatedString.Builder, text: CharSequence, code: List<IntRange>) {
        val room = SpanStyle(letterSpacing = codeRoom)
        for (mark in code.flatMap { listOfNotNull(CodeRooms.before(it.first, text), CodeRooms.after(it.last + 1, text)) }.distinct()) {
            builder.addStyle(room, mark.last, mark.last + 1)
            builder.addStringAnnotation(written, "", mark.first, mark.last + 1)
        }
        for ((at, rooms) in code.flatMap { listOf(it.first - 1, it.last + 1) }.groupingBy { it }.eachCount()) {
            val beside = text.getOrNull(at) ?: continue
            if (beside.isWhitespace() && beside != '\n') builder.addStyle(SpanStyle(letterSpacing = codeRoom * rooms), at, at + 1)
        }
    }
}
