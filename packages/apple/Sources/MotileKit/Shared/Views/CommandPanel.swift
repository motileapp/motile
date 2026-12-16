import SwiftUI

/// The panel that opens over the window to start a thread, open one, add a project, choose a
/// project's icon or run a command, all from the keyboard. ⌘N and the new-thread button open it on the projects when
/// there is more than one, ⌘P on the threads and ⌘K on the commands.
struct CommandPanel: View {
    @Environment(AppStore.self) private var store
    @Environment(\.dismiss) private var dismiss
    @Environment(\.leavePushedPanel) private var leavePushedPanel
    /// The panel is pushed on another view's stack, like the settings', not a sheet: each of its
    /// pages is a panel of its own, pushed by the one before.
    private let inStack: Bool
    @State private var next: PanelPage?
    @State private var pages: [PanelPage]
    @State private var query = ""
    @State private var highlighted = Highlight()
    /// Whether the keys have moved the highlight. A finger picks without one.
    @State private var steered = Platform.name == "macos"
    @State private var keys: Any?
    /// The folders under the path typed on the folder page. Missing while they are asked for.
    @State private var listing: FolderListing?
    /// The images that fit the search on the icon page. Missing while they are asked for.
    @State private var images: [ProjectImage]?
    @State private var browseError: String?
    @State private var browsesAsked = 0
    @State private var browsesAnswered = 0
    @State private var copied = false
    #if os(macOS)
    @FocusState private var searching: Bool
    #endif

    init(start: PanelPage, inStack: Bool = false) {
        self.inStack = inStack
        _pages = State(initialValue: [start])
    }

    private var page: PanelPage { pages.last ?? .commands }

    var body: some View {
        panel
            .onChange(of: query) {
                highlighted.key(startIndex(page))
                if store.panelNotice != nil || store.projectTaken != nil { store.clearPanelNotice() }
                browse()
            }
            .onChange(of: store.github) { followGitHub() }
            .onChange(of: store.projectsAdded) { close() }
            .onAppear {
                if inStack, leavePushedPanel == nil { store.readGitHubOfServers() }
                guard lists(page) else { return }
                arrive()
            }
    }

    #if os(macOS)
    private var panel: some View {
        VStack(spacing: 0) {
            header
            ThemeDivider()
            results(page)
            ThemeDivider()
            hints
        }
        .frame(width: 620)
        .background {
            RoundedRectangle(cornerRadius: Radius.xl, style: .continuous)
                .fill(Color.themePopover)
                .shadow(.xl, .shadowStrongest)
        }
        .environment(\.surface, .popover)
        .overlay(RoundedRectangle(cornerRadius: Radius.xl, style: .continuous).strokeBorder(Color.themeBorderPopover, lineWidth: 1))
        .padding(.top, 70)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        .onAppear {
            DispatchQueue.main.async { searching = true }
            keys = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { event in
                handle(event) ? nil : event
            }
        }
        .onDisappear {
            if let keys { NSEvent.removeMonitor(keys) }
            keys = nil
        }
    }
    #else
    /// The panel as a sheet: its pages pushed on a stack, each with a search field at its bottom,
    /// picked by a tap. The keyboard only comes by itself where the page is something to type.
    @ViewBuilder private var panel: some View {
        if inStack {
            screen(pages[0])
                .navigationDestination(item: $next) { page in
                    CommandPanel(start: page, inStack: true)
                        .environment(\.leavePushedPanel, leavePushedPanel ?? dismiss)
                        .glassBackButton()
                }
        } else {
            sheet
        }
    }

    private var sheet: some View {
        NavigationStack(path: pushed) {
            screen(pages[0])
                .toolbar {
                    GlassToolbarItem(placement: .topBarLeading) { SheetCloseButton() }
                }
                .navigationDestination(for: PanelPage.self) { screen($0).glassBackButton() }
        }
        .onKeyPress(.downArrow) { steer(1) }
        .onKeyPress(.upArrow) { steer(-1) }
        .onKeyPress(.escape) {
            close()
            return .handled
        }
        .presentationSizing(.page)
        .presentationDragIndicator(.visible)
    }

    /// The pages above the first. Only the stack's own way back changes them from there.
    private var pushed: Binding<[PanelPage]> {
        Binding {
            Array(pages.dropFirst())
        } set: { path in
            guard path.count < pages.count - 1 else { return }
            pages = [pages[0]] + path
            arrive()
        }
    }

    private func screen(_ page: PanelPage) -> some View {
        results(page)
            .background(Color.themeBackground.ignoresSafeArea())
            .navigationTitle(title(page))
            .navigationBarTitleDisplayMode(.inline)
            .bottomSearch(text: $query, prompt: prompt(page), focusesOnAppear: page.isTyped, submit: runHighlighted)
            .textInputAutocapitalization(.never)
            .autocorrectionDisabled()
            .toolbar {
                if let id = page.githubID {
                    GlassToolbarItem(placement: .topBarTrailing) { refreshButton(id) }
                }
            }
    }

    private func refreshButton(_ id: String) -> some View {
        let pending = store.listingRepos.contains(id)
        return Button {
            store.loadRepos(id, fresh: true)
        } label: {
            TurningSymbol(symbol: .rotateCw, size: .lg, turning: pending)
        }
        .disabled(pending)
        .accessibilityLabel("Refresh")
    }

    private func title(_ page: PanelPage) -> String {
        switch page {
        case .commands: "Commands"
        case .projects: "New Thread"
        case .draftProject: "Project"
        case .threads: "Go To"
        case .servers, .sources: "Add a Project"
        case .newProject: "New Project"
        case .github: "Your GitHub"
        case .githubSetup: "GitHub"
        case .folder: "Local Folder"
        case .icon: "Project Icon"
        case .newBot: "New Bot"
        }
    }

    private func steer(_ step: Int) -> KeyPress.Result {
        let count = sections(page).flatMap(\.items).filter(\.selectable).count
        highlighted.key(steered ? min(max(highlighted.index + step, 0), max(0, count - 1)) : startIndex(page))
        steered = true
        return .handled
    }
    #endif

    // MARK: Parts

    #if os(macOS)
    private var header: some View {
        HStack(spacing: 10) {
            if pages.count > 1 {
                ActionButton(icon: .arrowLeft, help: "Back") { back() }
            } else {
                Image(.search, size: .lg)
                    .foregroundStyle(Color.themeMutedStrongerForeground)
                    .frame(width: ControlSize.regular.height, height: ControlSize.regular.height)
            }
            LineField(text: $query, font: .ui(.lg))
                .placeholder(prompt(page), shown: query.isEmpty)
                .font(.ui(.lg))
                .focused($searching)
            if let id = page.githubID {
                refreshRepos(id)
            }
        }
        .padding(.horizontal, 16)
        .frame(height: 52)
    }

    /// Lists the repositories again, to find one made since. Pending while the server lists them.
    private func refreshRepos(_ id: String) -> some View {
        ActionButton(icon: .rotateCw, help: "Refresh (⌘R)", pending: store.listingRepos.contains(id)) {
            store.loadRepos(id, fresh: true)
        }
    }
    #else
    private func runHighlighted() {
        guard let item = sections(page).flatMap(\.items).first(where: { $0.index == highlighted.index }) else { return }
        run(item)
    }
    #endif

    private func prompt(_ page: PanelPage) -> String {
        switch page {
        case .commands: "Search chats, projects and commands"
        case .projects: "Start a thread in"
        case .draftProject: "Search projects"
        case .threads: "Go to a chat or thread"
        case .servers: "Add a project on"
        case .sources: "Add a project"
        case .newProject: "Project name"
        case .github: "Search your repositories"
        case .githubSetup: "Set up GitHub"
        case .folder(let id): "Path on \(serverName(id))"
        case .icon(let id): "Search the images in \(store.project(id)?.name ?? "the project")"
        case .newBot: "Bot name"
        }
    }

    private func results(_ page: PanelPage) -> some View {
        let sections = self.sections(page)
        let rows = sections.flatMap(\.items).count
        let refused = notice(page)
        #if os(macOS)
        let height = height(page, sections, notice: refused)
        let endPadding: CGFloat = rows == 0 ? 0 : 8
        #else
        let endPadding: CGFloat = 32
        #endif
        return ScrollViewReader { scroller in
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0) {
                    if rows == 0 {
                        Text(emptyText(page))
                            .font(.ui(.sm))
                            .foregroundStyle(Color.themeMutedStrongerForeground)
                            .multilineTextAlignment(.center)
                            .frame(maxWidth: .infinity)
                            .padding(.horizontal, 24)
                            #if os(macOS)
                            .frame(height: height - (refused == nil ? 0 : Self.noticeHeight))
                            #else
                            .padding(.vertical, 28)
                            #endif
                    }
                    ForEach(sections) { section in
                        Text(section.title)
                            .font(.ui(.xs, weight: .medium))
                            .foregroundStyle(Color.themeMutedStrongerForeground)
                            .padding(.horizontal, PanelRow.sideMargin + 10)
                            .padding(.top, 10)
                            .padding(.bottom, 4)
                        ForEach(section.items) { item in
                            PanelRow(item: item)
                                .button(.highlight(
                                    radius: PanelRow.radius, lit: steered && item.selectable && item.index == highlighted.index, inset: PanelRow.margin
                                )) { run(item) }
                                .onHover { if $0, item.index >= 0 { highlighted.point(item.index) } }
                        }
                    }
                    if let refused {
                        Text(refused)
                            .font(.ui(.xs))
                            .foregroundStyle(Color.themeDestructive)
                            .lineLimit(2)
                            .padding(.horizontal, PanelRow.sideMargin + 10)
                            .frame(height: Self.noticeHeight, alignment: .leading)
                    }
                }
                .padding(.bottom, endPadding)
            }
            #if os(macOS)
            .fadesHiddenEdges()
            .frame(height: height)
            #else
            .frame(maxHeight: .infinity)
            .scrollDismissesKeyboard(.interactively)
            #endif
            .onChange(of: highlighted.shown) { _, shown in
                guard let item = sections.flatMap(\.items).first(where: { $0.index == shown }) else { return }
                scroller.scrollTo(item.id)
            }
        }
    }

    private static let noticeHeight: CGFloat = 36
    private static let sectionHeight: CGFloat = 32
    /// One section of one row, so that finding nothing takes as much room as finding one thing.
    private static let minHeight = sectionHeight + PanelRow.height + 10

    /// The pages that fill as the server answers keep one height, so nothing moves when it does.
    private func height(_ page: PanelPage, _ sections: [PanelSection], notice: String?) -> CGFloat {
        switch page {
        case .github, .folder, .icon: return 420
        default:
            let notice = notice == nil ? 0 : Self.noticeHeight
            let rows = sections.flatMap(\.items).map(PanelRow.height).reduce(0, +)
            return min(420, max(Self.minHeight, rows + CGFloat(sections.count) * Self.sectionHeight + 10 + notice))
        }
    }

    /// What a server refused, what has the new project's folder, or why it couldn't list the
    /// repositories again.
    private func notice(_ page: PanelPage) -> String? {
        if case .newProject(let id) = page, let taken = store.projectTaken, taken.serverID == id {
            return store.takenNotice(taken)
        }
        guard case .github(let id) = page, store.repos[id] != nil else { return store.panelNotice }
        return store.panelNotice ?? store.repoErrors[id]
    }

    private func emptyText(_ page: PanelPage) -> String {
        switch page {
        case .folder: browseError ?? "No folders found"
        case .icon: browseError ?? "No images found"
        case .github(let id): store.repoErrors[id] ?? "No repository found"
        default: "Nothing found"
        }
    }

    #if os(macOS)
    private var hints: some View {
        HStack(spacing: 14) {
            hint(["↑", "↓"], "Navigate")
            if case .folder = page {
                hint(["↩"], "Open")
                hint(["⌘", "↩"], "Add")
            } else {
                hint(["↩"], "Select")
            }
            if case .github = page { hint(["⌘", "R"], "Refresh") }
            if pages.count > 1 { hint(["⌫"], "Back") }
            hint(["esc"], "Close")
            Spacer()
        }
        .padding(.horizontal, 16)
        .frame(height: 40)
    }

    private func hint(_ keys: [String], _ text: String) -> some View {
        HStack(spacing: 5) {
            KeyCaps(keys)
            Text(text)
                .font(.ui(.xs))
        }
        .foregroundStyle(Color.themeMutedForeground)
    }

    #endif

    // MARK: What is offered

    private func sections(_ page: PanelPage) -> [PanelSection] {
        var sections: [PanelSection]
        var narrows = true
        switch page {
        case .projects:
            let pick = { (project: Project) in store.startNewThread(in: project) }
            sections = [
                PanelSection(title: "Without a Project", items: noProjectItems(pick: pick)),
                PanelSection(title: "Projects", items: projectItems(shortcuts: Platform.name == "macos", pick: pick) + [addProject]),
            ]
        case .draftProject:
            let pick = { (project: Project) in store.setNewThreadProject(project.id) }
            sections = [
                PanelSection(title: "Without a Project", items: noProjectItems(pick: pick)),
                PanelSection(title: "Projects", items: projectItems(shortcuts: Platform.name == "macos", pick: pick) + [addProject]),
            ]
        case .threads: sections = [PanelSection(title: "Chats and Threads", items: botItems + groupItems + threadItems)]
        case .commands:
            // On iOS the sheet hides the thread, so its actions stay on the thread's screen, all but finding in it.
            if Platform.name == "macos" {
                sections = [
                    PanelSection(title: "This Bot", items: botCommands), PanelSection(title: "This Group", items: groupCommands),
                    PanelSection(title: "This Thread", items: threadCommands),
                    PanelSection(title: "Commands", items: commands),
                ]
            } else {
                sections = [PanelSection(title: "Commands", items: (findItem.map { [$0] } ?? []) + commands)]
            }
            // Searching from here looks through everything.
            if !query.isEmpty {
                sections.append(PanelSection(title: "Bots", items: botItems))
                sections.append(PanelSection(title: "Group Chats", items: groupItems))
                sections.append(PanelSection(title: "Threads", items: threadItems))
                sections.append(PanelSection(title: "Start a Thread In", items: projectItems(shortcuts: false) { store.startNewThread(in: $0) }))
                sections.append(PanelSection(title: "Without a Project", items: noProjectItems { store.startNewThread(in: $0) }))
            }
        case .servers: sections = [PanelSection(title: "Servers", items: serverItems)]
        case .sources(let id):
            let title = store.servers.count > 1 ? "Add a Project on \(serverName(id))" : "Add a Project"
            sections = [PanelSection(title: title, items: sourceItems(id))]
        case .newProject(let id):
            sections = [PanelSection(title: "New Project", items: newProjectItems(on: id))]
            narrows = false
        case .github(let id):
            sections = [PanelSection(title: "Your GitHub", items: repoItems(id))]
            narrows = false
        case .githubSetup(let id):
            let missing = store.github[id] == .missing
            let title = missing ? "GitHub's gh isn't installed on \(serverName(id))" : "GitHub isn't signed in on \(serverName(id))"
            sections = [PanelSection(title: title, items: setupItems(id))]
        case .folder(let id):
            sections = [PanelSection(title: "Folders on \(serverName(id))", items: folderItems(id))]
            narrows = false
        case .icon(let id):
            sections = [PanelSection(title: "Icon for \(store.project(id)?.name ?? "the project")", items: iconItems(id))]
            narrows = false
        case .newBot:
            sections = [PanelSection(title: "New Bot", items: newBotItems)]
            narrows = false
        }
        var index = 0
        return sections.compactMap { section -> PanelSection? in
            var items = narrows ? section.items.filter(matches) : section.items
            guard !items.isEmpty else { return nil }
            for position in items.indices where items[position].selectable {
                items[position].index = index
                index += 1
            }
            return PanelSection(title: section.title, items: items)
        }
    }

    private func matches(_ item: PanelItem) -> Bool {
        guard !query.isEmpty, item.placeholderLines == 0 else { return true }
        let text = "\(item.title) \(item.detail)"
        return query.split(whereSeparator: \.isWhitespace).allSatisfy { text.localizedCaseInsensitiveContains($0) }
    }

    private func serverName(_ id: String) -> String {
        store.server(id)?.shortName ?? "your server"
    }

    /// The projects, each once, the one the open thread works in first, then by when a thread
    /// last started.
    private var projects: [Project] {
        let recent = store.pickableProjects.filter { !$0.noProject }
        guard let current = recent.first(where: { $0.key == store.composerProject?.key }) else { return recent }
        return [current] + recent.filter { $0.key != current.key }
    }

    /// The servers that have the project, by their short names.
    private func serverNames(_ project: Project) -> String {
        store.copies(of: project.key).compactMap { store.server($0.serverID)?.shortName }.joined(separator: ", ")
    }

    /// `shortcuts` numbers the first nine for ⌘ and a digit.
    private func projectItems(shortcuts: Bool, pick: @escaping (Project) -> Void) -> [PanelItem] {
        projects.enumerated().map { position, project in
            let servers = serverNames(project)
            var item = PanelItem(
                id: "project-\(project.key)",
                title: project.name,
                detail: "\(servers) \(project.path)",
                icon: .project(project),
                shortcut: shortcuts && position < 9 ? position + 1 : nil
            ) { pick(project) }
            item.detailParts = servers.isEmpty ? [project.path] : [servers, project.path]
            return item
        }
    }

    /// "No project", once for every server.
    private func noProjectItems(pick: @escaping (Project) -> Void) -> [PanelItem] {
        guard let project = store.preferredCopy(of: Project.noProjectKey) else { return [] }
        let servers = serverNames(project)
        var item = PanelItem(id: "project-\(project.key)", title: "New Thread", detail: servers, icon: .project(project)) { pick(project) }
        item.detailParts = servers.isEmpty ? [] : [servers]
        item.oneLine = true
        return [item]
    }

    /// The highlight starts on the first project, past "No project".
    private func startIndex(_ page: PanelPage) -> Int {
        sections(page).flatMap(\.items).first { $0.selectable && !$0.oneLine }?.index ?? 0
    }

    private var addProject: PanelItem {
        PanelItem(id: "add-project", title: "Add a Project", detail: "A new one, one of your GitHub's or a folder", icon: .symbol(.folderPlus), keepsOpen: true) {
            open(store.addProjectPage)
        }
    }

    /// The servers a project can be added on: the open thread's first, the offline ones last.
    private var serverItems: [PanelItem] {
        let current = store.composerServer?.id
        let rank = { (server: Server) in server.state != .connected ? 2 : server.id == current ? 0 : 1 }
        let servers = store.servers.enumerated().sorted { (rank($0.element), $0.offset) < (rank($1.element), $1.offset) }
        return servers.map(\.element).map { server in
            let projects = store.projects.filter { $0.serverID == server.id }.count
            let detail = server.state != .connected ? server.offlineWord : projects == 1 ? "1 project" : "\(projects) projects"
            var item = PanelItem(id: "server-\(server.id)", title: server.shortName, detail: detail, icon: .symbol(server.icon.symbol), keepsOpen: true) {
                open(.sources(server.id))
            }
            item.off = server.state != .connected
            return item
        }
    }

    /// GitHub comes last while it still needs setting up on the server.
    private func sourceItems(_ id: String) -> [PanelItem] {
        let folder = PanelItem(id: "source-folder", title: "Local Folder", detail: "Browse the folders on \(serverName(id))", icon: .symbol(.folder), keepsOpen: true) {
            open(.folder(id))
        }
        guard store.startsProjects(store.server(id)) else { return [folder] }
        let new = PanelItem(id: "source-new", title: "New Project", detail: "Start a new Git repository from a name", icon: .symbol(.squarePlus), keepsOpen: true) {
            open(.newProject(id))
        }
        guard let state = store.github[id] else { return [new, .placeholder(0, lines: 2), folder] }
        var github = PanelItem(id: "source-github", title: "Your GitHub", detail: "Clone one of your repositories", icon: .symbol(.github), keepsOpen: true) {
            open(state == .ready ? .github(id) : .githubSetup(id))
        }
        guard state != .ready else { return [new, github, folder] }
        github.note = "Setup required"
        github.warns = true
        return [new, folder, github]
    }

    private func newProjectItems(on id: String) -> [PanelItem] {
        guard let taken = store.projectTaken, taken.serverID == id else { return [newProject(named: query.trimmingCharacters(in: .whitespaces), on: id)] }
        return [takenItem(taken), newProject(named: taken.freeName, on: id)]
    }

    private func newProject(named name: String, on id: String) -> PanelItem {
        let folder = store.server(id)?.projectsFolderShown ?? "~/projects"
        var item = PanelItem(id: "create", title: name.isEmpty ? "Name the Project" : "Create \(name)", detail: "A new Git repository in \(folder) on \(serverName(id))", icon: .symbol(.squarePlus), keepsOpen: true) {
            store.newProject(named: name, on: id)
        }
        item.off = name.isEmpty
        item.busy = store.addingProject == AddingProject(serverID: id, name: name)
        return item
    }

    /// A bot named as typed, on each server it can be made on, and the page that picks its face.
    private var newBotItems: [PanelItem] {
        let name = query.trimmingCharacters(in: .whitespaces)
        let servers = store.botServers
        var items = servers.map { server in
            let on = servers.count > 1 ? " on \(server.shortName)" : ""
            var item = PanelItem(
                id: "create-bot-\(server.id)", title: name.isEmpty ? "Name the Bot" : "Create \(name)\(on)",
                detail: "A face of its own, and its greeting once it is made", icon: .symbol(.botFace)
            ) {
                store.createBot(NewBot(name: name, serverID: server.id))
            }
            item.off = name.isEmpty
            return item
        }
        items.append(PanelItem(id: "choose-face", title: "Choose a Face", detail: "Its colour and shape, then its name", icon: .symbol(.palette)) {
            store.openNewBot(named: name)
        })
        return items
    }

    /// Opens the project that has the folder, or adds the folder as one.
    private func takenItem(_ taken: ProjectTaken) -> PanelItem {
        let path = store.server(taken.serverID)?.shown(taken.path) ?? taken.path
        guard let project = store.project(taken.projectID) else {
            return PanelItem(id: "taken", title: "Add \(taken.name)", detail: "Add \(path) as a project", icon: .symbol(.folder)) {
                store.addProject(serverID: taken.serverID, path: taken.path)
            }
        }
        return PanelItem(id: "taken", title: "Open \(taken.name)", detail: "Start a thread in \(path)", icon: .project(project)) {
            store.openTaken(taken)
        }
    }

    private func repoItems(_ id: String) -> [PanelItem] {
        guard let repos = store.repos[id] else {
            return store.repoErrors[id] == nil ? (0..<8).map { .placeholder($0, lines: 2) } : []
        }
        let clone = { (name: String, title: String, detail: String, symbol: Symbol) in
            PanelItem(id: "repo-\(name)", title: title, detail: detail, icon: .symbol(symbol)) {
                store.clone(name, on: id)
            }
        }
        let typed = query.trimmingCharacters(in: .whitespaces)
        var items = found(repos, typed.lowercased()).map { repo in
            var item = clone(repo.name, repo.name, repo.description ?? "", .bookMarked)
            item.note = repo.isPrivate ? "Private" : nil
            return item
        }
        // A repository that isn't listed is cloned by its name.
        let listed = repos.contains { $0.name.caseInsensitiveCompare(typed) == .orderedSame }
        if !listed, typed.wholeMatch(of: #/[\w.-]+/[\w.-]+/#) != nil {
            items.append(clone(typed, "Clone \(typed)", "A repository that isn't in your list", .circleArrowDown))
        }
        return items
    }

    /// The repositories that answer the search, the best first and the last pushed among equals.
    private func found(_ repos: [Repo], _ search: String) -> [Repo] {
        guard !search.isEmpty else { return repos }
        return repos.enumerated()
            .compactMap { position, repo in repo.rank(search).map { (rank: $0, position: position, repo: repo) } }
            .sorted { ($0.rank, $0.position) < ($1.rank, $1.position) }
            .map(\.repo)
    }

    private func setupItems(_ id: String) -> [PanelItem] {
        let name = serverName(id)
        let check = PanelItem(id: "check-github", title: "Check Again", detail: "Once that is done", icon: .symbol(.rotateCw), keepsOpen: true) {
            store.readGitHub(id)
        }
        guard store.github[id] != .missing else {
            let install = PanelItem(id: "install-gh", title: "Open cli.github.com", detail: "Install gh on \(name), then run gh auth login there", icon: .symbol(.squareArrowOutUpRight), keepsOpen: true) {
                guard let site = URL(string: "https://cli.github.com") else { return }
                Platform.open(site)
            }
            return [install, check]
        }
        let copy = PanelItem(id: "copy-login", title: copied ? "Copied" : "Copy gh auth login", detail: "Run it in a terminal on \(name)", icon: .symbol(copied ? .check : .copy), keepsOpen: true) {
            Platform.copy("gh auth login")
            copied = true
        }
        return [copy, check]
    }

    /// The folder that is typed, the one above it, and the folders in it.
    private func folderItems(_ id: String) -> [PanelItem] {
        guard let listing else {
            return browseError == nil ? (0..<8).map { .placeholder($0, lines: 1) } : []
        }
        let projects = Set(store.projects.filter { $0.serverID == id }.map(\.path))
        var items: [PanelItem] = []
        if query.hasSuffix("/") || query == "~" {
            items.append(PanelItem(id: "add-here", title: "Add This Folder", detail: listing.typed, icon: .symbol(.folderPlus)) {
                store.addProject(serverID: id, path: listing.path)
            })
            if let parent = listing.parent {
                items.append(PanelItem(id: "parent", title: "..", detail: "", icon: .symbol(.cornerLeftUp), keepsOpen: true) {
                    query = parent
                })
            }
        }
        items += listing.folders.map { folder in
            var item = PanelItem(id: folder.path, title: folder.name, detail: "", icon: .symbol(.folder), keepsOpen: true) {
                query = folder.typed
            }
            item.note = projects.contains(folder.path) ? "Project" : nil
            item.alternate = { store.addProject(serverID: id, path: folder.path) }
            return item
        }
        return items
    }

    /// The icon found in the project's folder, then the images in it that fit the search.
    private func iconItems(_ id: String) -> [PanelItem] {
        guard let project = store.project(id) else { return [] }
        guard let images else {
            return browseError == nil ? (0..<8).map { .placeholder($0, lines: 2) } : []
        }
        var items: [PanelItem] = []
        if query.isEmpty {
            items.append(PanelItem(id: "folder-icon", title: "Use the Icon in Its Folder", detail: project.path, icon: .symbol(.undo2)) {
                store.setIcon(of: project, to: nil)
            })
        }
        items += images.map { image in
            let folder = image.folder.isEmpty ? project.name : "\(project.name)/\(image.folder)"
            return PanelItem(id: image.path, title: image.name, detail: folder, icon: .image(image, of: project)) {
                store.setIcon(of: project, to: image.path)
            }
        }
        return items
    }

    /// "5 threads · 4 bots · 2 groups": what Go To lists, the bots and groups only when there are some.
    private var goToDetail: String {
        let threads = store.threads.count + store.startedThreads.count
        let counted = [(threads, "thread"), (store.bots.count, "bot"), (store.groups.count, "group")]
            .enumerated()
            .filter { $0.offset == 0 || $0.element.0 > 0 }
            .map { "\($0.element.0) \($0.element.1)\($0.element.0 == 1 ? "" : "s")" }
        return counted.joined(separator: " · ")
    }

    /// The bots, awake first, each with what it said last.
    private var botItems: [PanelItem] {
        (store.activeBots + store.workingBots + store.sleepingBots).map { bot in
            let state = bot.isAsleep ? "resting" : bot.needsYou ? "needs you" : bot.chat.working ? "working" : bot.lastAt.map { Time.ago($0) } ?? "new"
            let said = bot.preview.isEmpty ? "Bot" : bot.preview
            var item = PanelItem(id: "bot-\(bot.id)", title: bot.name, detail: "\(said) · \(state)", icon: .bot(bot)) {
                store.reveal(bot.chatID)
            }
            item.detailParts = [said, state]
            return item
        }
    }

    /// The group chats, awake first, each with who said what last.
    private var groupItems: [PanelItem] {
        (store.activeGroups + store.workingGroups + store.sleepingGroups).map { group in
            let state = group.isAsleep ? "resting" : group.needsYou ? "needs you" : group.chat.working ? "working" : group.lastAt.map { Time.ago($0) } ?? "new"
            let said = group.preview.isEmpty ? group.subtitle : group.preview
            var item = PanelItem(id: "group-\(group.id)", title: group.title, detail: "\(said) · \(state)", icon: .group(group)) {
                store.reveal(group.chatID)
            }
            item.detailParts = [said, state]
            return item
        }
    }

    /// The threads, then the ones agents started, each saying which thread started it. Side chats
    /// stay with their threads.
    private var threadItems: [PanelItem] {
        let started = store.startedThreads.values.filter { !$0.isSideChat }.sorted { $0.updatedAt > $1.updatedAt }
        return (store.allThreads + started).map { thread in
            let project = store.project(thread.projectID)
            let name = project?.name ?? (thread.cwd as NSString).lastPathComponent
            let from = thread.parentID.flatMap { store.anyThread($0)?.title }.map { " · from \($0)" } ?? ""
            let state = thread.isArchived ? "archived" : thread.section == .snoozed ? "snoozed" : thread.outOfReach && thread.unfinished ? "off" : thread.waitsFor?.phrase ?? (thread.working ? "working" : thread.monitoring ? "monitoring" : thread.interruption?.word ?? Time.ago(thread.updatedAt))
            return PanelItem(id: "thread-\(thread.id)", title: thread.title, detail: "\(name)\(from) · \(state)", icon: .project(project)) {
                store.reveal(thread.id)
            }
        }
    }

    /// Finding in the thread the main screen shows. An agent shown in its place has none.
    private var findItem: PanelItem? {
        guard let thread = store.selectedThread, store.shownAgent == nil else { return nil }
        let title = store.selectedChat ? "Search in Chat" : "Search in Thread"
        var find = PanelItem(id: "find", title: title, detail: "", icon: .symbol(.search)) { store.openFind() }
        find.keys = store.shortcuts.label("find.open")
        return find
    }

    /// Moving the open, idle thread between its server's projects and No project.
    private func projectCommands(for thread: ThreadInfo) -> [PanelItem] {
        guard !thread.unfinished, store.movesBetweenProjects(thread), let project = store.project(thread.projectID) else { return [] }
        guard project.noProject else {
            return [PanelItem(id: "no-project", title: "Continue Without Project", detail: "", icon: .symbol(.folder)) {
                store.continueWithoutProject(thread)
            }]
        }
        var items: [PanelItem] = []
        if store.turnsIntoProject(thread) {
            items.append(PanelItem(id: "turn-into-project", title: "Turn into Project", detail: "", icon: .symbol(.folderPlus)) {
                store.turnIntoProject(thread)
            })
        }
        return items + store.projectTargets(for: thread).map { target in
            PanelItem(id: "move-project-\(target.id)", title: "Move to Project \(target.name)", detail: "", icon: .symbol(.folder)) {
                store.moveToProject(thread, project: target)
            }
        }
    }

    /// What can be done with the open bot: what its menu offers, and its panel's tabs.
    private var botCommands: [PanelItem] {
        guard let bot = store.selectedBot, !bot.deleting, store.shownAgent == nil else { return [] }
        var items = findItem.map { [$0] } ?? []
        if bot.chat.busy {
            var stop = PanelItem(id: "stop", title: "Stop the Agent", detail: "", icon: .symbol(.circleStop)) { store.stop() }
            stop.keys = store.shortcuts.label("thread.stop")
            items.append(stop)
        }
        var sleep = PanelItem(id: "sleep", title: bot.isAsleep ? "Wake" : "Rest", detail: "", icon: .symbol(bot.isAsleep ? .sun : .moon)) {
            store.toggleArchived()
        }
        sleep.keys = store.shortcuts.label("thread.done")
        items.append(sleep)
        items.append(PanelItem(id: "mute", title: bot.muted ? "Unmute" : "Mute", detail: "", icon: .symbol(bot.muted ? .bell : .bellOff)) {
            store.setMuted(bot, !bot.muted)
        })
        items.append(PanelItem(id: "bot-settings", title: "Settings", detail: "\(bot.name)'s face, instructions and agent", icon: .symbol(.slidersHorizontal)) {
            store.openBotSettings(bot)
        })
        items += bot.pages.map { page in
            PanelItem(id: "page-\(page.slug)", title: "Open \(page.title)", detail: page.updatedText, icon: .symbol(.layoutDashboard)) {
                store.openPage(page.slug, of: bot)
            }
        }
        if store.openPage?.botID == bot.id {
            items.append(PanelItem(id: "close-page", title: "Close the Page", detail: store.openPage?.page?.title ?? "", icon: .symbol(.x)) {
                store.closePage()
            })
        }
        items += store.rightPanel.botTabs.map { tab in
            PanelItem(id: "tab-\(tab.id)", title: tab.title, detail: "", icon: .symbol(tab.symbol)) { store.rightPanel.open(tab) }
        }
        items.append(PanelItem(id: "delete-bot", title: "Delete", detail: "\(bot.name), its chat, memory, home folder and agents", icon: .symbol(.trash2)) {
            store.deletingBot = bot
        })
        return items
    }

    /// What can be done with the open group chat: what its menu offers, and its panel's tabs.
    private var groupCommands: [PanelItem] {
        guard let group = store.selectedGroup, store.shownAgent == nil else { return [] }
        var items = findItem.map { [$0] } ?? []
        if group.chat.busy {
            var stop = PanelItem(id: "stop", title: "Stop the Agents", detail: "", icon: .symbol(.circleStop)) { store.stop() }
            stop.keys = store.shortcuts.label("thread.stop")
            items.append(stop)
        }
        var sleep = PanelItem(id: "sleep", title: group.isAsleep ? "Wake" : "Rest", detail: "", icon: .symbol(group.isAsleep ? .sun : .moon)) {
            store.toggleArchived()
        }
        sleep.keys = store.shortcuts.label("thread.done")
        items.append(sleep)
        items.append(PanelItem(id: "mute", title: group.muted ? "Unmute" : "Mute", detail: "", icon: .symbol(group.muted ? .bell : .bellOff)) {
            store.updateGroup(group, ["muted": !group.muted])
        })
        items.append(PanelItem(id: "group-settings", title: "Settings", detail: "\(group.title)'s title and members", icon: .symbol(.slidersHorizontal)) {
            store.openGroupSettings(group)
        })
        items += PanelTab.group.map { tab in
            PanelItem(id: "tab-\(tab.id)", title: tab.title, detail: "", icon: .symbol(tab.symbol)) { store.rightPanel.open(tab) }
        }
        items.append(PanelItem(id: "delete-group", title: "Delete", detail: "\(group.title) and its chat", icon: .symbol(.trash2)) {
            store.deletingGroup = group
        })
        return items
    }

    /// What can be done with the open thread.
    private var threadCommands: [PanelItem] {
        guard let thread = store.selectedThread, !store.selectedChat, !store.onRemovedServer(thread), !thread.deleting else { return [] }
        var items = findItem.map { [$0] } ?? []
        if store.startsSideChats {
            items.append(PanelItem(id: "side-chat", title: "New Side Chat", detail: "", icon: .symbol(.messagesSquare)) {
                store.startSideChat()
            })
        }
        if thread.busy {
            var stop = PanelItem(id: "stop", title: "Stop the Agent", detail: "", icon: .symbol(.circleStop)) { store.stop() }
            stop.keys = store.shortcuts.label("thread.stop")
            items.append(stop)
        } else {
            if store.movable(thread) {
                items += store.moveTargets(for: thread).filter { $0.state == .connected }.map { server in
                    PanelItem(id: "move-\(server.id)", title: "Move to \(server.shortName)", detail: "", icon: .symbol(.arrowRightLeft)) {
                        store.chooseMove(thread, to: server.id)
                    }
                }
            }
            items += projectCommands(for: thread)
            if thread.interruption != nil {
                items.append(PanelItem(id: "continue", title: "Continue the Agent", detail: "", icon: .symbol(.play)) { store.continueThread() })
            }
            let archived = thread.isArchived
            guard archived || !thread.waitsOnAgents else { return items }
            var mark = PanelItem(
                id: "done", title: archived ? "Unarchive" : "Archive", detail: "", icon: .symbol(archived ? .archiveRestore : .archive)
            ) {
                store.toggleArchived()
            }
            mark.keys = store.shortcuts.label("thread.done")
            items.append(mark)
        }
        return items
    }

    /// The servers that run an older version than the newest release. One whose agents work is
    /// updated once they finish, or now, with their threads going on after.
    private var serverUpdates: [PanelItem] {
        store.servers.filter { store.isOutdated($0) && store.serverUpdate(of: $0) == nil }.flatMap { server in
            let detail = "From version \(server.version) to \(store.updater.latest ?? "")"
            guard store.isBusy(server), store.canChooseRestart(server) else {
                return [PanelItem(id: "update-\(server.id)", title: "Update \(server.shortName)", detail: detail, icon: .symbol(.circleArrowDown)) { store.update(server) }]
            }
            return [
                PanelItem(id: "update-\(server.id)", title: "Update \(server.shortName) When Agents Finish", detail: detail, icon: .symbol(.circleArrowDown)) {
                    store.update(server, when: .idle)
                },
                PanelItem(id: "update-now-\(server.id)", title: "Update \(server.shortName) Now", detail: "Its agents stop and continue once it is back", icon: .symbol(.circleArrowDown)) {
                    store.update(server, when: .now)
                },
            ]
        }
    }

    private var commands: [PanelItem] {
        let keyed = { (item: PanelItem, command: String) -> PanelItem in
            var item = item
            item.keys = store.shortcuts.label(command)
            return item
        }
        // Offered as soon as there are bots: the picker says when a server needs another first.
        let group = store.botServers.isEmpty ? [] : [
            PanelItem(id: "new-group", title: "New Group Chat", detail: "Two or more bots of a server, in one chat", icon: .symbol(.botGroup)) {
                store.openNewGroup()
            }
        ]
        let window = store.opensWindow == nil ? [] : [
            keyed(PanelItem(id: "new-window", title: "New Window", detail: "Another window, with a thread of its own", icon: .symbol(.appWindow)) {
                store.opensWindow?()
            }, "window.new")
        ]
        let always: [PanelItem] = [
            keyed(PanelItem(id: "new-thread", title: "New Thread", detail: "Choose a project to start in", icon: .symbol(.squarePen), keepsOpen: true) {
                open(.projects)
            }, "chat.new"),
        ] + window + [
            PanelItem(id: "new-bot", title: "New Bot", detail: "A persistent assistant with routines and memory", icon: .symbol(.botFace), keepsOpen: true) {
                open(.newBot)
            },
        ] + group + [
            keyed(PanelItem(id: "go-to-thread", title: "Go To", detail: goToDetail, icon: .symbol(.messageSquareText), keepsOpen: true) {
                open(.threads)
            }, "threadPicker.toggle"),
            addProject,
            PanelItem(id: "add-server", title: "Add a Server", detail: "A machine that runs your agents", icon: .symbol(.server)) {
                store.showsAddServer = true
            },
        ]
        let settings = keyed(PanelItem(id: "settings", title: "Settings", detail: "Appearance, servers and projects", icon: .symbol(.settings)) {
            store.openSettings()
        }, "settings.open")
        let usage = keyed(PanelItem(id: "usage", title: "Usage", detail: "Activity, cost, tokens and limits", icon: .symbol(.chartColumn)) {
            store.openUsage()
        }, "usage.open")

        #if os(macOS)
        let shortcuts = [
            PanelItem(id: "shortcuts", title: "Keybindings", detail: "Change the keys of every command", icon: .symbol(.keyboard)) {
                store.openSettings(.keyboard)
            }
        ]
        #else
        let shortcuts: [PanelItem] = []
        #endif
        return serverUpdates + always + appUpdate + [settings] + shortcuts + [usage]
    }

    /// The Mac app updates itself; the others are updated by where they came from.
    private var appUpdate: [PanelItem] {
        #if os(macOS)
        [
            PanelItem(id: "check-updates", title: "Check for Updates", detail: "Motile \(store.updater.current)", icon: .symbol(.refreshCw)) {
                store.updater.check(asked: true)
            }
        ]
        #else
        []
        #endif
    }

    // MARK: Acting

    private func open(_ page: PanelPage) {
        guard !inStack else { return next = page }
        pages.append(page)
        arrive()
    }

    private func close() {
        guard inStack else { return store.closePanel() }
        (leavePushedPanel ?? dismiss)()
    }

    private func back() {
        guard pages.count > 1 else { return }
        pages.removeLast()
        arrive()
    }

    /// Moves between the repositories and what GitHub still needs as the server's answer changes.
    private func followGitHub() {
        switch page {
        case .github(let id) where store.github[id] != .ready: pages[pages.count - 1] = .githubSetup(id)
        case .githubSetup(let id) where store.github[id] == .ready: pages[pages.count - 1] = .github(id)
        default: return
        }
        arrive()
    }

    private func arrive() {
        highlighted.key(startIndex(page))
        store.clearPanelNotice()
        copied = false
        listing = nil
        images = nil
        browseError = nil
        query = ""
        switch page {
        case .folder: query = "~/"
        case .icon: browse()
        case .github(let id): store.loadRepos(id)
        case .sources(let id) where store.github[id] == .ready: store.loadRepos(id)
        default: break
        }
    }

    /// Asks for the folders under the typed path, or the images that fit the search. Placeholders
    /// take the place of what is shown when the answer takes a while.
    private func browse() {
        guard lists(page) else { return }
        browsesAsked += 1
        let asked = browsesAsked
        switch page {
        case .folder(let id):
            store.browse(serverID: id, query: query) { result in
                answered(asked, result) { listing = $0 }
            }
        case .icon(let id):
            guard let project = store.project(id) else { return }
            store.images(of: project, query: query) { result in
                answered(asked, result) { images = $0 }
            }
        default: return
        }
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.15) {
            guard asked == browsesAsked, browsesAnswered < asked else { return }
            listing = nil
            images = nil
            browseError = nil
        }
    }

    /// Keeps what the server answered, unless something was asked for since.
    private func answered<Found>(_ asked: Int, _ result: Result<Found, CoreBridge.CoreError>, keep: (Found?) -> Void) {
        guard asked == browsesAsked else { return }
        browsesAnswered = asked
        switch result {
        case .success(let found):
            keep(found)
            browseError = nil
        case .failure(let error):
            keep(nil)
            browseError = error.message
        }
    }

    /// Whether the page lists what a server answers as the search changes.
    private func lists(_ page: PanelPage) -> Bool {
        switch page {
        case .folder, .icon: true
        default: false
        }
    }

    private func run(_ item: PanelItem) {
        guard item.selectable else { return }
        if !item.keepsOpen { close() }
        item.action()
    }

    #if os(macOS)
    /// Takes the keys the panel is steered with. `false` leaves the key to the search field.
    private func handle(_ event: NSEvent) -> Bool {
        let items = sections(page).flatMap(\.items)
        let command = event.modifierFlags.contains(.command)
        switch event.keyCode {
        case 53:
            close()
        case 125:
            highlighted.key(min(highlighted.index + 1, max(0, items.filter(\.selectable).count - 1)))
        case 126:
            highlighted.key(max(highlighted.index - 1, 0))
        case 36, 76:
            guard let item = items.first(where: { $0.index == highlighted.index }) else { return true }
            guard command, let alternate = item.alternate else {
                run(item)
                return true
            }
            close()
            alternate()
        case 51 where query.isEmpty && pages.count > 1:
            back()
        case 15 where command:
            guard case .github(let id) = page else { return false }
            store.loadRepos(id, fresh: true)
        default:
            guard command, let digit = Int(event.charactersIgnoringModifiers ?? ""),
                let item = items.first(where: { $0.shortcut == digit })
            else { return false }
            run(item)
        }
        return true
    }
    #endif
}

private extension PanelPage {
    /// The server whose repositories it lists.
    var githubID: String? {
        guard case .github(let id) = self else { return nil }
        return id
    }

    /// It asks for something to be typed rather than searched.
    var isTyped: Bool {
        switch self {
        case .newProject, .folder, .newBot: true
        default: false
        }
    }
}

private struct PanelSection: Identifiable {
    let title: String
    let items: [PanelItem]
    var id: String { title }
}

private struct PanelItem: Identifiable {
    enum Icon {
        case symbol(Symbol)
        case project(Project?)
        /// The image itself, as the project's icon would show it.
        case image(ProjectImage, of: Project)
        case bot(BotInfo)
        case group(GroupInfo)
    }

    let id: String
    let title: String
    let detail: String
    /// Shown instead of `detail`, between dots.
    var detailParts: [String] = []
    /// The detail follows the title on its line.
    var oneLine = false
    let icon: Icon
    /// The digit that runs it with ⌘.
    var shortcut: Int?
    /// The keys of the command it runs, as the shortcuts have them.
    var keys: String?
    /// It leads to another page of the panel.
    var keepsOpen = false
    /// Its place among what can be selected, for moving through with the arrow keys.
    var index = -1
    /// Said at the row's end, as a warning with `warns`.
    var note: String?
    var warns = false
    /// It is shown and can't be selected.
    var off = false
    /// What it started is still going on.
    var busy = false
    /// Stands in for a row that is on its way, with as many lines of text.
    var placeholderLines = 0
    /// What ⌘↩ does instead.
    var alternate: (() -> Void)?
    let action: () -> Void

    var selectable: Bool { !off && placeholderLines == 0 }

    static func placeholder(_ position: Int, lines: Int) -> PanelItem {
        var item = PanelItem(id: "placeholder-\(position)", title: "", detail: "", icon: .symbol(.folder)) {}
        item.placeholderLines = lines
        item.index = position
        return item
    }

    init(id: String, title: String, detail: String, icon: Icon, shortcut: Int? = nil, keepsOpen: Bool = false, action: @escaping () -> Void) {
        self.id = id
        self.title = title
        self.detail = detail
        self.icon = icon
        self.shortcut = shortcut
        self.keepsOpen = keepsOpen
        self.action = action
    }
}

private struct PanelRow: View {
    static let height: CGFloat = scaled(52)
    static let oneLineHeight: CGFloat = scaled(40)
    static let sideMargin: CGFloat = 8
    static let radius = Radius.md
    static let margin = EdgeInsets(top: 0, leading: sideMargin, bottom: 0, trailing: sideMargin)
    private static let titleHeight: CGFloat = scaled(17)
    private static let detailHeight: CGFloat = scaled(15)
    private static let dotGap: CGFloat = 6
    /// Its icon, beside a title and a detail under it.
    private static let iconSize = IconSize.lg

    let item: PanelItem
    @State private var faded = false

    var body: some View {
        HStack(spacing: 12) {
            icon
                .frame(width: PlatformImage.symbolSide(Self.iconSize), height: PlatformImage.symbolSide(Self.iconSize))
            VStack(alignment: .leading, spacing: 2) {
                if item.placeholderLines > 0 {
                    placeholderLines
                } else if item.oneLine {
                    HStack(spacing: Self.dotGap) {
                        Text(item.title)
                            .font(.ui(.md))
                            .lineLimit(1)
                        if !item.detailParts.isEmpty {
                            Text("·")
                                .font(.ui(.xs))
                                .foregroundStyle(Color.themeMutedStrongerForeground)
                            detailParts
                        }
                    }
                    .frame(height: Self.titleHeight)
                } else {
                    Text(item.title)
                        .font(.ui(.md))
                        .lineLimit(1)
                        .frame(height: Self.titleHeight)
                    if !item.detailParts.isEmpty {
                        detailParts
                    } else if !item.detail.isEmpty {
                        Text(item.detail)
                            .font(.ui(.xs))
                            .foregroundStyle(Color.themeMutedForeground)
                            .lineLimit(1)
                            .truncationMode(.middle)
                            .frame(height: Self.detailHeight)
                    }
                }
            }
            Spacer(minLength: 8)
            trailing
        }
        .padding(.horizontal, 10)
        .frame(height: Self.height(item))
        .frame(maxWidth: .infinity, alignment: .leading)
        .opacity(.disabled, when: item.off)
        .padding(.horizontal, Self.sideMargin)
        .opacity(.disabled, when: faded)
        .animation(item.placeholderLines > 0 ? .easeInOut(duration: 0.8).repeatForever(autoreverses: true) : nil, value: faded)
        .onAppear { faded = item.placeholderLines > 0 }
        .onChange(of: item.placeholderLines) { faded = item.placeholderLines > 0 }
    }

    /// A row with only its title, or with its detail on the title's line, is one line tall.
    static func height(_ item: PanelItem) -> CGFloat {
        let titleOnly = item.placeholderLines == 0 && item.detail.isEmpty && item.detailParts.isEmpty
        return item.oneLine || titleOnly ? oneLineHeight : height
    }

    private var detailParts: some View {
        HStack(spacing: Self.dotGap) {
            ForEach(Array(item.detailParts.enumerated()), id: \.offset) { position, part in
                if position > 0 {
                    Text("·")
                        .foregroundStyle(Color.themeMutedStrongerForeground)
                }
                Text(part)
                    .lineLimit(1)
                    .truncationMode(.middle)
                    .layoutPriority(position == 0 ? 1 : 0)
            }
        }
        .font(.ui(.xs))
        .foregroundStyle(Color.themeMutedForeground)
        .frame(height: Self.detailHeight)
    }

    /// Bars where the text will be, each in the room its line takes.
    @ViewBuilder private var placeholderLines: some View {
        let titles: [CGFloat] = [150, 210, 120, 180, 240, 140, 200, 160]
        let details: [CGFloat] = [280, 190, 320, 230, 150, 300, 210, 260]
        bar(width: titles[item.index % titles.count], height: 10)
            .frame(height: Self.titleHeight)
        if item.placeholderLines > 1 {
            bar(width: details[item.index % details.count], height: 8)
                .frame(height: Self.detailHeight)
        }
    }

    private func bar(width: CGFloat, height: CGFloat) -> some View {
        RoundedRectangle(cornerRadius: height / 2, style: .continuous)
            .fill(Color.themeMutedStrongestPlusForeground)
            .frame(width: width, height: height)
    }

    @ViewBuilder private var trailing: some View {
        if item.busy {
            Spinner()
                .foregroundStyle(Color.themeMutedForeground)
        } else if let note = item.note {
            Text(note)
                .font(.ui(.xs, weight: .medium))
                .foregroundStyle(item.warns ? Color.themeWarning : Color.themeMutedStrongerForeground)
                .padding(.horizontal, item.warns ? 8 : 0)
                .padding(.vertical, item.warns ? 3 : 0)
                .background(item.warns ? AnyShapeStyle(Color.themeWarning.wash()) : AnyShapeStyle(Color.clear), in: Capsule())
        } else if let keys = item.keys ?? item.shortcut.map({ "⌘\($0)" }) {
            Text(keys)
                .font(.ui(.xs, weight: .medium))
                .foregroundStyle(Color.themeMutedStrongerForeground)
                .monospacedDigit()
        }
    }

    @ViewBuilder private var icon: some View {
        switch item.icon {
        case .symbol where item.placeholderLines > 0:
            RoundedRectangle(cornerRadius: Radius.xs, style: .continuous)
                .fill(Color.themeMutedStrongestPlusForeground)
                .frame(width: PlatformImage.symbolSide(Self.iconSize), height: PlatformImage.symbolSide(Self.iconSize))
        case .symbol(let name):
            Image(name, size: Self.iconSize)
                .foregroundStyle(Color.themeMutedForeground)
        case .project(let project):
            ProjectIcon(project: project, size: Self.iconSize)
        case .image(let image, let project):
            ProjectImageIcon(image: image, project: project, size: Self.iconSize)
        case .bot(let bot):
            BotFace(bot: bot, size: Self.iconSize)
        case .group(let group):
            GroupFaces(faces: group.faces, size: Self.iconSize)
        }
    }
}

extension EnvironmentValues {
    /// Pops the first of the pushed panel's pages, and all that came after it.
    @Entry var leavePushedPanel: DismissAction?
}
