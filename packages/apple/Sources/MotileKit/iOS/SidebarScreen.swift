#if os(iOS)
import SwiftUI

/// The sidebar: the awake bots, the drafts, every active thread on every server, the working, the snoozed and the
/// archived ones, the servers and the account. On a phone it lies under the thread; in a wide window beside it.
struct SidebarScreen: View {
    @Environment(AppStore.self) private var store
    @Environment(Drawer.self) private var drawer
    /// The sidebar lies under the thread, which comes back over it when something is opened.
    var underThread = true
    @AppStorage(AppStore.botsExpandedKey) private var botsExpanded = true
    @AppStorage(AppStore.threadsExpandedKey) private var threadsExpanded = true
    @AppStorage(AppStore.archivedExpandedKey) private var archivedExpanded = false
    @AppStorage(AppStore.workingExpandedKey) private var workingExpanded = true
    @AppStorage(AppStore.snoozedExpandedKey) private var snoozedExpanded = false
    @AppStorage(AppStore.sleepingExpandedKey) private var sleepingExpanded = true
    @AppStorage("sidebar.serversExpanded") private var serversExpanded = false
    @State private var height: CGFloat = 0
    @State private var renaming: ThreadInfo?
    @State private var deleting: ThreadInfo?
    @FocusState private var searchFocused: Bool
    /// The row a swipe has slid aside, by its id in the list.
    @State private var swiped: String?
    /// Why a swipe couldn't archive a thread: its agent is still at it.
    @State private var busy = ""
    @State private var showsBusy = false
    /// The search's result the arrow keys are on, which return opens.
    @State private var highlighted = Highlight()
    @State private var listJumps = ListJumps()

    var body: some View {
        let searching = store.isSearchingThreads
        let bots = searching ? [] : store.listedBots
        let active = searching ? [] : store.listedActive
        let sections: [(section: ThreadSection, threads: [ThreadInfo])] = searching ? [] : [
            (.working, store.listedWorking), (.sleeping, store.listedSleeping), (.snoozed, store.snoozedThreads),
            (.archived, store.archivedThreads),
        ]
        let results = store.searchResults
        // Only keys steer the results, so without a keyboard none is lit.
        let highlightedID = store.shortcuts.shown && results.indices.contains(highlighted.index) ? results[highlighted.index].id : nil
        let shown = Shown(projects: store.projectsByID, selection: store.selection, swiped: swiped, highlighted: highlightedID)
        let starting = searching ? [] : store.startingDrafts
        let items = searching ? searchItems(results) : items(bots: bots, active: active, starting: starting, sections: sections)
        let revealedIndex = items.firstIndex { ($0.thread?.id ?? $0.startingDraft?.id) == store.revealedThreadID }
        // The thread goes to the top; its section's line only comes along when it is right above
        // it, so that a thread near the line isn't left down the screen under it.
        let revealedAnchor = revealedIndex.flatMap { index in
            items.indices.contains(index - 1) && items[index - 1].isHeader ? items[index - 1].id : nil
        }
        VStack(spacing: 0) {
            header
            RecycledList(
                items: items, bottomInset: 12,
                scrollTarget: searching
                    ? highlighted.shown.flatMap { results.indices.contains($0) ? "result:\(results[$0].id)" : nil } : revealedIndex.map { items[$0].id } ?? steppedItem(in: items),
                scrollsTargetToTop: !searching && store.revealedThreadID != nil,
                scrollAnchor: revealedAnchor,
                scrolled: { self.swiped = nil },
                rowInset: UIEdgeInsets(top: rowMargin.top, left: rowMargin.leading, bottom: rowMargin.bottom, right: rowMargin.trailing),
                rowRadius: 8,
                movable: { item in
                    guard !searching, let thread = item.listedThread, store.moves(thread) else { return nil }
                    return store.movesAmong(thread)
                },
                moved: { item, index in
                    guard let thread = item.listedThread else { return }
                    let list = store.movesAmong(thread)
                    store.move(thread, to: index, among: items.map { $0.listedThread.map(store.movesAmong) == list ? $0.listedThread : nil })
                },
                menu: { item in
                    if let bot = item.bot { return store.botActions(for: bot) }
                    if let group = item.group { return store.groupActions(for: group) }
                    guard let thread = item.thread else { return [] }
                    return store.rowActions(for: thread, rename: beginRename, delete: { deleting = $0 })
                },
                pointed: { item, row, view in
                    if case .result(let result) = item, let index = results.firstIndex(where: { $0.id == result.id }) { highlighted.point(index) }
                    ThreadPeek.shared.point(at: item?.peeked, row: row, in: view, store: store)
                },
                stretched: "gap",
                stretchedLeast: ListDivider.height,
                jumps: listJumps
            ) { item in
                row(item, shown: shown)
            }
            .overlay { ListJumpButtons(jumps: listJumps) }
            .onChange(of: store.swipeStep) { _, id in
                guard let thread = id.flatMap({ store.anyThread($0) }) else { return }
                swiped = thread.section == .active ? thread.id : "slim:\(thread.id)"
            }
            .onChange(of: store.revealedThreadID) { _, revealed in
                guard let revealed else { return }
                guard let section = store.shelf(of: revealed) else {
                    if store.isChat(revealed) { botsExpanded = true } else { threadsExpanded = true }
                    return
                }
                expanded(section).wrappedValue = true
            }
            if let undo = store.undo {
                UndoRow(notice: undo)
                    .appearing()
            }
            footer(results)
        }
        .contentShape(Rectangle())
        .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { height = $0 }
        .onTapGesture { Platform.endEditing() }
        .animation(.easeOut(duration: 0.15), value: store.undo)
        .onChange(of: store.threadsShown) {
            ThreadPeek.shared.hide()
            guard underThread else { return }
            drawer.isOpen = false
        }
        .onChange(of: store.find.shown) { _, shown in
            guard shown else { return }
            showThread()
        }
        .alert(busy, isPresented: $showsBusy) {
            Button("OK", role: .cancel) {}
        } message: {
            Text("Stop it first, then archive it.")
        }
        .threadPrompts(renaming: $renaming, deleting: $deleting)
    }

    private var header: some View {
        HStack(spacing: 10) {
            Mark()
                .fill(Color.themeForeground)
                .frame(width: 24, height: 24)
                .accessibilityElement()
                .accessibilityAddTraits(.isImage)
                .accessibilityLabel("Motile")
            Spacer()
            Menu {
                MenuItem("New Thread", symbol: .squarePen) { store.newThread() }
                MenuItem("Add Project", symbol: .folderPlus) { store.addProject() }
                    .disabled(store.servers.isEmpty)
                MenuItem("Create Bot", symbol: .botFace) { store.openNewBot() }
                    .disabled(store.botServers.isEmpty)
                MenuItem("Create Group Chat", symbol: .botGroup) { store.openNewGroup() }
                    .disabled(store.botServers.isEmpty)
            } label: {
                Image(.plus, size: .lg)
                    .foregroundStyle(Color.themeForeground)
                    .frame(width: GlassButtonStyle.side, height: GlassButtonStyle.side)
                    .contentShape(Circle())
            }
            .buttonStyle(.plain)
            .glassButton(in: Circle())
            .accessibilityLabel("New thread, project or bot")
            Button {
                store.openPanel(.commands)
            } label: {
                Image(.command, size: .lg)
                    .foregroundStyle(Color.themeForeground)
                    .frame(width: GlassButtonStyle.side, height: GlassButtonStyle.side)
                    .contentShape(Circle())
            }
            .buttonStyle(.plain)
            .glassButton(in: Circle())
            .accessibilityLabel("Commands")
        }
        .padding(.leading, sidebarEdge)
        .padding(.trailing, sidebarRowInset + 2)
        .padding(.top, 6)
        .padding(.bottom, 12)
    }

    /// The awake bots and group chats, then the drafts and the active threads, each under a line
    /// while both are there, and under them the working, the snoozed and the archived ones: each a
    /// line that opens into their list. The working one lists the drafts being sent first.
    private func items(
        bots: [ThreadInfo], active: [ThreadInfo], starting: [ListedDraft], sections: [(section: ThreadSection, threads: [ThreadInfo])]
    ) -> [SidebarItem] {
        var items: [SidebarItem] = []
        let drafts = store.listedDrafts
        let shelves = AppStore.showsTopShelves(bots: bots, active: active, drafts: drafts)
        if shelves { items.append(.topHeader(.bots, bots.count)) }
        if !shelves || botsExpanded {
            items += bots.map { store.bot(ofChat: $0.id).map(SidebarItem.bot) ?? store.group(ofChat: $0.id).map(SidebarItem.group) ?? .active($0) }
        }
        if shelves { items.append(.topHeader(.threads, drafts.count + active.count)) }
        if !shelves || threadsExpanded {
            items.append(.drafts)
            items += active.map(SidebarItem.active)
            if bots.isEmpty && active.isEmpty { items.append(.empty) }
            if store.offersNewThread(drafts: drafts, active: bots + active) {
                items.append(.newThread)
            }
        }
        let shown = sections.filter { !$0.threads.isEmpty || ($0.section == .working && !starting.isEmpty) }
        guard !shown.isEmpty else { return items }
        // The gap holds the sections at the bottom while everything fits.
        items.append(.gap)
        for (section, threads) in shown {
            let starting = section == .working ? starting : []
            items.append(.header(section, starting.count + threads.count))
            guard expanded(section).wrappedValue else { continue }
            items += starting.map(SidebarItem.starting) + threads.map {
                store.bot(ofChat: $0.id).map(SidebarItem.slimBot) ?? store.group(ofChat: $0.id).map(SidebarItem.slimGroup) ?? .slim($0)
            }
        }
        return items
    }

    /// The list's row that has what the keys last opened. The drafts are one row together.
    private func steppedItem(in items: [SidebarItem]) -> SidebarItem.ID? {
        switch store.steppedTo {
        case .thread(let id): items.first { $0.listedThread?.id == id }?.id
        case .draft(let id): items.first { $0.startingDraft?.id == id }?.id ?? SidebarItem.drafts.id
        case nil: nil
        }
    }

    private func expanded(_ section: ThreadSection) -> Binding<Bool> {
        switch section {
        case .working: $workingExpanded
        case .snoozed: $snoozedExpanded
        case .sleeping: $sleepingExpanded
        default: $archivedExpanded
        }
    }

    private func expanded(_ shelf: TopShelf) -> Binding<Bool> {
        shelf == .bots ? $botsExpanded : $threadsExpanded
    }

    /// What the search found, then the line that says the servers still search, or that line
    /// alone when it found nothing.
    private func searchItems(_ results: [SearchResult]) -> [SidebarItem] {
        guard !results.isEmpty else { return [.empty] }
        return results.map(SidebarItem.result) + (store.messageSearch.searching ? [.empty] : [])
    }

    /// What the rows show as the list was last drawn. They are drawn outside this view, so they
    /// only hear of a change when the list draws them again.
    private struct Shown {
        let projects: [String: Project]
        let selection: Selection
        let swiped: String?
        let highlighted: String?
    }

    @ViewBuilder
    private func row(_ item: SidebarItem, shown: Shown) -> some View {
        let (projects, selection) = (shown.projects, shown.selection)
        switch item {
        case .drafts:
            DraftRows(swiped: { swipe("draft:\($0)", swiped: shown.swiped) }, open: open)
        case .active(let thread):
            let row = ThreadRow(
                thread: thread, project: projects[thread.projectID]?.seen(from: thread),
                selected: selection == .thread(thread.id), rename: beginRename, delete: { deleting = $0 }, open: open
            )
            .equatable()
            if store.onRemovedServer(thread) {
                row
            } else {
                row.rowSwipe(swipeActions(thread), isOpen: swipe(item.id, swiped: shown.swiped))
            }
        case .bot(let bot):
            BotRow(bot: bot, selected: selection == .thread(bot.chatID), open: open)
                .equatable()
                .rowSwipe(botSwipeActions(bot), isOpen: swipe(item.id, swiped: shown.swiped))
        case .slimBot(let bot):
            SlimBotRow(bot: bot, selected: selection == .thread(bot.chatID), open: open)
                .equatable()
                .frame(height: slimRowHeight)
                .rowSwipe(botSwipeActions(bot), isOpen: swipe(item.id, swiped: shown.swiped))
        case .group(let group):
            GroupRow(group: group, selected: selection == .thread(group.chatID), open: open)
                .equatable()
                .rowSwipe(groupSwipeActions(group), isOpen: swipe(item.id, swiped: shown.swiped))
        case .slimGroup(let group):
            SlimGroupRow(group: group, selected: selection == .thread(group.chatID), open: open)
                .equatable()
                .frame(height: slimRowHeight)
                .rowSwipe(groupSwipeActions(group), isOpen: swipe(item.id, swiped: shown.swiped))
        case .result(let result):
            SearchResultRow(result: result, highlighted: result.id == shown.highlighted, open: openSearchResult)
        case .empty:
            Group {
                if store.isSearchingThreads {
                    SearchEmptyLine(size: .sm)
                } else {
                    Text(store.allThreads.isEmpty && store.bots.isEmpty ? "No threads yet" : "No active threads")
                        .font(.ui(.sm))
                        .foregroundStyle(Color.themeMutedStrongerForeground)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, sidebarEdge)
            .padding(.vertical, 10)
        case .newThread:
            NewThreadRow()
                .frame(height: slimRowHeight)
        case .gap:
            Color.clear
        case .header(let section, let count):
            sectionHeader(section.title, count: count, expanded: expanded(section))
        case .topHeader(let shelf, let count):
            sectionHeader(shelf.title, count: count, expanded: expanded(shelf))
        case .slim(let thread):
            let row = SlimThreadRow(
                thread: thread, project: projects[thread.projectID], selected: selection == .thread(thread.id),
                rename: beginRename, delete: { deleting = $0 }, open: open
            )
            .equatable()
            .frame(height: slimRowHeight)
            let actions = swipeActions(thread)
            if store.onRemovedServer(thread) || actions.isEmpty {
                row
            } else {
                row.rowSwipe(actions, isOpen: swipe(item.id, swiped: shown.swiped))
            }
        case .starting(let listed):
            StartingRow(listed: listed, open: open)
                .frame(height: slimRowHeight)
        }
    }

    /// What a swipe offers on a thread's row: an active one is archived, its tick first, or
    /// snoozed; a working one only snoozed; a snoozed one woken and an archived one brought back.
    /// One being deleted offers nothing.
    private func swipeActions(_ thread: ThreadInfo) -> [SwipeAction] {
        guard !thread.deleting else { return [] }
        let snooze = store.snoozes(thread)
            ? [SwipeAction.menu(.alarmClock, "Snooze", tint: .themeWarning) { SnoozeItems(store: store, threadIDs: [thread.id], fromSidebar: true) }]
            : []
        switch thread.section {
        case .active:
            let tint: Color = thread.unfinished ? .themeMutedForeground : .themeSuccess
            return [.button(.check, "Archive", tint: tint, leaves: !thread.unfinished) { archive(thread) }] + snooze
        case .working:
            return snooze
        case .snoozed:
            return [.button(.alarmClockOff, "Wake", tint: .themeWarning) { store.wake([thread.id]) }]
        case .archived:
            return [.button(.undo2, "Unarchive", tint: .themeMutedForeground) { store.setArchived([thread.id], archived: false) }]
        case .sleeping:
            return []
        }
    }

    /// A bot rests as a thread is archived, and is woken as one is brought back.
    private func groupSwipeActions(_ group: GroupInfo) -> [SwipeAction] {
        guard !group.outOfReach else { return [] }
        if group.isAsleep {
            return [.button(.undo2, "Wake", tint: .themeMutedForeground) { store.wake(group) }]
        }
        return [.button(.check, "Rest", tint: .themeSuccess, leaves: true) { store.sleep(group, fromSidebar: true) }]
    }

    private func botSwipeActions(_ bot: BotInfo) -> [SwipeAction] {
        guard !bot.deleting, !bot.outOfReach else { return [] }
        if bot.isAsleep {
            return [.button(.undo2, "Wake", tint: .themeMutedForeground) { store.wake(bot) }]
        }
        return [.button(.check, "Rest", tint: .themeSuccess, leaves: true) { store.sleep(bot, fromSidebar: true) }]
    }

    private func sectionHeader(_ title: String, count: Int, expanded: Binding<Bool>) -> some View {
        SectionLine(title: title, count: count, expanded: expanded.wrappedValue)
            .padding(.horizontal, sidebarEdge - rowMargin.leading)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .padding(rowMargin)
            .button(.highlight(radius: Radius.md, inset: rowMargin, opaque: true)) { expanded.wrappedValue.toggle() }
            .frame(height: slimRowHeight)
    }

    /// The servers and how the client reaches them, and under them the account, which leads to the
    /// settings and the usage, the search and the way to a new thread. While it searches, the
    /// search takes the line with a button that closes it, as the system's search does.
    private func footer(_ results: [SearchResult]) -> some View {
        @Bindable var store = store
        let searching = searchFocused || !store.threadSearch.isEmpty
        return VStack(alignment: .leading, spacing: 0) {
            if !store.servers.isEmpty {
                servers
                ThemeDivider()
            }
            HStack(spacing: 8) {
                if !searching {
                    AccountMenu()
                        .appearing(.scale.combined(with: .opacity))
                }
                SearchField(text: $store.threadSearch, capsule: true, focus: $searchFocused)
                    .steersSearch(highlighted: highlighted, open: openSearchResult)
                    .onChange(of: store.searchFocusRequests) { FieldFocus.take { searchFocused = true } }
                    .padding(.leading, 6)
                    .frame(height: GlassButtonStyle.side)
                    .glassButton(in: Capsule())
                if searching {
                    circleButton(.x, label: "Close search") {
                        store.threadSearch = ""
                        searchFocused = false
                    }
                    .appearing(.scale.combined(with: .opacity))
                } else {
                    circleButton(.squarePen, label: "New thread", primary: true) { store.newThread() }
                        .disabled(store.projects.isEmpty && store.noProjects.isEmpty)
                        .appearing(.scale.combined(with: .opacity))
                }
            }
            .glassGroup(spacing: 8)
            .animation(.smooth(duration: 0.3), value: searching)
            .padding(.horizontal, sidebarEdge)
            .padding(.top, 16)
        }
        .padding(.bottom, 8)
        .background(alignment: .top) {
            Rectangle()
                .fill(Color.themeBorder)
                .frame(height: 1)
        }
    }

    /// One line for every server that opens into a line for each, or the one server's line.
    @ViewBuilder
    private var servers: some View {
        let servers = store.servers
        if servers.count == 1 {
            ServerLine(server: servers[0])
                .padding(.leading, sidebarEdge)
                .padding(.trailing, sidebarEdge - serverButtonOutset)
                .frame(height: ServerLines.lineHeight)
                .button(.highlight(radius: 0, lit: store.statsServerID == servers[0].id)) { store.statsServerID = servers[0].id }
        } else if servers.count > 1 {
            Button {
                // Out of the tap's update, which the button animates.
                DispatchQueue.main.async { serversExpanded.toggle() }
            } label: {
                HStack(spacing: 7) {
                    AllServersLine(servers: servers, expanded: serversExpanded)
                    SidebarChevron(expanded: serversExpanded)
                }
                .padding(.horizontal, sidebarEdge)
                .frame(height: ServerLines.lineHeight)
            }
            .buttonStyle(.highlight(radius: 0))
            if serversExpanded {
                ServerLines(servers: servers, maxHeight: height * 0.6)
            }
        }
        ServerErrors(servers: servers)
    }

    private func circleButton(_ symbol: Symbol, label: String, primary: Bool = false, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Image(symbol, size: .lg)
                .foregroundStyle(primary ? Color.themePrimaryForeground : Color.themeForeground)
                .frame(width: GlassButtonStyle.side, height: GlassButtonStyle.side)
                .contentShape(Circle())
        }
        .buttonStyle(.plain)
        .glassButton(in: Circle(), primary: primary)
        .accessibilityLabel(label)
    }

    /// Opens a thread or a draft, and puts the sidebar away where it lies under the thread.
    private func open(_ selection: Selection) {
        store.select(selection)
        showThread()
    }

    /// Opens what the search found, ends the search and puts the sidebar away.
    private func openSearchResult(_ result: SearchResult) {
        searchFocused = false
        store.openSearchResult(result)
        showThread()
    }

    private func showThread() {
        guard underThread else { return }
        store.rightPanel.isOpen = false
        drawer.isOpen = false
    }

    private func archive(_ thread: ThreadInfo) {
        guard !thread.unfinished else {
            busy = thread.running ? "Still working" : thread.monitoring ? "Still monitoring" : "Still waiting on its agents"
            showsBusy = true
            return
        }
        store.setArchived([thread.id], archived: true, fromSidebar: true)
    }

    private func swipe(_ row: String, swiped: String?) -> Binding<Bool> {
        Binding(get: { swiped == row }, set: { open in
            if open { self.swiped = row } else if self.swiped == row { self.swiped = nil }
        })
    }

    private func beginRename(_ thread: ThreadInfo) {
        renaming = thread
    }
}

/// A line for each server, under the line of them all. A long list scrolls, and rests between two lines.
private struct ServerLines: View {
    static let lineHeight: CGFloat = 44
    /// Half of the last line shows, so that the others plainly scroll.
    private static let mostShown = 7.5

    @Environment(AppStore.self) private var store
    let servers: [Server]
    let maxHeight: CGFloat
    @State private var reorder = Reorder(.vertical)

    var body: some View {
        ScrollView {
            VStack(spacing: 0) {
                ForEach(reorder.arranged(servers, by: \.id)) { server in
                    line(server)
                        .button(.highlight(radius: 0, lit: store.statsServerID == server.id)) {
                            guard !reorder.isMoving else { return }
                            store.statsServerID = server.id
                        }
                        .reorderable(server.id, in: reorder)
                }
            }
            .reorderSpace(reorder, ids: servers.map(\.id)) { id, index in
                guard let server = servers.first(where: { $0.id == id }) else { return }
                store.moveServer(server, to: index)
            } copy: { id in
                if let server = servers.first(where: { $0.id == id }) {
                    line(server)
                }
            }
            .scrollTargetLayout()
        }
        .scrollDisabled(reorder.dragged != nil)
        .scrollTargetBehavior(.viewAligned)
        .scrollBounceBehavior(.basedOnSize)
        .fadesHiddenEdges()
        .frame(height: shownHeight)
    }

    private var shownHeight: CGFloat {
        let lines = min(CGFloat(servers.count), Self.mostShown) * Self.lineHeight
        return maxHeight > 0 ? min(lines, maxHeight) : lines
    }

    private func line(_ server: Server) -> some View {
        ServerLine(server: server)
            .padding(.leading, sidebarEdge)
            .padding(.trailing, sidebarEdge - serverButtonOutset)
            .frame(height: Self.lineHeight)
    }
}

private enum SidebarItem: Identifiable {
    case drafts
    case active(ThreadInfo)
    case result(SearchResult)
    case empty
    case newThread
    case gap
    case header(ThreadSection, Int)
    /// The line of the Bots or the Threads shelf at the top.
    case topHeader(TopShelf, Int)
    case slim(ThreadInfo)
    case bot(BotInfo)
    case slimBot(BotInfo)
    case group(GroupInfo)
    case slimGroup(GroupInfo)
    /// A draft being sent, whose thread takes its row once it is there.
    case starting(ListedDraft)

    var id: String {
        switch self {
        case .drafts: "drafts"
        case .active(let thread): thread.id
        case .result(let result): "result:\(result.id)"
        case .empty: "empty"
        case .newThread: "newThread"
        case .gap: "gap"
        case .header(let section, _): "header:\(section.rawValue)"
        case .topHeader(let shelf, _): "header:\(shelf.rawValue)"
        // A slim row has an id of its own, or the list keeps the thread's active row for it.
        case .slim(let thread): "slim:\(thread.id)"
        case .bot(let bot): bot.chatID
        case .slimBot(let bot): "slim:\(bot.chatID)"
        case .group(let group): group.chatID
        case .slimGroup(let group): "slim:\(group.chatID)"
        case .starting(let listed): "slim:\(listed.id)"
        }
    }

    var isHeader: Bool {
        switch self {
        case .header, .topHeader: true
        default: false
        }
    }

    /// The thread of an active row or a shelf's, which can be moved among the others of its list.
    var listedThread: ThreadInfo? {
        switch self {
        case .active(let thread), .slim(let thread): thread
        case .bot(let bot), .slimBot(let bot): bot.chat
        case .group(let group), .slimGroup(let group): group.chat
        default: nil
        }
    }

    var group: GroupInfo? {
        switch self {
        case .group(let group), .slimGroup(let group): group
        case .result(let result): result.group
        default: nil
        }
    }

    var bot: BotInfo? {
        switch self {
        case .bot(let bot), .slimBot(let bot): bot
        case .result(let result): result.bot
        default: nil
        }
    }

    var startingDraft: ListedDraft? {
        guard case .starting(let listed) = self else { return nil }
        return listed
    }

    var thread: ThreadInfo? {
        switch self {
        case .active(let thread), .slim(let thread): thread
        case .bot(let bot), .slimBot(let bot): bot.chat
        case .group(let group), .slimGroup(let group): group.chat
        case .result(let result): result.chat
        default: nil
        }
    }

    /// What its card, beside the row under a pointer, is of.
    var peeked: Peeked? {
        if case .result = self { return nil }
        if let bot { return .bot(bot.id) }
        if let group { return .group(group.id) }
        return thread.map { .thread($0.id) }
    }
}
#endif
