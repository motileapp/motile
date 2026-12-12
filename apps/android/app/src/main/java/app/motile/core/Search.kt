package app.motile.core

/** A draft or a thread the sidebar's search found, with the message it was found by when its title, its project and its pull request don't have what was searched for. */
sealed interface SearchResult {
    data class Draft(val listed: ListedDraft) : SearchResult
    data class Thread(val thread: ThreadInfo, val match: MessageMatch?) : SearchResult
    data class Bot(val bot: BotInfo, val match: MessageMatch?) : SearchResult
    data class Group(val group: GroupInfo, val match: MessageMatch?) : SearchResult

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
}

val AppStore.isSearchingThreads: Boolean get() = threadSearch.isNotBlank()

/** Whether the thread's title, project or pull request has what is searched for. */
fun AppStore.matches(thread: ThreadInfo, search: String): Boolean {
    if (search.isEmpty()) return true
    val project = project(thread.projectID)
    val pullRequest = project?.pullRequest(thread)
    val names = listOf(thread.title, project?.name, pullRequest?.let { "#${it.number}" }, pullRequest?.title, pullRequest?.url)
    return names.any { it?.contains(search, ignoreCase = true) == true }
}

/** The drafts whose text or project matches what is being searched for. */
fun AppStore.searched(drafts: List<ListedDraft>, search: String): List<ListedDraft> {
    if (search.isEmpty()) return drafts
    return drafts.filter { listed ->
        val project = project(listed.draft.projectID)?.name ?: ""
        listed.preview.contains(search, ignoreCase = true) || project.contains(search, ignoreCase = true)
    }
}

/**
 * What the sidebar lists while it searches, in one list: the drafts, the threads found by their
 * title, project or pull request, active before done, then the ones found by a message. What the
 * servers find later only ever comes below.
 */
val AppStore.searchResults: List<SearchResult>
    get() {
        val search = threadSearch.trim()
        if (search.isEmpty()) return emptyList()
        val threads = allThreads
        val named = threads.filter { matches(it, search) }
        val allBots = activeBots + workingBots + sleepingBots
        val allGroups = activeGroups + workingGroups + sleepingGroups
        val namedBots = allBots.filter { it.name.contains(search, ignoreCase = true) }
        val namedGroups = allGroups.filter { it.title.contains(search, ignoreCase = true) }
        val namedIDs = (named.map { it.id } + namedBots.map { it.chatID } + namedGroups.map { it.chatID }).toSet()
        val found = messageSearch.matches
        val byID: Map<String, SearchResult> = threads.associate { it.id to SearchResult.Thread(it, found[it.id]) } +
            allBots.associate { it.chatID to SearchResult.Bot(it, found[it.chatID]) } +
            allGroups.associate { it.chatID to SearchResult.Group(it, found[it.chatID]) }
        val byMessage = messageSearch.order.filter { it !in namedIDs }.mapNotNull { byID[it] }
        return searched(listedDrafts, search).map { SearchResult.Draft(it) } +
            namedBots.map { SearchResult.Bot(it, null) } +
            namedGroups.map { SearchResult.Group(it, null) } +
            named.map { SearchResult.Thread(it, null) } +
            byMessage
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
