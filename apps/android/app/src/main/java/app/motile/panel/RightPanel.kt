package app.motile.panel

import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import app.motile.core.AccountPreferences
import app.motile.core.Activity
import app.motile.core.AppStore
import app.motile.core.JSON
import app.motile.core.Preferences
import app.motile.core.ScreenID
import app.motile.core.ServerPath
import app.motile.core.Time
import app.motile.core.bool
import app.motile.core.integration
import app.motile.core.int
import app.motile.core.json
import app.motile.core.jsonOf
import app.motile.core.long
import app.motile.core.obj
import app.motile.core.objects
import app.motile.core.optionalBool
import app.motile.core.optionalInt
import app.motile.core.optionalString
import app.motile.core.pageChanged
import app.motile.core.parseJSON
import app.motile.core.selectedChat
import app.motile.core.string
import app.motile.platform.Platform
import app.motile.platform.Symbol
import kotlinx.serialization.json.JsonObject

/** Which changes a diff shows. */
sealed interface DiffScope {
    /** What isn't committed. */
    data object Uncommitted : DiffScope
    /** Everything since the branch left the one it started from. */
    data object Branch : DiffScope
    /** What the turn that ended with the item changed. */
    data class Turn(val itemID: String) : DiffScope
    /** What the pull request with the number changes, as GitHub has it. */
    data class PullRequest(val number: Int) : DiffScope
    /** What one commit changed, by its whole name. */
    data class Commit(val sha: String) : DiffScope

    val request: Map<String, Any?>
        get() = when (this) {
            Uncommitted -> mapOf("kind" to "uncommitted")
            Branch -> mapOf("kind" to "branch")
            is Turn -> mapOf("kind" to "turn", "item_id" to itemID)
            is PullRequest -> mapOf("kind" to "pull_request", "number" to number)
            is Commit -> mapOf("kind" to "commit", "sha" to sha)
        }

    companion object {
        fun of(json: JSON?): DiffScope? = when (json?.string("kind")) {
            "uncommitted" -> Uncommitted
            "branch" -> Branch
            "turn" -> Turn(json.string("item_id"))
            "pull_request" -> PullRequest(json.int("number"))
            "commit" -> Commit(json.string("sha"))
            else -> null
        }
    }
}

/** A tab of the panel beside the thread. */
sealed interface PanelTab {
    data object Diff : PanelTab
    /** The folder's files, to open one. */
    data object Files : PanelTab
    /** One file, by its path in the folder. */
    data class File(override val path: String) : PanelTab
    /** What one turn changed in one file, by the item that ended the turn. */
    data class Change(val turn: String, override val path: String) : PanelTab
    /** The agents the thread's agent has started, and what one of them did. */
    data object Agents : PanelTab
    /** The images and videos of the thread. */
    data object Media : PanelTab
    /** A bot's `MEMORY.md`. */
    data object Memory : PanelTab
    /** What a bot does by itself, on a schedule or when something changes. */
    data object Routines : PanelTab
    /** The programs a bot keeps apart from its chat. */
    data object Pages : PanelTab
    /** The bots of a group chat. */
    data object Members : PanelTab
    /** The screen of the thread's server, live, to watch and control. */
    data object Screen : PanelTab
    /** The pull request of the branch the thread works on. */
    data object PullRequest : PanelTab
    /** Another pull request of the repository, by its number. */
    data class PullRequestNumber(val number: Int) : PanelTab
    /** The repository's pull requests. */
    data object PullRequests : PanelTab
    /** The repository's GitHub Actions runs. */
    data object Actions : PanelTab
    /** One run of the repository's GitHub Actions, by its id, titled with its workflow and number. */
    data class ActionRun(val runID: Long, val name: String) : PanelTab
    /** The issues of the Linear workspace the server is connected to, or how to connect it. */
    data object Linear : PanelTab
    /** One issue of a workspace, by its id there, titled with its identifier. */
    data class LinearIssue(val workspace: String, val issueID: String, val identifier: String) : PanelTab
    /** The issues of the Ricrac workspace the server is connected to, or how to connect it. */
    data object Ricrac : PanelTab
    /** One issue of a Ricrac workspace, by its id there, titled with its identifier. */
    data class RicracIssue(val workspace: String, val issueID: String, val identifier: String) : PanelTab
    /** A tab that offers what there is to open. A thread can have several, told apart by number. */
    data class Blank(val number: Int) : PanelTab
    /** A side chat of the thread, by its thread's id. The launcher's row, which starts a new one, has none. */
    data class SideChat(val threadID: String) : PanelTab {
        companion object {
            val launcher = SideChat("")
        }
    }
    /** A shell of the thread's server in the thread's folder, by its terminal's id. The launcher's row, which starts a new one, has none. */
    data class Terminal(val terminalID: String) : PanelTab {
        companion object {
            val launcher = Terminal("")
        }
    }

    val id: String
        get() = when (this) {
            is Blank -> "blank:$number"
            Diff -> "diff"
            Files -> "files"
            Agents -> "agents"
            Media -> "media"
            Memory -> "memory"
            Routines -> "routines"
            Pages -> "pages"
            Members -> "members"
            Screen -> "screen"
            PullRequest -> "pull_request"
            is PullRequestNumber -> "pull_request:$number"
            PullRequests -> "pull_requests"
            Actions -> "actions"
            is ActionRun -> "action_run:$runID"
            Linear -> "linear"
            is LinearIssue -> "linear:$issueID"
            Ricrac -> "ricrac"
            is RicracIssue -> "ricrac:$issueID"
            is File -> "file:$path"
            is Change -> "change:$path"
            is SideChat -> if (threadID.isEmpty()) "side_chat" else "side_chat:$threadID"
            is Terminal -> if (terminalID.isEmpty()) "terminal" else "terminal:$terminalID"
        }

    val blankNumber: Int? get() = (this as? Blank)?.number

    /** The file a tab is about. */
    val path: String? get() = null

    val title: String
        get() = when (this) {
            Diff -> "Diff"
            Files -> "Files"
            Agents -> "Agents"
            Media -> "Media"
            Memory -> "Memory"
            Routines -> "Routines"
            Pages -> "Pages"
            Members -> "Members"
            Screen -> "Screen"
            PullRequest -> "Pull Request"
            is PullRequestNumber -> "PR #$number"
            PullRequests -> "Pull Requests"
            Actions -> "Actions"
            is ActionRun -> name
            Linear -> "Linear"
            is LinearIssue -> identifier
            Ricrac -> "Ricrac"
            is RicracIssue -> identifier
            is Blank -> "New Tab"
            is File -> ServerPath.name(path)
            is Change -> ServerPath.name(path)
            is SideChat -> "Side Chat"
            is Terminal -> "Terminal"
        }

    /** It shows what is in the folder, which a thread without a project only has once it starts. */
    val looksInFolder: Boolean get() = this == Diff || this == Files || this is File || this is Change

    /** The letter that opens it from a blank tab that has the keyboard. */
    val launcherKey: Char?
        get() = when (this) {
            Agents -> 'a'
            SideChat.launcher -> 's'
            Files -> 'f'
            Diff -> 'd'
            PullRequest -> 'p'
            PullRequests -> 'l'
            Actions -> 'w'
            Linear -> 'i'
            Ricrac -> 'r'
            Media -> 'm'
            Screen -> 'c'
            Terminal.launcher -> 't'
            else -> null
        }

    val symbol: Symbol
        get() = when (this) {
            Diff, is Change -> Symbol.Diff
            Files -> Symbol.Folder
            Agents -> Symbol.Bot
            Media -> Symbol.Images
            Memory -> Symbol.Brain
            Routines -> Symbol.Repeat
            Pages -> Symbol.LayoutDashboard
            Members -> Symbol.Users
            Screen -> Symbol.Monitor
            PullRequest, is PullRequestNumber, PullRequests -> Symbol.GitPullRequest
            Actions, is ActionRun -> Symbol.CirclePlay
            Linear, is LinearIssue -> Symbol.Linear
            Ricrac, is RicracIssue -> Symbol.Ricrac
            is Blank -> Symbol.Plus
            is File -> FileSymbol.symbol(path)
            is SideChat -> Symbol.MessagesSquare
            is Terminal -> Symbol.SquareTerminal
        }

    val json: Map<String, Any?>
        get() = when (this) {
            Diff -> mapOf("tab" to "diff")
            Files -> mapOf("tab" to "files")
            Agents -> mapOf("tab" to "agents")
            Media -> mapOf("tab" to "media")
            Memory -> mapOf("tab" to "memory")
            Routines -> mapOf("tab" to "routines")
            Pages -> mapOf("tab" to "pages")
            Members -> mapOf("tab" to "members")
            Screen -> mapOf("tab" to "screen")
            PullRequest -> mapOf("tab" to "pull_request")
            PullRequests -> mapOf("tab" to "pull_requests")
            Actions -> mapOf("tab" to "actions")
            is ActionRun -> mapOf("tab" to "action_run", "id" to runID, "name" to name)
            Linear -> mapOf("tab" to "linear")
            Ricrac -> mapOf("tab" to "ricrac")
            is File -> mapOf("tab" to "file", "path" to path)
            is Change -> mapOf("tab" to "change", "turn" to turn, "path" to path)
            is PullRequestNumber -> mapOf("tab" to "pull_request_number", "number" to number)
            is LinearIssue -> mapOf("tab" to "linear_issue", "workspace" to workspace, "id" to issueID, "identifier" to identifier)
            is RicracIssue -> mapOf("tab" to "ricrac_issue", "workspace" to workspace, "id" to issueID, "identifier" to identifier)
            is Blank -> mapOf("tab" to "blank", "number" to number)
            is SideChat -> mapOf("tab" to "side_chat", "thread_id" to threadID)
            is Terminal -> mapOf("tab" to "terminal", "id" to terminalID)
        }

    companion object {
        /** A group chat's tabs, always open in this order. */
        val group: List<PanelTab> get() = listOf(Members, Media)

        fun of(json: JSON?): PanelTab? = when (json?.string("tab")) {
            "diff" -> Diff
            "files" -> Files
            "agents" -> Agents
            "media" -> Media
            "memory" -> Memory
            "routines" -> Routines
            "pages" -> Pages
            "members" -> Members
            "screen" -> Screen
            "pull_request" -> PullRequest
            "pull_requests" -> PullRequests
            "actions" -> Actions
            "action_run" -> ActionRun(json.long("id"), json.string("name"))
            "linear" -> Linear
            "ricrac" -> Ricrac
            "file" -> File(json.string("path"))
            "change" -> Change(json.string("turn"), json.string("path"))
            "pull_request_number" -> PullRequestNumber(json.int("number"))
            "linear_issue" -> LinearIssue(json.string("workspace"), json.string("id"), json.string("identifier"))
            "ricrac_issue" -> RicracIssue(json.string("workspace"), json.string("id"), json.string("identifier"))
            "blank" -> Blank(json.int("number"))
            "side_chat" -> SideChat(json.string("thread_id"))
            "terminal" -> Terminal(json.string("id"))
            else -> null
        }
    }
}

/** The tabs a thread has open in the panel. */
data class PanelTabs(
    val tabs: List<PanelTab> = emptyList(),
    val active: PanelTab? = null,
    /** What the diff tab shows, once that was chosen. */
    val scope: DiffScope? = null,
    /** The panel covers the thread. */
    val maximized: Boolean? = null,
    /** The agent opened last from the agents tab, for as long as the tab is open. */
    val visitedAgent: String? = null,
    /** In a chat, the file or the change shown in its Files tab, or a group's Members tab. */
    val detail: PanelDetail? = null,
) {
    /** All there is is a blank tab, as before one was opened. */
    val isBlank: Boolean get() = tabs.size == 1 && tabs[0].blankNumber != null

    /** The tabs with `tab` moved to `index` among the others. */
    fun moving(tab: PanelTab, index: Int): PanelTabs {
        val others = tabs - tab
        if (others.size == tabs.size) return this
        return copy(tabs = others.toMutableList().apply { add(index.coerceIn(0, size), tab) })
    }

    /**
     * The tabs with the thread's terminals as its server lists them: those that were listed and no
     * longer are were closed or ended, and those it lists that aren't open are added at the end.
     */
    fun syncingTerminals(listed: List<String>, seen: Set<String>): PanelTabs {
        val kept = tabs.filter { tab -> tab !is PanelTab.Terminal || tab.terminalID in listed || tab.terminalID !in seen }
        val missing = listed.filter { id -> kept.none { it is PanelTab.Terminal && it.terminalID == id } }.map(PanelTab::Terminal)
        if (kept.size == tabs.size && missing.isEmpty()) return this
        val all = kept + missing
        return copy(tabs = all, active = active?.takeIf { it in all })
    }

    /** The tabs with `new` shown in the place of `old`, or only shown where it already is. */
    fun replacing(old: PanelTab, new: PanelTab): PanelTabs {
        val index = tabs.indexOf(old)
        if (index < 0) return this
        val list = tabs.toMutableList()
        if (new in list) list.removeAt(index) else list[index] = new
        return copy(tabs = list, active = new)
    }

    val json: Map<String, Any?>
        get() = mapOf(
            "tabs" to tabs.map { it.json }, "active" to active?.json, "scope" to scope?.request, "maximized" to maximized,
            "visited_agent" to visitedAgent, "detail" to detail?.json,
        )

    companion object {
        fun of(json: JSON) = PanelTabs(
            tabs = json.objects("tabs").mapNotNull(PanelTab::of),
            active = PanelTab.of(json.obj("active")),
            scope = DiffScope.of(json.obj("scope")),
            maximized = json.optionalBool("maximized"),
            visitedAgent = json.optionalString("visited_agent"),
            detail = PanelDetail.of(json.obj("detail")),
        )
    }
}

/** A file or a change a chat shows in place of one of its tabs, since a chat's tabs are fixed. */
data class PanelDetail(
    /** A file or a change, or the diff of a turn. */
    val tab: PanelTab,
    /** The member of a group chat whose home folder it is in. */
    val botID: String?,
    /** Where its back button goes. */
    val back: Back,
) {
    sealed interface Back {
        /** The folder's files, in the tab it is shown in. */
        data object Files : Back
        /** Another of the chat's tabs, which was open when a chip opened it. */
        data class Tab(val tab: PanelTab) : Back
        /** The chat alone: the panel was closed when a chip opened it. */
        data object Chat : Back

        val json: Map<String, Any?>
            get() = when (this) {
                Files -> mapOf("to" to "files")
                is Tab -> mapOf("to" to "tab", "tab" to tab.json)
                Chat -> mapOf("to" to "chat")
            }

        companion object {
            fun of(json: JSON?): Back? = when (json?.string("to")) {
                "files" -> Files
                "tab" -> PanelTab.of(json.obj("tab"))?.let(::Tab)
                "chat" -> Chat
                else -> null
            }
        }
    }

    val json: Map<String, Any?> get() = mapOf("tab" to tab.json, "bot_id" to botID, "back" to back.json)

    companion object {
        /** The tabs a chat shows this way. */
        fun shows(tab: PanelTab): Boolean = tab is PanelTab.File || tab is PanelTab.Change || tab == PanelTab.Diff

        fun of(json: JSON?): PanelDetail? {
            json ?: return null
            val tab = PanelTab.of(json.obj("tab")) ?: return null
            val back = Back.of(json.obj("back")) ?: return null
            return PanelDetail(tab, json.optionalString("bot_id"), back)
        }
    }
}

/** An order of tabs the user drags them into, alike on every device: a blank tab's rows, or a bot's tabs. */
class PanelOrder(val default: List<PanelTab>) {
    /** The saved order without the ids it doesn't know, and with the tabs it lacks after the ones they follow by default. */
    fun of(ids: List<String>): List<PanelTab> {
        val order = ids.distinct().mapNotNull { id -> default.firstOrNull { it.id == id } }.toMutableList()
        default.forEachIndexed { index, tab ->
            if (tab in order) return@forEachIndexed
            val previous = default.getOrNull(index - 1)
            order.add(if (previous == null) 0 else order.indexOf(previous) + 1, tab)
        }
        return order
    }

    companion object {
        val launcher = PanelOrder(
            listOf(
                PanelTab.Agents, PanelTab.SideChat.launcher, PanelTab.Files, PanelTab.Terminal.launcher, PanelTab.Diff, PanelTab.PullRequest,
                PanelTab.PullRequests, PanelTab.Actions, PanelTab.Linear, PanelTab.Ricrac, PanelTab.Media, PanelTab.Screen,
            ),
        )

        val bot = PanelOrder(
            listOf(PanelTab.Routines, PanelTab.Media, PanelTab.Pages, PanelTab.Agents, PanelTab.Screen, PanelTab.Memory, PanelTab.Files),
        )

        /** `order` with `tab` moved to `index` among the `shown` tabs without it: before the shown tab it lands before, or after the last one. */
        fun moving(order: List<PanelTab>, tab: PanelTab, index: Int, shown: List<PanelTab>): List<PanelTab> {
            val others = shown - tab
            val rest = order - tab
            if (rest.size == order.size || others.isEmpty()) return order
            val at = others.getOrNull(index.coerceAtLeast(0))?.let(rest::indexOf) ?: (rest.indexOf(others.last()) + 1)
            if (at < 0) return order
            return rest.toMutableList().apply { add(at, tab) }
        }
    }
}

/** The folder the panel looks into: the one the open thread works in, or the project's when a thread is about to start there. */
data class PanelTarget(
    /** What its tabs are kept under: the thread, or the draft. */
    val key: String,
    val serverID: String,
    val projectID: String,
    val threadID: String?,
    val name: String,
    /** It has a folder to look into: a draft without a project has none until its thread starts. */
    val hasFolder: Boolean,
    val repository: Boolean,
    /** The thread works in a worktree of its own. */
    val worktree: Boolean,
    /** The thread will start in a worktree that isn't made yet, so the folder is still the project's. */
    val awaitsWorktree: Boolean,
    /** The number of the pull request of the branch it works on, when there is one. */
    val pullRequest: Int?,
    /** The bot whose own screen it shows, on a server that gives each bot one. */
    val botScreen: String? = null,
) {
    /** The screen its Screen tab shows: a bot's own, or the server's. */
    val screenID: String get() = ScreenID.of(serverID, botScreen)

    /** What the server keeps the terminals under: the thread, or the draft whose thread takes them once it starts. */
    val terminalOwner: String get() = threadID ?: key

    /** Names the folder in a request to its server. */
    val request: Map<String, Any?>
        get() = buildMap {
            put("project_id", projectID)
            if (threadID != null) put("thread_id", threadID)
        }
}

/** A turn of the open thread that changed files. */
data class TurnChange(
    /** The item that ended the turn. */
    val id: String,
    val at: Double,
    val files: Int,
)

/** The lines of a file to show and select when its tab opens from a reply's chip, counted from 1. Each ask has its own `count`. */
data class CodeLines(val path: String, val first: Int, val last: Int, val count: Int)

/** The symbol a file is shown with, by what its name ends in. */
object FileSymbol {
    fun symbol(path: String): Symbol = when (path.substringAfterLast('/').let { if ('.' in it) it.substringAfterLast('.') else "" }.lowercase()) {
        "png", "jpg", "jpeg", "gif", "webp", "heic", "bmp", "tiff", "ico", "svg" -> Symbol.Image
        "mp4", "mov", "m4v", "webm" -> Symbol.CirclePlay
        "md", "markdown", "txt", "rst" -> Symbol.FileText
        "json", "yaml", "yml", "toml", "xml", "plist", "lock" -> Symbol.Braces
        "sh", "bash", "zsh", "fish" -> Symbol.Terminal
        "" -> Symbol.File
        else -> Symbol.Code
    }
}

/**
 * The panel beside the thread: whether it is open, the tabs each thread has in it, and what the
 * tabs of the open thread show. All of it is used on the main thread.
 */
class RightPanel {
    var store: AppStore? = null

    /** What the changes, files and file tabs show. */
    val content = PanelContent(this)

    /** What the pull request tabs show. */
    val pullRequests = PullRequestState(this)

    /** What the GitHub Actions tabs show. */
    val actions = ActionsState(this)

    private var openState by mutableStateOf(Preferences.bool("panel.open"))
    var isOpen: Boolean
        get() = openState
        set(value) {
            val old = openState
            val heldKeyboard = holdsKeyboard
            openState = value
            Preferences.set("panel.open", value)
            if (!value) change { tabs ->
                // Its way back to the chat would close the panel it is opened in next.
                val detail = tabs.detail?.takeIf { it.back == PanelDetail.Back.Chat }?.copy(back = homeBack) ?: tabs.detail
                tabs.copy(maximized = null, detail = detail)
            }
            if (value && !old) {
                showPullRequestIfBlank()
                if (tabs.active?.blankNumber != null) askLauncherFocus()
            }
            if (old && !value && heldKeyboard) store?.focusComposer()
        }

    /** Something in the panel has the focus. The panel's screen says. */
    var focusInside = false
    /** A keyboard with keys is attached. Without one, the composer taking the keyboard back would bring up the screen's. */
    var keyboardWithKeys = false
    private val holdsKeyboard: Boolean get() = isOpen && focusInside && keyboardWithKeys

    var tabsByKey by mutableStateOf(loadTabs())
        private set
    /** The turns of the open thread that changed files, the first one first. */
    var turns by mutableStateOf(emptyList<TurnChange>())
    /** Each thread's agents list, kept so that it is where it was left when the thread shows it again, by the key of its tabs. */
    private val agentLists = mutableMapOf<String, LazyListState>()
    /** The agent whose transcript shows in the thread's place, read only. */
    private var shownAgentState by mutableStateOf<String?>(null)
    var shownAgent: String?
        get() = shownAgentState
        private set(value) {
            shownAgentState = value
            store?.pageChanged()
        }

    /** The order of a blank tab's rows on every device, the hidden ones too. */
    val launcherOrder: List<PanelTab>
        get() = PanelOrder.launcher.of(store?.preferences?.strings(AccountPreferences.LAUNCHER) ?: emptyList())

    /** A bot's tabs in the order they were dragged into, alike for every bot and on every device, its screen too. */
    val botOrder: List<PanelTab>
        get() = PanelOrder.bot.of(store?.preferences?.strings(AccountPreferences.BOT_TABS) ?: emptyList())

    /** The tabs a bot shows: its screen only where it has one. */
    val botTabs: List<PanelTab>
        get() = botOrder.filter { it != PanelTab.Screen || store?.showsScreen == true }

    /** Counts up when a blank tab should take the keyboard. */
    var launcherFocus by mutableIntStateOf(0)
        private set
    private var launcherFocusAsked = false

    private fun askLauncherFocus() {
        launcherFocus += 1
        launcherFocusAsked = true
    }

    /** Whether the blank tab shown now was asked to take the keyboard, once. */
    fun takeLauncherFocus(): Boolean {
        val asked = launcherFocusAsked
        launcherFocusAsked = false
        return asked
    }

    /** Moves the row to `index` among the `shown` rows without it, and the hidden ones keep their places. */
    fun moveLauncherRow(tab: PanelTab, index: Int, shown: List<PanelTab>) {
        val order = PanelOrder.moving(launcherOrder, tab, index, shown)
        store?.preferences?.set(AccountPreferences.LAUNCHER, order.map { it.id })
    }

    /** Moves a bot's tab to `index` among the ones it shows, for every bot, and its screen keeps its place where it has none. */
    fun moveBotTab(tab: PanelTab, index: Int) {
        val order = PanelOrder.moving(botOrder, tab, index, botTabs)
        store?.preferences?.set(AccountPreferences.BOT_TABS, order.map { it.id })
    }

    private fun loadTabs(): Map<String, PanelTabs> {
        val saved = Preferences.string("panel.tabs")?.let(::parseJSON) ?: return emptyMap()
        return saved.mapNotNull { (key, value) -> (value as? JsonObject)?.let { key to PanelTabs.of(it) } }.toMap()
    }

    // Tabs

    private val key: String? get() = store?.panelTarget?.key

    /** The thread's tabs. There is always one: a blank one when none was opened. */
    val tabs: PanelTabs
        get() {
            var tabs = key?.let { tabsByKey[it] } ?: PanelTabs()
            store?.takeIf { it.selectedChat }?.let { store ->
                val fixed = if (store.selectedGroup != null) PanelTab.group else botTabs
                val active = tabs.active?.takeIf { it in fixed } ?: fixed.first()
                return tabs.copy(tabs = fixed, active = active)
            }
            tabs = tabs.copy(tabs = tabs.tabs.filter { tab -> tab.integration?.let { store?.isOn(it) != false } ?: true })
            store?.let { store ->
                val listed = store.panelTarget?.threadID?.let(store::anyThread)?.terminals ?: emptyList()
                tabs = tabs.syncingTerminals(listed - store.terminals.closed, store.terminals.seen)
            }
            if (tabs.active != null && tabs.active !in tabs.tabs) tabs = tabs.copy(active = null)
            if (tabs.tabs.isEmpty()) tabs = tabs.copy(tabs = listOf(PanelTab.Blank(0)))
            if (tabs.active == null) tabs = tabs.copy(active = tabs.tabs.first())
            return tabs
        }

    private fun change(change: (PanelTabs) -> PanelTabs) {
        val key = key ?: return
        val shown = this.tabs.active
        val heldKeyboard = holdsKeyboard
        val tabs = change(this.tabs).let { if (PanelTab.Agents in it.tabs) it else it.copy(visitedAgent = null) }
        val untouched = tabs.isBlank && tabs.scope == null && tabs.maximized == null
        tabsByKey = if (untouched) tabsByKey - key else tabsByKey + (key to tabs)
        Preferences.set("panel.tabs", jsonOf(tabsByKey.mapValues { it.value.json }).toString())
        val active = this.tabs.active
        if (!heldKeyboard || active == shown || launcherFocusAsked || takesKeyboard(active)) return
        // What had the keyboard went away with its tab.
        store?.focusComposerBesidePanel()
    }

    /** A side chat shown to be written in takes the keyboard for its own composer. */
    private fun takesKeyboard(tab: PanelTab?): Boolean = tab is PanelTab.SideChat && tab.threadID == store?.sideChats?.focusing

    /** The lines a file's tab is asked to show, until it has. */
    var fileLines by mutableStateOf<CodeLines?>(null)
        private set
    private var linesAsked = 0

    /**
     * Opens the file's tab, which shows and selects its lines from `line` to `endLine` when there are any. In a group chat it is in
     * the home folder of the member `botID`.
     */
    fun openFile(path: String, line: Int?, endLine: Int?, botID: String? = null) {
        linesAsked += 1
        fileLines = line?.let { CodeLines(path, it, maxOf(it, endLine ?: it), linesAsked) }
        if (store?.selectedChat == true) return openDetail(PanelTab.File(path), botID)
        open(PanelTab.File(path))
    }

    /** The file's tab has shown the lines it was asked to. */
    fun shownLines(lines: CodeLines) {
        if (fileLines == lines) fileLines = null
    }

    /** Shows the tab, opening it and the panel when they aren't. It takes the place of the blank tab it is opened from. */
    fun open(tab: PanelTab) {
        if (store?.selectedChat == true && PanelDetail.shows(tab)) return openDetail(tab)
        change { tabs ->
            val list = tabs.tabs.toMutableList()
            val blank = list.indexOfFirst { it == tabs.active && it.blankNumber != null }.takeIf { it >= 0 }
            when {
                tab in list -> if (blank != null) list.removeAt(blank)
                blank != null -> list[blank] = tab
                else -> list.add(tab)
            }
            tabs.copy(tabs = list, active = tab)
        }
        isOpen = true
    }

    /** A thread with a pull request is most likely looked into for it, so a panel that opens on its blank tab shows it. */
    fun showPullRequestIfBlank() {
        val store = store ?: return
        if (!tabs.isBlank || store.panelTarget?.pullRequest == null || store.pullRequestsUnavailable != null) return
        open(PanelTab.PullRequest)
    }

    /** Adds a blank tab, which takes the keyboard so that a row's letter opens the row. A hidden panel that only has its blank tab just opens. */
    fun openBlank() {
        if (store?.selectedChat == true) return run { isOpen = true }
        askLauncherFocus()
        if (!isOpen && tabs.isBlank) {
            isOpen = true
            return
        }
        change { tabs ->
            val tab = PanelTab.Blank((tabs.tabs.mapNotNull { it.blankNumber }.maxOrNull() ?: -1) + 1)
            tabs.copy(tabs = tabs.tabs + tab, active = tab)
        }
        isOpen = true
    }

    /** The tab a chat shows its files and changes in: a bot's Files, a group chat's Members. */
    val detailHome: PanelTab get() = if (store?.selectedGroup != null) PanelTab.Members else PanelTab.Files

    /** Where a chat's file or change goes back to once the panel it was opened in is closed. */
    private val homeBack: PanelDetail.Back get() = detailHome.let { if (it == PanelTab.Files) PanelDetail.Back.Files else PanelDetail.Back.Tab(it) }

    /** Shows a file or a change in the chat's tab for them. Its back button goes where the user was: the folder it was opened from, the tab that was open, or the chat. */
    fun openDetail(tab: PanelTab, botID: String? = null) {
        val home = detailHome
        val wasOpen = isOpen
        change { tabs ->
            val shown = tabs.detail
            val active = tabs.active
            val back = when {
                shown != null && wasOpen && active == home -> shown.back
                !wasOpen -> PanelDetail.Back.Chat
                active != null && (active != home || home != PanelTab.Files) -> PanelDetail.Back.Tab(active)
                else -> PanelDetail.Back.Files
            }
            // A file opened from a group member's change stays in that member's folder.
            val owner = botID ?: shown?.botID?.takeIf { active == home }
            tabs.copy(active = home, detail = PanelDetail(tab, owner, back))
        }
        isOpen = true
    }

    /** Leaves the file or the change for where its back button goes. */
    fun goBack() {
        val detail = tabs.detail ?: return
        val back = detail.back
        change { it.copy(detail = null, active = (back as? PanelDetail.Back.Tab)?.tab ?: it.active) }
        if (back == PanelDetail.Back.Chat) isOpen = false
        if (back == PanelDetail.Back.Files && detailHome == PanelTab.Files) detail.tab.path?.let(content::revealInFiles)
    }

    /** Leaves the file or the change for the folder's files, with the file's folder open, or for a group chat's members. */
    fun showFiles() {
        val detail = tabs.detail ?: return
        change { it.copy(detail = null) }
        if (detailHome == PanelTab.Files) detail.tab.path?.let(content::revealInFiles)
    }

    /** Shows the tab. A chat's tab that shows a file or a change goes back to what it shows itself. */
    fun activate(tab: PanelTab) {
        if (store?.selectedChat == true && tab == tabs.active && tabs.detail != null) return showFiles()
        change { it.copy(active = tab) }
    }

    /** Moves the tab to `index` among the others. The active tab stays the active one. */
    fun moveTab(tab: PanelTab, index: Int) = change { it.moving(tab, index) }

    /** Shows the tab `offset` places from the active one, wrapping around the ends. */
    fun activate(offset: Int) {
        val tabs = tabs
        val active = tabs.active ?: return
        val index = tabs.tabs.indexOf(active)
        if (!isOpen || tabs.tabs.size <= 1 || index < 0) return
        val count = tabs.tabs.size
        activate(tabs.tabs[((index + offset) % count + count) % count])
    }

    /** Closes the tab. The one beside it is shown in its place. A terminal's goes once its shell has ended. */
    fun close(tab: PanelTab) {
        if (store?.selectedChat == true) return
        if (tab is PanelTab.Terminal) return store?.terminals?.close(tab.terminalID, store?.panelTarget) ?: Unit
        change { tabs ->
            val index = tabs.tabs.indexOf(tab)
            if (index < 0) return@change tabs
            val list = tabs.tabs.toMutableList().apply { removeAt(index) }
            val active = if (tabs.active != tab) tabs.active else list.getOrNull(minOf(index, list.size - 1))
            tabs.copy(tabs = list, active = active)
        }
        content.forget(tab)
        onClosed?.invoke(tab)
        closedSideChats(listOf(tab))
    }

    /** Takes the server's screen out of the panel, to be shown elsewhere. The panel goes with it when that was all it had. */
    fun removeScreen() {
        close(PanelTab.Screen)
        if (isOpen && tabs.isBlank) isOpen = false
    }

    /** Shows `new` in the place of `old`, or only shows it where it is already open. */
    fun replace(old: PanelTab, new: PanelTab) {
        change { it.replacing(old, new) }
        content.forget(old)
    }

    /** What else a closed tab lets go of, as the tabs' contents. */
    var onClosed: ((PanelTab) -> Unit)? = null

    fun closeOthers(tab: PanelTab) {
        val others = tabs.tabs - tab
        change { it.copy(tabs = listOf(tab), active = tab) }
        closedSideChats(others)
        closedTerminals(others)
    }

    fun closeAll() {
        val closed = tabs.tabs
        change { it.copy(tabs = emptyList(), active = null) }
        closedSideChats(closed)
        closedTerminals(closed)
    }

    /** The terminals of tabs closed together end without asking. */
    private fun closedTerminals(tabs: List<PanelTab>) {
        val target = store?.panelTarget
        for (tab in tabs) if (tab is PanelTab.Terminal) store?.terminals?.close(tab.terminalID, target, force = true)
    }

    /** A side chat whose tab closed before anything was sent in it is dropped. */
    private fun closedSideChats(tabs: List<PanelTab>) {
        for (tab in tabs) if (tab is PanelTab.SideChat) store?.sideChats?.closed(tab.threadID)
    }

    /** Closes the side chat's tab, in whichever thread's panel it is, once it is gone. */
    fun dropSideChat(id: String) = dropEverywhere(PanelTab.SideChat(id))

    /** Takes the terminal's tab away, in whichever thread's panel it is, once the terminal is gone. */
    fun dropTerminal(id: String) = dropEverywhere(PanelTab.Terminal(id))

    private fun dropEverywhere(tab: PanelTab) {
        val dropped = tabsByKey.mapValues { (_, tabs) ->
            if (tab !in tabs.tabs) return@mapValues tabs
            val index = tabs.tabs.indexOf(tab)
            val list = tabs.tabs - tab
            tabs.copy(tabs = list, active = if (tabs.active != tab) tabs.active else list.getOrNull(minOf(index, list.size - 1)))
        }
        if (dropped == tabsByKey) return
        tabsByKey = dropped
        Preferences.set("panel.tabs", jsonOf(tabsByKey.mapValues { it.value.json }).toString())
    }

    /** What closing the active tab does while the panel is open: closes its tab, or hides it when all it has is a blank one. */
    fun closeActive(): Boolean {
        if (!isOpen) return false
        val tabs = tabs
        val active = tabs.active
        if (tabs.isBlank || active == null || store?.selectedChat == true) {
            isOpen = false
            return true
        }
        close(active)
        return true
    }

    /** The panel covers the thread, so the window shows the sidebar and the panel. */
    val isMaximized: Boolean get() = isOpen && tabs.maximized == true

    /** A panel that has no folder to show stays beside the thread. */
    val canMaximize: Boolean get() = isOpen && key != null

    fun toggleMaximized() {
        if (!canMaximize) return
        val maximized = !isMaximized
        change { it.copy(maximized = if (maximized) true else null) }
        // The composer is behind the panel now, and must not take what is typed.
        if (maximized) Platform.endEditing()
    }

    /** The tabs a draft had go to the thread it became. */
    fun move(from: String, to: String) {
        val tabs = tabsByKey[from] ?: return
        tabsByKey = tabsByKey - from + (to to tabs)
        content.moved(from)
        onMoved?.invoke(from)
    }

    /** What else follows a draft's tabs to its thread. */
    var onMoved: ((String) -> Unit)? = null

    fun agentList(key: String): LazyListState = agentLists.getOrPut(key) { LazyListState() }

    fun forget(key: String) {
        tabsByKey = tabsByKey - key
        agentLists.remove(key)
    }

    /** The terminals open in the tabs kept under the key. */
    fun terminals(key: String): List<String> =
        tabsByKey[key]?.tabs.orEmpty().mapNotNull { (it as? PanelTab.Terminal)?.terminalID?.takeIf(String::isNotEmpty) }

    // Agents

    /** Shows what the agent did that the tool call started in the thread's place, read only. On a phone the panel it was opened from goes away. */
    fun showAgent(id: String) {
        val store = store ?: return
        val threadID = store.transcript.threadID ?: return
        leaveAgent()
        shownAgent = id
        store.agentTranscript.begin(threadID, live = store.transcript.live)
        agentsChanged()
        store.core.send("open_agent", json("thread_id" to threadID, "agent_id" to id))
        if (Platform.panelCoversThread) isOpen = false
    }

    /** The agent opened last from the agents tab. */
    val visitedAgent: String? get() = tabs.visitedAgent

    /** Marks the agent as the one opened last, before it is opened and the tabs may be another thread's. */
    fun visit(agentID: String) {
        change { it.copy(visitedAgent = agentID) }
    }

    /** Goes back from the agent shown to the thread. */
    fun showAgents() {
        val store = store ?: return
        if (shownAgent == null) return
        leaveAgent()
        shownAgent = null
        store.agentTranscript.threadID?.let { store.core.send("close_agent", json("thread_id" to it)) }
        store.agentTranscript.begin(null)
    }

    private fun leaveAgent() {
        val store = store ?: return
        val agentID = shownAgent ?: return
        val threadID = store.agentTranscript.threadID ?: return
        store.agentTranscript.leave { store.keepPlace(it, threadID, agentID) }
    }

    /** The shown agent's transcript says that it works for as long as it does. */
    fun agentsChanged() {
        val store = store ?: return
        val agent = store.agents.firstOrNull { it.id == shownAgent } ?: return
        store.agentTranscript.changeActivity(Activity(running = agent.working, startedAt = agent.startedAt))
    }

    // Diff

    /** What the diff tab shows: what was chosen, or the turn's work as far as it is known. */
    fun scope(target: PanelTarget): DiffScope {
        tabs.scope?.let { if (canShow(it, target)) return it }
        return if (target.worktree) DiffScope.Branch else DiffScope.Uncommitted
    }

    /** A turn that is no longer known, or a pull request the folder no longer has, isn't shown. */
    private fun canShow(scope: DiffScope, target: PanelTarget): Boolean = when (scope) {
        is DiffScope.Turn -> turns.any { it.id == scope.itemID }
        is DiffScope.PullRequest -> scope.number == target.pullRequest || scope.number == shownPullRequestNumber
        else -> true
    }

    /** The number of the pull request the pull request tab last read. */
    var shownPullRequestNumber: Int? = null

    fun choose(scope: DiffScope) = change { it.copy(scope = scope) }

    /** The file of the diff to bring into view, and a count that goes up with every request. */
    var reveal by mutableStateOf<Pair<String, Int>?>(null)
        private set

    /** Opens the diff tab on `scope`, with the file at `path` in view. */
    fun showDiff(scope: DiffScope? = null, revealing: String? = null) {
        scope?.let(::choose)
        revealing?.let { reveal = it to ((reveal?.second ?: 0) + 1) }
        open(PanelTab.Diff)
    }

    /** Opens what the turn changed in the file in a tab of its own. A file has one such tab, which shows the turn that was asked for last. */
    fun showChange(turn: String, path: String) {
        val tab = PanelTab.Change(turn, path)
        change { tabs ->
            val index = tabs.tabs.indexOfFirst { it.id == tab.id }
            if (index < 0 || tabs.tabs[index] == tab) return@change tabs
            content.forget(tabs.tabs[index])
            onClosed?.invoke(tabs.tabs[index])
            tabs.copy(tabs = tabs.tabs.toMutableList().apply { this[index] = tab })
        }
        open(tab)
    }

    /** What the diff's menu and a change's tab call the turn. */
    fun nameOfTurn(id: String): String {
        val turn = turns.firstOrNull { it.id == id } ?: return "Earlier Turn"
        return if (turn.id == turns.lastOrNull()?.id) "Latest Turn" else "Turn at ${Time.stamp(turn.at)}"
    }

    /** The highlighting of what a request answered with has arrived. */
    var onColour: ((request: Long, file: Int, lines: List<IntArray>) -> Unit)? = null

    fun colour(request: Long, file: Int, lines: List<IntArray>) {
        content.colour(request, file, lines)
        onColour?.invoke(request, file, lines)
    }
}
