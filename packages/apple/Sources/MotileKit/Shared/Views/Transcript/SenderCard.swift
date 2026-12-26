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
        if let agent = avatar.agent { card(agent) }
    }

    /// Who sent it, the lines of its thread, what it did and the way to its thread.
    private func card(_ agent: Agent) -> some View {
        let sending = store.anyThread(sender.threadID)
        return InfoCard(title: sending?.title ?? agent.name) {
            InfoSection {
                if sending == nil, sender.serverID == nil {
                    CardLine(text: "Its thread was deleted") { Image(.trash2, size: ThreadCard.iconSize) }
                }
                WorkLines(
                    thread: sending, agent: agent, account: sender.account, model: sender.model, effort: sender.effort,
                    serverID: sender.serverID ?? store.anyThread(threadID)?.serverID ?? "", serverName: sender.server
                )
            }
            if !sender.note.isEmpty {
                InfoSection {
                    CardLine(text: sender.note, wraps: true) { Image(.messageSquareText, size: ThreadCard.iconSize) }
                }
            }
            if sending != nil || sender.serverID != nil {
                InfoSection {
                    ActionButton("Open Thread", icon: .squareArrowOutUpRight, fills: true) {
                        store.openThread(sender.threadID, on: sender.serverID)
                    }
                }
            }
        }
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
