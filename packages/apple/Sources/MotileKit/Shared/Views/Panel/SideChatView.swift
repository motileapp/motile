import SwiftUI

/// A side chat in the right panel: what it says, written to in a composer of its own, while the
/// thread beside it goes on.
struct SideChatSurface: View {
    @Environment(AppStore.self) private var store
    let threadID: String

    var body: some View {
        let sideChat = store.sideChat.flatMap { $0.threadID == threadID ? $0 : nil }
        let earlier = sideChat.map { $0.sending != nil || store.anyThread(threadID) != nil ? [] : store.sideChats(of: $0.parentID) } ?? []
        VStack(spacing: 0) {
            SideChatBar(threadID: threadID)
            ZStack(alignment: .bottom) {
                if let sideChat {
                    ComposerView()
                        .environment(\.composerScope, .sideChat(sideChat))
                        .padding(.horizontal, Theme.panelComposerPadding)
                        .padding(.top, TranscriptView.overlayGap)
                        .padding(.bottom, Theme.panelComposerPadding)
                        .frame(maxWidth: .infinity)
                        .transformAnchorPreference(key: ComposerPlace.self, value: .bounds) { $0.room = $1 }
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottom)
            #if os(iOS)
            .readingKeyboard()
            #endif
            .coordinateSpace(.named(ComposerView.roomSpace))
            .transcriptBehind(of: store, sideChat: sideChat, shown: sideChat != nil && earlier.isEmpty, under: .bottom)
            .backgroundPreferenceValue(ComposerPlace.self) { place in
                if !earlier.isEmpty { list(of: earlier, behind: place) }
            }
        }
        .task(id: threadID) { store.showSideChat(threadID) }
        .onDisappear { store.leaveSideChat(threadID) }
    }

    /// The list lies behind the composer and fades out there as the transcript does.
    private func list(of sideChats: [ThreadInfo], behind place: ComposerPlace.Value) -> some View {
        GeometryReader { proxy in
            SideChatList(sideChats: sideChats, draftID: threadID, bottomRoom: place.room.map { proxy.size.height - proxy[$0].minY } ?? 0)
                .fadesBehindComposer(height: place.box.map { proxy.size.height - proxy[$0].midY } ?? 0)
        }
        .ignoresSafeArea(.all, edges: .bottom)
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
            Text(started ? store.title(of: .sideChat(threadID)) : "New Side Chat")
                .font(.ui(.sm, weight: .medium))
                .foregroundStyle(Color.themeForeground)
                .lineLimit(1)
                .truncationMode(.tail)
            Spacer(minLength: 4)
            if started {
                ActionButton("Add to Chat", icon: .squarePlus, help: "Point the thread's next message at this side chat", variant: .ghost) {
                    store.addToChat(threadID)
                }
                ActionButton(icon: .squareArrowOutUpRight, help: "Open as a thread") { store.openSideChatAsThread(threadID) }
                ActionButton(icon: .trash2, help: "Delete the side chat") { store.deleteSideChat(threadID) }
            }
        }
    }
}

/// Over the thread's composer while one of its side chats works, monitors or waits, with the way to it.
struct SideChatStrip: View {
    @Environment(AppStore.self) private var store
    let sideChat: ThreadInfo

    var body: some View {
        let (does, tint) = sideChat.needsApproval
            ? ("needs you", Color.themeWarning)
            : sideChat.running ? ("working", Color.themeProcess) : ("monitoring", Color.themeForeground)
        HStack(spacing: 0) {
            Image(.messagesSquare, size: .sm)
                .foregroundStyle(tint)
                .padding(.leading, 14)
                .padding(.trailing, 7)
            Text("Side chat \(does): \(sideChat.title)")
                .font(.ui(.xs, weight: .medium))
                .foregroundStyle(tint)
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

/// The thread's side chats, the newest first, over the composer of a new one. A click shows one
/// in the tab in its place.
private struct SideChatList: View {
    let sideChats: [ThreadInfo]
    let draftID: String
    let bottomRoom: CGFloat

    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 0) {
                Text("Previous Side Chats")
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
        .contentMargins(.bottom, bottomRoom, for: .scrollIndicators)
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
                Image(.messagesSquare, size: .md)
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
        } else if thread.running {
            Text("Working").font(.ui(.xs, weight: .medium)).foregroundStyle(Color.themeProcess)
        } else if thread.monitoring {
            Text("Monitoring").font(.ui(.xs, weight: .medium)).foregroundStyle(Color.themeForeground)
        } else if thread.unread {
            Text("Finished").font(.ui(.xs, weight: .medium)).foregroundStyle(Color.themeSuccess)
        } else {
            Text(Time.ago(thread.updatedAt)).font(.ui(.xs)).foregroundStyle(Color.themeMutedStrongerForeground)
        }
    }
}
