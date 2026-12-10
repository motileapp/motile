package app.motile.commandpanel

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import app.motile.core.AppStore
import app.motile.core.FolderListing
import app.motile.core.GitHubState
import app.motile.core.PanelPage
import app.motile.core.Project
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
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/**
 * The command panel's pages, what is typed, the highlight and the folders browsed, and what each
 * page offers. Pages are pushed on `pages`; outside a stack the store is told the one in front.
 */
internal class PanelState(start: PanelPage, private val store: AppStore, private val scope: CoroutineScope, val inStack: Boolean) {
    val pages = mutableStateListOf(start)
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

    val page: PanelPage get() = pages.lastOrNull() ?: PanelPage.Commands

    // Moving

    fun type(new: String) {
        if (new == query) return
        query = new
        highlighted = startIndex
        if (store.panelNotice != null) store.panelNotice = null
        if (store.projectTaken != null) store.projectTaken = null
        browse()
    }

    fun open(page: PanelPage) {
        forward = true
        pages.add(page)
        arrive()
    }

    fun back() {
        if (pages.size <= 1) return
        forward = false
        pages.removeAt(pages.lastIndex)
        arrive()
    }

    /** Starts over on the page the store opened the panel on. */
    fun restart(page: PanelPage) {
        forward = true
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

    fun arrive() {
        if (!inStack) store.goToPanelPage(page)
        highlighted = startIndex
        store.panelNotice = null
        store.projectTaken = null
        copied = false
        listing = null
        images = null
        browseError = null
        val page = page
        val start = if (page is PanelPage.Folder) "~/" else ""
        when (page) {
            is PanelPage.GitHub -> store.loadRepos(page.serverID)
            is PanelPage.Sources -> if (store.github[page.serverID] == GitHubState.Ready) store.loadRepos(page.serverID)
            else -> Unit
        }
        query = start
        browse()
    }

    fun steer(step: Int) {
        val count = sections(page).flatMap { it.items }.count { it.selectable }
        highlighted = if (steered) (highlighted + step).coerceIn(0, maxOf(0, count - 1)) else startIndex
        steered = true
    }

    /** The highlight starts on the first project, past "No project". */
    private val startIndex: Int
        get() = sections(page).flatMap { it.items }.firstOrNull { it.selectable && !it.oneLine }?.index ?: 0

    fun runHighlighted() {
        val item = sections(page).flatMap { it.items }.firstOrNull { it.index == highlighted } ?: return
        run(item)
    }

    fun run(item: PanelItem) {
        if (!item.selectable) return
        if (!item.keepsOpen) close()
        item.action()
    }

    /** Asks for the folders under the typed path, or the images that fit the search. Placeholders take the place of what is shown when the answer takes a while. */
    private fun browse() {
        if (!lists(page)) return
        browsesAsked += 1
        val asked = browsesAsked
        when (val page = page) {
            is PanelPage.Folder -> store.browse(page.serverID, query) { result -> answered(asked, result) { listing = it } }
            is PanelPage.Icon -> {
                val project = store.project(page.projectID) ?: return
                store.images(project, query) { result -> answered(asked, result) { images = it } }
            }
            else -> return
        }
        scope.launch {
            delay(150)
            if (asked != browsesAsked || browsesAnswered >= asked) return@launch
            listing = null
            images = null
            browseError = null
        }
    }

    /** Keeps what the server answered, unless something was asked for since. */
    private fun <Found> answered(asked: Int, result: Result<Found>, keep: (Found?) -> Unit) {
        if (asked != browsesAsked) return
        browsesAnswered = asked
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
    fun lists(page: PanelPage): Boolean = page is PanelPage.Folder || page is PanelPage.Icon

    // What is shown

    fun title(page: PanelPage): String = when (page) {
        PanelPage.Commands -> "Commands"
        PanelPage.Projects -> "New Thread"
        PanelPage.DraftProject -> "Project"
        PanelPage.Threads -> "Threads"
        PanelPage.Servers, is PanelPage.Sources -> "Add a Project"
        is PanelPage.NewProject -> "New Project"
        is PanelPage.GitHub -> "Your GitHub"
        is PanelPage.GitHubSetup -> "GitHub"
        is PanelPage.Folder -> "Local Folder"
        is PanelPage.Icon -> "Project Icon"
    }

    fun prompt(page: PanelPage): String = when (page) {
        PanelPage.Commands -> "Search threads, projects and commands"
        PanelPage.Projects -> "Start a thread in"
        PanelPage.DraftProject -> "Search projects"
        PanelPage.Threads -> "Go to thread"
        PanelPage.Servers -> "Add a project on"
        is PanelPage.Sources -> "Add a project"
        is PanelPage.NewProject -> "Project name"
        is PanelPage.GitHub -> "Search your repositories"
        is PanelPage.GitHubSetup -> "Set up GitHub"
        is PanelPage.Folder -> "Path on ${serverName(page.serverID)}"
        is PanelPage.Icon -> "Search the images in ${store.project(page.projectID)?.name ?: "the project"}"
    }

    /** What a server refused, or why it couldn't list the repositories again. */
    fun notice(page: PanelPage): String? {
        if (page !is PanelPage.GitHub || store.repos[page.serverID] == null) return store.panelNotice
        return store.panelNotice ?: store.repoErrors[page.serverID]
    }

    fun emptyText(page: PanelPage): String = when (page) {
        is PanelPage.Folder -> browseError ?: "No folders found"
        is PanelPage.Icon -> browseError ?: "No images found"
        is PanelPage.GitHub -> store.repoErrors[page.serverID] ?: "No repository found"
        else -> "Nothing found"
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
            PanelPage.Threads -> listOf(PanelSection("Threads", threadItems))
            // The sheet hides the thread, so its actions stay on the thread's screen. Searching from here looks through everything.
            PanelPage.Commands -> buildList {
                add(PanelSection("Commands", commands))
                if (query.isEmpty()) return@buildList
                add(PanelSection("Threads", threadItems))
                add(PanelSection("Start a thread in", projectItems { store.startNewThread(it) }))
                add(PanelSection("Without a Project", noProjectItems { store.startNewThread(it) }))
            }
            PanelPage.Servers -> listOf(PanelSection("Servers", serverItems))
            is PanelPage.Sources -> {
                val title = if (store.servers.size > 1) "Add a project on ${serverName(page.serverID)}" else "Add a project"
                listOf(PanelSection(title, sourceItems(page.serverID)))
            }
            is PanelPage.NewProject -> {
                narrows = false
                listOfNotNull(PanelSection("New project", listOf(newProject(page.serverID))), takenSection(page.serverID))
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
    private fun noProjectItems(pick: (Project) -> Unit): List<PanelItem> {
        val project = store.preferredCopy(Project.NO_PROJECT_KEY) ?: return emptyList()
        val servers = serverNames(project)
        val item = PanelItem("project-${project.key}", "New thread", servers, PanelIcon.Project(project)) { pick(project) }.apply {
            detailParts = if (servers.isEmpty()) emptyList() else listOf(servers)
            oneLine = true
        }
        return listOf(item)
    }

    private val addProject: PanelItem
        get() = PanelItem("add-project", "Add a project", "A new one, one of your GitHub's or a folder", PanelIcon.Glyph(Symbol.FolderPlus), keepsOpen = true) {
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
        val folder = PanelItem("source-folder", "Local folder", "Browse the folders on ${serverName(id)}", PanelIcon.Glyph(Symbol.Folder), keepsOpen = true) {
            open(PanelPage.Folder(id))
        }
        if (!store.startsProjects(store.server(id))) return listOf(folder)
        val new = PanelItem("source-new", "New project", "Start a new Git repository from a name", PanelIcon.Glyph(Symbol.SquarePlus), keepsOpen = true) {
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
        val title = if (name.isEmpty()) "Name the project" else "Create $name"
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
        val check = PanelItem("check-github", "Check again", "Once that is done", PanelIcon.Glyph(Symbol.RotateCw), keepsOpen = true) {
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
            items.add(PanelItem("add-here", "Add this folder", listing.typed, PanelIcon.Glyph(Symbol.FolderPlus)) { store.addProject(id, listing.path) })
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
            items.add(PanelItem("folder-icon", "Use the icon in its folder", project.path, PanelIcon.Glyph(Symbol.Undo2)) { store.setIcon(project, null) })
        }
        items += images.map { image ->
            val folder = if (image.folder.isEmpty()) project.name else "${project.name}/${image.folder}"
            PanelItem(image.path, image.name, folder, PanelIcon.Image(image, project)) { store.setIcon(project, image.path) }
        }
        return items
    }

    /** The threads, then the ones agents started, each saying which thread started it, and the side chats, each saying whose it is. */
    private val threadItems: List<PanelItem>
        get() {
            val started = store.startedThreads.values.sortedByDescending { it.updatedAt }
            return (store.allThreads + started).map(::threadItem)
        }

    private fun threadItem(thread: ThreadInfo): PanelItem {
        val project = store.project(thread.projectID)
        val name = project?.name ?: thread.cwd.trimEnd('/').substringAfterLast('/')
        val parent = thread.parentID?.let { store.anyThread(it)?.title }
        val from = parent?.let { if (thread.side) " · side chat of $it" else " · from $it" } ?: ""
        val waitsFor = thread.waitsFor
        val state = when {
            thread.isArchived -> "archived"
            thread.section == app.motile.core.ThreadSection.Snoozed -> "snoozed"
            thread.outOfReach && thread.unfinished -> "off"
            waitsFor != null -> waitsFor.phrase
            thread.working -> "working"
            thread.monitoring -> "monitoring"
            else -> thread.interruption?.word ?: Time.ago(thread.updatedAt)
        }
        return PanelItem("thread-${thread.id}", thread.title, "$name$from · $state", PanelIcon.Project(project)) {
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
                PanelItem("update-${server.id}", "Update ${server.shortName} when agents finish", detail, symbol) { store.update(server, RestartWhen.Idle) },
                PanelItem("update-now-${server.id}", "Update ${server.shortName} now", "Its agents stop and continue once it is back", symbol) {
                    store.update(server, RestartWhen.Now)
                },
            )
        }

    private val commands: List<PanelItem>
        get() {
            fun PanelItem.keyed(command: String) = apply { keys = store.shortcuts.label(command) }
            val always = listOf(
                PanelItem("new-thread", "New thread", "Choose a project to start in", PanelIcon.Glyph(Symbol.SquarePen), keepsOpen = true) {
                    open(PanelPage.Projects)
                }.keyed("chat.new"),
                PanelItem("go-to-thread", "Go to thread", "${store.threads.size + store.startedThreads.size} threads", PanelIcon.Glyph(Symbol.MessageSquareText), keepsOpen = true) {
                    open(PanelPage.Threads)
                }.keyed("threadPicker.toggle"),
                addProject,
                PanelItem("add-server", "Add a server", "A machine that runs your agents", PanelIcon.Glyph(Symbol.Server)) {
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
            val find = if (thread == null || store.shownAgent != null) emptyList() else listOf(
                PanelItem("find", "Search in thread", thread.title, PanelIcon.Glyph(Symbol.Search)) { store.openFind() }.keyed("find.open"),
            ) + moveItems(thread) + projectItems(thread)
            return find + serverUpdates + always + settings + usage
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
            return listOf(PanelItem("no-project", "Continue without project", thread.title, PanelIcon.Glyph(Symbol.Folder)) { store.continueWithoutProject(thread) })
        }
        val turn = if (!store.turnsIntoProject(thread)) emptyList() else listOf(
            PanelItem("turn-into-project", "Turn into project", thread.title, PanelIcon.Glyph(Symbol.FolderPlus)) { store.turnIntoProject(thread) },
        )
        return turn + store.projectTargets(thread).map { target ->
            PanelItem("move-project-${target.id}", "Move to project ${target.name}", thread.title, PanelIcon.Glyph(Symbol.Folder)) { store.moveToProject(thread, target) }
        }
    }

    private companion object {
        val repoName = Regex("""[\w.-]+/[\w.-]+""")
    }
}

/** The server whose repositories the page lists. */
internal val PanelPage.githubID: String? get() = (this as? PanelPage.GitHub)?.serverID

/** It asks for something to be typed rather than searched. */
internal val PanelPage.isTyped: Boolean
    get() = this is PanelPage.NewProject || this is PanelPage.Folder
