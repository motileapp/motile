import SwiftUI

/// What the avatar beside a message the user didn't write opens: who sent it, with the lines of the
/// sidebar's thread card, and what it did.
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
            if sending == nil, sender.serverID == nil {
                CardLine(text: "Its thread was deleted") { Image(.trash2, size: ThreadCard.iconSize) }
            }
            WorkLines(
                thread: sending, agent: agent, account: sender.account, model: sender.model, effort: sender.effort,
                serverID: sender.serverID ?? store.anyThread(threadID)?.serverID ?? "", serverName: sender.server
            )
        }
        .padding(.top, 10)
        if !sender.note.isEmpty || sender.serverID != nil {
            ThemeDivider()
                .padding(.vertical, 10)
            VStack(alignment: .leading, spacing: 10) {
                if !sender.note.isEmpty {
                    CardLine(text: sender.note, wraps: true) { Image(.messageSquareText, size: ThreadCard.iconSize) }
                }
                if let serverID = sender.serverID {
                    ActionButton("Open Thread", icon: .squareArrowOutUpRight, size: .small) {
                        store.openThread(sender.threadID, on: serverID)
                    }
                }
            }
        }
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
