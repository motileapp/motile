package app.motile.core

import app.motile.panel.PanelTarget

// The command panel's ranking, and its pages that search a thread's files, as the core answers them
// (crates/core/src/palette, crates/core/src/project_search.rs).

/** What the command panel shows for `query`, `searching` while servers may still find messages. */
data class PanelRanking(val session: Long, val query: String, val searching: Boolean, val sections: List<Section>) {
    data class Section(val title: String, val rows: List<Row>)

    /** One of the client's items, or a thread, a bot or a group chat, with what fits the search set off. */
    data class Row(
        val kind: Kind,
        val id: String,
        val title: List<MessageMatch.Part>,
        /** The detail, when the search found something in it. */
        val detail: List<MessageMatch.Part>,
        /** What else of a chat the search found, when not its title. */
        val hint: Hint?,
        /** The message a chat was found by. */
        val message: MessageMatch?,
    ) {
        constructor(json: JSON) : this(
            Kind.of(json.string("kind")),
            json.string("id"),
            parts(json, "title"),
            parts(json, "detail"),
            json.obj("hint")?.let { Hint(it.string("label"), parts(it, "parts")) },
            json.obj("message")?.let(::MessageMatch),
        )
    }

    enum class Kind {
        Item, Thread, Bot, Group;

        companion object {
            fun of(raw: String): Kind = when (raw) {
                "thread" -> Thread
                "bot" -> Bot
                "group" -> Group
                else -> Item
            }
        }
    }

    data class Hint(val label: String, val parts: List<MessageMatch.Part>)

    companion object {
        fun of(json: JSON) = PanelRanking(
            json.long("session"),
            json.string("query"),
            json.bool("searching"),
            sections(json),
        )

        fun sections(json: JSON): List<Section> =
            json.objects("sections").map { section -> Section(section.string("title"), section.objects("rows").map { Row(it) }) }
    }
}

/** The answer to a question asked in the command panel, as far as it has come. */
data class PanelAnswer(
    val session: Long,
    val question: String,
    val phase: Phase,
    /** What is being done, while something is. */
    val status: String,
    val sections: List<PanelRanking.Section>,
    /** The first row does something at once, so it isn't chosen by itself. */
    val firstActs: Boolean,
    /** What wasn't searched, or why it failed. */
    val note: String?,
) {
    enum class Phase(val raw: String) {
        Reading("reading"), Searching("searching"), Done("done"), Failed("failed")
    }

    val running: Boolean get() = phase == Phase.Reading || phase == Phase.Searching

    constructor(json: JSON) : this(
        json.long("session"),
        json.string("question"),
        json.string("phase").let { raw -> Phase.entries.firstOrNull { it.raw == raw } ?: Phase.Done },
        json.string("status"),
        PanelRanking.sections(json),
        json.bool("first_acts"),
        json.optionalString("note"),
    )
}

/** The files of a thread's folder whose paths fit, with what matched set off in the name and the folder it is in, empty at the top. */
data class FoundPaths(val files: List<File>, val truncated: Boolean) {
    data class File(val path: String, val name: List<MessageMatch.Part>, val folder: List<MessageMatch.Part>)

    constructor(json: JSON) : this(
        json.objects("files").map { File(it.string("path"), parts(it, "name"), parts(it, "folder")) },
        json.bool("truncated"),
    )
}

/** The lines of a thread's folder's files that fit, by file, with every match counted. */
data class FoundContents(val files: List<File>, val matches: Int, val truncated: Boolean, val invalidRegex: Boolean) {
    data class File(val path: String, val name: String, val folder: String, val count: Int, val lines: List<Line>)

    /** A line coloured as its file's language: `spans` are `[start, length, colour]` and `matches` `[start, end]`, in UTF-16 units. */
    data class Line(val line: Int, val text: String, val spans: IntArray, val matches: List<IntArray>)

    constructor(json: JSON) : this(
        json.objects("files").map { file ->
            File(
                file.string("path"), file.string("name"), file.string("folder"), file.int("count"),
                file.objects("lines").map { Line(it.int("line"), it.string("text"), it.ints("spans"), it.intLists("matches")) },
            )
        },
        json.int("matches"),
        json.bool("truncated"),
        json.bool("invalid_regex"),
    )
}

/** How a search through the files' contents reads what is typed. */
data class ContentOptions(val caseSensitive: Boolean = false, val wholeWord: Boolean = false, val regex: Boolean = false) {
    val json: Map<String, Any?> get() = mapOf("case_sensitive" to caseSensitive, "whole_word" to wholeWord, "regex" to regex)
}

private fun parts(json: JSON, key: String): List<MessageMatch.Part> = json.objects(key).map { MessageMatch.Part(it.string("text"), it.bool("matched")) }

/** Has the core rank what the panel offers for `query`; `panel` events answer. */
fun AppStore.rankPanel(session: Long, query: String, items: List<Map<String, Any?>>, chats: String, current: String?) {
    core.send("rank_panel", mapOf("session" to session, "query" to query, "items" to items, "chats" to chats, "current" to current))
}

/** The row `id` was chosen after typing `query`, which ranks it first for that search a while. */
fun AppStore.panelPicked(query: String, id: String) {
    core.send("panel_picked", mapOf("query" to query, "id" to id))
}

/** Asks AI a question about the threads and the app; `panel_answer` events answer. */
fun AppStore.askPanel(session: Long, question: String, items: List<Map<String, Any?>>) {
    val current = selectedBot?.chatID ?: selectedGroup?.chatID ?: selectedThread?.id
    core.send("ask_panel", mapOf("session" to session, "question" to question, "items" to items, "current" to current))
}

fun AppStore.stopAsking() {
    core.send("stop_asking")
}

/** Opens a new thread with the question in its composer, for an agent to look into. */
fun AppStore.startNewThread(asking: String) {
    startNewThread()
    setText(asking, draftKey)
}

/** The folder the open thread, draft or bot works in, when it has one on a connected server to search. */
val AppStore.searchedFolder: PanelTarget?
    get() = panelTarget?.takeIf { folderUnavailable == null && it.hasFolder }

fun AppStore.searchPaths(folder: PanelTarget, query: String, done: (Result<FoundPaths>) -> Unit) {
    val fields = folder.request + mapOf("server_id" to folder.serverID, "query" to query)
    core.send("search_paths", fields, { FoundPaths(it) }, done)
}

fun AppStore.searchContents(folder: PanelTarget, query: String, options: ContentOptions, done: (Result<FoundContents>) -> Unit) {
    val fields = folder.request + mapOf("server_id" to folder.serverID, "query" to query, "options" to options.json)
    core.send("search_contents", fields, { FoundContents(it) }, done)
}
