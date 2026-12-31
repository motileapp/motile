package app.motile.core

import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import app.motile.platform.Symbol
import app.motile.theme.Palette
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive

/** The shapes a bot's face can have, in the New Bot sheet's order. */
enum class BotShape(val raw: String) {
    Circle("circle"), Square("square"), Triangle("triangle"), Hexagon("hexagon"), Home("home"), Pill("pill"), Spool("spool"), Blob("blob"), Ghost("ghost"), Scroll("scroll"), Cloud("cloud"), Drop("drop");

    val title: String get() = raw.replaceFirstChar { it.uppercase() }

    companion object {
        fun of(raw: String?): BotShape? = entries.firstOrNull { it.raw == raw }
    }
}

/** The colours a bot's face can have, in the New Bot sheet's order. */
enum class BotColor(val raw: String) {
    Red("red"), Orange("orange"), Amber("amber"), Green("green"), Teal("teal"), Blue("blue"), Purple("purple"), Pink("pink"), Brown("brown"), Gray("gray");

    val title: String get() = raw.replaceFirstChar { it.uppercase() }
    val token: String get() = "bot-$raw"

    fun color(palette: Palette): Color = palette.named(token) ?: palette.foreground

    companion object {
        fun of(raw: String?): BotColor? = entries.firstOrNull { it.raw == raw }

        /** The colour of a token as the core names it, "bot-blue". */
        fun ofToken(token: String): BotColor = of(token.removePrefix("bot-")) ?: Blue
    }
}

/** A face as the core draws it, on a square `size` units wide, y down: an outline and two eyes, each stroked `stroke` wide with round caps and joins. */
class FaceDrawing(val size: Float = 24f, val stroke: Float = 2f, private val body: List<Segment> = emptyList(), val eyes: List<Eye> = emptyList()) {
    sealed interface Segment {
        data class Move(val to: Offset) : Segment
        data class Line(val to: Offset) : Segment
        data class Quad(val control: Offset, val to: Offset) : Segment
        data class Cubic(val control1: Offset, val control2: Offset, val to: Offset) : Segment
        data object Close : Segment
    }

    data class Eye(val x: Float, val top: Float, val bottom: Float)

    /** The outline in a square `side` pixels wide. */
    fun outline(side: Float): Path {
        val scale = side / size
        fun at(point: Offset) = Offset(point.x * scale, point.y * scale)
        return Path().apply {
            for (segment in body) {
                when (segment) {
                    is Segment.Move -> at(segment.to).let { moveTo(it.x, it.y) }
                    is Segment.Line -> at(segment.to).let { lineTo(it.x, it.y) }
                    is Segment.Quad -> {
                        val (control, to) = at(segment.control) to at(segment.to)
                        quadraticTo(control.x, control.y, to.x, to.y)
                    }
                    is Segment.Cubic -> {
                        val (one, two, to) = Triple(at(segment.control1), at(segment.control2), at(segment.to))
                        cubicTo(one.x, one.y, two.x, two.y, to.x, to.y)
                    }
                    Segment.Close -> close()
                }
            }
        }
    }

    /** Where the eyes' middle is, down from the top, as a share of the face's height. */
    val eyesMiddle: Float
        get() = if (eyes.isEmpty() || size <= 0f) 0.5f else eyes.map { (it.top + it.bottom) / 2 }.average().toFloat() / size

    override fun equals(other: Any?): Boolean = other is FaceDrawing && other.size == size && other.stroke == stroke && other.body == body && other.eyes == eyes
    override fun hashCode(): Int = body.hashCode() * 31 + eyes.hashCode()

    companion object {
        fun of(json: JSON?): FaceDrawing {
            json ?: return FaceDrawing()
            fun point(segment: JSON, x: String = "x", y: String = "y") = Offset(segment.double(x).toFloat(), segment.double(y).toFloat())
            val body = json.objects("body").mapNotNull { segment ->
                when (segment.string("type")) {
                    "move" -> Segment.Move(point(segment))
                    "line" -> Segment.Line(point(segment))
                    "quad" -> Segment.Quad(point(segment, "x1", "y1"), point(segment))
                    "cubic" -> Segment.Cubic(point(segment, "x1", "y1"), point(segment, "x2", "y2"), point(segment))
                    "close" -> Segment.Close
                    else -> null
                }
            }
            val eyes = json.objects("eyes").map { Eye(it.double("x").toFloat(), it.double("top").toFloat(), it.double("bottom").toFloat()) }
            return FaceDrawing(json.optionalDouble("size")?.toFloat() ?: 24f, json.optionalDouble("stroke")?.toFloat() ?: 2f, body, eyes)
        }
    }
}

/** How a bot is, as its eyes show it: glancing from side to side while it works, looking up while it waits for the user, blinking now and then while it rests, and more often while it is eager, as a bot about to be made. */
enum class FaceMood { Still, Idle, Eager, Working, NeedsYou }

/** What a bot does by itself: on a schedule, or when what a check returns changes. Its texts are the core's. */
data class RoutineInfo(
    val id: String,
    val name: String,
    val prompt: String,
    /** "daily", "weekly", "every", "watch", or "unknown" for a newer server's. */
    val kind: String,
    val enabled: Boolean,
    val builtIn: Boolean,
    val running: Boolean,
    val paused: Boolean,
    /** "Every day at 2:00", "When git log changes · Every 15 minutes". */
    val triggerText: String,
    /** "Last: Monday · 1m 40s", "Checked 2m ago", "Check failed 2m ago", "Never run", "Off". */
    val statusText: String,
    /** "Next: Tomorrow at 9:00"; none while it is off or runs. */
    val nextText: String?,
    val nextAt: Double? = null,
    /** When it runs as its form shows it, its times on the device's clock. */
    val schedule: Schedule = Schedule(),
) {
    /** "09:00"; "mon" … "sun"; a watch's command or address. */
    data class Schedule(val at: String = "", val days: List<String> = emptyList(), val minutes: Int = 0, val check: String = "")

    val symbol: Symbol
        get() = when (kind) {
            "watch" -> Symbol.Eye
            "every" -> Symbol.Repeat
            else -> Symbol.Clock
        }

    /** Its status and when it runs next, on one line. */
    val statusLine: String get() = listOfNotNull(statusText.takeIf { it.isNotEmpty() }, nextText).joinToString(" · ")

    companion object {
        fun of(json: JSON) = RoutineInfo(
            id = json.string("id"),
            name = json.string("name"),
            prompt = json.string("prompt"),
            kind = json.obj("trigger")?.string("kind") ?: "",
            enabled = json.bool("enabled"),
            builtIn = json.bool("built_in"),
            running = json.bool("running"),
            paused = json.bool("paused"),
            triggerText = json.string("trigger_text"),
            statusText = json.string("status_text"),
            nextText = json.optionalString("next_text"),
            nextAt = json.optionalDouble("next_run_at"),
            schedule = json.obj("shown_trigger")?.let { shown ->
                val check = shown.obj("check")
                Schedule(
                    at = shown.string("at"), days = shown.strings("days"),
                    minutes = if (shown.containsKey("minutes")) shown.int("minutes") else shown.int("every_minutes"),
                    check = check?.optionalString("command") ?: check?.string("url") ?: "",
                )
            } ?: Schedule(),
        )
    }
}

/** A page a bot keeps: a program of its own, shown apart from its chat. */
data class PageInfo(val id: String, val slug: String, val title: String, val description: String, val version: Int, val updatedText: String) {
    companion object {
        fun of(json: JSON) = PageInfo(
            json.string("id"), json.string("slug"), json.string("title"), json.string("description"), json.int("version"), json.string("updated_text"),
        )
    }
}

/** Where a bot or a group chat is listed in the sidebar. */
enum class ChatSection(val raw: String) {
    Active("active"), Working("working"), Asleep("asleep");

    val thread: ThreadSection
        get() = when (this) {
            Active -> ThreadSection.Active
            Working -> ThreadSection.Working
            Asleep -> ThreadSection.Sleeping
        }

    companion object {
        fun of(raw: String?): ChatSection = entries.firstOrNull { it.raw == raw } ?: Active
    }
}

/** A chat kept as a thread, which the transcript, the composer and the panel open as they open one. */
private fun chatThread(json: JSON, chatID: String, title: String, cwd: String, section: ChatSection): ThreadInfo {
    val waits = json.bool("needs_approval") || json.optionalString("asking") != null
    val chat = JsonObject(
        json + mapOf(
            "id" to JsonPrimitive(chatID), "title" to JsonPrimitive(title), "project_id" to JsonPrimitive(""), "cwd" to JsonPrimitive(cwd),
            "needs_approval" to JsonPrimitive(waits), "section" to JsonPrimitive(section.thread.raw),
        ),
    )
    return ThreadInfo(chat)
}

/** A bot as its server and the core describe it. */
data class BotInfo(
    val id: String,
    /** The thread its chat is kept in, which every request about the chat names. */
    val chatID: String,
    val serverID: String,
    val name: String,
    /** What it is for, in a line. Empty until it, or the user, says. */
    val description: String,
    val shape: BotShape,
    val color: BotColor,
    val drawing: FaceDrawing,
    val timeZone: String,
    /** Its home folder on its server. */
    val home: String,
    val createdAt: Double,
    val asleepAt: Double?,
    val muted: Boolean,
    val position: Double,
    val workingPosition: Double,
    val running: Boolean,
    val section: ChatSection,
    /** It waits for the user: an approval, a question or a dialog. */
    val needsYou: Boolean,
    val unread: Boolean,
    /** Its card's second line: its latest message, or what it is for before it has said anything. */
    val preview: String,
    val lastAt: Double?,
    val deleting: Boolean,
    val outOfReach: Boolean,
    val routines: List<RoutineInfo>,
    /** Its pages, the latest changed first. */
    val pages: List<PageInfo>,
    /** The routine that runs now, by its name. */
    val working: String?,
    /** Its computer use has a display of its own, as on a Linux server. */
    val ownScreen: Boolean,
    /** "Atlas is using the screen", while a bot holds its server's one screen. */
    val screenText: String?,
    val chat: ThreadInfo,
    /** Its `AGENTS.md` as this device last read it, which its settings open with at once. */
    val instructions: String? = null,
    /** When one of its memory's files last changed, for its Memory tab to read them again. */
    val memoryChangedAt: Double = 0.0,
) {
    val isAsleep: Boolean get() = asleepAt != null

    /** Where the sidebar lists it, among the threads of its part. */
    val listedAt: Double
        get() = when (section) {
            ChatSection.Active -> position
            ChatSection.Working -> workingPosition
            ChatSection.Asleep -> asleepAt ?: 0.0
        }

    val mood: FaceMood
        get() = when {
            isAsleep -> FaceMood.Still
            needsYou -> FaceMood.NeedsYou
            chat.busy -> FaceMood.Working
            else -> FaceMood.Idle
        }

    /** The bot put to rest at `at`, or woken with null, as its server will say it is: here at once, before its server answers. */
    fun resting(at: Double?, keepPlace: Boolean = false): BotInfo {
        val section = when {
            at != null -> ChatSection.Asleep
            chat.busy && !needsYou && !outOfReach -> ChatSection.Working
            else -> ChatSection.Active
        }
        val position = if (at == null && !keepPlace) maxOf(position, Time.now()) else position
        return copy(asleepAt = at, section = section, position = position, chat = chat.copy(section = section.thread, position = position))
    }

    /** The bot among the active threads, as a working one is while working threads have no shelf. */
    val unshelved: BotInfo
        get() = if (section != ChatSection.Working) this else copy(section = ChatSection.Active, chat = chat.copy(section = ThreadSection.Active))

    /** The line under its name in its header: what it is for, and its server. */
    fun subtitle(server: String?): String = listOf(description, server ?: "").filter { it.isNotEmpty() }.joinToString(" · ")

    companion object {
        /** The project its server knows its home folder by, as the protocol's `bot_project_id`. */
        fun projectID(botID: String): String = "bot:$botID"

        fun of(json: JSON): BotInfo {
            val id = json.string("id")
            val chatID = json.string("chat_id")
            val name = json.string("name")
            val face = json.obj("face") ?: EmptyJSON
            val createdAt = json.double("created_at")
            val section = ChatSection.of(json.optionalString("section"))
            val home = json.string("home")
            return BotInfo(
                id = id, chatID = chatID, serverID = json.string("server_id"), name = name, description = json.string("description"),
                shape = BotShape.of(face.optionalString("shape")) ?: BotShape.Circle, color = BotColor.of(face.optionalString("color")) ?: BotColor.Blue,
                drawing = FaceDrawing.of(json.obj("drawing")), timeZone = json.string("time_zone"), home = home, createdAt = createdAt,
                asleepAt = json.optionalDouble("asleep_at"), muted = json.bool("muted"),
                position = json.double("position").takeIf { it > 0 } ?: createdAt,
                workingPosition = json.double("working_position").takeIf { it > 0 } ?: createdAt,
                running = json.bool("running"), section = section, needsYou = json.bool("needs_you"), unread = json.bool("unread"),
                preview = json.string("preview"), lastAt = json.optionalDouble("last_at"), deleting = json.bool("deleting"),
                outOfReach = json.bool("out_of_reach"), routines = json.objects("routines").map(RoutineInfo::of),
                pages = json.objects("pages").map(PageInfo::of), working = json.optionalString("working"), ownScreen = json.bool("own_screen"),
                screenText = json.optionalString("screen_text"), chat = chatThread(json, chatID, name, home, section),
                instructions = json.optionalString("instructions"), memoryChangedAt = json.double("memory_changed_at"),
            )
        }
    }
}

/** A member of a group chat as its avatar, its @mentions and its bubbles show it. */
data class GroupFace(val botID: String, val name: String, val drawing: FaceDrawing, val color: BotColor) {
    companion object {
        fun of(json: JSON) = GroupFace(json.string("bot_id"), json.string("name"), FaceDrawing.of(json.obj("drawing")), BotColor.ofToken(json.string("color")))
    }
}

/** The user and two or more bots of one server in one chat, as its server and the core describe it. */
data class GroupInfo(
    val id: String,
    val chatID: String,
    val serverID: String,
    /** The user's title, or the members' names. */
    val title: String,
    /** The user named it; otherwise the title follows the members' names. */
    val titled: Boolean,
    /** Its bots, in the order they answer. */
    val members: List<String>,
    /** The members that are still bots of the server, in order: the first is drawn on top. */
    val faces: List<GroupFace>,
    val createdAt: Double,
    val asleepAt: Double?,
    val muted: Boolean,
    val position: Double,
    val workingPosition: Double,
    /** Fewer than two bots are left: it can only be read. */
    val closed: Boolean,
    val section: ChatSection,
    val needsYou: Boolean,
    val unread: Boolean,
    /** "Scout: All green.", or empty before any member has said anything. */
    val preview: String,
    val lastAt: Double?,
    /** The member whose turn runs. */
    val speakingName: String?,
    /** The line under its title in its header: who answers now, or who is in it. */
    val subtitle: String,
    val outOfReach: Boolean,
    val chat: ThreadInfo,
) {
    val isAsleep: Boolean get() = asleepAt != null

    val listedAt: Double
        get() = when (section) {
            ChatSection.Active -> position
            ChatSection.Working -> workingPosition
            ChatSection.Asleep -> asleepAt ?: 0.0
        }

    /** The group chat put to rest at `at`, or woken with null, here at once as a bot is. */
    fun resting(at: Double?, keepPlace: Boolean = false): GroupInfo {
        val section = when {
            at != null -> ChatSection.Asleep
            chat.running && !needsYou && !outOfReach -> ChatSection.Working
            else -> ChatSection.Active
        }
        val position = if (at == null && !keepPlace) maxOf(position, Time.now()) else position
        return copy(asleepAt = at, section = section, position = position, chat = chat.copy(section = section.thread, position = position))
    }

    val unshelved: GroupInfo
        get() = if (section != ChatSection.Working) this else copy(section = ChatSection.Active, chat = chat.copy(section = ThreadSection.Active))

    /** Its card's second line: who answers now, or who said what last. */
    val line: String get() = speakingName?.let { "$it is answering" } ?: preview.ifEmpty { "Group chat" }

    companion object {
        fun of(json: JSON): GroupInfo {
            val chatID = json.string("chat_id")
            val title = json.string("title")
            val createdAt = json.double("created_at")
            val section = ChatSection.of(json.optionalString("section"))
            return GroupInfo(
                id = json.string("id"), chatID = chatID, serverID = json.string("server_id"), title = title, titled = json.bool("titled"),
                members = json.strings("members"), faces = json.objects("faces").map(GroupFace::of), createdAt = createdAt,
                asleepAt = json.optionalDouble("asleep_at"), muted = json.bool("muted"),
                position = json.double("position").takeIf { it > 0 } ?: createdAt,
                workingPosition = json.double("working_position").takeIf { it > 0 } ?: createdAt,
                closed = json.bool("closed"), section = section, needsYou = json.bool("needs_you"), unread = json.bool("unread"),
                preview = json.string("preview"), lastAt = json.optionalDouble("last_at"), speakingName = json.optionalString("speaking_name"),
                subtitle = json.string("subtitle"), outOfReach = json.bool("out_of_reach"), chat = chatThread(json, chatID, title, "", section),
            )
        }
    }
}

/** The bot the New Bot sheet makes. */
data class NewBot(
    val name: String = "",
    val shape: BotShape = BotShape.entries.random(),
    val color: BotColor = BotColor.entries.random(),
    /** The server it is made on, where there is a choice. */
    val serverID: String? = null,
    /** The model it runs, under which account and at which effort, once picked in the sheet. Until then the composer's last choices on its server. */
    val model: String? = null,
    val agentAccount: String? = null,
    val effort: String? = null,
    /** How much it may do without asking. */
    val access: Access = Access.Auto,
    /** Its server is making it. */
    val creating: Boolean = false,
) {
    val trimmedName: String get() = name.trim()
}

/** The model a bot runs, its account and its effort, null where the model has none. */
data class BotRuns(val model: ModelInfo?, val account: AgentAccount?, val effort: String?)

/** The effort a bot runs `model` at: `effort` where the model offers it, else the model's default, else its first. */
fun botEffort(effort: String, model: ModelInfo?): String {
    if (model == null || effort in model.effortChoices) return effort
    return model.defaultEffort ?: model.effortChoices.firstOrNull() ?: ""
}

/** The group chat the New Group Chat sheet makes. */
data class NewGroup(
    val serverID: String? = null,
    /** Left empty, it is the members' names. */
    val title: String = "",
    val members: List<String> = emptyList(),
    val creating: Boolean = false,
)
