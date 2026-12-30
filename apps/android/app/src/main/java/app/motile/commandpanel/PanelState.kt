package app.motile.commandpanel

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import app.motile.core.AppStore
import app.motile.core.Appearance
import app.motile.core.BotInfo
import app.motile.core.capitalizedFirst
import app.motile.core.ChipFile
import app.motile.core.ContentOptions
import app.motile.core.CustomSnooze
import app.motile.core.FoundContents
import app.motile.core.FoundPaths
import app.motile.core.GroupInfo
import app.motile.core.MessageMatch
import app.motile.core.PanelRanking
import app.motile.core.PanelAnswer
import app.motile.core.ChipQuote
import app.motile.core.askPanel
import app.motile.core.stopAsking
import app.motile.core.startNewThread
import app.motile.core.openQuote
import app.motile.core.SettingsEntry
import app.motile.core.SettingsSection
import app.motile.core.lightFound
import app.motile.core.panelPicked
import app.motile.core.rankPanel
import app.motile.core.searchContents
import app.motile.core.searchPaths
import app.motile.core.searchedFolder
import app.motile.panel.FileSymbol
import app.motile.core.FolderListing
import app.motile.core.GitHubState
import app.motile.core.PanelPage
import app.motile.core.Project
import app.motile.core.ServerPath
import app.motile.core.openFind
import app.motile.core.ProjectImage
import app.motile.core.Repo
import app.motile.core.RestartWhen
import app.motile.core.Server
import app.motile.core.ThreadInfo
import app.motile.core.Time
import app.motile.core.coreError
import app.motile.platform.Platform
import app.motile.platform.Symbol
import app.motile.settings.offlineWord
import app.motile.sidebar.snoozeSuggestions
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import app.motile.core.rememberedNewBot
import app.motile.core.botServers
import app.motile.core.createBot
import app.motile.core.openNewBot
import app.motile.core.openNewGroup
import app.motile.core.selectedChat
import app.motile.core.setMuted
import app.motile.core.openBotSettings
import app.motile.core.openPage
import app.motile.core.updateGroup
import app.motile.core.openGroupSettings
import app.motile.panel.PanelTab

/**
 * The command panel's pages, what is typed, the highlight and the folders browsed, and what each
 * page offers. Pages are pushed on `pages`; outside a stack the store is told the one in front.
 */
internal class PanelState(start: PanelPage, private val store: AppStore, private val scope: CoroutineScope, val inStack: Boolean) {
    val pages = mutableStateListOf(start)
    /** What each page under the last one showed when the next was pushed over it. */
    private val under = mutableListOf<ShownPage>()
    /** The page left last, which still shows as it slides away. */
    private var gone: Pair<PanelPage, ShownPage>? = null
    var query by mutableStateOf("")
        private set
    var highlighted by mutableIntStateOf(0)
    /** Whether the keys have moved the highlight. A finger picks without one. */
    var steered by mutableStateOf(false)
        private set
    /** The folders under the path typed on the folder page. Missing while they are asked for. */
    var listing by mutableStateOf<FolderListing?>(null)
        private set
    /** The images that fit the search on the icon page. Missing while they are asked for. */
    var images by mutableStateOf<List<ProjectImage>?>(null)
        private set
    var browseError by mutableStateOf<String?>(null)
        private set
    private var browsesAsked = 0
    private var browsesAnswered = 0
    var copied by mutableStateOf(false)
        private set
    /** The last move pushed a page rather than went back. */
    var forward by mutableStateOf(true)
        private set
    /** What closes the panel in a stack: leaves it for the page it was pushed from. */
    var leave: () -> Unit = {}
    /** The panel's number with the core, which ranks what it offers. */
    private val session = ++sessions
    /** What the core ranked for the page, kept while it ranks what is typed since. */
    var ranking by mutableStateOf<PanelRanking?>(null)
        private set
    /** The files whose paths fit the search on Go to File. Missing while they are asked for. */
    var paths by mutableStateOf<FoundPaths?>(null)
        private set
    /** The lines of the files that fit the search on Search Project Contents. */
    var contents by mutableStateOf<FoundContents?>(null)
        private set
    var options by mutableStateOf(ContentOptions())
        private set
    /** A server is asked for what is listed, and hasn't answered yet. */
    var waiting by mutableStateOf(false)
        private set
    /** The question asked last on Ask AI, and what came for it so far. */
    var asked by mutableStateOf<String?>(null)
        private set
    var answer by mutableStateOf<PanelAnswer?>(null)
        private set
    var askedAt = 0.0
        private set
    /** Puts the keyboard away, so that it doesn't cover what is found. */
    var dismissKeyboard: () -> Unit = {}

    val page: PanelPage get() = pages.lastOrNull() ?: PanelPage.Commands

    // Moving

    fun type(new: String) {
        if (new == query) return
        query = new
        highlighted = startIndex
        if (store.panelNotice != null) store.panelNotice = null
        if (store.projectTaken != null) store.projectTaken = null
        browse()
        rank()
    }

    fun changeOptions(new: ContentOptions) {
        if (new == options) return
        options = new
        browse()
    }

    fun open(page: PanelPage) {
        forward = true
        under.add(now(this.page))
        pages.add(page)
        arrive()
    }

    /** Goes back to the page before, which shows what it did when it was left. */
    fun back() {
        if (pages.size <= 1) return
        forward = false
        gone = page to now(page)
        val left = pages.removeAt(pages.lastIndex)
        arrive(from = left, to = under.removeAt(under.lastIndex))
    }

    private fun now(page: PanelPage) = ShownPage(query, ranking, asked, answer, sections(page))

    /** What the page shows, or showed when it went under another or was left. */
    fun shown(page: PanelPage): ShownPage {
        if (page == this.page) return now(page)
        under.getOrNull(pages.dropLast(1).lastIndexOf(page))?.let { return it }
        return gone?.takeIf { it.first == page }?.second ?: now(page)
    }

    /** Starts over on the page the store opened the panel on. */
    fun restart(page: PanelPage) {
        forward = true
        under.clear()
        pages.clear()
        pages.add(page)
        arrive()
    }

    fun close() {
        if (!inStack) return store.closePanel()
        leave()
    }

    /** Moves between the repositories and what GitHub still needs as the server's answer changes. */
    fun followGitHub() {
        val replaced = when (val page = page) {
            is PanelPage.GitHub -> if (store.github[page.serverID] != GitHubState.Ready) PanelPage.GitHubSetup(page.serverID) else null
            is PanelPage.GitHubSetup -> if (store.github[page.serverID] == GitHubState.Ready) PanelPage.GitHub(page.serverID) else null
            else -> null
        } ?: return
        pages[pages.lastIndex] = replaced
        arrive()
    }

    /** Starts the page anew. Back `from` Ask AI, the search it was opened with is there again. */
    fun arrive(from: PanelPage? = null, to: ShownPage? = null) {
        stopAsking()
        if (!inStack) store.goToPanelPage(page)
        store.panelNotice = null
        store.projectTaken = null
        copied = false
        listing = null
        images = null
        paths = null
        contents = null
        browseError = null
        asked = null
        answer = null
        val page = page
        val start = if (page is PanelPage.Folder) "~/" else (from as? PanelPage.Ask)?.question ?: ""
        when (page) {
            is PanelPage.GitHub -> store.loadRepos(page.serverID)
            is PanelPage.Sources -> if (store.github[page.serverID] == GitHubState.Ready) store.loadRepos(page.serverID)
            else -> Unit
        }
        query = start
        ranking = to?.takeIf { it.query == start }?.ranking
        highlighted = startIndex
        browse()
        rank()
        if (page is PanelPage.Ask) ask(page.question)
    }

    /** Asks the core to rank what the page offers for the search, with the chats. */
    private fun rank() {
        val page = page
        if (!ranks(page)) return
        val items = offered(page).map { it.json }
        val current = store.selectedBot?.id ?: store.selectedGroup?.id ?: store.selectedThread?.id
        store.rankPanel(session, query, items, if (page == PanelPage.Commands) "recent" else "all", current)
    }

    /** Takes what the core ranked, when it is for this panel and what is typed now. The highlight starts over for a new search. */
    fun ranked(new: PanelRanking) {
        if (new.session != session || new.query != query || !ranks(page)) return
        val fresh = ranking?.query != new.query
        ranking = new
        if (fresh) highlighted = startIndex
    }

    /** Runs the selectable row at `number`, from 1. */
    fun runNumber(number: Int) {
        val item = sections(page).flatMap { it.items }.firstOrNull { it.selectable && it.index == number - 1 } ?: return
        run(item)
    }

    /** Tab asks AI what is searched for, and on the folder page goes into the highlighted folder, as Enter does. Whether the page takes it. */
    fun complete(): Boolean {
        if (ranks(page)) {
            openAsk()
            return true
        }
        if (page is PanelPage.Ask) return true
        if (page !is PanelPage.Folder) return false
        val item = sections(page).flatMap { it.items }.firstOrNull { it.index == highlighted && it.selectable } ?: return true
        if (item.keepsOpen) run(item)
        return true
    }

    fun steer(step: Int) {
        val count = sections(page).flatMap { it.items }.count { it.selectable }
        highlighted = if (steered) (highlighted + step).coerceIn(0, maxOf(0, count - 1)) else maxOf(0, startIndex)
        steered = true
    }

    /**
     * The highlight starts on the first project, past "No project", or on the appearance chosen. On Ask AI
     * a question that is typed has it on no row, so that Return asks it.
     */
    private val startIndex: Int
        get() {
            val asks = page is PanelPage.Ask
            if (asks && (typed.isNotEmpty() || answer?.firstActs == true)) return -1
            val items = sections(page).flatMap { it.items }
            val first = if (page == PanelPage.Appearance) items.firstOrNull { it.note != null } else items.firstOrNull { it.selectable && (asks || !it.oneLine) }
            return first?.index ?: 0
        }

    /** Return in the search field: asks the question typed, unless the keys chose a row since, or runs the highlighted row. */
    fun submit() {
        if (page !is PanelPage.Ask) return runHighlighted()
        if (typed.isNotEmpty() && highlighted < 0) return ask(typed)
        if (typed.isNotEmpty() || steered) runHighlighted()
    }

    private fun runHighlighted() {
        val item = sections(page).flatMap { it.items }.firstOrNull { it.index == highlighted } ?: return
        run(item)
    }

    fun run(item: PanelItem) {
        if (!item.selectable) return
        if (ranks(page) && query.isNotBlank()) store.panelPicked(query, item.id)
        if (!item.keepsOpen) close()
        item.action()
    }

    /**
     * Asks for the folders under the typed path, the images, the files or the lines that fit the
     * search. Placeholders take the place of what is shown when the answer takes a while, but the
     * lines, which stay while their search says it goes on.
     */
    private fun browse() {
        if (!lists(page)) return
        browsesAsked += 1
        val asked = browsesAsked
        val folder = store.searchedFolder
        when (val page = page) {
            is PanelPage.Folder -> store.browse(page.serverID, query) { result -> answered(asked, result) { listing = it } }
            is PanelPage.Icon -> {
                val project = store.project(page.projectID) ?: return
                store.images(project, query) { result -> answered(asked, result) { images = it } }
            }
            PanelPage.Files -> {
                folder ?: return
                store.searchPaths(folder, query) { result -> answered(asked, result) { paths = it } }
            }
            PanelPage.Contents -> {
                if (folder == null || query.isEmpty()) {
                    browsesAnswered = asked
                    waiting = false
                    contents = null
                    browseError = null
                    return
                }
                store.searchContents(folder, query, options) { result -> answered(asked, result) { contents = it } }
            }
            else -> return
        }
        waiting = true
        scope.launch {
            delay(if (page == PanelPage.Files || page == PanelPage.Contents) 400 else 150)
            if (asked != browsesAsked || browsesAnswered >= asked || page == PanelPage.Contents) return@launch
            listing = null
            images = null
            paths = null
            browseError = null
        }
    }

    /** Keeps what the server answered, unless something was asked for since. */
    private fun <Found> answered(asked: Int, result: Result<Found>, keep: (Found?) -> Unit) {
        if (asked != browsesAsked) return
        browsesAnswered = asked
        waiting = false
        result.onSuccess {
            keep(it)
            browseError = null
        }
        result.onFailure {
            keep(null)
            browseError = result.coreError?.message ?: it.message
        }
    }

    /** Whether the page lists what a server answers as the search changes. */
    fun lists(page: PanelPage): Boolean =
        page is PanelPage.Folder || page is PanelPage.Icon || page == PanelPage.Files || page == PanelPage.Contents

    /** Whether the core ranks what the page offers, with the chats. */
    fun ranks(page: PanelPage): Boolean = page == PanelPage.Commands || page == PanelPage.Threads

    // Asking AI

    val typed: String get() = query.trim()

    val asking: Boolean get() = asked != null && answer?.running != false

    /** Asks what is typed on a page of its own, or shows what can be asked. */
    fun openAsk() = open(PanelPage.Ask(if (typed.startsWith(">")) "" else typed))

    fun ask(question: String) {
        if (question.isEmpty()) return
        query = ""
        asked = question
        askedAt = Time.now()
        answer = null
        highlighted = startIndex
        dismissKeyboard()
        store.askPanel(session, question, offered(PanelPage.Commands).filter { it.item.id != ASK }.map { it.json })
    }

    /** Stops the question that runs, which goes back in the field unless another is typed. */
    fun stopAsking() {
        if (!asking) return
        store.stopAsking()
        if (typed.isEmpty()) query = asked ?: ""
        asked = null
        answer = null
        highlighted = startIndex
    }

    /** Shows what came for the question. The row the keys moved to stays chosen where it goes. */
    fun answered(new: PanelAnswer) {
        if (page !is PanelPage.Ask || new.session != session || new.question != asked) return
        val chosen = if (steered && highlighted > startIndex) rows().firstOrNull { it.second.index == highlighted }?.first else null
        answer = new
        highlighted = chosen?.let { place -> rows().firstOrNull { it.first == place }?.second?.index } ?: startIndex
    }

    /** The page's selectable rows, each by its section and its key. */
    private fun rows(): List<Pair<String, PanelItem>> =
        sections(page).flatMap { section -> section.items.filter { it.selectable }.map { "${section.title}/${it.key}" to it } }

    /** A row that asks AI, under a search that found nothing or reads like a question. */
    private fun askSection(found: List<PanelSection>): PanelSection? {
        if (ranking == null || typed.isEmpty() || typed.startsWith(">")) return null
        val empty = found.all { it.items.isEmpty() }
        if (!empty && typed.split(Regex("\\s+")).size < 3) return null
        val item = PanelItem("ask-typed", "Ask AI", "“$typed”", PanelIcon.Glyph(Symbol.Sparkles), keepsOpen = true) { openAsk() }
        return PanelSection("Ask", listOf(item))
    }

    private val askSections: List<PanelSection>
        get() {
            val asked = asked ?: return listOf(PanelSection("Try Asking", examples.map { example ->
                PanelItem(example, example, "", icon = null, keepsOpen = true) { ask(example) }.apply { oneLine = true }
            }))
            val found = answer?.let { rankedSections(it.sections, PanelPage.Commands, wraps = true) }?.filter { it.items.isNotEmpty() } ?: emptyList()
            if (asking) return found
            val thread = PanelItem("ask-thread", "Ask in a New Thread", "Opens with your question, ready to send", PanelIcon.Glyph(Symbol.SquarePen)) {
                store.startNewThread(asking = asked)
            }
            if (answer?.phase == PanelAnswer.Phase.Failed) {
                val again = PanelItem("ask-again", "Try Again", "", PanelIcon.Glyph(Symbol.RotateCw), keepsOpen = true) { ask(asked) }.apply { oneLine = true }
                return listOf(PanelSection("", listOf(again, thread)))
            }
            return found + PanelSection(if (found.isEmpty()) "Nothing Found" else "Not What You Meant?", listOf(thread))
        }

    // What is shown

    fun title(page: PanelPage): String = when (page) {
        PanelPage.Commands -> "Commands"
        is PanelPage.Ask -> "Ask AI"
        PanelPage.Projects -> "New Thread"
        PanelPage.DraftProject -> "Project"
        PanelPage.Threads -> "Go To"
        PanelPage.Servers, is PanelPage.Sources -> "Add Project"
        is PanelPage.NewProject -> "New Project"
        is PanelPage.GitHub -> "Your GitHub"
        is PanelPage.GitHubSetup -> "GitHub"
        is PanelPage.Folder -> "Local Folder"
        is PanelPage.Icon -> "Project Icon"
        PanelPage.NewBot -> "New Bot"
        PanelPage.Files -> "Go to File"
        PanelPage.Contents -> "Search Contents"
        PanelPage.Appearance -> "Appearance"
        is PanelPage.Snooze -> "Snooze Until"
        is PanelPage.SnoozeDate -> "Pick a Date"
    }

    fun prompt(page: PanelPage): String = when (page) {
        PanelPage.Commands -> "Search chats and commands"
        is PanelPage.Ask -> "Ask about threads or settings"
        PanelPage.Projects -> "Start a thread in"
        PanelPage.DraftProject -> "Search projects"
        PanelPage.Threads -> "Go to a chat or thread"
        PanelPage.Servers -> "Add a project on"
        is PanelPage.Sources -> "Add a project"
        is PanelPage.NewProject -> "Project name"
        is PanelPage.GitHub -> "Search your repositories"
        is PanelPage.GitHubSetup -> "Set up GitHub"
        is PanelPage.Folder -> "Path on ${serverName(page.serverID)}"
        is PanelPage.Icon -> "Search the images in ${store.project(page.projectID)?.name ?: "the project"}"
        PanelPage.NewBot -> "Bot name"
        PanelPage.Files -> "Search files by name"
        PanelPage.Contents -> "Search in files"
        PanelPage.Appearance -> "Choose an appearance"
        is PanelPage.Snooze -> "Try 4 pm, 2 days or Feb 9"
        is PanelPage.SnoozeDate -> ""
    }

    /** What a server refused, or why it couldn't list the repositories again. */
    fun notice(page: PanelPage): String? {
        if (page !is PanelPage.GitHub || store.repos[page.serverID] == null) return store.panelNotice
        return store.panelNotice ?: store.repoErrors[page.serverID]
    }

    /** What an empty page says, nothing while what it lists is still on its way. */
    fun emptyText(page: PanelPage): String? = when (page) {
        is PanelPage.Folder -> browseError ?: "No folders found"
        is PanelPage.Icon -> browseError ?: "No images found"
        is PanelPage.Ask -> null
        is PanelPage.GitHub -> store.repoErrors[page.serverID] ?: "No repository found"
        PanelPage.Commands, PanelPage.Threads -> when {
            ranking == null -> null
            page == PanelPage.Commands -> "No matching commands."
            else -> "Nothing found"
        }
        PanelPage.Files -> when {
            store.searchedFolder == null -> NO_FOLDER
            browseError != null -> browseError
            query.isEmpty() -> "No files found."
            else -> "No matching files."
        }
        PanelPage.Contents -> when {
            store.searchedFolder == null -> NO_FOLDER
            query.isEmpty() -> "Type to search across your project."
            browseError != null -> browseError
            contents == null -> null
            else -> "No results found."
        }
        else -> "Nothing found"
    }

    /** Whether there is something to type in: Go to File and Search Project Contents need a folder to search. */
    fun canType(page: PanelPage): Boolean = (page != PanelPage.Files && page != PanelPage.Contents) || store.searchedFolder != null

    /** What the search through the files' contents found, or that it goes on. */
    val contentStatus: ContentStatus?
        get() {
            if (page != PanelPage.Contents || query.isEmpty() || store.searchedFolder == null) return null
            if (waiting) return ContentStatus.Searching
            val found = contents ?: return null
            if (found.invalidRegex) return ContentStatus.InvalidRegex
            val results = "${found.matches}${if (found.truncated) "+" else ""} ${if (found.matches == 1 && !found.truncated) "result" else "results"}"
            val files = found.files.size
            return ContentStatus.Counted("$results in $files ${if (files == 1) "file" else "files"}")
        }

    // What is offered

    fun sections(page: PanelPage): List<PanelSection> {
        var narrows = true
        val sections = when (page) {
            PanelPage.Projects -> listOf(
                PanelSection("Without a Project", noProjectItems { store.startNewThread(it) }),
                PanelSection("Projects", projectItems { store.startNewThread(it) } + addProject),
            )
            PanelPage.DraftProject -> listOf(
                PanelSection("Without a Project", noProjectItems { store.setNewThreadProject(it.id) }),
                PanelSection("Projects", projectItems { store.setNewThreadProject(it.id) } + addProject),
            )
            PanelPage.Commands, PanelPage.Threads -> {
                narrows = false
                val found = ranking?.let { rankedSections(it.sections, page) } ?: emptyList()
                found + listOfNotNull(askSection(found))
            }
            is PanelPage.Ask -> {
                narrows = false
                askSections
            }
            PanelPage.Files -> {
                narrows = false
                listOf(PanelSection(folderName, fileItems))
            }
            PanelPage.Contents -> {
                narrows = false
                listOf(PanelSection(folderName, contentItems))
            }
            PanelPage.Appearance -> listOf(PanelSection("Appearance", appearanceItems))
            is PanelPage.Snooze -> {
                narrows = false
                listOf(PanelSection("Snooze Until", snoozeItems(page.snooze)))
            }
            is PanelPage.SnoozeDate -> emptyList()
            PanelPage.Servers -> listOf(PanelSection("Servers", serverItems))
            is PanelPage.Sources -> {
                val title = if (store.servers.size > 1) "Add Project on ${serverName(page.serverID)}" else "Add Project"
                listOf(PanelSection(title, sourceItems(page.serverID)))
            }
            is PanelPage.NewProject -> {
                narrows = false
                listOfNotNull(PanelSection("New Project", listOf(newProject(page.serverID))), takenSection(page.serverID))
            }
            is PanelPage.GitHub -> {
                narrows = false
                listOf(PanelSection("Your GitHub", repoItems(page.serverID)))
            }
            is PanelPage.GitHubSetup -> {
                val name = serverName(page.serverID)
                val missing = store.github[page.serverID] == GitHubState.Missing
                val title = if (missing) "GitHub's gh isn't installed on $name" else "GitHub isn't signed in on $name"
                listOf(PanelSection(title, setupItems(page.serverID)))
            }
            is PanelPage.Folder -> {
                narrows = false
                listOf(PanelSection("Folders on ${serverName(page.serverID)}", folderItems(page.serverID)))
            }
            PanelPage.NewBot -> {
                narrows = false
                listOf(PanelSection("New Bot", newBotItems))
            }
            is PanelPage.Icon -> {
                narrows = false
                listOf(PanelSection("Icon for ${store.project(page.projectID)?.name ?: "the project"}", iconItems(page.projectID)))
            }
        }
        var index = 0
        return sections.mapNotNull { section ->
            val items = if (narrows) section.items.filter(::matches) else section.items
            if (items.isEmpty()) return@mapNotNull null
            for (item in items) {
                if (!item.selectable) continue
                item.index = index
                index += 1
            }
            PanelSection(section.title, items)
        }
    }

    /** What the page offers the core to rank, each with its kind and the section it is listed in. */
    private fun offered(page: PanelPage): List<Offered> {
        if (page != PanelPage.Commands) return emptyList()
        fun List<PanelItem>.offered(kind: String, section: String) = map { Offered(it, kind, section) }
        // The sheet hides the thread, so its actions stay on the thread's screen. Searching from here looks through everything.
        return botCommands.offered("command", "This Bot") +
            groupCommands.offered("command", "This Group") +
            commands.offered("command", "Commands") +
            projectItems { store.startNewThread(it) }.offered("project", "New Thread In") +
            noProjectItems("New Thread") { store.startNewThread(it) }.offered("project", "Without a Project") +
            suggestions.offered("suggestion", "Suggestions") +
            settingItems.offered("setting", "Settings")
    }

    /** The sections the core ranked, each row the page's item or the chat it names. One that is gone is left out. */
    private fun rankedSections(ranked: List<PanelRanking.Section>, page: PanelPage, wraps: Boolean = false): List<PanelSection> {
        val offered = offered(page).associate { it.item.id to it.item }
        return ranked.map { section -> PanelSection(section.title, section.rows.mapNotNull { row -> rankedItem(row, offered)?.also { it.wraps = wraps } }.distinctBy { it.key }) }
    }

    private fun rankedItem(row: PanelRanking.Row, offered: Map<String, PanelItem>): PanelItem? {
        val item = when (row.kind) {
            PanelRanking.Kind.Item -> offered[row.id]
            PanelRanking.Kind.Thread -> store.anyThread(row.id)?.let(::threadItem)
            PanelRanking.Kind.Bot -> store.bots[row.id]?.let(::botItem)
            PanelRanking.Kind.Group -> store.groups[row.id]?.let(::groupItem)
        } ?: return null
        item.titleParts = row.title
        val message = row.message
        val hint = row.hint
        item.found = when {
            message != null -> FoundDetail(if (message.passage == MessageMatch.Passage.Highlight) "" else if (message.byUser) "You: " else "Agent: ", message.parts)
            hint != null -> FoundDetail("${hint.label} · ", hint.parts)
            row.detail.isNotEmpty() -> FoundDetail("", row.detail)
            else -> null
        }
        if (message == null || row.kind == PanelRanking.Kind.Item) return item
        val opens = item.action
        val searched = typed
        val quote = message.quote?.let(ChipQuote::of)
        val icon = when (message.passage) {
            MessageMatch.Passage.Message -> PanelIcon.Glyph(Symbol.MessageSquareText)
            MessageMatch.Passage.Quote -> PanelIcon.Glyph(Symbol.Quote)
            MessageMatch.Passage.Highlight -> PanelIcon.Glyph(Symbol.Highlighter)
            null -> item.icon
        }
        return PanelItem(item.id, item.title, item.detail, icon) {
            if (quote != null) return@PanelItem store.openQuote(quote)
            opens()
            store.lightFound(searched, message.itemID)
        }.apply {
            titleParts = item.titleParts
            found = item.found
            if (message.passage != null) passageOf = PassageSource(item.icon, listOfNotNull(projectName(row), item.title))
            note = message.at?.let { Time.ago(it).capitalizedFirst }
            key = "${item.id}/${message.quote ?: ""}"
        }
    }

    private fun projectName(row: PanelRanking.Row): String? {
        val thread = store.anyThread(row.id).takeIf { row.kind == PanelRanking.Kind.Thread } ?: return null
        return store.project(thread.projectID)?.name ?: ServerPath.name(thread.cwd)
    }

    private fun matches(item: PanelItem): Boolean {
        if (query.isEmpty() || item.placeholderLines != 0) return true
        val text = "${item.title} ${item.detail}"
        return query.split(Regex("\\s+")).filter { it.isNotEmpty() }.all { text.contains(it, ignoreCase = true) }
    }

    private fun serverName(id: String): String = store.server(id)?.shortName ?: "your server"

    /** The projects, each once, the one the open thread works in first, then by when a thread last started. */
    private val projects: List<Project>
        get() {
            val recent = store.pickableProjects.filter { !it.noProject }
            val current = recent.firstOrNull { it.key == store.composerProject?.key } ?: return recent
            return listOf(current) + recent.filter { it.key != current.key }
        }

    /** The servers that have the project, by their short names. */
    private fun serverNames(project: Project): String =
        store.copies(project.key).mapNotNull { store.server(it.serverID)?.shortName }.joinToString(", ")

    private fun projectItems(pick: (Project) -> Unit): List<PanelItem> = projects.map { project ->
        val servers = serverNames(project)
        PanelItem("project-${project.key}", project.name, "$servers ${project.path}", PanelIcon.Project(project)) { pick(project) }.apply {
            detailParts = if (servers.isEmpty()) listOf(project.path) else listOf(servers, project.path)
        }
    }

    /** "No project", once for every server. */
    private fun noProjectItems(title: String = "No project", pick: (Project) -> Unit): List<PanelItem> {
        val project = store.preferredCopy(Project.NO_PROJECT_KEY) ?: return emptyList()
        val servers = serverNames(project)
        val item = PanelItem("project-${project.key}", title, servers, PanelIcon.Project(project)) { pick(project) }.apply {
            detailParts = if (servers.isEmpty()) emptyList() else listOf(servers)
            oneLine = true
        }
        return listOf(item)
    }

    private val addProject: PanelItem
        get() = PanelItem("add-project", "Add Project", "A new one, one of your GitHub's or a folder", PanelIcon.Glyph(Symbol.FolderPlus), keepsOpen = true) {
            open(store.addProjectPage)
        }

    /** The servers a project can be added on: the open thread's first, the offline ones last. */
    private val serverItems: List<PanelItem>
        get() {
            val current = store.composerServer?.id
            fun rank(server: Server) = when {
                server.state != Server.State.Connected -> 2
                server.id == current -> 0
                else -> 1
            }
            return store.servers.withIndex().sortedWith(compareBy({ rank(it.value) }, { it.index })).map { (_, server) ->
                val count = store.projects.count { it.serverID == server.id }
                val offline = server.state != Server.State.Connected
                val detail = if (offline) server.offlineWord else if (count == 1) "1 project" else "$count projects"
                PanelItem("server-${server.id}", server.shortName, detail, PanelIcon.Glyph(server.icon.symbol), keepsOpen = true) {
                    open(PanelPage.Sources(server.id))
                }.apply { off = offline }
            }
        }

    /** GitHub comes last while it still needs setting up on the server. */
    private fun sourceItems(id: String): List<PanelItem> {
        val folder = PanelItem("source-folder", "Local Folder", "Browse the folders on ${serverName(id)}", PanelIcon.Glyph(Symbol.Folder), keepsOpen = true) {
            open(PanelPage.Folder(id))
        }
        if (!store.startsProjects(store.server(id))) return listOf(folder)
        val new = PanelItem("source-new", "New Project", "Start a new Git repository from a name", PanelIcon.Glyph(Symbol.SquarePlus), keepsOpen = true) {
            open(PanelPage.NewProject(id))
        }
        val state = store.github[id] ?: return listOf(new, PanelItem.placeholder(0, lines = 2), folder)
        val github = PanelItem("source-github", "Your GitHub", "Clone one of your repositories", PanelIcon.Glyph(Symbol.GitHub), keepsOpen = true) {
            open(if (state == GitHubState.Ready) PanelPage.GitHub(id) else PanelPage.GitHubSetup(id))
        }
        if (state == GitHubState.Ready) return listOf(new, github, folder)
        github.note = "Setup required"
        github.warns = true
        return listOf(new, folder, github)
    }

    private fun newProject(id: String): PanelItem {
        val name = query.trim()
        val title = if (name.isEmpty()) "Name the Project" else "Create $name"
        val folder = store.server(id)?.shownProjectsFolder ?: "~/projects"
        return PanelItem("create", title, "A new Git repository in $folder on ${serverName(id)}", PanelIcon.Glyph(Symbol.SquarePlus), keepsOpen = true) {
            store.newProject(name, id)
        }.apply {
            off = name.isEmpty()
            busy = store.addingProject == app.motile.core.AddingProject(id, name)
        }
    }

    /** What can be done about the folder the new project would have had, which is taken. */
    private fun takenSection(id: String): PanelSection? {
        val taken = store.projectTaken?.takeIf { it.serverID == id } ?: return null
        val message = taken.message(store.server(id)?.home ?: "")
        val use = if (taken.projectID != null) {
            PanelItem("taken-open", "Open ${taken.name}", "Start a thread in the project", PanelIcon.Glyph(Symbol.Folder)) { store.openTakenProject() }
        } else {
            PanelItem("taken-add", "Add ${taken.name}", "Add the folder as a project", PanelIcon.Glyph(Symbol.FolderPlus)) { store.addTakenFolder() }
        }
        val create = PanelItem("taken-create", "Create ${taken.freeName}", "A new Git repository beside it", PanelIcon.Glyph(Symbol.SquarePlus), keepsOpen = true) {
            type(taken.freeName)
            store.newProject(taken.freeName, id)
        }
        return PanelSection(message, listOf(use, create))
    }

    private fun repoItems(id: String): List<PanelItem> {
        val repos = store.repos[id] ?: return if (store.repoErrors[id] == null) (0 until 8).map { PanelItem.placeholder(it, lines = 2) } else emptyList()
        fun clone(name: String, title: String, detail: String, symbol: Symbol) =
            PanelItem("repo-$name", title, detail, PanelIcon.Glyph(symbol)) { store.clone(name, id) }
        val typed = query.trim()
        val items = found(repos, typed.lowercase()).map { repo ->
            clone(repo.name, repo.name, repo.description ?: "", Symbol.BookMarked).apply { note = if (repo.isPrivate) "Private" else null }
        }.toMutableList()
        // A repository that isn't listed is cloned by its name.
        val listed = repos.any { it.name.equals(typed, ignoreCase = true) }
        if (!listed && repoName.matches(typed)) {
            items.add(clone(typed, "Clone $typed", "A repository that isn't in your list", Symbol.CircleArrowDown))
        }
        return items
    }

    /** The repositories that answer the search, the best first and the last pushed among equals. */
    private fun found(repos: List<Repo>, search: String): List<Repo> {
        if (search.isEmpty()) return repos
        return repos.withIndex()
            .mapNotNull { (position, repo) -> repo.rank(search)?.let { Triple(it, position, repo) } }
            .sortedWith(compareBy({ it.first }, { it.second }))
            .map { it.third }
    }

    private fun setupItems(id: String): List<PanelItem> {
        val name = serverName(id)
        val check = PanelItem("check-github", "Check Again", "Once that is done", PanelIcon.Glyph(Symbol.RotateCw), keepsOpen = true) {
            store.readGitHub(id)
        }
        if (store.github[id] == GitHubState.Missing) {
            val install = PanelItem(
                "install-gh", "Open cli.github.com", "Install gh on $name, then run gh auth login there", PanelIcon.Glyph(Symbol.SquareArrowOutUpRight), keepsOpen = true,
            ) { Platform.open("https://cli.github.com") }
            return listOf(install, check)
        }
        val copy = PanelItem(
            "copy-login", if (copied) "Copied" else "Copy gh auth login", "Run it in a terminal on $name", PanelIcon.Glyph(if (copied) Symbol.Check else Symbol.Copy), keepsOpen = true,
        ) {
            Platform.copy("gh auth login")
            copied = true
        }
        return listOf(copy, check)
    }

    /** The folder that is typed, the one above it, and the folders in it. */
    private fun folderItems(id: String): List<PanelItem> {
        val listing = listing ?: return if (browseError == null) (0 until 8).map { PanelItem.placeholder(it, lines = 1) } else emptyList()
        val projects = store.projects.filter { it.serverID == id }.map { it.path }.toSet()
        val items = mutableListOf<PanelItem>()
        if (query.endsWith("/") || query == "~") {
            items.add(PanelItem("add-here", "Add This Folder", listing.typed, PanelIcon.Glyph(Symbol.FolderPlus)) { store.addProject(id, listing.path) })
            listing.parent?.let { parent -> items.add(PanelItem("parent", "..", "", PanelIcon.Glyph(Symbol.CornerLeftUp), keepsOpen = true) { type(parent) }) }
        }
        items += listing.folders.map { folder ->
            PanelItem(folder.path, folder.name, "", PanelIcon.Glyph(Symbol.Folder), keepsOpen = true) { type(folder.typed) }.apply {
                note = if (folder.path in projects) "Project" else null
            }
        }
        return items
    }

    /** The icon found in the project's folder, then the images in it that fit the search. */
    private fun iconItems(projectID: String): List<PanelItem> {
        val project = store.project(projectID) ?: return emptyList()
        val images = images ?: return if (browseError == null) (0 until 8).map { PanelItem.placeholder(it, lines = 2) } else emptyList()
        val items = mutableListOf<PanelItem>()
        if (query.isEmpty()) {
            items.add(PanelItem("folder-icon", "Use the Icon in Its Folder", project.path, PanelIcon.Glyph(Symbol.Undo2)) { store.setIcon(project, null) })
        }
        items += images.map { image ->
            val folder = if (image.folder.isEmpty()) project.name else "${project.name}/${image.folder}"
            PanelItem(image.path, image.name, folder, PanelIcon.Image(image, project)) { store.setIcon(project, image.path) }
        }
        return items
    }

    /** "5 threads · 4 bots · 2 groups": what Go To lists, the bots and groups only when there are some. */
    private val goToDetail: String
        get() {
            val counted = listOf(store.threads.size + store.startedThreads.size to "thread", store.bots.size to "bot", store.groups.size to "group")
            return counted.filterIndexed { index, (count, _) -> index == 0 || count > 0 }
                .joinToString(" · ") { (count, word) -> "$count $word${if (count == 1) "" else "s"}" }
        }

    /** A bot, with what it said last. */
    private fun botItem(bot: BotInfo): PanelItem {
        val state = when {
            bot.isAsleep -> "Resting"
            bot.needsYou -> "Needs you"
            bot.chat.working -> "Working"
            else -> bot.lastAt?.let { Time.ago(it).capitalizedFirst } ?: "New"
        }
        val said = bot.preview.ifEmpty { "Bot" }
        return PanelItem(bot.id, bot.name, "$said · $state", PanelIcon.Bot(bot)) { store.reveal(bot.chatID) }.apply { detailParts = listOf(said, state) }
    }

    /** A group chat, with who said what last. */
    private fun groupItem(group: GroupInfo): PanelItem {
        val state = when {
            group.isAsleep -> "Resting"
            group.needsYou -> "Needs you"
            group.chat.working -> "Working"
            else -> group.lastAt?.let { Time.ago(it).capitalizedFirst } ?: "New"
        }
        val said = group.preview.ifEmpty { group.subtitle }
        return PanelItem(group.id, group.title, "$said · $state", PanelIcon.Group(group)) { store.reveal(group.chatID) }.apply { detailParts = listOf(said, state) }
    }

    /** The name of the folder Go to File and Search Project Contents look through. */
    private val folderName: String
        get() {
            val folder = store.searchedFolder ?: return "Files"
            return store.project(folder.projectID)?.takeIf { !it.noProject }?.name ?: folder.name
        }

    private val fileItems: List<PanelItem>
        get() {
            if (store.searchedFolder == null) return emptyList()
            val listed = paths ?: return if (browseError == null) (0 until 8).map { PanelItem.placeholder(it, lines = 2) } else emptyList()
            return listed.files.map { file ->
                PanelItem("file:${file.path}", file.name.joinToString("") { it.text }, "", PanelIcon.Glyph(FileSymbol.symbol(file.path))) {
                    store.openLinkedFile(ChipFile(file.path))
                }.apply {
                    titleParts = file.name
                    if (file.folder.isNotEmpty()) found = FoundDetail("", file.folder, cutInMiddle = true)
                }
            }
        }

    /** Each file's heading, then its lines that fit. */
    private val contentItems: List<PanelItem>
        get() {
            val listed = contents?.takeIf { store.searchedFolder != null && query.isNotEmpty() } ?: return emptyList()
            return listed.files.flatMap { file ->
                val heading = PanelItem("file:${file.path}", file.name, file.folder, PanelIcon.Glyph(FileSymbol.symbol(file.path))) {}.apply {
                    content = ContentRow.Heading(file)
                }
                listOf(heading) + file.lines.map { line ->
                    PanelItem("line:${file.path}:${line.line}", line.text, file.path, PanelIcon.Glyph(Symbol.File)) {
                        store.openLinkedFile(ChipFile(file.path, line.line))
                    }.apply { content = ContentRow.Line(line) }
                }
            }
        }

    /** When what is written may mean, then the calendar. */
    private fun snoozeItems(snooze: CustomSnooze): List<PanelItem> {
        val suggestions = store.snoozeSuggestions(query).mapIndexed { position, suggestion ->
            PanelItem("snooze-$position", suggestion.title, "", PanelIcon.Glyph(Symbol.AlarmClock)) {
                store.snooze(snooze.threadIDs, suggestion.until, snooze.fromSidebar)
            }.apply { note = suggestion.moment }
        }
        return suggestions + PanelItem("snooze-date", "Pick a Date", "", PanelIcon.Glyph(Symbol.Calendar), keepsOpen = true) { open(PanelPage.SnoozeDate(snooze)) }
    }

    private val appearanceItems: List<PanelItem>
        get() = Appearance.entries.map { appearance ->
            PanelItem("appearance-${appearance.raw}", appearance.label, "", PanelIcon.Glyph(appearance.symbol)) { Appearance.choose(appearance) }.apply {
                oneLine = true
                note = if (appearance == Appearance.chosen) "Current" else null
            }
        }

    /** A page's choices offered at the top, only to a search: asking AI, the appearances, and adding a project on each server when there are several. */
    private val suggestions: List<PanelItem>
        get() {
            val ask = PanelItem(ASK, "Ask AI", "Find threads, messages and settings in your own words", PanelIcon.Glyph(Symbol.Sparkles), keepsOpen = true) {
                open(PanelPage.Ask(""))
            }
            val choices = listOf(ask) + Appearance.entries.map { appearance ->
                PanelItem("appearance-${appearance.raw}", "Appearance: ${appearance.label}", "", PanelIcon.Glyph(appearance.symbol)) { Appearance.choose(appearance) }.apply {
                    note = if (appearance == Appearance.chosen) "Current" else null
                }
            }
            val connected = store.servers.filter { it.state == Server.State.Connected }
            if (connected.size < 2) return choices
            return choices + connected.map { server ->
                PanelItem("add-project-on-${server.id}", "Add Project on ${server.shortName}", "A new one, one of your GitHub's or a folder", PanelIcon.Glyph(Symbol.FolderPlus), keepsOpen = true) {
                    open(PanelPage.Sources(server.id))
                }
            }
        }

    /** Every group of the settings, found by its words and its section's title. */
    private val settingItems: List<PanelItem>
        get() = SettingsEntry.all.filter { it.section in SettingsSection.shown }.map { entry ->
            PanelItem("setting-${entry.id}", entry.title, entry.detail, PanelIcon.Glyph(entry.section.symbol)) { store.openFoundSetting(entry) }.apply {
                keywords = entry.keywords.split(" ").filter { it.isNotEmpty() } + entry.section.title
            }
        }

    /** A bot named as typed, on each server it can be made on, and the sheet that picks its face. */
    private val newBotItems: List<PanelItem>
        get() {
            val name = query.trim()
            val servers = store.botServers
            val items = servers.map { server ->
                val on = if (servers.size > 1) " on ${server.shortName}" else ""
                PanelItem(
                    "create-bot-${server.id}", if (name.isEmpty()) "Name the Bot" else "Create $name$on",
                    "A face of its own, and its greeting once it is made", PanelIcon.Glyph(Symbol.BotFace),
                ) { store.createBot(store.rememberedNewBot(name, server.id)) }.apply { off = name.isEmpty() }
            }
            return items + PanelItem("choose-face", "Choose Face", "Its colour and shape, then its name", PanelIcon.Glyph(Symbol.Palette)) {
                store.openNewBot(name)
            }
        }

    /** Finding in the open chat, named in its detail. */
    private fun chatFind(title: String): List<PanelItem> =
        listOf(PanelItem("find", "Search in Chat", title, PanelIcon.Glyph(Symbol.Search)) { store.openFind() }.apply { keys = store.shortcuts.label("find.open") })

    /** What can be done with the open bot: what its menu offers, and its panel's tabs. */
    private val botCommands: List<PanelItem>
        get() {
            val bot = store.selectedBot?.takeIf { !it.deleting && store.shownAgent == null } ?: return emptyList()
            val items = chatFind(bot.name).toMutableList()
            if (bot.chat.busy) {
                items += PanelItem("stop", "Stop the Agent", bot.name, PanelIcon.Glyph(Symbol.CircleStop)) { store.stop() }.apply { keys = store.shortcuts.label("thread.stop") }
            }
            items += PanelItem("sleep", if (bot.isAsleep) "Wake" else "Rest", bot.name, PanelIcon.Glyph(if (bot.isAsleep) Symbol.Sun else Symbol.Moon)) {
                store.toggleArchived()
            }.apply { keys = store.shortcuts.label("thread.done") }
            items += PanelItem("mute", if (bot.muted) "Unmute" else "Mute", bot.name, PanelIcon.Glyph(if (bot.muted) Symbol.Bell else Symbol.BellOff)) {
                store.setMuted(bot, !bot.muted)
            }
            items += PanelItem("bot-settings", "Settings", "${bot.name}'s face, instructions and agent", PanelIcon.Glyph(Symbol.SlidersHorizontal)) {
                store.openBotSettings(bot)
            }
            items += bot.pages.map { page ->
                PanelItem("page-${page.slug}", "Open ${page.title}", page.updatedText, PanelIcon.Glyph(Symbol.LayoutDashboard)) { store.openPage(page.slug, bot) }
            }
            items += store.rightPanel.botTabs.map { tab ->
                PanelItem("tab-${tab.id}", tab.title, bot.name, PanelIcon.Glyph(tab.symbol)) { store.rightPanel.open(tab) }
            }
            items += PanelItem("delete-bot", "Delete", "${bot.name}, its chat, memory, home folder and agents", PanelIcon.Glyph(Symbol.Trash2)) { store.deletingBot = bot }
            return items
        }

    /** What can be done with the open group chat: what its menu offers, and its panel's tabs. */
    private val groupCommands: List<PanelItem>
        get() {
            val group = store.selectedGroup?.takeIf { store.shownAgent == null } ?: return emptyList()
            val items = chatFind(group.title).toMutableList()
            if (group.chat.busy) {
                items += PanelItem("stop", "Stop the Agents", group.title, PanelIcon.Glyph(Symbol.CircleStop)) { store.stop() }.apply { keys = store.shortcuts.label("thread.stop") }
            }
            items += PanelItem("sleep", if (group.isAsleep) "Wake" else "Rest", group.title, PanelIcon.Glyph(if (group.isAsleep) Symbol.Sun else Symbol.Moon)) {
                store.toggleArchived()
            }.apply { keys = store.shortcuts.label("thread.done") }
            items += PanelItem("mute", if (group.muted) "Unmute" else "Mute", group.title, PanelIcon.Glyph(if (group.muted) Symbol.Bell else Symbol.BellOff)) {
                store.updateGroup(group, mapOf("muted" to !group.muted))
            }
            items += PanelItem("group-settings", "Settings", "${group.title}'s title and members", PanelIcon.Glyph(Symbol.SlidersHorizontal)) {
                store.openGroupSettings(group)
            }
            items += PanelTab.group.map { tab ->
                PanelItem("tab-${tab.id}", tab.title, group.title, PanelIcon.Glyph(tab.symbol)) { store.rightPanel.open(tab) }
            }
            items += PanelItem("delete-group", "Delete", "${group.title} and its chat", PanelIcon.Glyph(Symbol.Trash2)) { store.deletingGroup = group }
            return items
        }

    private fun threadItem(thread: ThreadInfo): PanelItem {
        val project = store.project(thread.projectID)
        val name = project?.name ?: ServerPath.name(thread.cwd)
        val parent = thread.parentID?.let { store.anyThread(it)?.title }
        val from = parent?.let { if (thread.side) " · Side chat of $it" else " · From $it" } ?: ""
        val waitsFor = thread.waitsFor
        val state = when {
            thread.isArchived -> "Archived"
            thread.section == app.motile.core.ThreadSection.Snoozed -> "Snoozed"
            thread.outOfReach && thread.unfinished -> "Off"
            waitsFor != null -> waitsFor.phrase.capitalizedFirst
            thread.moving?.underWay == true -> "Moving"
            thread.working -> "Working"
            thread.monitoring -> "Monitoring"
            else -> thread.interruption?.word ?: Time.ago(thread.updatedAt).capitalizedFirst
        }
        return PanelItem(thread.id, thread.title, "$name$from · $state", PanelIcon.Project(project)) {
            if (thread.side) store.openSideChat(thread.id) else store.reveal(thread.id)
        }
    }

    /** The servers that run an older version than the newest release. One whose agents work is updated once they finish, or now, with their threads going on after. */
    private val serverUpdates: List<PanelItem>
        get() = store.servers.filter { store.isOutdated(it) && store.serverUpdate(it) == null }.flatMap { server ->
            val detail = "From version ${server.version} to ${store.updater.latest ?: ""}"
            val symbol = PanelIcon.Glyph(Symbol.CircleArrowDown)
            if (!store.isBusy(server) || !store.canChooseRestart(server)) {
                return@flatMap listOf(PanelItem("update-${server.id}", "Update ${server.shortName}", detail, symbol) { store.update(server) })
            }
            listOf(
                PanelItem("update-${server.id}", "Update ${server.shortName} When Agents Finish", detail, symbol) { store.update(server, RestartWhen.Idle) },
                PanelItem("update-now-${server.id}", "Update ${server.shortName} Now", "Its agents stop and continue once it is back", symbol) {
                    store.update(server, RestartWhen.Now)
                },
            )
        }

    private val commands: List<PanelItem>
        get() {
            fun PanelItem.keyed(command: String) = apply { keys = store.shortcuts.label(command) }
            val always = listOfNotNull(
                PanelItem("new-thread", "New Thread", "Choose a project to start in", PanelIcon.Glyph(Symbol.SquarePen), keepsOpen = true) {
                    open(PanelPage.Projects)
                }.keyed("chat.new"),
                PanelItem("new-bot", "New Bot", "A persistent assistant with routines and memory", PanelIcon.Glyph(Symbol.BotFace), keepsOpen = true) {
                    open(PanelPage.NewBot)
                },
                if (store.botServers.isEmpty()) null else PanelItem("new-group", "New Group Chat", "Two or more bots of a server, in one chat", PanelIcon.Glyph(Symbol.BotGroup)) {
                    store.openNewGroup()
                },
                PanelItem("go-to-thread", "Go To", goToDetail, PanelIcon.Glyph(Symbol.MessageSquareText), keepsOpen = true) {
                    open(PanelPage.Threads)
                }.keyed("threadPicker.toggle"),
                store.searchedFolder?.let {
                    PanelItem("go-to-file", "Go to File", "Open a file of this thread's folder", PanelIcon.Glyph(Symbol.FileSearch), keepsOpen = true) {
                        open(PanelPage.Files)
                    }.keyed("filePicker.toggle")
                },
                store.searchedFolder?.let {
                    PanelItem("search-contents", "Search Project Contents", "Find text in this thread's files", PanelIcon.Glyph(Symbol.TextSearch), keepsOpen = true) {
                        open(PanelPage.Contents)
                    }.keyed("projectSearch.toggle")
                },
                PanelItem("appearance", "Appearance", "System, light or dark", PanelIcon.Glyph(Symbol.SunMoon), keepsOpen = true) {
                    open(PanelPage.Appearance)
                }.keyed("appearance.choose"),
                addProject,
                PanelItem("add-server", "Add Server", "A machine that runs your agents", PanelIcon.Glyph(Symbol.Server)) {
                    store.showsAddServer = true
                },
            )
            val settings = PanelItem("settings", "Settings", "Appearance, servers and projects", PanelIcon.Glyph(Symbol.Settings)) {
                store.openSettings()
            }.keyed("settings.open")
            val usage = PanelItem("usage", "Usage", "Activity, cost, tokens and limits", PanelIcon.Glyph(Symbol.ChartColumn)) {
                store.openUsage()
            }.keyed("usage.open")
            // Finding in the thread the main screen shows, named in its detail. An agent shown in its place has none.
            val thread = store.selectedThread
            val find = if (thread == null || store.shownAgent != null || store.selectedChat) emptyList() else listOf(
                PanelItem("find", "Search in Thread", thread.title, PanelIcon.Glyph(Symbol.Search)) { store.openFind() }.keyed("find.open"),
            ) + forkItems(thread) + moveItems(thread) + projectItems(thread)
            return find + serverUpdates + always + settings + usage
        }

    /** Forking the thread from its last reply, and merging it back into the one it was forked from. */
    private fun forkItems(thread: ThreadInfo): List<PanelItem> {
        val source = thread.mergesInto?.let(store::anyThread)
        return listOfNotNull(
            if (!thread.canFork) null else PanelItem("fork", "Fork", "Go on from the last reply in a new thread", PanelIcon.Glyph(Symbol.GitFork)) {
                store.forks.fork(thread)
            },
            if (source == null) null else PanelItem("merge-back", "Merge Back", source.title, PanelIcon.Glyph(Symbol.GitMerge)) {
                store.forks.mergeBack(thread)
            },
        )
    }

    /** A move of the thread to each server it can go to; one that can't be reached is shown, and can't be chosen. */
    private fun moveItems(thread: ThreadInfo): List<PanelItem> {
        if (!store.canMove(thread)) return emptyList()
        return store.moveTargets(thread.serverID).map { server ->
            val reached = server.state == Server.State.Connected
            PanelItem("move-${server.id}", "Move to ${server.shortName}", if (reached) thread.title else server.offlineWord, PanelIcon.Glyph(Symbol.ArrowRightLeft)) {
                store.chooseMove(thread, server.id)
            }.apply { off = !reached }
        }
    }

    /** Moving the open, idle thread between its server's projects and No project. */
    private fun projectItems(thread: ThreadInfo): List<PanelItem> {
        if (thread.unfinished || !store.movesBetweenProjects(thread)) return emptyList()
        val project = store.project(thread.projectID) ?: return emptyList()
        if (!project.noProject) {
            return listOf(PanelItem("no-project", "Continue Without Project", thread.title, PanelIcon.Glyph(Symbol.Folder)) { store.continueWithoutProject(thread) })
        }
        val turn = if (!store.turnsIntoProject(thread)) emptyList() else listOf(
            PanelItem("turn-into-project", "Turn into Project", thread.title, PanelIcon.Glyph(Symbol.FolderPlus)) { store.turnIntoProject(thread) },
        )
        return turn + store.projectTargets(thread).map { target ->
            PanelItem("move-project-${target.id}", "Move to Project ${target.name}", thread.title, PanelIcon.Glyph(Symbol.Folder)) { store.moveToProject(thread, target) }
        }
    }

    private companion object {
        val repoName = Regex("""[\w.-]+/[\w.-]+""")
        const val NO_FOLDER = "Open a thread to search its files."
        /** The row that opens Ask AI, which isn't one to find by asking. */
        const val ASK = "ask-ai"
        val examples = listOf(
            "Where did I ask about the login bug?",
            "What did I highlight this week?",
            "Threads I worked on yesterday",
            "Where do I change how titles are written?",
        )
        /** The panels opened so far, which number each one's session with the core. */
        var sessions = 0L
    }
}

/** An item the core ranks, as it is sent. */
private class Offered(val item: PanelItem, val kind: String, val section: String) {
    val json: Map<String, Any?>
        get() = mapOf("id" to item.id, "kind" to kind, "section" to section, "title" to item.title, "keywords" to item.keywords, "detail" to item.detail)
}

/** What the status line of Search Project Contents says. */
internal sealed interface ContentStatus {
    data object Searching : ContentStatus
    data object InvalidRegex : ContentStatus
    data class Counted(val text: String) : ContentStatus
}

/** The symbol of an appearance, as the settings' choice shows it. */
internal val Appearance.symbol: Symbol
    get() = when (this) {
        Appearance.System -> Symbol.Monitor
        Appearance.Light -> Symbol.Sun
        Appearance.Dark -> Symbol.Moon
    }

/** The server whose repositories the page lists. */
internal val PanelPage.githubID: String? get() = (this as? PanelPage.GitHub)?.serverID

/** It asks for something to be typed rather than searched. */
internal val PanelPage.isTyped: Boolean
    get() = (this is PanelPage.Ask && question.isEmpty()) || this is PanelPage.NewProject || this is PanelPage.Folder || this == PanelPage.NewBot || this is PanelPage.Snooze

/** The keyboard comes by itself: the page asks for something to be typed, or searches the files. */
internal val PanelPage.takesKeyboard: Boolean
    get() = isTyped || this == PanelPage.Files || this == PanelPage.Contents
