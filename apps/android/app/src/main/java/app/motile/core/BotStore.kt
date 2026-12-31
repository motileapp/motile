package app.motile.core

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import app.motile.notifications.KeptBot
import app.motile.notifications.KeptBots
import app.motile.notifications.Pushes
import app.motile.platform.Platform
import app.motile.transcript.RowModel
import app.motile.ui.MenuBuilder
import java.net.URLDecoder
import java.time.Month
import java.time.format.TextStyle
import java.util.Locale
import java.util.TimeZone
import java.util.UUID

/** The bot's page that is open. Its program is a transcript of one row, the core's `page` row of the bot's chat, so that it runs, changes and is drawn as a program in the chat is. */
class OpenPage(val botID: String, val serverID: String, val slug: String) {
    var page by mutableStateOf<PageInfo?>(null)
        private set
    val transcript = TranscriptModel()
    var rowID = ""
        private set

    fun show(page: PageInfo, row: RowModel, chatID: String) {
        if (this.page != page) this.page = page
        if (transcript.threadID != chatID) transcript.begin(chatID, live = true)
        rowID = row.id
        transcript.apply(true, 0, 0, listOf(row), earlier = false)
    }
}

/** The open thread is a bot's chat or a group chat. */
val AppStore.selectedChat: Boolean get() = selectedBot != null || selectedGroup != null

/** Whether the thread is a bot's or a group's chat. */
fun AppStore.isChat(id: String): Boolean = id in botIDsByChat || id in groupIDsByChat

fun AppStore.botOfChat(chatID: String?): BotInfo? = chatID?.let { botIDsByChat[it] }?.let { bots[it] }

fun AppStore.bot(id: String?): BotInfo? = id?.let { bots[it] }

fun AppStore.groupOfChat(chatID: String?): GroupInfo? = chatID?.let { groupIDsByChat[it] }?.let { groups[it] }

fun AppStore.group(id: String?): GroupInfo? = id?.let { groups[it] }

private fun merged(threads: List<ThreadInfo>, chats: List<ThreadInfo>): List<ThreadInfo> =
    if (chats.isEmpty()) threads else (threads + chats).sortedWith(ThreadInfo.order)

/** The awake bots' and group chats' chats, on the Bots shelf above the threads. */
val AppStore.listedBots: List<ThreadInfo> get() = merged(emptyList(), activeBots.map { it.chat } + activeGroups.map { it.chat })

/** The active threads, on the Threads shelf under the bots. */
val AppStore.listedActive: List<ThreadInfo> get() = activeThreads

/** Whether the bots and the threads at the top each sit under a line: only while both are there. */
val AppStore.showsTopShelves: Boolean get() = showsTopShelves(listedBots, listedActive, listedDrafts)

fun showsTopShelves(bots: List<ThreadInfo>, active: List<ThreadInfo>, drafts: List<ListedDraft>): Boolean =
    bots.isNotEmpty() && (active.isNotEmpty() || drafts.isNotEmpty())

/** The bots and the active threads in the sidebar's order, those of the shelves that are open. */
val AppStore.listedTop: List<ThreadInfo>
    get() {
        if (!showsTopShelves) return listedBots + listedActive
        return (if (shelfExpanded(AppStore.BOTS_EXPANDED_KEY)) listedBots else emptyList()) + (if (shelfExpanded(AppStore.THREADS_EXPANDED_KEY)) listedActive else emptyList())
    }

/** The working threads and the working bots' and group chats' chats, as the working shelf lists them. */
val AppStore.listedWorking: List<ThreadInfo> get() = merged(workingThreads, workingBots.map { it.chat } + workingGroups.map { it.chat })

/** The sleeping bots' and group chats' chats, the latest asleep first. */
val AppStore.listedSleeping: List<ThreadInfo>
    get() {
        val bots = sleepingBots.map { (it.asleepAt ?: 0.0) to it.chat }
        val groups = sleepingGroups.map { (it.asleepAt ?: 0.0) to it.chat }
        if (groups.isEmpty()) return bots.map { it.second }
        return (bots + groups).sortedByDescending { it.first }.map { it.second }
    }

// Bots

fun AppStore.applyBots(new: List<BotInfo>, serverID: String) {
    val kept = bots.filterValues { it.serverID != serverID }.toMutableMap()
    for (bot in new) kept[bot.id] = bot
    botDeletions.filter { (id, server) -> server == serverID && new.none { it.id == id } }.keys.forEach { forgetBotDeletion(it) }
    setBots(kept)
    afterChatsChanged()
}

fun AppStore.upsertBot(bot: BotInfo) {
    if (bots[bot.id] == bot) return
    setBot(bot)
    markOpenThreadSeen()
}

fun AppStore.setBot(bot: BotInfo) = setBots(bots + (bot.id to bot))

fun AppStore.removeBot(id: String) {
    forgetBotDeletion(id)
    hideBot(id)
}

/** Lets a bot deleted here go once its server has deleted it. */
private fun AppStore.forgetBotDeletion(id: String) {
    if (id !in botDeletions) return
    botDeletions = botDeletions - id
    deletedBots -= id
}

/** Takes the bot out of every list and out of view. */
fun AppStore.hideBot(id: String) {
    val bot = bots[id] ?: return
    setBots(bots - id)
    rightPanel.forget(bot.chatID)
    if (editingBotID == id) editingBotID = null
    if (openPage?.botID == id) closePage()
    leftPages.remove(id)
    if (selection == Selection.Thread(bot.chatID)) openEmptyDraft()
}

/** Puts every bot where the sidebar lists it, and changes only the lists that changed. */
fun AppStore.setBots(given: Map<String, BotInfo>) {
    for (id in botDeletions.keys) given[id]?.let { deletedBots[id] = it }
    val new = given - botDeletions.keys
    bots = new
    leftPages.keys.retainAll(new.keys)
    botIDsByChat = new.values.associate { it.chatID to it.id }
    val listed = new.values.map { if (workingShelf) it else it.unshelved }.sortedWith(compareByDescending<BotInfo> { it.listedAt }.thenByDescending { it.id })
    val active = listed.filter { it.section == ChatSection.Active }
    val working = listed.filter { it.section == ChatSection.Working }
    val sleeping = listed.filter { it.section == ChatSection.Asleep }
    if (active != activeBots) activeBots = active
    if (working != workingBots) workingBots = working
    if (sleeping != sleepingBots) sleepingBots = sleeping
    showSelectedThread()
    keepWidgetBots()
}

/** Keeps every bot for the Bot widgets to offer, by name, off the main thread, once the cached ones are in. None while signed out. */
fun AppStore.keepWidgetBots() {
    if (!ready) return
    val kept = if (!account.signedIn) emptyList() else bots.values
        .map { KeptBot(it.serverID, server(it.serverID)?.shortName ?: "", it.id, it.chatID, it.name, it.shape.raw, it.color.raw, it.preview, it.lastAt, it.widgetState, it.working) }
        .sortedWith(compareBy({ it.name.lowercase() }, { it.id }))
    Pushes.later { KeptBots.set(Platform.context, kept) }
}

/** After a server's bots or group chats came: what was open and is gone gives way, and what was open before the client last closed opens. */
private fun AppStore.afterChatsChanged() {
    (selection as? Selection.Thread)?.let { if (anyThread(it.id) == null) openEmptyDraft() }
    markOpenThreadSeen()
    restoreSelection()
}

/** The faces the New Bot sheet offers, asked of the core once. */
fun AppStore.loadBotFaces() {
    if (botFaces.isNotEmpty()) return
    core.send("bot_faces") { result ->
        val answer = result.getOrNull() ?: return@send
        botFaces = answer.objects("faces").mapNotNull { face -> BotShape.of(face.string("shape"))?.let { it to FaceDrawing.of(face.obj("drawing")) } }.toMap()
    }
}

/** The servers a bot can be made on: the connected ones, the composer's first. */
val AppStore.botServers: List<Server>
    get() {
        val current = composerServer?.id
        return servers.filter { it.state == Server.State.Connected }.sortedBy { if (it.id == current) 0 else 1 }
    }

/** Opens the New Bot sheet, on the server the last bot was made on. */
fun AppStore.openNewBot(name: String = "") {
    closeRoute()
    closePanel()
    loadBotFaces()
    val last = preferences.string(AccountPreferences.NEW_BOT_SERVER)
    newBot = rememberedNewBot(name, (botServers.firstOrNull { it.id == last } ?: botServers.firstOrNull())?.id)
}

/** A new bot on [serverID] with the access the last one was made with; it runs the last one's model there. */
fun AppStore.rememberedNewBot(name: String, serverID: String?): NewBot =
    NewBot(name = name, serverID = serverID, access = Access.of(preferences.string(AccountPreferences.NEW_BOT_ACCESS)) ?: Access.Auto)

/** Makes the New Bot sheet's bot. */
fun AppStore.createBot() {
    val bot = newBot ?: return
    if (bot.creating || bot.trimmedName.isEmpty()) return
    newBot = bot.copy(creating = true)
    createBot(bot) { made -> newBot = if (made) null else newBot?.copy(creating = false) }
}

/** Makes the new bot on another server, with that server's models. */
fun AppStore.setNewBotServer(id: String) {
    val bot = newBot ?: return
    if (bot.serverID == id) return
    newBot = bot.copy(serverID = id, model = null, agentAccount = null, effort = null)
}

/** The server the New Bot sheet's bot is made on. */
val AppStore.newBotServer: Server? get() = server(newBot?.serverID ?: botServers.firstOrNull()?.id)

/**
 * What a new bot runs: the model picked for it, else the last bot's on its server, else the composer's last there, else the
 * server's first; the account picked or last chosen when the model runs under it, else the first it runs under; and its effort.
 */
fun AppStore.newBotRuns(bot: NewBot, server: Server): BotRuns {
    fun last(own: String, composer: String) = preferences.string(own) ?: preferences.string(composer)
    val id = server.id
    val accountID = bot.agentAccount ?: last(AccountPreferences.newBotAgentAccount(id), AccountPreferences.newAgentAccount(id))
    val named = bot.model ?: last(AccountPreferences.newBotModel(id), AccountPreferences.newModel(id))
    val model = Server.model(named, accountID, server.models) ?: return BotRuns(null, null, null)
    val remembered = server.account(accountID, model.agent)
    val account = remembered?.takeIf { model.runs(it) } ?: server.accounts(model.agent).firstOrNull { model.runs(it) }
    val effort = if (model.efforts.isEmpty()) null else botEffort(bot.effort ?: last(AccountPreferences.newBotEffort(id), AccountPreferences.newEffort(id)) ?: "", model)
    return BotRuns(model, account, effort)
}

/** Keeps what a bot was made with for the next one: its server, its access, and its model, account and effort on that server. */
private fun AppStore.rememberNewBot(bot: NewBot, server: Server, runs: BotRuns) {
    preferences.set(AccountPreferences.NEW_BOT_SERVER, server.id)
    preferences.set(AccountPreferences.NEW_BOT_ACCESS, bot.access.raw)
    preferences.set(AccountPreferences.newBotModel(server.id), runs.model?.id)
    preferences.set(AccountPreferences.newBotAgentAccount(server.id), runs.account?.id)
    preferences.set(AccountPreferences.newBotEffort(server.id), runs.effort)
}

/** Makes the bot on its server with the model picked for it, and opens it once its server has it. Its greeting comes from the server. */
fun AppStore.createBot(bot: NewBot, done: (Boolean) -> Unit = {}) {
    if (bot.trimmedName.isEmpty()) return done(false)
    val server = server(bot.serverID ?: botServers.firstOrNull()?.id) ?: return done(false)
    val runs = newBotRuns(bot, server)
    val request = mapOf(
        "id" to UUID.randomUUID().toString().lowercase(), "name" to bot.trimmedName,
        "face" to mapOf("shape" to bot.shape.raw, "color" to bot.color.raw), "agent" to (runs.model?.agent ?: Agent.Claude).raw,
        "time_zone" to TimeZone.getDefault().id, "model" to runs.model?.id, "agent_account" to runs.account?.id, "effort" to runs.effort,
        "access" to bot.access.raw,
    )
    core.send("request", mapOf("server_id" to server.id, "request" to mapOf("type" to "create_bot", "bot" to request))) { result ->
        result.onSuccess { answer ->
            val made = BotInfo.of(JsonObjectWith(answer.obj("bot") ?: EmptyJSON, "server_id", server.id))
            if (bots[made.id] == null) setBot(made)
            rememberNewBot(bot, server, runs)
            done(true)
            show(Selection.Thread(made.chatID))
            focusComposer()
        }.onFailure {
            done(false)
            alert(result)
        }
    }
}

/** The object with `key` set to `value` where it has none. */
@Suppress("FunctionName")
internal fun JsonObjectWith(json: JSON, key: String, value: String): JSON =
    if (json.containsKey(key)) json else kotlinx.serialization.json.JsonObject(json + (key to kotlinx.serialization.json.JsonPrimitive(value)))

/** Changes the bot's settings on its server. */
fun AppStore.updateBot(bot: BotInfo, change: Map<String, Any?>) = request(bot.serverID, mapOf("type" to "update_bot", "bot_id" to bot.id, "change" to change))

fun AppStore.sleep(bot: BotInfo, fromSidebar: Boolean = false) {
    if (bot.isAsleep) return
    if (fromSidebar) leave(listOf(bot.chat))
    setBot((bots[bot.id] ?: bot).resting(Time.now()))
    request(bot.serverID, mapOf("type" to "sleep_bot", "bot_id" to bot.id))
    showUndo(UndoNotice(UndoNotice.Kind.Rest, listOf(bot.chatID), "Rested"))
}

/** Wakes the bot to the top of the list, or where it was before it rested with [keepPlace]. */
fun AppStore.wake(bot: BotInfo, keepPlace: Boolean = false) {
    if (!bot.isAsleep) return
    endUndo()
    setBot((bots[bot.id] ?: bot).resting(null, keepPlace))
    request(bot.serverID, mapOf("type" to "wake_bot", "bot_id" to bot.id, "keep_place" to keepPlace))
}

fun AppStore.setMuted(bot: BotInfo, muted: Boolean) = updateBot(bot, mapOf("muted" to muted))

/** Opens the routine form on the routine, or on a new one. */
fun AppStore.openRoutineForm(bot: BotInfo, routine: RoutineInfo? = null) {
    editingRoutineID = routine?.id
    routineBotID = bot.id
}

fun AppStore.closeRoutineForm() {
    routineBotID = null
    editingRoutineID = null
}

/** Changes the routine with `change`, what of it differs. `done` says whether its server took it. */
fun AppStore.updateRoutine(routine: RoutineInfo, bot: BotInfo, change: Map<String, Any?>, done: (Boolean) -> Unit) {
    val request = mapOf("type" to "update_routine", "bot_id" to bot.id, "routine_id" to routine.id, "change" to change)
    request(bot.serverID, request, done = { done(true) }, failed = { done(false) })
}

fun AppStore.setRoutine(routine: RoutineInfo, bot: BotInfo, enabled: Boolean) =
    request(bot.serverID, mapOf("type" to "enable_routine", "bot_id" to bot.id, "routine_id" to routine.id, "enabled" to enabled))

fun AppStore.runRoutine(routine: RoutineInfo, bot: BotInfo) =
    request(bot.serverID, mapOf("type" to "run_routine", "bot_id" to bot.id, "routine_id" to routine.id))

fun AppStore.deleteRoutine(routine: RoutineInfo, bot: BotInfo) =
    request(bot.serverID, mapOf("type" to "delete_routine", "bot_id" to bot.id, "routine_id" to routine.id))

/** Makes a routine for the bot. `done` says whether its server took it. */
fun AppStore.createRoutine(routine: Map<String, Any?>, bot: BotInfo, done: (Boolean) -> Unit) {
    val made = routine + ("id" to UUID.randomUUID().toString().lowercase())
    request(bot.serverID, mapOf("type" to "create_routine", "bot_id" to bot.id, "routine" to made), done = { done(true) }, failed = { done(false) })
}

/** Reads the bot's `AGENTS.md` (`instructions`) or `MEMORY.md` (`memory`). */
fun AppStore.readBotFile(bot: BotInfo, file: String, done: (Result<String>) -> Unit) {
    val request = mapOf("type" to "read_bot_file", "bot_id" to bot.id, "file" to file)
    core.send("request", mapOf("server_id" to bot.serverID, "request" to request)) { result -> done(result.map { it.string("text") }) }
}

fun AppStore.writeBotFile(bot: BotInfo, file: String, text: String, done: (Boolean) -> Unit) {
    val request = mapOf("type" to "write_bot_file", "bot_id" to bot.id, "file" to file, "text" to text)
    core.send("request", mapOf("server_id" to bot.serverID, "request" to request)) { result ->
        if (result.isFailure) alert(result)
        done(result.isSuccess)
    }
}

/** The bot's memory files: `MEMORY.md`, its topics by name, then the journal's months, the latest first. */
fun AppStore.memoryFiles(bot: BotInfo, done: (Result<List<MemoryFile>>) -> Unit) {
    val request = mapOf("type" to "bot_memory_files", "bot_id" to bot.id)
    core.send("request", mapOf("server_id" to bot.serverID, "request" to request)) { result ->
        done(result.map { answer -> answer.objects("files").map(::MemoryFile) })
    }
}

/** A memory file's text: of a journal's month only its latest entries, with how many `earlier` ones it leaves out. */
data class MemoryRead(val text: String, val earlier: Int)

/** Reads the file, of a journal's month only its latest `entries`. */
fun AppStore.readMemory(bot: BotInfo, path: String, entries: Int? = null, done: (Result<MemoryRead>) -> Unit) {
    val request = buildMap {
        put("type", "read_bot_memory")
        put("bot_id", bot.id)
        put("path", path)
        if (entries != null) put("entries", entries)
    }
    core.send("request", mapOf("server_id" to bot.serverID, "request" to request)) { result ->
        done(result.map { MemoryRead(it.string("text"), it.int("earlier")) })
    }
}

/** Writes the file, refused when it no longer has `base`, the text the user changed. */
fun AppStore.writeMemory(bot: BotInfo, path: String, text: String, base: String?, done: (Boolean) -> Unit) {
    val request = buildMap {
        put("type", "write_bot_memory")
        put("bot_id", bot.id)
        put("path", path)
        put("text", text)
        if (base != null) put("base", base)
    }
    core.send("request", mapOf("server_id" to bot.serverID, "request" to request)) { result ->
        if (result.isFailure) alert(result)
        done(result.isSuccess)
    }
}

/** The versions of the bot's memory its server keeps, the latest first. */
fun AppStore.memoryHistory(bot: BotInfo, done: (Result<List<MemoryVersion>>) -> Unit) {
    val request = mapOf("type" to "bot_memory_history", "bot_id" to bot.id)
    core.send("request", mapOf("server_id" to bot.serverID, "request" to request)) { result ->
        done(result.map { answer -> answer.objects("versions").map(::MemoryVersion) })
    }
}

fun AppStore.readMemoryVersion(bot: BotInfo, version: MemoryVersion, done: (Result<String>) -> Unit) {
    val request = mapOf("type" to "read_memory_version", "bot_id" to bot.id, "version_id" to version.id)
    core.send("request", mapOf("server_id" to bot.serverID, "request" to request)) { result -> done(result.map { it.string("text") }) }
}

/** Writes the version back to its file. `done` says whether it was. */
fun AppStore.restoreMemoryVersion(bot: BotInfo, version: MemoryVersion, done: (Boolean) -> Unit) {
    val request = mapOf("type" to "restore_memory_version", "bot_id" to bot.id, "version_id" to version.id)
    core.send("request", mapOf("server_id" to bot.serverID, "request" to request)) { result ->
        if (result.isFailure) alert(result)
        done(result.isSuccess)
    }
}

/** One of a bot's memory files, as the Memory tab lists it. */
data class MemoryFile(
    val path: String,
    val kind: Kind,
    val bytes: Int,
    val lines: Int,
    val preview: String,
    val changedAt: Double,
    val by: String?,
) {
    enum class Kind { Index, Topic, Journal }

    constructor(json: JSON) : this(
        json.string("path"), Kind.entries.firstOrNull { it.name.lowercase() == json.string("kind") } ?: Kind.Topic,
        json.int("bytes"), json.int("lines"), json.string("preview"), json.double("changed_at"), json.optionalString("by"),
    )

    companion object {
        /** What a link to one of the memory's files starts with, before its path. */
        const val LINK_SCHEME = "motile-memory:"

        /** How many entries of a journal's month are read at a time. */
        const val JOURNAL_PAGE = 100

        /** The file a link names, before the list has it. */
        fun of(path: String): MemoryFile {
            val kind = when {
                path == "MEMORY.md" -> Kind.Index
                path.startsWith("memory/journal/") -> Kind.Journal
                else -> Kind.Topic
            }
            return MemoryFile(path, kind, bytes = 0, lines = 0, preview = "", changedAt = 0.0, by = null)
        }

        /** The path a memory link opens, percent-decoded: `motile-memory:memory/my%20notes.md` opens `memory/my notes.md`. */
        fun pathOf(url: String): String? {
            if (!url.startsWith(LINK_SCHEME)) return null
            val path = url.removePrefix(LINK_SCHEME).takeIf { it.isNotEmpty() } ?: return null
            // URLDecoder reads `+` as a space, which a path's `+` is not.
            return runCatching { URLDecoder.decode(path.replace("+", "%2B"), "UTF-8") }.getOrDefault(path)
        }

        /** "Show 100 earlier entries", or as many as are left. */
        fun showEarlier(earlier: Int): String {
            val count = minOf(earlier, JOURNAL_PAGE)
            return if (count == 1) "Show 1 earlier entry" else "Show $count earlier entries"
        }
    }

    /** `MEMORY.md`, a topic's file name, or a journal's month: "December 2026". */
    val name: String
        get() {
            val file = ServerPath.name(path)
            if (kind != Kind.Journal) return file
            val parts = file.replace(".md", "").split("-").mapNotNull { it.toIntOrNull() }
            if (parts.size != 2 || parts[1] !in 1..12) return file
            return "${Month.of(parts[1]).getDisplayName(TextStyle.FULL_STANDALONE, Locale.getDefault())} ${parts[0]}"
        }

    /** "14 lines · 2h ago · You", or a journal's "3 entries · 2h ago". */
    fun detail(now: Double = Time.now()): String {
        if (bytes <= 0) return "Empty"
        val count = if (kind == Kind.Journal) {
            if (lines == 1) "1 entry" else "$lines entries"
        } else {
            if (lines == 1) "1 line" else "$lines lines"
        }
        return (listOf(count, agoText(changedAt, now)) + listOfNotNull(by)).joinToString(" · ")
    }
}

/** "5m ago", or "Just now". */
private fun agoText(at: Double, now: Double): String = Time.ago(at, now).let { if (it == "now") "Just now" else "$it ago" }

/** A version of one of a bot's memory files, `MEMORY.md` or `memory/<topic>.md`, that its server keeps. */
data class MemoryVersion(
    val id: Long,
    val path: String,
    /** Who changed it: "You", "Ada, in its chat"… */
    val by: String,
    val savedAt: Double,
    val deleted: Boolean,
    val added: Int,
    val removed: Int,
) {
    constructor(json: JSON) : this(
        json.long("id"), json.string("path"), json.string("by"), json.double("saved_at"), json.bool("deleted"),
        json.int("added"), json.int("removed"),
    )

    /**
     * "5m ago · memory/trips.md", as its row says it under who changed it, the file left out in that file's own
     * history; the lines it changed are beside who did.
     */
    fun detail(showsPath: Boolean): String {
        val parts = mutableListOf(agoText(savedAt, Time.now()))
        if (showsPath && path != "MEMORY.md") parts += path
        if (deleted) parts += "Deleted"
        return parts.joinToString(" · ")
    }
}

fun AppStore.openBotSettings(bot: BotInfo) {
    closePanel()
    if (Platform.panelCoversThread) rightPanel.isOpen = false
    editingBotID = bot.id
}

/** What a bot's menu offers, in groups a line divides. */
fun MenuBuilder.botMenu(store: AppStore, bot: BotInfo) {
    if (bot.deleting) return
    if (bot.isAsleep) item("Wake") { store.wake(bot) } else item("Rest") { store.sleep(bot, fromSidebar = true) }
    item(if (bot.muted) "Unmute" else "Mute") { store.setMuted(bot, !bot.muted) }
    item("Settings") { store.openBotSettings(bot) }
    item("Details") { store.chipBotID = bot.id }
    if (store.groupableBots(bot.serverID).size >= 2) {
        divider()
        item("New Group Chat") { store.openNewGroup(bot) }
    }
    divider()
    item("Delete", destructive = true) { store.deletingBot = bot }
}

// Group chats

fun AppStore.applyGroups(new: List<GroupInfo>, serverID: String) {
    val kept = groups.filterValues { it.serverID != serverID }.toMutableMap()
    for (group in new) kept[group.id] = group
    groupDeletions.filter { (id, server) -> server == serverID && new.none { it.id == id } }.keys.forEach { forgetGroupDeletion(it) }
    setGroups(kept)
    afterChatsChanged()
}

fun AppStore.upsertGroup(group: GroupInfo) {
    if (groups[group.id] == group) return
    setGroup(group)
    markOpenThreadSeen()
}

fun AppStore.setGroup(group: GroupInfo) = setGroups(groups + (group.id to group))

fun AppStore.removeGroup(id: String) {
    forgetGroupDeletion(id)
    hideGroup(id)
}

/** Lets a group chat deleted here go once its server has deleted it. */
private fun AppStore.forgetGroupDeletion(id: String) {
    if (id !in groupDeletions) return
    groupDeletions = groupDeletions - id
    deletedGroups -= id
}

/** Takes the group chat out of every list and out of view. */
fun AppStore.hideGroup(id: String) {
    val group = groups[id] ?: return
    setGroups(groups - id)
    rightPanel.forget(group.chatID)
    if (editingGroupID == id) editingGroupID = null
    if (selection == Selection.Thread(group.chatID)) openEmptyDraft()
}

/** Puts every group chat where the sidebar lists it, beside the bots. */
fun AppStore.setGroups(given: Map<String, GroupInfo>) {
    for (id in groupDeletions.keys) given[id]?.let { deletedGroups[id] = it }
    val new = given - groupDeletions.keys
    groups = new
    groupIDsByChat = new.values.associate { it.chatID to it.id }
    val listed = new.values.map { if (workingShelf) it else it.unshelved }.sortedWith(compareByDescending<GroupInfo> { it.listedAt }.thenByDescending { it.id })
    val active = listed.filter { it.section == ChatSection.Active }
    val working = listed.filter { it.section == ChatSection.Working }
    val sleeping = listed.filter { it.section == ChatSection.Asleep }
    if (active != activeGroups) activeGroups = active
    if (working != workingGroups) workingGroups = working
    if (sleeping != sleepingGroups) sleepingGroups = sleeping
    showSelectedThread()
}

/** The bots a group chat can be made of: those of the server, awake or asleep. */
fun AppStore.groupableBots(serverID: String?): List<BotInfo> =
    bots.values.filter { it.serverID == serverID && !it.deleting }.sortedWith(compareBy(String.CASE_INSENSITIVE_ORDER) { it.name })

/** The title a group chat of `members` has untitled, as the server writes it: "Scout, Nap & Ledger". */
fun AppStore.namesTitle(members: List<String>): String {
    val names = members.mapNotNull { bots[it]?.name }
    return if (names.size > 1) names.dropLast(1).joinToString(", ") + " & " + names.last() else names.firstOrNull() ?: ""
}

/** The servers with two bots or more, the composer's first. */
val AppStore.groupServers: List<Server> get() = botServers.filter { groupableBots(it.id).size >= 2 }

/** Opens the New Group Chat sheet, with `bot` picked when it is given. */
fun AppStore.openNewGroup(bot: BotInfo? = null) {
    closeRoute()
    closePanel()
    newGroup = NewGroup(
        serverID = bot?.serverID ?: groupServers.firstOrNull()?.id,
        members = listOfNotNull(bot?.id),
    )
}

/** Makes the group chat on its server and opens it once its server has it. */
fun AppStore.createGroup() {
    val new = newGroup ?: return
    val serverID = new.serverID ?: return
    if (new.creating || new.members.size < 2) return
    newGroup = new.copy(creating = true)
    val title = new.title.trim()
    val group = buildMap {
        put("id", UUID.randomUUID().toString().lowercase())
        put("members", new.members)
        if (title.isNotEmpty()) put("title", title)
    }
    core.send("request", mapOf("server_id" to serverID, "request" to mapOf("type" to "create_group", "group" to group))) { result ->
        result.onSuccess { answer ->
            val made = GroupInfo.of(JsonObjectWith(answer.obj("group") ?: EmptyJSON, "server_id", serverID))
            if (groups[made.id] == null) setGroup(made)
            newGroup = null
            show(Selection.Thread(made.chatID))
            focusComposer()
        }.onFailure {
            newGroup = newGroup?.copy(creating = false)
            alert(result)
        }
    }
}

fun AppStore.updateGroup(group: GroupInfo, change: Map<String, Any?>) =
    request(group.serverID, mapOf("type" to "update_group", "group_id" to group.id, "change" to change))

fun AppStore.sleep(group: GroupInfo, fromSidebar: Boolean = false) {
    if (group.isAsleep) return
    if (fromSidebar) leave(listOf(group.chat))
    setGroup((groups[group.id] ?: group).resting(Time.now()))
    request(group.serverID, mapOf("type" to "sleep_group", "group_id" to group.id))
    showUndo(UndoNotice(UndoNotice.Kind.Rest, listOf(group.chatID), "Rested"))
}

fun AppStore.wake(group: GroupInfo, keepPlace: Boolean = false) {
    if (!group.isAsleep) return
    endUndo()
    setGroup((groups[group.id] ?: group).resting(null, keepPlace))
    request(group.serverID, mapOf("type" to "wake_group", "group_id" to group.id, "keep_place" to keepPlace))
}

fun AppStore.openGroupSettings(group: GroupInfo) {
    closePanel()
    if (Platform.panelCoversThread) rightPanel.isOpen = false
    editingGroupID = group.id
}

/** What a group chat's menu offers, in groups a line divides. */
fun MenuBuilder.groupMenu(store: AppStore, group: GroupInfo) {
    if (group.isAsleep) item("Wake") { store.wake(group) } else item("Rest") { store.sleep(group, fromSidebar = true) }
    item(if (group.muted) "Unmute" else "Mute") { store.updateGroup(group, mapOf("muted" to !group.muted)) }
    item("Settings") { store.openGroupSettings(group) }
    item("Details") { store.detailsGroupID = group.id }
    divider()
    item("Delete", destructive = true) { store.deletingGroup = group }
}

/** Sleeps or wakes the open bot or group chat, as archiving does a thread. Whether one was open. */
fun AppStore.toggleChatAsleep(): Boolean {
    selectedBot?.let { bot ->
        if (bot.isAsleep) wake(bot) else sleep(bot, fromSidebar = true)
        return true
    }
    selectedGroup?.let { group ->
        if (group.isAsleep) wake(group) else sleep(group, fromSidebar = true)
        return true
    }
    return false
}

// Pages

/** Opens the bot's page over its chat; it takes the place of whichever of its pages was open. */
fun AppStore.openPage(slug: String, bot: BotInfo) {
    openPage?.let { if (it.botID == bot.id && it.slug == slug) return }
    leftPages.remove(bot.id)
    if (selectedBot?.id != bot.id) select(Selection.Thread(bot.chatID))
    openPage?.let { if (it.botID != bot.id) core.send("close_page", mapOf("bot_id" to it.botID)) }
    openPage = OpenPage(bot.id, bot.serverID, slug)
    core.send("open_page", mapOf("server_id" to bot.serverID, "bot_id" to bot.id, "slug" to slug))
}

/** Opens a page of the chat's bot, or of the group chat's member that saved it. */
fun AppStore.openPage(slug: String, chatID: String?, botID: String?) {
    val bot = bot(botID) ?: botOfChat(chatID) ?: return
    openPage(slug, bot)
}

fun AppStore.closePage() {
    val open = openPage ?: return
    openPage = null
    core.send("close_page", mapOf("bot_id" to open.botID))
}

/** Closes the page as its bot's chat is left, to open it again when the chat is back. */
fun AppStore.leavePage(open: OpenPage) {
    leftPages[open.botID] = open.slug
    closePage()
}

/** The open page, while its bot's chat is the open thread. */
val AppStore.shownPage: OpenPage?
    get() {
        val open = openPage ?: return null
        return if (selectedBot?.id == open.botID) open else null
    }

/** Takes the open page's program, off the main thread, and shows it. */
fun AppStore.takePage(event: JSON): (() -> Unit)? {
    val botID = event.string("bot_id")
    val chatID = event.string("chat_id")
    val rowID = event.string("row_id")
    val ui = event.obj("ui") ?: return null
    val page = PageInfo.of(event.obj("page") ?: EmptyJSON)
    val json = kotlinx.serialization.json.JsonObject(
        ui + mapOf(
            "id" to kotlinx.serialization.json.JsonPrimitive(rowID), "item" to kotlinx.serialization.json.JsonPrimitive(rowID),
            "kind" to kotlinx.serialization.json.JsonPrimitive("ui"),
        ),
    )
    val row = RowModel.parse(json) ?: return null
    return {
        openPage?.takeIf { it.botID == botID && it.slug == page.slug }?.show(page, row, chatID)
    }
}

fun AppStore.pageGone(botID: String, slug: String, message: String) {
    if (leftPages[botID] == slug) leftPages.remove(botID)
    val open = openPage ?: return
    if (open.botID != botID || open.slug != slug) return
    openPage = null
    if (message.isNotEmpty()) show(Toast(title = message, failed = true))
}

/** Opens the bot's chat by its link on `serverID`, as for the bot that answered an agent. */
fun AppStore.openBotChat(botID: String, serverID: String) = openLinkedThread("${ChatLink.Kind.Bot.scheme}$serverID/$botID")

/** A link to a bot or a group chat as a link to its chat, which is what opens. One not known here keeps its id, which opens nothing. */
fun AppStore.chatLink(url: String): ThreadLink? {
    ChatLink.of(url)?.let { link ->
        val chatID = when (link.kind) {
            ChatLink.Kind.Bot -> bots[link.id]?.chatID
            ChatLink.Kind.Group -> groups[link.id]?.chatID
        }
        return ThreadLink(link.serverID, chatID ?: link.id)
    }
    return null
}

/** A link to a bot, `motile://bot/<server>/<bot>`, or to a group chat, `motile://group/<server>/<group>`. */
data class ChatLink(val kind: Kind, val serverID: String, val id: String) {
    enum class Kind(val scheme: String) { Bot("motile://bot/"), Group("motile://group/") }

    companion object {
        fun of(url: String): ChatLink? {
            val kind = Kind.entries.firstOrNull { url.startsWith(it.scheme) } ?: return null
            val parts = url.removePrefix(kind.scheme).split('/')
            if (parts.size != 2 || parts.any { it.isEmpty() }) return null
            return ChatLink(kind, parts[0], parts[1])
        }
    }
}

private val BotInfo.widgetState: KeptBot.State
    get() = when {
        isAsleep -> KeptBot.State.Resting
        needsYou -> KeptBot.State.NeedsYou
        chat.busy -> KeptBot.State.Working
        else -> KeptBot.State.Idle
    }
