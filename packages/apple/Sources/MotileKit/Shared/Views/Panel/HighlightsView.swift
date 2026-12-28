import SwiftUI

/// The thread's highlights, the latest first. A click shows one in the chat.
struct HighlightsSurface: View {
    @Environment(AppStore.self) private var store
    let threadID: String?

    var body: some View {
        if let threadID {
            HighlightList(kept: store.threadHighlights[threadID], threadID: threadID)
                .id(threadID)
        } else {
            NoHighlights()
        }
    }
}

private struct NoHighlights: View {
    var body: some View {
        PanelMessage(text: "Select words in the chat to highlight them, or ask the agent to highlight what matters.")
    }
}

/// The core loads them ahead of where the list is scrolled to, first those kept on this device.
private struct HighlightList: View {
    @Environment(AppStore.self) private var store
    let kept: ThreadHighlights?
    let threadID: String
    @State private var wanted = ThreadHighlights.wanted(from: 0)

    var body: some View {
        list.panelTask(id: wanted) { store.listHighlights(threadID, count: wanted) }
    }

    @ViewBuilder private var list: some View {
        if let kept, !kept.highlights.isEmpty {
            VStack(spacing: 0) {
                PanelBar {
                    Text(kept.total == 1 ? "1 highlight" : "\(kept.total) highlights")
                        .font(.ui(.xs, weight: .medium))
                        .foregroundStyle(Color.themeMutedForeground)
                    Spacer()
                }
                ScrollView {
                    LazyVStack(spacing: 0) {
                        ForEach(Array(kept.highlights.enumerated()), id: \.element.id) { index, highlight in
                            HighlightRow(highlight: highlight) { store.showInChat(highlight, of: threadID) }
                                .contextMenu { HighlightMenu(highlight: highlight, threadID: threadID) }
                                .onAppear { wanted = max(wanted, ThreadHighlights.wanted(from: index)) }
                        }
                        if kept.highlights.count < kept.total {
                            Spinner(size: ControlSize.large.symbol)
                                .foregroundStyle(Color.themeMutedStrongerForeground)
                                .padding(.top, panelEndRoom)
                        }
                    }
                    .padding(6)
                    .padding(.bottom, panelEndRoom - 6)
                }
            }
        } else if let error = kept?.error {
            PanelMessage(text: error, failed: true)
        } else if kept?.loaded == true {
            NoHighlights()
        } else {
            PanelLoading()
        }
    }
}

private struct HighlightRow: View {
    let highlight: ThreadHighlight
    let action: () -> Void
    private static let lines = 5

    var body: some View {
        Button(action: action) {
            HStack(spacing: 10) {
                Capsule().fill(Color.themeMutedStrongestForeground).frame(width: 2)
                VStack(alignment: .leading, spacing: scaled(6)) {
                    ProseText(text: highlight.excerpt, lines: Self.lines)
                        .allowsHitTesting(false)
                    HStack(spacing: 6) {
                        HighlightAuthor(highlight: highlight)
                        Text(Time.stamp(highlight.at))
                            .font(.ui(.xs))
                            .foregroundStyle(Color.themeMutedStrongerForeground)
                    }
                }
                .padding(.bottom, 2)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .fixedSize(horizontal: false, vertical: true)
            .padding(.horizontal, 10)
            .padding(.vertical, 8)
            .padding(panelRowMargin)
        }
        .buttonStyle(.highlight(inset: panelRowMargin))
        .accessibilityLabel("\(highlight.text), \(highlight.author), \(Time.stamp(highlight.at))")
        .accessibilityHint("Shows it in the chat")
    }
}

/// Who highlighted it: the agent's logo, the bot's face or the account's picture.
private struct HighlightAuthor: View {
    @Environment(AppStore.self) private var store
    let highlight: ThreadHighlight
    private static let size = IconSize.sm

    var body: some View {
        icon.tooltip(highlight.author)
    }

    @ViewBuilder private var icon: some View {
        if let bot = highlight.bot {
            BotFace(drawing: bot.drawing, color: bot.color, size: Self.size)
        } else if let agent = highlight.agent {
            AgentIcon(agent: agent, size: Self.size)
        } else {
            let side = PlatformImage.symbolSide(Self.size)
            AccountPicture(account: store.account, initialSize: .xxs)
                .frame(width: side, height: side)
        }
    }
}

private struct HighlightMenu: View {
    @Environment(AppStore.self) private var store
    let highlight: ThreadHighlight
    let threadID: String

    var body: some View {
        MenuItem("Show in Chat", symbol: .messageSquareText) { store.showInChat(highlight, of: threadID) }
        MenuItem("Reply", symbol: .reply) { store.reply(to: highlight, of: threadID) }
        MenuItem("Copy", symbol: .copy) { Platform.copy(highlight.text) }
        Divider()
        MenuItem("Remove Highlight", symbol: .trash2, role: .destructive) { store.removeHighlight(highlight.id, itemID: highlight.itemID, of: threadID) }
    }
}
