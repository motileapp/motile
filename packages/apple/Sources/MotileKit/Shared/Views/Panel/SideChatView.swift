import SwiftUI

/// A side chat in the right panel: what it says, written to in a composer of its own, while the
/// thread beside it goes on.
struct SideChatSurface: View {
    @Environment(AppStore.self) private var store
    let threadID: String

    private static let composerGap: CGFloat = 12

    var body: some View {
        let sideChat = store.sideChat.flatMap { $0.threadID == threadID ? $0 : nil }
        VStack(spacing: 0) {
            SideChatBar(threadID: threadID)
            ZStack(alignment: .bottom) {
                if let sideChat {
                    if store.anyThread(threadID) == nil, !sideChat.sending {
                        intro(sideChat)
                    }
                    ComposerView()
                        .environment(\.composerScope, .sideChat(sideChat))
                        .padding(.horizontal, Self.composerGap)
                        .padding(.top, TranscriptView.overlayGap)
                        .padding(.bottom, Self.composerGap)
                        .frame(maxWidth: .infinity)
                        .transformAnchorPreference(key: ComposerPlace.self, value: .bounds) { $0.room = $1 }
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottom)
            .coordinateSpace(.named(ComposerView.roomSpace))
            .transcriptBehind(of: store, sideChat: sideChat, shown: sideChat != nil, under: [])
        }
        .task(id: threadID) { store.showSideChat(threadID) }
        .onDisappear { store.leaveSideChat(threadID) }
    }

    private func intro(_ sideChat: SideChat) -> some View {
        let parent = store.anyThread(sideChat.parentID)?.title ?? "the thread"
        return VStack(spacing: 8) {
            Image(.messageSquareText, size: .lg)
                .foregroundStyle(Color.themeMutedForeground)
            Text("Ask about “\(parent)” without adding to it. It goes on while you do.")
                .font(.ui(.xs))
                .foregroundStyle(Color.themeMutedForeground)
                .multilineTextAlignment(.center)
        }
        .padding(panelEmptyPadding)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

/// Over a side chat: its title, and what can be done with it.
private struct SideChatBar: View {
    @Environment(AppStore.self) private var store
    let threadID: String

    var body: some View {
        let started = store.anyThread(threadID) != nil
        PanelBar {
            Text(store.title(of: .sideChat(threadID)))
                .font(.ui(.sm, weight: .medium))
                .foregroundStyle(Color.themeForeground)
                .lineLimit(1)
                .truncationMode(.tail)
            Spacer(minLength: 4)
            if started {
                ActionButton("Add to chat", icon: .squarePlus, help: "Point the thread's next message at this side chat", variant: .ghost) {
                    store.addToChat(threadID)
                }
                ActionButton(icon: .squareArrowOutUpRight, help: "Open as a thread") { store.openSideChatAsThread(threadID) }
                ActionButton(icon: .trash2, help: "Delete the side chat") { store.deleteSideChat(threadID) }
            }
        }
    }
}

/// Over the thread's composer while one of its side chats works or waits, with the way to it.
struct SideChatStrip: View {
    @Environment(AppStore.self) private var store
    let sideChat: ThreadInfo

    var body: some View {
        let waits = sideChat.needsApproval
        HStack(spacing: 0) {
            Image(.messageSquareText, size: .sm)
                .foregroundStyle(waits ? Color.themeWarning : Color.themeProcess)
                .padding(.leading, 14)
                .padding(.trailing, 7)
            Text(waits ? "Side chat needs you: \(sideChat.title)" : "Side chat working: \(sideChat.title)")
                .font(.ui(.xs, weight: .medium))
                .foregroundStyle(waits ? Color.themeWarning : Color.themeProcess)
                .lineLimit(1)
                .truncationMode(.tail)
                .tooltip(sideChat.title)
            Spacer(minLength: 8)
            ActionButton("Open", help: "Open \(sideChat.title)", variant: .ghost, margin: ComposerStrip.margin) {
                store.openSideChat(sideChat.id)
            }
        }
        .modifier(ComposerStrip(edge: .top))
    }
}

/// A side chat the composer's message points at, which a click on its cross lets go.
struct SideChatMentionChip: View {
    @Environment(AppStore.self) private var store
    let mention: SideChatMention

    var body: some View {
        HStack(spacing: 5) {
            Image(.messageSquareText, size: .sm)
            Text("Side chat · \(mention.title)")
                .lineLimit(1)
            ActionButton(icon: .x, help: "Leave it out", size: .small, round: true) { store.dropMention(mention) }
                .environment(\.row, .chip)
        }
        .font(.ui(.xs))
        .padding(.leading, 9)
        .padding([.vertical, .trailing], 2)
        .modifier(SideChatChipLook())
        .tooltip("The agent reads “\(mention.title)” as far as it needs")
    }
}

private struct SideChatChipLook: ViewModifier {
    @Environment(\.surface) private var surface

    func body(content: Content) -> some View {
        content
            .background(surface.color(.chip), in: Capsule())
            .overlay(Capsule().strokeBorder(Color.themeBorderAccent, lineWidth: 1))
    }
}

/// The thread's side chats in the agents tab, the newest first, each opening beside the thread.
struct SideChatsSection: View {
    @Environment(AppStore.self) private var store
    let threadID: String

    var body: some View {
        let sideChats = store.sideChats(of: threadID)
        if !sideChats.isEmpty {
            VStack(alignment: .leading, spacing: 0) {
                Text("Side chats")
                    .font(.ui(.xs, weight: .semibold))
                    .foregroundStyle(Color.themeForeground)
                    .padding(.horizontal, 10)
                    .frame(height: ControlSize.regular.height)
                    .padding(panelRowMargin)
                ForEach(sideChats) { SideChatRow(thread: $0) }
            }
            .padding(.bottom, 6)
        }
    }
}

private struct SideChatRow: View {
    @Environment(AppStore.self) private var store
    let thread: ThreadInfo

    var body: some View {
        Button {
            store.openSideChat(thread.id)
        } label: {
            HStack(spacing: 8) {
                Image(.messageSquareText, size: .md)
                    .foregroundStyle(Color.themeMutedForeground)
                Text(thread.title)
                    .font(.ui(.sm, weight: .medium))
                    .foregroundStyle(Color.themeForeground)
                    .lineLimit(1)
                Spacer(minLength: 6)
                if thread.needsApproval {
                    Text("Waiting")
                        .font(.ui(.xs, weight: .medium))
                        .foregroundStyle(Color.themeWarning)
                } else if thread.busy {
                    Text("Working")
                        .font(.ui(.xs, weight: .medium))
                        .foregroundStyle(Color.themeProcess)
                } else if thread.unread {
                    Text("Finished")
                        .font(.ui(.xs, weight: .medium))
                        .foregroundStyle(Color.themeSuccess)
                }
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 8)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(panelRowMargin)
        }
        .buttonStyle(.highlight(inset: panelRowMargin))
    }
}
