import SwiftUI

/// What a thread is, beside its row in the sidebar: where it works, the model, effort and server it
/// runs with as the composer shows them, and its pull request.
struct ThreadCard: View {
    static let maxWidth: CGFloat = 320
    static let iconSize = IconSize.sm
    @Environment(AppStore.self) private var store
    let threadID: String

    var body: some View {
        if let thread = store.anyThread(threadID) {
            card(thread, project: store.project(thread.projectID)?.seen(from: thread))
        }
    }

    private func card(_ thread: ThreadInfo, project: Project?) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(thread.title)
                .font(.ui(.sm, weight: .medium))
                .foregroundStyle(Color.themeForeground)
                .lineLimit(1)
            WorkLines(
                thread: thread, agent: thread.agent, account: thread.agentAccount, model: thread.model,
                effort: thread.effort ?? "", serverID: thread.serverID
            )
            .padding(.top, 10)
            if let pullRequest = project?.pullRequest(of: thread) {
                ThemeDivider()
                    .padding(.vertical, 10)
                PullRequestLine(pullRequest: pullRequest)
            }
        }
        .padding(12)
        .dropdownCard()
    }
}

/// What a thread's card and the card of an agent's message both say, in this order: the project
/// and the branch or folder the thread works in, the model and effort it runs with, and its server.
struct WorkLines: View {
    @Environment(AppStore.self) private var store
    /// Where it works, when the thread is at hand.
    let thread: ThreadInfo?
    let agent: Agent
    let account: String
    let model: String?
    /// "" for the model's default; nil where it isn't known.
    let effort: String?
    let serverID: String
    /// The server's name where this client doesn't know it.
    var serverName: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            if let thread { place(of: thread) }
            let server = store.server(serverID)
            let proxied = server?.runsThroughGateway(account, of: agent) ?? false
            let pinned = server?.runsPinned(account, of: agent) ?? false
            CardLine(text: store.modelLabel(model, account: account, of: agent, on: serverID), proxied: proxied, pinned: pinned) {
                AgentIcon(agent: agent, size: ThreadCard.iconSize)
            }
            if let effort = effort.flatMap({ store.effort($0, of: model, account: account, of: agent, on: serverID) }) {
                CardLine(text: ComposerView.effortLabel(effort)) {
                    Image(ComposerView.effortSymbol(effort), size: ThreadCard.iconSize)
                }
            }
            if let server {
                CardLine(text: server.shortName) { Image(server.icon.symbol, size: ThreadCard.iconSize) }
            } else if let serverName {
                CardLine(text: serverName) { Image(.server, size: ThreadCard.iconSize) }
            }
        }
    }

    @ViewBuilder private func place(of thread: ThreadInfo) -> some View {
        let project = store.project(thread.projectID)?.seen(from: thread)
        CardLine(text: project?.name ?? (thread.cwd as NSString).lastPathComponent) {
            ProjectIcon(project: project, size: ThreadCard.iconSize)
        }
        if let project, let branch = project.branch {
            CardLine(text: branch, middle: true) { Image(project.checkoutSymbol, size: ThreadCard.iconSize) }
        } else {
            let home = store.server(thread.serverID)?.home ?? ""
            CardLine(text: ThreadFolderLabel.shortened(thread.cwd, home: home), middle: true) { Image(.folder, size: ThreadCard.iconSize) }
        }
    }
}

struct CardLine<Icon: View>: View {
    let text: String
    /// Cut in the middle, as a path or a branch is.
    var middle = false
    var proxied = false
    var pinned = false
    /// Goes on to more lines rather than being cut.
    var wraps = false
    @ViewBuilder let icon: () -> Icon

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            icon()
                .levelWithFirstLine(.xs)
            ProxiedLine(text, proxied: proxied, pinned: pinned, fontSize: .xs, size: ThreadCard.iconSize)
                .font(.ui(.xs))
                .lineLimit(wraps ? nil : 1)
                .truncationMode(middle ? .middle : .tail)
        }
        .foregroundStyle(Color.themeMutedForeground)
    }
}

extension View {
    /// Stands an icon level with the middle of the first line of the text of `size` beside it, in
    /// a stack lined up by their first baselines.
    func levelWithFirstLine(_ size: TextSize) -> some View {
        let font = PlatformFont.ui(size)
        return alignmentGuide(.firstTextBaseline) { $0[VerticalAlignment.center] + (font.ascender + font.descender) / 2 }
    }
}

/// What a sidebar row's card is of.
enum Peeked {
    case thread(String)
    case bot(String)
    case group(String)

    func card(_ store: AppStore) -> AnyView {
        switch self {
        case .thread(let id): AnyView(ThreadCard(threadID: id).environment(store))
        case .bot(let id): AnyView(BotCard(botID: id).environment(store))
        case .group(let id): AnyView(GroupCard(groupID: id).environment(store))
        }
    }
}

/// Brings up the card of the thread, bot or group chat whose row the pointer rests on. It waits a
/// moment the first time, then goes at once to every row the pointer moves to, and shortly after
/// it went away.
final class ThreadPeek {
    static let shared = ThreadPeek()
    private static let rest: TimeInterval = 0.3
    private static let linger: TimeInterval = 0.4
    private let card = ThreadCardWindow()
    private var waiting: Timer?
    private var hiddenAt = Date.distantPast

    private init() {}

    private static var behindModal: Bool {
        #if os(macOS)
        !Modals.noneShown
        #else
        false
        #endif
    }

    /// The pointer is on the row of what `peeked` is, `row` in `view`, or on a row without a card.
    func point(at peeked: Peeked?, row: CGRect, in view: PlatformView, store: AppStore) {
        waiting?.invalidate()
        guard let peeked, !Self.behindModal else {
            hide()
            return
        }
        let content = peeked.card(store)
        guard card.isShown || Date().timeIntervalSince(hiddenAt) < Self.linger else {
            waiting = Timer.scheduledTimer(withTimeInterval: Self.rest, repeats: false) { [weak self, weak view] _ in
                guard let self, let view else { return }
                card.show(content, beside: row, in: view, fading: true)
            }
            return
        }
        card.show(content, beside: row, in: view, fading: false)
    }

    func hide() {
        waiting?.invalidate()
        guard card.isShown else { return }
        card.hide()
        hiddenAt = Date()
    }
}

/// The card in a layer as tall as the window, beside its row: level with the row's top, lifted
/// where it would pass the window's bottom. The layer's margin leaves room for the card's shadow.
struct ThreadCardLayer: View {
    static let margin: CGFloat = 16
    static let width = ThreadCard.maxWidth + 2 * margin
    /// Between the row's light and the card.
    private static let gap: CGFloat = 4
    let card: AnyView
    /// How far below the layer's top the row's top is.
    let rowTop: CGFloat

    /// Where the layer starts beside a row whose side is at `rowEnd`.
    static func left(besideRowEndingAt rowEnd: CGFloat) -> CGFloat {
        rowEnd - rowMargin.trailing + gap - margin
    }

    var body: some View {
        Beside(top: rowTop + rowMargin.top - Self.margin) {
            card.padding(Self.margin)
        }
    }
}

private struct Beside: Layout {
    let top: CGFloat

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        proposal.replacingUnspecifiedDimensions()
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        guard let card = subviews.first else { return }
        let width = min(card.sizeThatFits(.unspecified).width, bounds.width)
        let size = card.sizeThatFits(ProposedViewSize(width: width, height: nil))
        let y = max(bounds.minY, min(bounds.minY + top, bounds.maxY - size.height))
        card.place(at: CGPoint(x: bounds.minX, y: y), proposal: ProposedViewSize(size))
    }
}
