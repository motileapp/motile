import SwiftUI

/// A draft or a thread the sidebar's search found, with the message it was found by when its
/// title, its project and its pull request don't have what was searched for.
enum SearchResult: Identifiable {
    case draft(ListedDraft)
    case thread(ThreadInfo, MessageMatch?)
    case bot(BotInfo, MessageMatch?)
    case group(GroupInfo, MessageMatch?)

    var id: String {
        switch self {
        case .draft(let listed): "draft:\(listed.id)"
        case .thread(let thread, _): thread.id
        case .bot(let bot, _): bot.chatID
        case .group(let group, _): group.chatID
        }
    }

    var selection: Selection {
        switch self {
        case .draft(let listed): .draft(listed.id)
        case .thread(let thread, _): .thread(thread.id)
        case .bot(let bot, _): .thread(bot.chatID)
        case .group(let group, _): .thread(group.chatID)
        }
    }

    var thread: ThreadInfo? {
        guard case .thread(let thread, _) = self else { return nil }
        return thread
    }

    var bot: BotInfo? {
        guard case .bot(let bot, _) = self else { return nil }
        return bot
    }

    var group: GroupInfo? {
        guard case .group(let group, _) = self else { return nil }
        return group
    }

    /// What it opens: the thread, or the bot's or the group's chat.
    var chat: ThreadInfo? {
        switch self {
        case .draft: nil
        case .thread(let thread, _): thread
        case .bot(let bot, _): bot.chat
        case .group(let group, _): group.chat
        }
    }

    var found: MessageMatch? {
        switch self {
        case .draft: nil
        case .thread(_, let found), .bot(_, let found), .group(_, let found): found
        }
    }
}

extension AppStore {
    var isSearchingThreads: Bool { !threadSearch.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }

    /// What the sidebar lists while it searches, in one list: the drafts, then the threads, bots and
    /// group chats whose names fit, as the core ranks them, then the ones found by a message. What
    /// the servers find later only ever comes below.
    var searchResults: [SearchResult] {
        let search = threadSearch.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !search.isEmpty else { return [] }
        let found = messageSearch.matches
        let allBots = activeBots + workingBots + sleepingBots
        let allGroups = activeGroups + workingGroups + sleepingGroups
        let threads = allThreads.map { ($0.id, SearchResult.thread($0, found[$0.id])) }
        let chats = allBots.map { ($0.chatID, SearchResult.bot($0, found[$0.chatID])) } + allGroups.map { ($0.chatID, SearchResult.group($0, found[$0.chatID])) }
        let byID = Dictionary(threads + chats, uniquingKeysWith: { first, _ in first })
        let named: [SearchResult] = messageSearch.chats.compactMap { row in
            switch row.kind {
            case .thread: byID[row.id]?.thread.map { .thread($0, nil) }
            case .bot: bot(row.id).flatMap { byID[$0.chatID]?.bot }.map { .bot($0, nil) }
            case .group: group(row.id).flatMap { byID[$0.chatID]?.group }.map { .group($0, nil) }
            case .item: nil
            }
        }
        let namedIDs = Set(named.map(\.id))
        let byMessage = messageSearch.order.compactMap { namedIDs.contains($0) ? nil : byID[$0] }
        return searched(listedDrafts, for: search).map(SearchResult.draft) + named + byMessage
    }

    /// The parts of the title of a chat the search found by its name, with what fits set off.
    func foundTitle(_ result: SearchResult) -> [FoundPart]? {
        let key: (PanelRanking.Row.Kind, String)? =
            switch result {
            case .draft: nil
            case .thread(let thread, _): (.thread, thread.id)
            case .bot(let bot, _): (.bot, bot.id)
            case .group(let group, _): (.group, group.id)
            }
        guard let key, result.found == nil else { return nil }
        return messageSearch.chats.first { $0.kind == key.0 && $0.id == key.1 }?.title
    }

    /// Opens what the search found and ends the search, then shows it in the sidebar. A thread
    /// found by a message opens at that message with what was searched for lit.
    func openSearchResult(_ result: SearchResult) {
        let search = threadSearch.trimmingCharacters(in: .whitespacesAndNewlines)
        select(result.selection)
        threadSearch = ""
        revealedThreadID = result.chat?.id
        guard let found = result.found else { return }
        lightFound(search, itemID: found.itemID)
    }
}

extension View {
    /// The arrow keys move the highlight through what the search found, round from either end,
    /// and return opens it. It stays on its row while what is found later comes in below. The
    /// keys read what is found and the row as they are pressed: the field keeps an older
    /// closure at times.
    func steersSearch(highlighted: Highlight, open: @escaping (SearchResult) -> Void) -> some View {
        modifier(SearchKeys(highlighted: highlighted, open: open))
    }
}

private struct SearchKeys: ViewModifier {
    @Environment(AppStore.self) private var store
    let highlighted: Highlight
    let open: (SearchResult) -> Void

    func body(content: Content) -> some View {
        content
            .onLineKey(.downArrow) { steer(1) }
            .onLineKey(.upArrow) { steer(-1) }
            .onReturn {
                let results = store.searchResults
                guard results.indices.contains(highlighted.index) else { return }
                open(results[highlighted.index])
            }
            .onChange(of: store.searchResults.map(\.id)) { old, new in
                let kept = old.prefix(highlighted.index + 1)
                highlighted.key(new.prefix(kept.count).elementsEqual(kept) ? highlighted.index : 0)
            }
    }

    private func steer(_ step: Int) -> KeyPress.Result {
        let count = store.searchResults.count
        guard count > 0 else { return .ignored }
        highlighted.key((highlighted.index + step + count) % count)
        return .handled
    }
}

/// The line under what the search found while the servers still search, or in its place when it
/// found nothing.
struct SearchEmptyLine: View {
    @Environment(AppStore.self) private var store
    let size: TextSize

    var body: some View {
        HStack(spacing: 6) {
            if store.messageSearch.searching {
                Spinner(size: IconSize(text: size))
                Text("Searching messages")
            } else {
                Text("No threads found")
            }
        }
        .font(.ui(size))
        .foregroundStyle(Color.themeMutedStrongerForeground)
    }
}

/// What the search found, on two lines that are as tall whatever was found: its project's icon, its
/// title and what it is up to, then the message it was found by, or else its project.
struct SearchResultRow: View {
    @Environment(AppStore.self) private var store
    let result: SearchResult
    /// The arrow keys or the pointer are on it.
    let highlighted: Bool
    /// The keys that open it, while they are held.
    var jump: String?
    var open: (SearchResult) -> Void = { _ in }

    static let height = ThreadRow.topPadding + scaled(22) + scaled(18) + ThreadRow.bottomPadding

    var body: some View {
        let project = project
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 6) {
                if case .bot(let bot, _) = result {
                    BotFace(bot: bot, size: .md)
                } else if case .group(let group, _) = result {
                    GroupFaces(faces: group.faces, size: .md)
                } else {
                    ProjectIcon(project: project, size: .md)
                        .modifier(FadedUnlit(faded: isDone))
                }
                Text(titleText)
                    .font(.ui(.sm, weight: .medium))
                    .lineLimit(1)
                    .rowText(unlit: isDone ? .themeMutedStrongerForeground : .themeMutedForeground)
                    .layoutPriority(1)
                Spacer(minLength: 6)
                HStack(spacing: 6) {
                    status(project: project)
                }
                .fixedSize()
            }
            .frame(height: scaled(22))
            detail(project: project)
                .font(.ui(.xs))
                .lineLimit(1)
                .frame(maxWidth: .infinity, alignment: .leading)
                .frame(height: scaled(18))
        }
        .padding(.horizontal, ThreadRow.sidePadding)
        .padding(.top, ThreadRow.topPadding)
        .padding(.bottom, ThreadRow.bottomPadding)
        .frame(maxWidth: .infinity, alignment: .leading)
        .frame(height: Self.height)
        .padding(rowMargin)
        #if os(macOS)
        // The table the row is in takes the click.
        .contentShape(Rectangle())
        .hoverHighlight(radius: Radius.md, inset: rowMargin, hovered: highlighted, opaque: true)
        #else
        .button(.highlight(radius: Radius.md, lit: highlighted, inset: rowMargin, opaque: true)) { open(result) }
        #endif
    }

    private var project: Project? {
        switch result {
        case .draft(let listed): store.project(listed.draft.projectID)
        case .thread(let thread, _): store.project(thread.projectID)?.seen(from: thread)
        case .bot, .group: nil
        }
    }

    private var title: String {
        switch result {
        case .draft(let listed): listed.preview
        case .thread(let thread, _): thread.title
        case .bot(let bot, _): bot.name
        case .group(let group, _): group.title
        }
    }

    /// The title, with what the search found in it set off.
    private var titleText: AttributedString {
        guard let parts = store.foundTitle(result), parts.contains(where: \.matched) else { return AttributedString(title) }
        return parts.reduce(into: AttributedString()) { line, part in
            var piece = AttributedString(part.text)
            if part.matched { piece.font = .ui(.sm, weight: .bold) }
            line += piece
        }
    }

    private var isDone: Bool { result.thread?.isArchived == true }

    @ViewBuilder private func status(project: Project?) -> some View {
        switch result {
        case .draft:
            HStack(spacing: 3) {
                Image(.file, size: .sm)
                Text("Draft")
                    .font(.ui(.xs, weight: .medium))
            }
            .foregroundStyle(Color.themeMutedForeground)
        case .thread(let thread, _):
            let readOnly = store.onRemovedServer(thread)
            if !readOnly, let pullRequest = project?.pullRequest(of: thread) {
                PullRequestLabel(pullRequest: pullRequest, colored: !thread.isArchived)
            }
            if let jump {
                KeyCaps([jump])
                    .foregroundStyle(Color.themeForeground)
            } else if readOnly {
                ThreadStatus(thread: thread, readOnly: true)
            } else if thread.isArchived && !thread.deleting {
                Text(Time.ago(thread.archivedAt ?? thread.updatedAt, now: AgoClock.shared.now))
                    .font(.ui(.xs))
                    .foregroundStyle(Color.themeMutedStrongerForeground)
            } else {
                ThreadStatus(thread: thread)
            }
        case .bot(let bot, _):
            if let jump {
                KeyCaps([jump])
                    .foregroundStyle(Color.themeForeground)
            } else {
                BotStatus(bot: bot)
            }
        case .group(let group, _):
            if let jump {
                KeyCaps([jump])
                    .foregroundStyle(Color.themeForeground)
            } else {
                BotStatus(group: group)
            }
        }
    }

    @ViewBuilder private func detail(project: Project?) -> some View {
        if let found = result.found {
            Text(Self.excerpt(found, by: result.bot?.name ?? result.group?.title))
        } else if let group = result.group {
            Text(group.preview.isEmpty ? group.subtitle : group.preview)
                .foregroundStyle(Color.themeMutedStrongerForeground)
        } else if let bot = result.bot {
            Text(bot.preview.isEmpty ? "Bot" : bot.preview)
                .foregroundStyle(Color.themeMutedStrongerForeground)
        } else {
            Text(project?.name ?? result.thread.map { CoreBridge.pathName($0.cwd) } ?? "No project")
                .foregroundStyle(Color.themeMutedStrongerForeground)
        }
    }

    /// Who wrote the message, then the message with what was searched for set off.
    private static func excerpt(_ found: MessageMatch, by bot: String?) -> AttributedString {
        var line = AttributedString(found.byUser ? "You: " : "\(bot ?? "Agent"): ")
        line.foregroundColor = .themeMutedForeground
        line.font = .ui(.xs, weight: .medium)
        for part in found.parts {
            var piece = AttributedString(part.text)
            piece.foregroundColor = part.matched ? .themeForeground : .themeMutedStrongerForeground
            if part.matched { piece.font = .ui(.xs, weight: .semibold) }
            line += piece
        }
        return line
    }
}

/// Faded while the row it lies on is unlit.
private struct FadedUnlit: ViewModifier {
    let faded: Bool
    @Environment(\.row) private var row

    func body(content: Content) -> some View {
        content.opacity(.disabled, when: faded && row == nil)
    }
}
