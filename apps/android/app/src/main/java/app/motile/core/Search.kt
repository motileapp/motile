package app.motile.core

/** A draft or a thread the sidebar's search found, by its name with what fits set off in `named`, or by the message it was found by. */
sealed interface SearchResult {
    data class Draft(val listed: ListedDraft) : SearchResult
    data class Thread(val thread: ThreadInfo, val match: MessageMatch?, val named: List<MessageMatch.Part>? = null) : SearchResult
    data class Bot(val bot: BotInfo, val match: MessageMatch?, val named: List<MessageMatch.Part>? = null) : SearchResult
    data class Group(val group: GroupInfo, val match: MessageMatch?, val named: List<MessageMatch.Part>? = null) : SearchResult

    val id: String
        get() = when (this) {
            is Draft -> "draft:${listed.id}"
            else -> chat?.id ?: ""
        }

    val selection: Selection
        get() = when (this) {
            is Draft -> Selection.Draft(listed.id)
            else -> Selection.Thread(chat?.id ?: "")
        }

    val threadInfo: ThreadInfo? get() = (this as? Thread)?.thread

    /** What it opens: the thread, or the bot's or the group's chat. */
    val chat: ThreadInfo?
        get() = when (this) {
            is Draft -> null
            is Thread -> thread
            is Bot -> bot.chat
            is Group -> group.chat
        }

    val found: MessageMatch?
        get() = when (this) {
            is Draft -> null
            is Thread -> match
            is Bot -> match
            is Group -> match
        }

    /** Its title with what fits the search set off, when it was found by its name. */
    val titleParts: List<MessageMatch.Part>?
        get() = when (this) {
            is Draft -> null
            is Thread -> named
            is Bot -> named
            is Group -> named
        }
}

val AppStore.isSearchingThreads: Boolean get() = threadSearch.isNotBlank()

/** The drafts whose text or project matches what is being searched for. */
fun AppStore.searched(drafts: List<ListedDraft>, search: String): List<ListedDraft> {
    if (search.isEmpty()) return drafts
    return drafts.filter { listed ->
        val project = project(listed.draft.projectID)?.name ?: ""
        listed.preview.contains(search, ignoreCase = true) || project.contains(search, ignoreCase = true)
    }
}

/**
 * What the sidebar lists while it searches, in one list: the drafts, the threads, bots and group
 * chats the core found by their names, best first, then the ones found by a message. What the
 * servers find later only ever comes below.
 */
val AppStore.searchResults: List<SearchResult>
    get() {
        val search = threadSearch.trim()
        if (search.isEmpty()) return emptyList()
        val threads = allThreads.associateBy { it.id }
        val allBots = activeBots + workingBots + sleepingBots
        val allGroups = activeGroups + workingGroups + sleepingGroups
        val botsByID = allBots.associateBy { it.id }
        val groupsByID = allGroups.associateBy { it.id }
        val named = messageSearch.chats.mapNotNull { row ->
            when (row.kind) {
                PanelRanking.Kind.Thread -> threads[row.id]?.let { SearchResult.Thread(it, null, row.title) }
                PanelRanking.Kind.Bot -> botsByID[row.id]?.let { SearchResult.Bot(it, null, row.title) }
                PanelRanking.Kind.Group -> groupsByID[row.id]?.let { SearchResult.Group(it, null, row.title) }
                PanelRanking.Kind.Item -> null
            }
        }
        val namedIDs = named.mapNotNull { it.chat?.id }.toSet()
        val found = messageSearch.matches
        val byID: Map<String, SearchResult> = threads.mapValues { SearchResult.Thread(it.value, found[it.key]) } +
            allBots.associate { it.chatID to SearchResult.Bot(it, found[it.chatID]) } +
            allGroups.associate { it.chatID to SearchResult.Group(it, found[it.chatID]) }
        val byMessage = messageSearch.order.filter { it !in namedIDs }.mapNotNull { byID[it] }
        return searched(listedDrafts, search).map { SearchResult.Draft(it) } + named + byMessage
    }

/** Opens what the search found and ends the search, then shows it in the sidebar. A thread found by a message opens at that message with what was searched for lit. */
fun AppStore.openSearchResult(result: SearchResult) {
    val search = threadSearch.trim()
    show(result.selection)
    threadSearch = ""
    revealedThreadID = result.chat?.id
    val found = result.found ?: return
    lightFound(search, found.itemID)
}
