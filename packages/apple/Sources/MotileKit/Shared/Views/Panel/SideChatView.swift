import SwiftUI

/// A side chat in the right panel: what it says, written to in a composer of its own, while the
/// thread beside it goes on.
struct SideChatSurface: View {
    @Environment(AppStore.self) private var store
    let threadID: String
    /// How tall the composer is with the room around it, which the list keeps clear of.
    @State private var composerRoom: CGFloat = 0

    var body: some View {
        let sideChat = store.sideChat.flatMap { $0.threadID == threadID ? $0 : nil }
        let earlier = sideChat.map { $0.sending || store.anyThread(threadID) != nil ? [] : store.sideChats(of: $0.parentID) } ?? []
        VStack(spacing: 0) {
            SideChatBar(threadID: threadID)
            ZStack(alignment: .bottom) {
                if !earlier.isEmpty {
                    SideChatList(sideChats: earlier, draftID: threadID, bottomRoom: composerRoom)
                }
                if let sideChat {
                    ComposerView()
                        .environment(\.composerScope, .sideChat(sideChat))
                        .padding(.horizontal, Theme.panelComposerPadding)
                        .padding(.top, TranscriptView.overlayGap)
                        .padding(.bottom, Theme.panelComposerPadding)
                        .frame(maxWidth: .infinity)
                        .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { composerRoom = $0 }
                        .transformAnchorPreference(key: ComposerPlace.self, value: .bounds) { $0.room = $1 }
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottom)
            #if os(iOS)
            .readingKeyboard()
            #endif
            .coordinateSpace(.named(ComposerView.roomSpace))
            .transcriptBehind(of: store, sideChat: sideChat, shown: sideChat != nil && earlier.isEmpty, under: [])
        }
        .task(id: threadID) { store.showSideChat(threadID) }
        .onDisappear { store.leaveSideChat(threadID) }
    }
}

/// Over a side chat: its title, and what can be done with it.
private struct SideChatBar: View {
    @Environment(AppStore.self) private var store
    let threadID: String

    var body: some View {
        let started = store.anyThread(threadID) != nil
        PanelBar(leadsWithButton: started) {
            if started {
                ActionButton(icon: .arrowLeft, help: "All side chats") { store.showSideChats(from: threadID) }
            }
            Text(started ? store.title(of: .sideChat(threadID)) : "New side chat")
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

/// The thread's side chats, the newest first, over the composer of a new one. A click shows one
/// in the tab in its place.
private struct SideChatList: View {
    let sideChats: [ThreadInfo]
    let draftID: String
    let bottomRoom: CGFloat

    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 0) {
                Text("Previous side chats")
                    .font(.ui(.xs, weight: .medium))
                    .foregroundStyle(Color.themeMutedForeground)
                    .padding(.horizontal, 10)
                    .frame(height: SideChatRow.height)
                    .padding(panelRowMargin)
                ForEach(sideChats) { SideChatRow(thread: $0, draftID: draftID) }
            }
            .padding(.horizontal, 8)
            .padding(.top, 8 - panelRowMargin.top)
            .padding(.bottom, bottomRoom - panelRowMargin.bottom)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
    }
}

private struct SideChatRow: View {
    @Environment(AppStore.self) private var store
    let thread: ThreadInfo
    let draftID: String

    var body: some View {
        Button {
            store.switchSideChat(from: draftID, to: thread.id)
        } label: {
            HStack(spacing: 8) {
                Image(.messageSquareText, size: .md)
                    .foregroundStyle(Color.themeMutedForeground)
                Text(thread.title)
                    .font(.ui(.sm))
                    .foregroundStyle(Color.themeForeground)
                    .lineLimit(1)
                Spacer(minLength: 6)
                status
            }
            .padding(.horizontal, 10)
            .frame(maxWidth: .infinity, minHeight: Self.height, alignment: .leading)
            .padding(panelRowMargin)
        }
        .buttonStyle(.highlight(inset: panelRowMargin))
    }

    /// As tall as the sidebar's rows, without the margin around the highlight.
    static let height = slimRowHeight - panelRowMargin.top - panelRowMargin.bottom

    @ViewBuilder
    private var status: some View {
        if thread.needsApproval {
            Text("Waiting").font(.ui(.xs, weight: .medium)).foregroundStyle(Color.themeWarning)
        } else if thread.busy {
            Text("Working").font(.ui(.xs, weight: .medium)).foregroundStyle(Color.themeProcess)
        } else if thread.unread {
            Text("Finished").font(.ui(.xs, weight: .medium)).foregroundStyle(Color.themeSuccess)
        } else {
            Text(Time.ago(thread.updatedAt)).font(.ui(.xs)).foregroundStyle(Color.themeMutedStrongerForeground)
        }
    }
}
