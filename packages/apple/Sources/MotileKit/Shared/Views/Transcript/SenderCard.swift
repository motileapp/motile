import SwiftUI

/// What the avatar beside a message the user didn't write opens: who sent it and what it did, in
/// the look and the order of the sidebar's thread card.
struct SenderCard: View {
    @Environment(AppStore.self) private var store
    let avatar: MessageAvatar
    let sender: MessageSender
    /// The thread the message is in.
    let threadID: String

    var body: some View {
        Hugging {
            VStack(alignment: .leading, spacing: 0) {
                if let agent = avatar.agent { agentLines(agent) }
            }
            .padding(12)
            .dropdownCard()
        }
    }

    @ViewBuilder private func agentLines(_ agent: Agent) -> some View {
        let sending = store.anyThread(sender.threadID)
        title(sending?.title ?? agent.name)
        VStack(alignment: .leading, spacing: 10) {
            if let sending {
                let project = store.project(sending.projectID)?.seen(from: sending)
                CardLine(text: project?.name ?? (sending.cwd as NSString).lastPathComponent, wraps: true) {
                    ProjectIcon(project: project, size: ThreadCard.iconSize)
                }
            } else if sender.serverID == nil {
                CardLine(text: "Its thread was deleted", wraps: true) { Image(.trash2, size: ThreadCard.iconSize) }
            }
            let serverID = sender.serverID ?? store.anyThread(threadID)?.serverID ?? ""
            let server = store.server(serverID)
            let proxied = server?.runsThroughGateway(sender.account, of: agent) ?? false
            let pinned = server?.runsPinned(sender.account, of: agent) ?? false
            let label = store.modelLabel(sender.model, account: sender.account, of: agent, on: serverID)
            CardLine(text: label, proxied: proxied, pinned: pinned, wraps: true) {
                AgentIcon(agent: agent, size: ThreadCard.iconSize)
            }
            if let effort = sender.effort.flatMap({ store.effort($0, of: sender.model, account: sender.account, of: agent, on: serverID) }) {
                CardLine(text: ComposerView.effortLabel(effort)) {
                    Image(ComposerView.effortSymbol(effort), size: ThreadCard.iconSize)
                }
            }
            if let server {
                CardLine(text: server.shortName, wraps: true) { Image(server.icon.symbol, size: ThreadCard.iconSize) }
            } else if let name = sender.server {
                CardLine(text: name, wraps: true) { Image(.server, size: ThreadCard.iconSize) }
            }
            if !sender.note.isEmpty {
                CardLine(text: sender.note, wraps: true) { Image(.messageSquareText, size: ThreadCard.iconSize) }
            }
            if let serverID = sender.serverID {
                ActionButton("Open Thread", icon: .squareArrowOutUpRight, size: .small) {
                    store.openThread(sender.threadID, on: serverID)
                }
            }
        }
        .padding(.top, 10)
    }

    private func title(_ text: String) -> some View {
        Text(text)
            .font(.ui(.sm, weight: .medium))
            .foregroundStyle(Color.themeForeground)
    }
}

/// A pull request's state, number and title on one line, as the thread card shows it.
struct PullRequestLine: View {
    let pullRequest: PullRequest
    /// Its title goes on to more lines rather than being cut.
    var wraps = false

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Image(pullRequest.state.symbol, size: ThreadCard.iconSize)
                .foregroundStyle(pullRequest.state.color)
                .levelWithFirstLine(.xs)
            Text(verbatim: "#\(pullRequest.number)")
                .font(.ui(.xs, weight: .medium))
                .monospacedDigit()
                .foregroundStyle(Color.themeMutedStrongerForeground)
            Text(pullRequest.title)
                .font(.ui(.xs))
                .foregroundStyle(Color.themeMutedForeground)
                .lineLimit(wraps ? nil : 1)
        }
    }
}

/// Lays the card out as wide as what it holds, up to the thread card's widest.
private struct Hugging: Layout {
    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        guard let card = subviews.first else { return .zero }
        let width = min(card.sizeThatFits(.unspecified).width, ThreadCard.maxWidth)
        return card.sizeThatFits(ProposedViewSize(width: width, height: nil))
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        subviews.first?.place(at: bounds.origin, proposal: ProposedViewSize(bounds.size))
    }
}
