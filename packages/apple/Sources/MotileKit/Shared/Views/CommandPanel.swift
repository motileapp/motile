import SwiftUI

/// The panel that opens over the window to start a thread, open one, add a project, choose a
/// project's icon, open a file, search the files, snooze threads or run a command, all from the keyboard. ⌘N and
/// the new-thread button open it on the projects when there is more than one, ⌘K on the commands,
/// ⌘P on the open thread's files and ⌘⇧F on their contents. The core ranks what the commands and
/// Go To offer. Tab, or the button beside the search, asks AI what is typed there.
struct CommandPanel: View {
    @Environment(AppStore.self) private var store
    @Environment(\.dismiss) private var dismiss
    @Environment(\.leavePushedPanel) private var leavePushedPanel
    /// The panel is pushed on another view's stack, like the settings', not a sheet: each of its
    /// pages is a panel of its own, pushed by the one before.
    private let inStack: Bool
    @State private var next: PanelPage?
    @State private var pages: [PanelPage]
    /// What each page under the last one showed when the next was pushed over it.
    @State private var under: [ShownPage] = []
    /// The page left last, which still shows as it slides away.
    @State private var gone: (page: PanelPage, shown: ShownPage)?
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
    /// The files whose paths fit the search on Go to File. Missing while they are asked for.
    @State private var paths: FoundPaths?
    /// The lines that have what is searched for on Search Project Contents.
    @State private var contents: FoundContents?
    @State private var options = ContentOptions()
    /// The panel's number for the core, which ranks what it offers.
    @State private var session = 0
    /// What the core ranked last for what is typed, shown until it ranks again.
    @State private var ranked: PanelRanking?
    /// The question asked last on Ask AI, and what came for it so far.
    @State private var asked: String?
    @State private var answer: PanelAnswer?
    @State private var askedAt = 0.0
    @State private var copied = false
    #if os(macOS)
    @FocusState private var searching: Bool
    #else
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
                rank()
            }
            .onChange(of: options) { browse() }
            .onChange(of: store.panelRankings) { take(store.panelRanking) }
            .onChange(of: store.panelAnswers) { take(store.panelAnswer) }
            .onDisappear { stopAsking() }
            .onChange(of: store.github) { followGitHub() }
            .onChange(of: store.projectsAdded) { close() }
            .onAppear {
                if inStack, leavePushedPanel == nil { store.readGitHubOfServers() }
                session = AppStore.newPanelSession()
                guard lists(page) || ranks(page) || asks(page) else { return }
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
        .onKeyPress(.tab) {
            guard !ranks(page) else {
                openAsk()
                return .handled
            }
            guard case .folder = page, let item = sections(page).flatMap(\.items).first(where: { $0.index == highlighted.index }), item.keepsOpen else {
                return .ignored
            }
            run(item)
            return .handled
        }
        .onKeyPress(.escape) {
            pages.count > 1 ? back() : close()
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
            leave(for: [pages[0]] + path)
        }
    }

    @ViewBuilder private func screen(_ page: PanelPage) -> some View {
        if case .snoozeDate(let snooze) = page {
            SnoozeDateView(snooze: snooze)
        } else {
            searched(page)
        }
    }

    private func searched(_ page: PanelPage) -> some View {
        results(page)
            .background(Color.themeBackground.ignoresSafeArea())
            .navigationTitle(title(page))
            .navigationBarTitleDisplayMode(.inline)
            .bottomSearch(text: kept(page).map { .constant($0.query) } ?? typing, prompt: prompt(page), focusesOnAppear: page.isTyped, readiesKeyboard: ranks(page), button: searchButton(page), asks: asks(page), submit: submit)
            .textInputAutocapitalization(asks(page) ? .sentences : .never)
            .autocorrectionDisabled(!asks(page))
            .toolbar {
                if let id = page.githubID {
                    GlassToolbarItem(placement: .topBarTrailing) { refreshButton(id) }
                }
                if page == .contents {
                    GlassToolbarItem(placement: .topBarTrailing) {
                        HStack(spacing: 0) { optionToggles }
                    }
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
        case .ask: "Ask AI"
        case .projects: "New Thread"
        case .draftProject: "Project"
        case .threads: "Go To"
        case .servers, .sources: "Add Project"
        case .newProject: "New Project"
        case .github: "Your GitHub"
        case .githubSetup: "GitHub"
        case .folder: "Local Folder"
        case .icon: "Project Icon"
        case .newBot: "New Bot"
        case .files: "Go to File"
        case .contents: "Search Contents"
        case .appearance: "Appearance"
        case .snooze: "Snooze Until"
        case .snoozeDate: "Pick a Date"
        }
    }

    /// Asks AI what is typed, sends the question or stops the one that runs.
    private func searchButton(_ page: PanelPage) -> BottomSearchButton? {
        if ranks(page) { return BottomSearchButton(symbol: .sparkles, label: "Ask AI", action: openAsk) }
        guard asks(page) else { return nil }
        guard !asking || !typed.isEmpty else { return BottomSearchButton(symbol: nil, label: "Stop", action: stopAsking) }
        return BottomSearchButton(symbol: .arrowUp, label: "Ask", primary: true, disabled: typed.isEmpty) { ask(typed) }
    }

    private func submit() {
        guard steered || !asks(page) || !typed.isEmpty else { return }
        asksTyped ? ask(typed) : runHighlighted()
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
    /// How far the header's buttons stand from its top, bottom and right edges.
    private static let headerMargin = PanelRow.edge + (PlatformImage.symbolSide(PanelRow.iconSize) - ControlSize.regular.height) / 2
    /// The icon and what is typed stand slightly left of the rows' icons and titles.
    private static let headerLeading = headerMargin - 2
    private static let headerGap = PanelRow.titleEdge - headerMargin - ControlSize.regular.height

    private var header: some View {
        HStack(spacing: 10) {
            HStack(spacing: Self.headerGap) {
                if pages.count > 1 {
                    ActionButton(icon: .arrowLeft, help: "Back", symbolSize: PanelRow.iconSize) { back() }
                } else {
                    Image(.search, size: PanelRow.iconSize)
                        .foregroundStyle(Color.themeMutedStrongerForeground)
                        .frame(width: ControlSize.regular.height, height: ControlSize.regular.height)
                }
                LineField(text: typing, font: .ui(.lg))
                    .placeholder(prompt(page), shown: query.isEmpty)
                    .font(.ui(.lg))
                    .focused($searching)
                    .disabled(searchesFiles(page) && store.fileSearchTarget == nil)
            }
            if let id = page.githubID {
                refreshRepos(id)
            }
            if ranks(page) {
                ActionButton("Ask AI", icon: .sparkles, detailMark: AnyView(KeyCaps(["Tab"])), help: "Find threads, messages and settings in your own words", variant: .ghost, padding: PanelRow.edge - Self.headerMargin) { openAsk() }
            }
            if asks(page) {
                if asking, typed.isEmpty {
                    ActionButton(
                        "", picture: AnyView(StopMark()), help: "Stop (Esc)", round: true
                    ) { stopAsking() }
                    .accessibilityLabel("Stop")
                } else {
                    ActionButton(icon: .arrowUp, help: "Ask (↩)", variant: .primary, symbolSize: .md, round: true) { ask(typed) }
                        .disabled(typed.isEmpty)
                }
            }
            if page == .contents {
                HStack(spacing: 2) { optionToggles }
            }
        }
        .padding([.vertical, .trailing], Self.headerMargin)
        .padding(.leading, Self.headerLeading)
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
        case .commands: Platform.name == "ios" ? "Search chats and commands" : "Search chats, projects and commands"
        case .ask: Platform.name == "ios" ? "Ask about threads or settings" : "Ask about your threads, highlights or settings"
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
        case .files: "Search files by name"
        case .contents: "Search in files"
        case .appearance: "Choose an appearance"
        case .snooze: "Try 4 pm, 2 days or Feb 9"
        case .snoozeDate: ""
        }
    }

    /// Match case, whole word and regular expression, which search again at once.
    @ViewBuilder private var optionToggles: some View {
        ActionButton(icon: .caseSensitive, help: "Match case", selected: options.caseSensitive) { options.caseSensitive.toggle() }
        ActionButton(icon: .wholeWord, help: "Match whole word", selected: options.wholeWord) { options.wholeWord.toggle() }
        ActionButton(icon: .regex, help: "Use regular expression", selected: options.regex) { options.regex.toggle() }
    }

    private func results(_ page: PanelPage) -> some View {
        let shown = kept(page) ?? now(page)
        let sections = shown.sections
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
                    if asks(page), let asked = shown.asked {
                        question(asked, of: shown)
                        progress(of: shown)
                    }
                    if rows == 0, !asks(page) {
                        EmptyNote(emptyText(page))
                            #if os(macOS)
                            .frame(height: height - (refused == nil ? 0 : Self.noticeHeight))
                            #endif
                    }
                    ForEach(sections) { section in
                        if section.title.isEmpty {
                            Color.clear.frame(height: PanelRow.sideMargin)
                        } else {
                            Text(section.title)
                                .font(.ui(.xs, weight: .medium))
                                .foregroundStyle(Color.themeMutedStrongerForeground)
                                .padding(.horizontal, PanelRow.edge)
                                .padding(.top, 10)
                                .padding(.bottom, 4)
                        }
                        ForEach(section.items) { item in
                            if case .fileHeader = item.look {
                                PanelRow(item: item)
                            } else {
                                PanelRow(item: item)
                                    .button(.highlight(
                                        radius: PanelRow.radius, lit: steered && item.selectable && item.index == highlighted.index, inset: PanelRow.margin,
                                        hovered: steered ? false : nil
                                    )) { run(item) }
                                    .onContinuousHover { if case .active = $0, item.index >= 0 { highlighted.move(item.index) } }
                            }
                        }
                    }
                    #if os(iOS)
                    if let status = contentsStatus {
                        statusLine(status)
                            .frame(maxWidth: .infinity)
                            .padding(.vertical, 12)
                    }
                    #endif
                    if asks(page), let answer = shown.answer, answer.phase == .done, let note = answer.note {
                        Text(note)
                            .font(.ui(.xs))
                            .foregroundStyle(Color.themeMutedForeground)
                            .fixedSize(horizontal: false, vertical: true)
                            .padding(.horizontal, PanelRow.edge)
                            .padding(.top, 10)
                    }
                    if let refused {
                        Text(refused)
                            .font(.ui(.xs))
                            .foregroundStyle(Color.themeDestructive)
                            .lineLimit(2)
                            .padding(.horizontal, PanelRow.edge)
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
        case .github, .folder, .icon, .files, .contents: return 420
        case .ask where asked != nil: return 420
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
        case .commands: "No matching commands."
        case .files where store.fileSearchTarget == nil, .contents where store.fileSearchTarget == nil: "Open a thread to search its files."
        case .files: browseError ?? (query.isEmpty ? "No files found." : "No matching files.")
        case .contents: query.isEmpty ? "Type to search across your project." : browseError ?? "No results found."
        default: "Nothing found"
        }
    }

    /// The question asked last and how it went, on a line over what was found for it.
    private func question(_ asked: String, of shown: ShownPage) -> some View {
        let state = shown.asking ? "Answering" : shown.answer?.phase == .failed ? "Couldn't answer" : "Answered"
        let label = Text("\(state): ").foregroundStyle(Color.themeMutedStrongerForeground)
        return Text("\(label)\(asked)")
            .font(.ui(.sm))
            .foregroundStyle(Color.themeMutedForeground)
            .lineLimit(1)
            .truncationMode(.tail)
            .padding(.horizontal, PanelRow.edge)
            .padding(.top, 14)
            .padding(.bottom, 6)
    }

    /// How long the answer takes, or why there is none. It is where and as
    /// large as the title of the first section, which takes its place without moving anything.
    @ViewBuilder private func progress(of shown: ShownPage) -> some View {
        if shown.waitsForRows {
            TimelineView(.periodic(from: Time.nextSecond, by: 1)) { context in
                ShimmerText(
                    text: "Thinking for \(Time.elapsed(since: askedAt, now: context.date.timeIntervalSince1970))", font: .ui(.xs, weight: .medium),
                    color: .themeMutedStrongerForeground, bright: .themeEmphasizedForeground
                )
            }
            .padding(.horizontal, PanelRow.edge)
            .padding(.top, 10)
            .padding(.bottom, 4)
        } else if let answer = shown.answer, answer.phase == .failed {
            Text(answer.note ?? "That didn't work.")
                .font(.ui(.xs, weight: .medium))
                .foregroundStyle(Color.themeDestructive)
                .fixedSize(horizontal: false, vertical: true)
                .padding(.horizontal, PanelRow.edge)
                .padding(.top, 10)
        }
    }

    /// What Search Project Contents found, or that it searches: how many matches in how many files.
    private var contentsStatus: (text: String, failed: Bool, waits: Bool)? {
        guard page == .contents, store.fileSearchTarget != nil, !query.isEmpty, browseError == nil else { return nil }
        guard browsesAnswered == browsesAsked, let contents else { return ("Searching", false, true) }
        guard !contents.invalidRegex else { return ("Invalid regular expression", true, false) }
        let results = "\(contents.matches)\(contents.truncated ? "+" : "") \(contents.matches == 1 && !contents.truncated ? "result" : "results")"
        let files = contents.files.count == 1 ? "1 file" : "\(contents.files.count) files"
        return ("\(results) in \(files)", false, false)
    }

    private func statusLine(_ status: (text: String, failed: Bool, waits: Bool)) -> some View {
        HStack(spacing: 6) {
            if status.waits { Spinner(size: IconSize(text: .xs)) }
            Text(status.text)
                .font(.ui(.xs))
        }
        .foregroundStyle(status.failed ? Color.themeDestructive : Color.themeMutedForeground)
    }

    #if os(macOS)
    private var hints: some View {
        HStack(spacing: 14) {
            if !waitsForRows { hint(["↑", "↓"], "Navigate") }
            switch page {
            case .ask where waitsForRows: EmptyView()
            case .folder:
                hint(["↩"], "Open")
                hint(["⌘", "↩"], "Add")
            case .files, .contents: hint(["↩"], "Open")
            case .ask: hint(["↩"], asksTyped || asked == nil ? "Ask" : answer?.sections.isEmpty ?? true ? "Select" : "Open")
            default: hint(["↩"], "Select")
            }
            if case .github = page { hint(["⌘", "R"], "Refresh") }
            hint(["Esc"], asking ? "Stop" : pages.count > 1 ? "Back" : "Close")
            Spacer()
            if let status = contentsStatus {
                statusLine(status)
            } else if ranks(page), ranked?.searching == true, !query.isEmpty {
                statusLine(("Searching messages", false, true))
            }
        }
        .padding(.horizontal, PanelRow.edge)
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

    private func now(_ page: PanelPage) -> ShownPage {
        ShownPage(query: query, ranked: ranked, asked: asked, answer: answer, sections: sections(page))
    }

    /// What a page that isn't the last showed, under another or sliding away.
    private func kept(_ page: PanelPage) -> ShownPage? {
        guard page != self.page else { return nil }
        if let place = pages.dropLast().lastIndex(of: page), under.indices.contains(place) { return under[place] }
        return gone?.page == page ? gone?.shown : nil
    }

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
        case .threads, .commands:
            narrows = false
            sections = ranked.map { rankedSections($0.sections, offered: offered(page)) } ?? unranked(page)
            sections += askSection(after: sections)
        case .ask:
            narrows = false
            sections = askSections
        case .files:
            sections = [PanelSection(title: folderTitle, items: fileItems)]
            narrows = false
        case .contents:
            sections = [PanelSection(title: folderTitle, items: lineItems)]
            narrows = false
        case .appearance: sections = [PanelSection(title: "Appearance", items: appearanceItems)]
        case .servers: sections = [PanelSection(title: "Servers", items: serverItems)]
        case .sources(let id):
            let title = store.servers.count > 1 ? "Add Project on \(serverName(id))" : "Add Project"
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
        case .snooze(let snooze):
            sections = [PanelSection(title: "Snooze Until", items: snoozeItems(snooze))]
            narrows = false
        case .snoozeDate: sections = []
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
        guard !query.isEmpty, item.placeholderLines == 0, item.look == .row else { return true }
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
    private func noProjectItems(title: String = "No project", pick: @escaping (Project) -> Void) -> [PanelItem] {
        guard let project = store.preferredCopy(of: Project.noProjectKey) else { return [] }
        let servers = serverNames(project)
        var item = PanelItem(id: "project-\(project.key)", title: title, detail: servers, icon: .project(project)) { pick(project) }
        item.detailParts = servers.isEmpty ? [] : [servers]
        item.oneLine = true
        return [item]
    }

    /// The highlight starts on the first project, past "No project".
    private func startIndex(_ page: PanelPage) -> Int {
        if asks(page), !typed.isEmpty || answer?.firstActs ?? false { return -1 }
        let items = sections(page).flatMap(\.items)
        if page == .appearance, let current = items.first(where: { $0.note != nil }) { return current.index }
        return items.first { $0.selectable && (asks(page) || !$0.oneLine) }?.index ?? 0
    }

    /// When what is written may mean, then the calendar.
    private func snoozeItems(_ snooze: CustomSnooze) -> [PanelItem] {
        let suggestions = store.snoozeSuggestions(query).enumerated().map { position, suggestion in
            var item = PanelItem(id: "snooze-\(position)", title: suggestion.title, detail: "", icon: .symbol(.alarmClock)) {
                store.snooze(snooze.threadIDs, until: suggestion.until, fromSidebar: snooze.fromSidebar)
            }
            item.note = suggestion.when
            return item
        }
        #if os(macOS)
        let calendar = PanelItem(id: "snooze-date", title: "Pick a Date", detail: "", icon: .symbol(.calendar)) { store.snoozeDate = snooze }
        #else
        let calendar = PanelItem(id: "snooze-date", title: "Pick a Date", detail: "", icon: .symbol(.calendar), keepsOpen: true) { open(.snoozeDate(snooze)) }
        #endif
        return suggestions + [calendar]
    }

    private var addProject: PanelItem {
        PanelItem(id: "add-project", title: "Add Project", detail: "A new one, one of your GitHub's or a folder", icon: .symbol(.folderPlus), keepsOpen: true) {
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
                store.createBot(store.rememberedNewBot(named: name, on: server.id))
            }
            item.off = name.isEmpty
            return item
        }
        items.append(PanelItem(id: "choose-face", title: "Choose Face", detail: "Its colour and shape, then its name", icon: .symbol(.palette)) {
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
        (store.activeBots + store.workingBots + store.sleepingBots).map(botItem)
    }

    private func botItem(_ bot: BotInfo) -> PanelItem {
        let state = bot.isAsleep ? "Resting" : bot.needsYou ? "Needs you" : bot.chat.working ? "Working" : bot.lastAt.map { Time.ago($0).capitalizedFirst } ?? "New"
        let said = bot.preview.isEmpty ? "Bot" : bot.preview
        var item = PanelItem(id: "bot-\(bot.id)", title: bot.name, detail: "\(said) · \(state)", icon: .bot(bot)) {
            store.reveal(bot.chatID)
        }
        item.detailParts = [said, state]
        return item
    }

    /// The group chats, awake first, each with who said what last.
    private var groupItems: [PanelItem] {
        (store.activeGroups + store.workingGroups + store.sleepingGroups).map(groupItem)
    }

    private func groupItem(_ group: GroupInfo) -> PanelItem {
        let state = group.isAsleep ? "Resting" : group.needsYou ? "Needs you" : group.chat.working ? "Working" : group.lastAt.map { Time.ago($0).capitalizedFirst } ?? "New"
        let said = group.preview.isEmpty ? group.subtitle : group.preview
        var item = PanelItem(id: "group-\(group.id)", title: group.title, detail: "\(said) · \(state)", icon: .group(group)) {
            store.reveal(group.chatID)
        }
        item.detailParts = [said, state]
        return item
    }

    /// The threads, then the ones agents started, each saying which thread started it. Side chats
    /// stay with their threads.
    private var threadItems: [PanelItem] {
        let started = store.startedThreads.values.filter { !$0.isSideChat }.sorted { $0.updatedAt > $1.updatedAt }
        return (store.allThreads + started).map(threadItem)
    }

    private func threadItem(_ thread: ThreadInfo) -> PanelItem {
        let project = store.project(thread.projectID)
        let name = project?.name ?? CoreBridge.pathName(thread.cwd)
        let from = thread.parentID.flatMap { store.anyThread($0)?.title }.map { " · From \($0)" } ?? ""
        let state = thread.isArchived ? "Archived" : thread.section == .snoozed ? "Snoozed" : thread.outOfReach && thread.unfinished ? "Off" : thread.waitsFor?.phrase.capitalizedFirst ?? (thread.moving?.underWay == true ? "Moving" : thread.working ? "Working" : thread.monitoring ? "Monitoring" : thread.interruption?.word ?? Time.ago(thread.updatedAt).capitalizedFirst)
        return PanelItem(id: "thread-\(thread.id)", title: thread.title, detail: "\(name)\(from) · \(state)", icon: .project(project)) {
            store.reveal(thread.id)
        }
    }

    // MARK: Ranked by the core

    /// Whether the core ranks what the page offers, with the chats.
    private func ranks(_ page: PanelPage) -> Bool {
        page == .commands || page == .threads
    }

    /// Asks the core to rank what the page offers for what is typed.
    private func rank() {
        guard ranks(page), session > 0 else { return }
        let offers = offered(page).map(\.offer)
        store.rankPanel(session: session, query: query, offers: offers, chats: page == .threads ? "all" : "recent")
    }

    /// Shows what the core ranked when it is for this panel and what is typed now.
    private func take(_ ranking: PanelRanking?) {
        guard let ranking, ranking.session == session, ranking.query == query, ranks(page) else { return }
        let fresh = ranked?.query != ranking.query
        ranked = ranking
        if fresh { highlighted.key(startIndex(page)) }
    }

    /// What the page offers before the core has ranked it: its commands, or every chat.
    private func unranked(_ page: PanelPage) -> [PanelSection] {
        guard page == .commands else { return [PanelSection(title: "Chats and Threads", items: botItems + groupItems + threadItems)] }
        let offered = offered(page).filter { $0.offer.kind == .command }
        var sections: [PanelSection] = []
        for entry in offered {
            guard let last = sections.last, last.title == entry.offer.section else {
                sections.append(PanelSection(title: entry.offer.section, items: [entry.item]))
                continue
            }
            sections[sections.count - 1] = PanelSection(title: last.title, items: last.items + [entry.item])
        }
        return sections
    }

    /// The core's sections, each row the item it names or the chat, with what fits set off.
    private func rankedSections(_ ranked: [PanelRanking.Section], offered: [Offered], wraps: Bool = false) -> [PanelSection] {
        let items = Dictionary(offered.map { ($0.offer.id, $0.item) }, uniquingKeysWith: { first, _ in first })
        return ranked.compactMap { section in
            let rows = section.rows.compactMap { row -> PanelItem? in
                guard var item = row.kind == .item ? items[row.id] : chatItem(row) else { return nil }
                item.id = "\(section.title)/\(row.kind.rawValue)/\(row.id)/\(row.message?.quote ?? "")"
                item.pickID = row.id
                item.wraps = wraps
                item.titleParts = row.title
                if !row.detail.isEmpty { item.detailFound = row.detail }
                if let hint = row.hint { item.detailFound = [FoundPart(text: "\(hint.label) · ")] + hint.parts }
                return item
            }
            return rows.isEmpty ? nil : PanelSection(title: section.title, items: rows)
        }
    }

    /// A thread, a bot or a group chat the core found, opened at the message it was found by.
    private func chatItem(_ row: PanelRanking.Row) -> PanelItem? {
        let found: (item: PanelItem, chatID: String)? =
            switch row.kind {
            case .thread: store.anyThread(row.id).map { (threadItem($0), $0.id) }
            case .bot: store.bot(row.id).map { (botItem($0), $0.chatID) }
            case .group: store.group(row.id).map { (groupItem($0), $0.chatID) }
            case .item: nil
            }
        guard var item = found?.item, let chatID = found?.chatID else { return nil }
        guard let message = row.message else { return item }
        let searched = query.trimmingCharacters(in: .whitespacesAndNewlines)
        let speaker = message.byUser ? "You: " : "Agent: "
        let parts = message.parts.map { FoundPart(text: $0.text, matched: $0.matched) }
        item.detailFound = [FoundPart(text: speaker)] + parts
        item.message = true
        if let passage = message.passage {
            item.detailFound = parts
            let thread = row.kind == .thread ? store.anyThread(row.id) : nil
            let project = thread.map { store.project($0.projectID)?.name ?? CoreBridge.pathName($0.cwd) }
            item.passageOf = PanelItem.Source(
                icon: item.icon, words: [project, item.title].compactMap { $0 }, speaker: passage == .highlight ? "" : speaker
            )
            item.icon =
                switch passage {
                case .message: .symbol(.messageSquareText)
                case .quote: .symbol(.quote)
                case .highlight: .symbol(.highlighter)
                }
        }
        if let at = message.at { item.note = Time.ago(at).capitalizedFirst }
        if let quote = message.quote.flatMap(QuoteLink.init(written:)) {
            item.action = { store.openQuote(quote) }
            return item
        }
        item.action = {
            store.reveal(chatID)
            store.lightFound(searched, itemID: message.itemID)
        }
        return item
    }

    /// What the page offers the core to rank, each with the row it is.
    private func offered(_ page: PanelPage) -> [Offered] {
        guard page == .commands || asks(page) else { return [] }
        let commands: [(String, [PanelItem])] =
            Platform.name == "macos"
            ? [("This Bot", botCommands), ("This Group", groupCommands), ("This Thread", threadCommands), ("Commands", self.commands)]
            // On iOS the sheet hides the thread, so its actions stay on the thread's screen, all but finding in it.
            : [("Commands", (findItem.map { [$0] } ?? []) + self.commands)]
        let start = { (project: Project) in store.startNewThread(in: project) }
        let projects: [(String, [PanelItem])] = [
            ("New Thread In", projectItems(shortcuts: false, pick: start)), ("Without a Project", noProjectItems(title: "New Thread", pick: start)),
        ]
        return commands.flatMap { section, items in items.map { Offered(.command, section, $0) } }
            + suggestions.map { Offered(.suggestion, "Suggestions", $0) }
            + projects.flatMap { section, items in items.map { Offered(.project, section, $0) } }
            + settingsItems
    }

    /// The choices of other pages, offered to a search from the commands.
    private var suggestions: [PanelItem] {
        let ask = PanelItem(id: "ask-ai", title: "Ask AI", detail: "Find threads, messages and settings in your own words", icon: .symbol(.sparkles), keepsOpen: true) {
            open(.ask(""))
        }
        let appearances = [ask] + Appearance.allCases.map { option in
            PanelItem(id: "suggest-appearance-\(option.rawValue)", title: "Appearance: \(option.label)", detail: "", icon: .symbol(option.symbol)) {
                Appearance.choose(option)
            }
        }
        let connected = store.servers.filter { $0.state == .connected }
        guard connected.count > 1 else { return appearances }
        return appearances + connected.map { server in
            PanelItem(id: "suggest-add-project-\(server.id)", title: "Add Project on \(server.shortName)", detail: "", icon: .symbol(.folderPlus), keepsOpen: true) {
                open(.sources(server.id))
            }
        }
    }

    /// The groups of the settings, each opened lit as the settings' search opens it.
    private var settingsItems: [Offered] {
        SettingsEntry.all.filter { $0.shown && SettingsSection.shown.contains($0.section) }.map { entry in
            let item = PanelItem(id: "setting-\(entry.id)", title: entry.title, detail: entry.detail, icon: .symbol(entry.section.symbol)) {
                store.openSettingsFound(entry)
            }
            var offered = Offered(.setting, "Settings", item)
            offered.offer.keywords = entry.keywords.split(separator: " ").map(String.init) + [entry.section.title]
            return offered
        }
    }

    // MARK: Asking AI

    private func asks(_ page: PanelPage) -> Bool {
        guard case .ask = page else { return false }
        return true
    }

    private var typed: String { query.trimmingCharacters(in: .whitespacesAndNewlines) }

    /// The field's text. Another question takes the highlight off the last one's answers as it is typed,
    /// so that a Return right behind it asks.
    private var typing: Binding<String> {
        Binding(get: { query }, set: { text in
            if asks(page), text != query, !text.isEmpty { highlighted.key(-1) }
            query = text
        })
    }

    private var asking: Bool { ShownPage.asking(asked, answer) }

    /// Nothing is found yet, so there is no row to move to or open.
    private var waitsForRows: Bool { asks(page) && asking && answer?.sections.isEmpty ?? true }

    /// Return asks what is typed, as the keys chose no row since.
    private var asksTyped: Bool { asks(page) && !typed.isEmpty && (highlighted.shown ?? -1) < 0 }

    /// Asks what is typed on a page of its own, or shows what can be asked.
    private func openAsk() {
        open(.ask(typed.hasPrefix(">") ? "" : typed))
    }

    private func ask(_ question: String) {
        guard !question.isEmpty else { return }
        query = ""
        (asked, answer) = (question, nil)
        askedAt = Date().timeIntervalSince1970
        highlighted.key(startIndex(page))
        #if os(iOS)
        Platform.endEditing()
        #endif
        store.askPanel(session: session, question: question, offers: offered(.commands).filter { $0.item.id != "ask-ai" }.map(\.offer))
    }

    /// Stops the question that runs, which goes back in the field unless another is typed.
    private func stopAsking() {
        guard asking, let asked else { return }
        store.stopAsking()
        if typed.isEmpty { query = asked }
        (self.asked, answer) = (nil, nil)
        highlighted.key(startIndex(page))
    }

    /// Shows what came for the question. The row the keys moved to stays chosen where it goes.
    private func take(_ came: PanelAnswer?) {
        guard asks(page), let came, came.session == session, came.question == asked else { return }
        let place = { (item: (PanelItem) -> Bool) in sections(page).flatMap(\.items).first(where: item) }
        let moved = highlighted.shown.map { $0 > startIndex(page) } ?? false
        let chosen = moved ? place { $0.index == highlighted.index }?.id : nil
        answer = came
        guard highlighted.shown != nil else { return }
        highlighted.key(chosen.flatMap { id in place { $0.id == id }?.index } ?? startIndex(page))
    }

    /// A row that asks AI, under a search that found nothing or reads like a question.
    private func askSection(after found: [PanelSection]) -> [PanelSection] {
        guard !typed.isEmpty, !typed.hasPrefix(">") else { return [] }
        guard found.isEmpty || typed.split(whereSeparator: \.isWhitespace).count > 2 else { return [] }
        let item = PanelItem(id: "ask-typed", title: "Ask AI", detail: "“\(typed)”", icon: .symbol(.sparkles), keepsOpen: true) { openAsk() }
        return [PanelSection(title: "Ask", items: [item])]
    }

    private static let examples = [
        "Where did I ask about the login bug?", "What did I highlight this week?", "Threads I worked on yesterday", "Where do I change how titles are written?",
    ]

    private var askSections: [PanelSection] {
        guard let asked else {
            let examples = Self.examples.map { example in
                PanelItem(id: example, title: example, detail: "", icon: nil, keepsOpen: true) { ask(example) }
            }
            return [PanelSection(title: "Try Asking", items: examples)]
        }
        let found = answer.map { rankedSections($0.sections, offered: offered(.commands), wraps: true) } ?? []
        guard !asking else { return found }
        let thread = PanelItem(id: "ask-thread", title: "Ask in a New Thread", detail: "Opens with your question, ready to send", icon: .symbol(.squarePen)) {
            store.startNewThread(asking: asked)
        }
        guard answer?.phase != .failed else {
            let again = PanelItem(id: "ask-again", title: "Try Again", detail: "", icon: .symbol(.rotateCw), keepsOpen: true) { ask(asked) }
            return [PanelSection(title: "", items: [again, thread])]
        }
        return found + [PanelSection(title: found.isEmpty ? "Nothing Found" : "Not What You Meant?", items: [thread])]
    }

    // MARK: The thread's files

    private func searchesFiles(_ page: PanelPage) -> Bool {
        page == .files || page == .contents
    }

    /// The name of the folder the files are searched in: the project's, or the bot's.
    private var folderTitle: String {
        guard let target = store.fileSearchTarget else { return "Files" }
        return store.project(target.projectID)?.name ?? target.name
    }

    private var fileItems: [PanelItem] {
        guard store.fileSearchTarget != nil else { return [] }
        guard let paths else {
            return browseError == nil ? (0..<8).map { .placeholder($0, lines: 2) } : []
        }
        return paths.files.map { file in
            let folder = (file.path as NSString).deletingLastPathComponent
            var item = PanelItem(id: "file-\(file.path)", title: (file.path as NSString).lastPathComponent, detail: folder, icon: .symbol(FileSymbol.symbol(for: file.path))) {
                store.openFile(FileLink(path: file.path, line: nil, endLine: nil))
            }
            item.titleParts = file.name
            item.detailFound = file.folder.isEmpty ? nil : file.folder
            return item
        }
    }

    /// Each file that has matches, then its lines.
    private var lineItems: [PanelItem] {
        guard store.fileSearchTarget != nil, !query.isEmpty else { return [] }
        guard let contents else {
            return browseError == nil ? (0..<8).map { .placeholder($0, lines: 1) } : []
        }
        return contents.files.flatMap { file in
            let header = PanelItem(id: "header-\(file.path)", title: file.name, detail: file.folder, icon: .symbol(FileSymbol.symbol(for: file.path)), look: .fileHeader(file))
            return [header] + file.lines.map { line in
                PanelItem(id: "line-\(file.path):\(line.line)", title: line.text, detail: "", icon: .symbol(.file), look: .line(line)) {
                    store.openFile(FileLink(path: file.path, line: line.line, endLine: nil))
                }
            }
        }
    }

    private var appearanceItems: [PanelItem] {
        let current = Appearance.current
        return Appearance.allCases.map { option in
            var item = PanelItem(id: "appearance-\(option.rawValue)", title: option.label, detail: "", icon: .symbol(option.symbol)) {
                Appearance.choose(option)
            }
            item.note = option == current ? "Current" : nil
            return item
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
        if store.forks(thread) {
            items.append(PanelItem(id: "fork", title: "Fork", detail: "Go on from the last reply in a new thread", icon: .symbol(.gitFork)) {
                store.fork(thread)
            })
        }
        if let source = thread.mergesInto.flatMap(store.anyThread) {
            items.append(PanelItem(id: "merge-back", title: "Merge Back", detail: source.title, icon: .symbol(.gitMerge)) {
                store.mergeBack(thread)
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
        ] + fileCommands + [
            addProject,
            PanelItem(id: "add-server", title: "Add Server", detail: "A machine that runs your agents", icon: .symbol(.server)) {
                store.showsAddServer = true
            },
        ]
        let settings = keyed(PanelItem(id: "settings", title: "Settings", detail: "Appearance, servers and projects", icon: .symbol(.settings)) {
            store.openSettings()
        }, "settings.open")
        let appearance = keyed(PanelItem(id: "appearance", title: "Appearance", detail: "System, light or dark", icon: .symbol(.sunMoon), keepsOpen: true) {
            open(.appearance)
        }, "appearance.choose")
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
        return serverUpdates + always + appUpdate + [settings, appearance] + shortcuts + [usage]
    }

    /// Going to a file of the open thread's folder and searching its files, while it has one.
    private var fileCommands: [PanelItem] {
        guard store.fileSearchTarget != nil else { return [] }
        var file = PanelItem(id: "go-to-file", title: "Go to File", detail: "Open a file of this thread's folder", icon: .symbol(.fileSearch), keepsOpen: true) {
            open(.files)
        }
        file.keys = store.shortcuts.label("filePicker.toggle")
        var search = PanelItem(id: "search-contents", title: "Search Project Contents", detail: "Find text in this thread's files", icon: .symbol(.textSearch), keepsOpen: true) {
            open(.contents)
        }
        search.keys = store.shortcuts.label("projectSearch.toggle")
        return [file, search]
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
        #if os(iOS)
        guard page.isTyped else { return push(page) }
        KeyboardLift.raise(asks: asks(page)) { push(page) }
        #else
        push(page)
        #endif
    }

    private func push(_ page: PanelPage) {
        guard !inStack else { return next = page }
        under.append(now(self.page))
        pages.append(page)
        arrive()
    }

    private func close() {
        guard inStack else { return store.closePanel() }
        (leavePushedPanel ?? dismiss)()
    }

    private func back() {
        guard pages.count > 1 else { return }
        leave(for: pages.dropLast())
    }

    /// Goes back to the last of `path`, which shows what it did when it was left.
    private func leave(for path: [PanelPage]) {
        let left = page
        gone = (left, now(left))
        let back = under.indices.contains(path.count - 1) ? under[path.count - 1] : nil
        under = Array(under.prefix(path.count - 1))
        pages = path
        arrive(from: left, to: back)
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

    /// Starts the page anew. Back `from` Ask AI, the search it was opened with is there again.
    private func arrive(from left: PanelPage? = nil, to back: ShownPage? = nil) {
        stopAsking()
        if !inStack { store.panelShows = page }
        var search = ""
        if case .ask(let question) = left { search = question }
        ranked = back?.query == search ? back?.ranked : nil
        highlighted.key(startIndex(page))
        store.clearPanelNotice()
        copied = false
        listing = nil
        images = nil
        paths = nil
        contents = nil
        options = ContentOptions()
        browseError = nil
        (asked, answer) = (nil, nil)
        query = search
        switch page {
        case .ask(let question): ask(question)
        case .folder: query = "~/"
        case .icon, .files: browse()
        case .github(let id): store.loadRepos(id)
        case .sources(let id) where store.github[id] == .ready: store.loadRepos(id)
        case .commands, .threads: rank()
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
        case .files:
            guard let target = store.fileSearchTarget else { return }
            store.searchPaths(in: target, query: query) { result in
                answered(asked, result) { paths = $0 }
            }
        case .contents:
            guard let target = store.fileSearchTarget, !query.isEmpty else {
                browsesAnswered = asked
                contents = nil
                browseError = nil
                return
            }
            store.searchContents(in: target, query: query, options: options) { result in
                answered(asked, result) { contents = $0 }
            }
        default: return
        }
        // The files' searches wait out the core's pause before asking, so their placeholders wait longer.
        let filesSearched = page == .files || page == .contents
        DispatchQueue.main.asyncAfter(deadline: .now() + (filesSearched ? 0.4 : 0.15)) {
            guard asked == browsesAsked, browsesAnswered < asked else { return }
            listing = nil
            images = nil
            paths = nil
            contents = nil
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
        case .folder, .icon, .files, .contents: true
        default: false
        }
    }

    private func run(_ item: PanelItem) {
        guard item.selectable else { return }
        if ranks(page), let id = item.pickID, !query.trimmingCharacters(in: .whitespaces).isEmpty {
            store.panelPicked(query: query, id: id)
        }
        if !item.keepsOpen { close() }
        item.action()
    }

    #if os(macOS)
    /// Takes the keys the panel is steered with. `false` leaves the key to the search field.
    private func handle(_ event: NSEvent) -> Bool {
        let items = sections(page).flatMap(\.items)
        let command = event.modifierFlags.contains(.command)
        switch event.keyCode {
        case 53 where asking:
            stopAsking()
        case 53:
            pages.count > 1 ? back() : close()
        case 125:
            highlighted.key(min(highlighted.index + 1, max(0, items.filter(\.selectable).count - 1)))
        case 126:
            highlighted.key(max(highlighted.index - 1, 0))
        case 36 where asksTyped, 76 where asksTyped:
            ask(typed)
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
        case 48 where event.modifierFlags.intersection([.command, .control, .option, .shift]).isEmpty:
            guard !ranks(page) else {
                openAsk()
                return true
            }
            guard case .folder = page else { return asks(page) }
            guard let item = items.first(where: { $0.index == highlighted.index }), item.keepsOpen else { return true }
            run(item)
        default:
            guard command, let digit = Int(event.charactersIgnoringModifiers ?? ""), (1...9).contains(digit),
                let item = numbered(digit, in: items)
            else { return false }
            run(item)
        }
        return true
    }

    /// The row ⌘ and the digit run: the one that shows the digit, or else the digit's selectable row.
    private func numbered(_ digit: Int, in items: [PanelItem]) -> PanelItem? {
        guard items.contains(where: { $0.shortcut != nil }) else {
            return items.first { $0.selectable && $0.index == digit - 1 }
        }
        return items.first { $0.shortcut == digit }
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
        case .ask(let question): question.isEmpty
        case .newProject, .folder, .newBot, .files, .contents, .snooze: true
        default: false
        }
    }
}

/// What a page shows: what is typed, what the core ranked, the question asked and the rows.
private struct ShownPage {
    let query: String
    let ranked: PanelRanking?
    let asked: String?
    let answer: PanelAnswer?
    let sections: [PanelSection]

    var asking: Bool { Self.asking(asked, answer) }
    var waitsForRows: Bool { asking && answer?.sections.isEmpty ?? true }

    static func asking(_ asked: String?, _ answer: PanelAnswer?) -> Bool { asked != nil && answer?.running ?? true }
}

private struct PanelSection: Identifiable {
    let title: String
    let items: [PanelItem]
    var id: String { title }
}

/// What the panel offers the core to rank, and the row it is.
private struct Offered {
    var offer: PanelOffer
    let item: PanelItem

    init(_ kind: PanelOffer.Kind, _ section: String, _ item: PanelItem) {
        offer = PanelOffer(id: item.id, kind: kind, section: section, title: item.title, detail: item.detail)
        self.item = item
    }
}

private struct PanelItem: Identifiable {
    /// How the row is drawn: as a row of the panel, a file whose lines follow, or one of its lines.
    enum Look: Equatable {
        case row
        case fileHeader(FoundContents.File)
        case line(FoundContents.Line)
    }

    enum Icon {
        case symbol(Symbol)
        case project(Project?)
        /// The image itself, as the project's icon would show it.
        case image(ProjectImage, of: Project)
        case bot(BotInfo)
        case group(GroupInfo)
    }

    struct Source {
        let icon: Icon?
        let words: [String]
        /// Who wrote it, before its words.
        let speaker: String
    }

    var id: String
    let title: String
    let detail: String
    /// Shown instead of `detail`, between dots.
    var detailParts: [String] = []
    /// The title and the detail with what the search found set off, instead of `title` and `detail`.
    var titleParts: [FoundPart]?
    var detailFound: [FoundPart]?
    /// Its detail is the message it was found by.
    var message = false
    /// What was found takes a few lines rather than one.
    var wraps = false
    /// Where the message, the quote or the highlight it shows is, under its words.
    var passageOf: Source?
    var look = Look.row
    /// The id the core ranked it by.
    var pickID: String?
    /// The detail follows the title on its line.
    var oneLine = false
    var icon: Icon?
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
    var action: () -> Void

    var selectable: Bool {
        guard case .fileHeader = look else { return !off && placeholderLines == 0 }
        return false
    }

    static func placeholder(_ position: Int, lines: Int) -> PanelItem {
        var item = PanelItem(id: "placeholder-\(position)", title: "", detail: "", icon: .symbol(.folder)) {}
        item.placeholderLines = lines
        item.index = position
        return item
    }

    init(
        id: String, title: String, detail: String, icon: Icon?, shortcut: Int? = nil, keepsOpen: Bool = false, look: Look = .row,
        action: @escaping () -> Void = {}
    ) {
        self.id = id
        self.title = title
        self.detail = detail
        self.icon = icon
        self.shortcut = shortcut
        self.keepsOpen = keepsOpen
        self.look = look
        self.action = action
    }
}

private struct PanelRow: View {
    static let height: CGFloat = scaled(52)
    static let oneLineHeight: CGFloat = scaled(40)
    static let fileHeight: CGFloat = scaled(30)
    static let lineHeight: CGFloat = scaled(26)
    private static let lineNumberWidth: CGFloat = scaled(40)
    static let sideMargin: CGFloat = 8
    private static let inset: CGFloat = 10
    private static let iconGap: CGFloat = 12
    /// Where what a row shows starts and ends, and where its title starts.
    static let edge = sideMargin + inset
    static let titleEdge = edge + PlatformImage.symbolSide(iconSize) + iconGap
    static let radius = Radius.md
    static let margin = EdgeInsets(top: 0, leading: sideMargin, bottom: 0, trailing: sideMargin)
    private static let titleHeight: CGFloat = scaled(17)
    private static let detailHeight: CGFloat = scaled(15)
    private static let dotGap: CGFloat = 6
    private static let foundLines = 3
    /// Its icon, beside a title and a detail under it.
    static let iconSize = IconSize.lg

    let item: PanelItem
    @State private var faded = false

    private var wraps: Bool { item.wraps && item.detailFound != nil }

    var body: some View {
        content
            .padding(.horizontal, Self.inset)
            .padding(.vertical, wraps ? 10 : 0)
            .frame(height: wraps ? nil : Self.height(item))
            .frame(maxWidth: .infinity, alignment: .leading)
            .opacity(.disabled, when: item.off)
            .padding(.horizontal, Self.sideMargin)
            .opacity(.disabled, when: faded)
            .animation(item.placeholderLines > 0 ? .easeInOut(duration: 0.8).repeatForever(autoreverses: true) : nil, value: faded)
            .onAppear { faded = item.placeholderLines > 0 }
            .onChange(of: item.placeholderLines) { faded = item.placeholderLines > 0 }
    }

    @ViewBuilder private var content: some View {
        switch item.look {
        case .row: row
        case .fileHeader(let file): fileHeader(file)
        case .line(let line): lineRow(line)
        }
    }

    /// A file that has matches: its icon, its name, its folder and how many matches.
    private func fileHeader(_ file: FoundContents.File) -> some View {
        HStack(spacing: 8) {
            Image(FileSymbol.symbol(for: file.path), size: .md)
                .foregroundStyle(Color.themeMutedForeground)
            Text(file.name)
                .font(.ui(.sm, weight: .medium))
                .lineLimit(1)
                .layoutPriority(1)
            Text(file.folder)
                .font(.ui(.xs))
                .foregroundStyle(Color.themeMutedStrongerForeground)
                .lineLimit(1)
                .truncationMode(.middle)
            Spacer(minLength: 8)
            Text("\(file.count)")
                .font(.ui(.xs, weight: .medium))
                .foregroundStyle(Color.themeMutedStrongerForeground)
                .monospacedDigit()
        }
    }

    /// A line of a file: its number, then its text in its colours with the matches lit.
    private func lineRow(_ line: FoundContents.Line) -> some View {
        HStack(spacing: 10) {
            Text("\(line.line)")
                .font(.ui(.xs, design: .monospaced))
                .foregroundStyle(Color.themeMutedStrongerForeground)
                .monospacedDigit()
                .frame(width: Self.lineNumberWidth, alignment: .trailing)
            Text(line.shown)
                .font(.ui(.xs, design: .monospaced))
                .foregroundStyle(Color.themeForeground)
                .lineLimit(1)
                .truncationMode(.tail)
            Spacer(minLength: 0)
        }
    }

    private var row: some View {
        HStack(alignment: wraps ? .top : .center, spacing: Self.iconGap) {
            if let icon = item.icon {
                self.icon(icon, size: Self.iconSize)
                    .frame(width: PlatformImage.symbolSide(Self.iconSize), height: PlatformImage.symbolSide(Self.iconSize))
            }
            VStack(alignment: .leading, spacing: wraps ? 4 : 2) {
                if let source = item.passageOf {
                    passage(of: source)
                } else if item.placeholderLines > 0 {
                    placeholderLines
                } else if item.oneLine {
                    HStack(spacing: Self.dotGap) {
                        Text(titleText)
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
                    Text(titleText)
                        .font(.ui(.md))
                        .lineLimit(1)
                        .frame(height: Self.titleHeight)
                    if wraps, let found = item.detailFound {
                        Text(Self.setOff(found, size: .sm))
                            .font(.ui(.sm))
                            .foregroundStyle(Color.themeMutedForeground)
                            .lineLimit(Self.foundLines)
                            .fixedSize(horizontal: false, vertical: true)
                    } else if let found = item.detailFound {
                        Text(Self.setOff(found, size: .xs))
                            .font(.ui(.xs))
                            .foregroundStyle(Color.themeMutedForeground)
                            .lineLimit(1)
                            .truncationMode(item.message ? .tail : .middle)
                            .frame(height: Self.detailHeight)
                    } else if !item.detailParts.isEmpty {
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
    }

    /// The words, then where they are.
    @ViewBuilder private func passage(of source: PanelItem.Source) -> some View {
        let speaker = Text(source.speaker).foregroundStyle(Color.themeMutedForeground)
        Text("\(speaker)\(Text(Self.setOff(item.detailFound ?? [], size: .md)))")
            .font(.ui(.md))
            .foregroundStyle(Color.themeForeground)
            .lineLimit(Self.foundLines)
            .fixedSize(horizontal: false, vertical: true)
        HStack(spacing: Self.dotGap) {
            if let icon = source.icon { self.icon(icon, size: .xs) }
            dotted(source.words)
        }
    }

    private var titleText: AttributedString {
        guard let parts = item.titleParts else { return AttributedString(item.title) }
        return Self.setOff(parts, size: .md)
    }

    /// The parts, with what the search found in bold in the foreground's colour.
    private static func setOff(_ parts: [FoundPart], size: TextSize) -> AttributedString {
        parts.reduce(into: AttributedString()) { line, part in
            var piece = AttributedString(part.text)
            if part.matched {
                piece.font = .ui(size, weight: .semibold)
                piece.foregroundColor = .themeForeground
            }
            line += piece
        }
    }

    /// A row with only its title, or with its detail on the title's line, is one line tall.
    static func height(_ item: PanelItem) -> CGFloat {
        switch item.look {
        case .fileHeader: return fileHeight
        case .line: return lineHeight
        case .row:
            let titleOnly = item.placeholderLines == 0 && item.detail.isEmpty && item.detailParts.isEmpty && item.detailFound == nil
            return item.oneLine || titleOnly ? oneLineHeight : height
        }
    }

    private var detailParts: some View { dotted(item.detailParts) }

    private func dotted(_ parts: [String]) -> some View {
        HStack(spacing: Self.dotGap) {
            ForEach(Array(parts.enumerated()), id: \.offset) { position, part in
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

    @ViewBuilder private func icon(_ icon: PanelItem.Icon, size: IconSize) -> some View {
        switch icon {
        case .symbol where item.placeholderLines > 0:
            RoundedRectangle(cornerRadius: Radius.xs, style: .continuous)
                .fill(Color.themeMutedStrongestPlusForeground)
                .frame(width: PlatformImage.symbolSide(size), height: PlatformImage.symbolSide(size))
        case .symbol(let name):
            Image(name, size: size)
                .foregroundStyle(Color.themeMutedForeground)
        case .project(let project):
            ProjectIcon(project: project, size: size)
        case .image(let image, let project):
            ProjectImageIcon(image: image, project: project, size: size)
        case .bot(let bot):
            BotFace(bot: bot, size: size)
        case .group(let group):
            GroupFaces(faces: group.faces, size: size)
        }
    }
}

extension EnvironmentValues {
    /// Pops the first of the pushed panel's pages, and all that came after it.
    @Entry var leavePushedPanel: DismissAction?
}
