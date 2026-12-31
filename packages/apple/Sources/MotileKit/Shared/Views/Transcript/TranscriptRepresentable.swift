import SwiftUI

/// Puts the transcript in SwiftUI and joins it to one of the store's transcript models: the open
/// thread's, that of an agent the thread started, or that of the side chat the panel shows.
struct TranscriptRepresentable {
    let store: AppStore
    var ofAgent = false
    var sideChat: SideChat?
    /// It shows in the right panel: a side chat, or a bot's chat beside its page.
    var inPanel = false
    /// The bot's page, whose program is a transcript of one row.
    var page: OpenPage?
    /// The height of what covers the top of the transcript.
    var topInset: CGFloat = 0
    /// The height of what floats over the end of the transcript.
    let bottomInset: CGFloat
    /// How far up from its bottom the transcript fades out.
    var bottomFade: CGFloat = 0
    var keyboardHeight: CGFloat = 0

    private var model: TranscriptModel { page?.transcript ?? sideChat?.transcript ?? (ofAgent ? store.agentTranscript : store.transcript) }
    /// The open thread's own transcript, not one shown beside it.
    private var ofThread: Bool { !ofAgent && sideChat == nil && page == nil }
    /// The thread the transcript's queued messages and side chats are of, when it isn't the open one.
    private var besideThread: String? { sideChat?.threadID }

    /// The goal of the thread whose transcript it is. One whose server is out of reach can't be cleared.
    private var goal: ThreadGoal? {
        guard !ofAgent, page == nil else { return nil }
        let thread = sideChat.map { store.anyThread($0.threadID) } ?? store.selectedThread
        return thread?.outOfReach == false ? thread?.goal : nil
    }

    private func make(_ coordinator: Coordinator) -> TranscriptView {
        let view = TranscriptView()
        let (store, model, besideThread) = (store, model, besideThread)
        view.startedBy = ofThread ? store.parentThread?.id : nil
        view.contextFrom = sideChat.map { store.anyThread($0.parentID)?.title ?? "the thread" }
        view.goal = goal
        view.onClearGoal = { model.threadID.flatMap(store.anyThread).map(store.clearGoal(of:)) }
        view.inPanel = sideChat != nil || inPanel
        view.startsAtTop = page != nil
        view.chat = ofThread && store.selectedChat
        view.facesColumn = facesColumn
        view.topInset = topInset
        view.findCover = findCover
        view.topTaken = findCover > 0 || store.openToast != nil || store.showsFinding
        view.bottomInset = bottomInset
        view.bottomFade = bottomFade
        view.keyboardHeight = keyboardHeight
        view.measuresAhead = ofThread
        view.onNeedHighlight = { rowIDs in
            guard let threadID = model.threadID else { return }
            store.core.send("highlight", ["thread_id": threadID, "row_ids": rowIDs])
        }
        view.onRowsInView = ofAgent ? nil : { rowIDs in
            guard let threadID = model.threadID else { return }
            store.core.send("in_view", ["thread_id": threadID, "row_ids": rowIDs])
        }
        view.onToggleRow = { rowID in
            guard let threadID = model.threadID else { return }
            store.core.send("toggle_row", ["thread_id": threadID, "row_id": rowID])
        }
        view.onNeedMedia = { id, done in store.media(id, done: done) }
        view.onFetchFile = { id, done in store.fetchMedia(id, done: done) }
        view.onCancelFetch = { id in store.cancelMedia(id) }
        view.onViewMedia = { media, index in
            guard let threadID = model.threadID else { return store.view(media, at: index) }
            store.view(media, at: index, among: threadID)
        }
        view.onExpandPage = { page in store.expand(page) }
        view.onSendQueued = { messageID in store.sendNow(queued: messageID, in: besideThread) }
        view.onCancelQueued = { messageID in store.takeBack(queued: messageID, in: besideThread) }
        view.onOpenAgent = { itemID in
            // An agent a side chat's agent started shows in the side chat's place, opened as a thread.
            if let besideThread { store.openSideChatAsThread(besideThread) }
            store.rightPanel.showAgent(itemID)
        }
        view.onOpenThread = { threadID in store.openStartedThread(threadID) }
        view.onOpenThreadOn = { threadID, serverID in store.openThread(threadID, on: serverID) }
        view.onOpenBot = { botID in store.bot(botID).map(store.openChat(of:)) }
        view.onOpenThreadLink = { link in store.openLinked(link) }
        view.onOpenPage = { slug, botID in store.openPage(slug, ofChat: model.threadID, botID: botID) }
        view.onOpenQuoteLink = { quote in store.openQuote(quote) }
        if ofThread || sideChat != nil {
            let scope = sideChat.map(ComposerScope.sideChat) ?? .main
            view.onQuote = { words, rowID in store.quote(words, ofRow: rowID, in: scope) }
            view.onReply = { rowID in store.reply(to: rowID, in: scope) }
        }
        if ofThread {
            view.onSideChat = { words, rowID in store.sideChat(quoting: words, ofRow: rowID) }
            view.startsSideChats = { store.startsSideChats }
            view.onHighlight = { change, rowID in store.highlight(change, ofRow: rowID) }
            view.onPlaceSettled = { model.settled { store.keepPlace($1, threadID: $0) } }
        }
        if ofThread || besideThread != nil {
            view.offersForks = { store.forksReplies(of: model.threadID) }
            view.onFork = { itemID in model.threadID.flatMap(store.anyThread).map { store.fork($0, after: itemID) } }
        }
        view.onOpenFileLink = { link, botID in store.openFile(link, botID: botID) }
        view.describeThread = { link in store.summary(of: link) }
        view.onRevealed = { rowID in store.revealed(rowID: rowID) }
        view.makeSenderCard = { avatar, sender in
            AnyView(SenderCard(avatar: avatar, sender: sender, threadID: model.threadID ?? "").environment(store))
        }
        view.onMention = { mention in
            let serverID = store.anyThread(model.threadID ?? "")?.serverID ?? ""
            #if os(iOS)
            store.showSheet(of: mention, serverID: serverID)
            return nil
            #else
            switch mention {
            case .model(let mentioned):
                return AnyView(ModelCard(mention: mentioned, serverID: serverID).environment(store))
            case .server(let mentioned) where mentioned.group:
                return store.serverGroups.first { $0.id == mentioned.id }.map {
                    AnyView(ServerGroupCard(group: $0).environment(store))
                }
            case .server(let mentioned):
                return store.server(mentioned.id).map { AnyView(ServerStatsCard(server: $0).environment(store)) }
            case .member(let mentioned):
                return store.bot(mentioned.botID).map { AnyView(BotChipCard(botID: $0.id).environment(store)) }
            }
            #endif
        }
        view.canFetchAgain = { store.openThreadRemovedServer == nil }
        view.onProgramEvent = { rowID, node, event in
            guard let threadID = model.threadID else { return }
            store.programEvent(threadID: threadID, rowID: rowID, node: node, event: event)
        }
        view.onLoadToolCall = { itemID in
            guard let threadID = model.threadID else { return }
            store.core.send("load_tool_call", ["thread_id": threadID, "item_id": itemID])
        }
        view.onLeaveToolCall = { itemID in
            guard let threadID = model.threadID else { return }
            store.core.send("leave_tool_call", ["thread_id": threadID, "item_id": itemID])
        }
        if !ofAgent && page == nil {
            view.onLoadGap = { rowID in
                guard let threadID = model.threadID else { return }
                store.core.send("load_gap", ["thread_id": threadID, "row_id": rowID])
            }
            view.onNeedEarlier = { done in
                guard let threadID = model.threadID else { return done() }
                store.core.send("load_earlier", ["thread_id": threadID]) { _ in done() }
            }
            view.onNeedStart = { done in
                guard let threadID = model.threadID else { return done() }
                store.core.send("load_start", ["thread_id": threadID]) { _ in done() }
            }
            view.onTrimEarlier = { keepRows, done in
                guard let threadID = model.threadID else { return done() }
                store.core.send("trim_earlier", ["thread_id": threadID, "keep_rows": keepRows]) { _ in done() }
            }
            view.onSignIn = { accountID in
                guard let threadID = model.threadID else { return }
                store.signInAgain(accountID, for: threadID)
            }
            view.onOpenScreen = {
                guard let threadID = model.threadID else { return }
                store.openScreen(of: threadID)
            }
            view.onOpenDiff = { itemID, path in
                guard let path else { return store.rightPanel.showDiff(.turn(itemID)) }
                store.rightPanel.showChange(turn: itemID, path: path)
            }
        }
        let hooks = TranscriptModel.Hooks(
            reset: { [weak view] rows, place, sameThread in view?.reset(rows: rows, at: place, sameThread: sameThread) },
            pendingIsOpen: { [weak view] in view?.isExpanded(id: RowModel.pendingID) ?? false },
            place: { [weak view] in view?.place },
            isFarFromEnd: { [weak view] in view?.isFarFromEnd ?? false },
            keep: { [weak view] in view?.keepRows() },
            splice: { [weak view] start, remove, rows in view?.splice(start: start, remove: remove, rows: rows) },
            pending: { [weak view] rows in view?.setPending(rows) },
            activity: { [weak view] activity in view?.setActivity(activity) },
            recolor: { [weak view] rowID, content in view?.recolor(rowID: rowID, content: content) },
            earlier: { [weak view] earlier in view?.setEarlier(earlier) },
            live: { [weak view] live in view?.live = live },
            findFrom: { [weak view] cover in view?.findFrom(cover: cover) },
            found: { [weak view] found in view?.setFound(found) },
            reveal: { [weak view] rowID, range, lit in view?.reveal(rowID: rowID, range: range, lit: lit) }
        )
        model.attach(hooks, owner: view)
        coordinator.model = model
        return view
    }

    private func update(_ view: TranscriptView) {
        view.startedBy = ofThread ? store.parentThread?.id : nil
        view.contextFrom = sideChat.map { store.anyThread($0.parentID)?.title ?? "the thread" }
        view.goal = goal
        view.inPanel = sideChat != nil || inPanel
        view.chat = ofThread && store.selectedChat
        view.facesColumn = facesColumn
        view.topInset = topInset
        view.findCover = findCover
        view.topTaken = findCover > 0 || store.openToast != nil || store.showsFinding
        view.bottomInset = bottomInset
        view.bottomFade = bottomFade
        view.keyboardHeight = keyboardHeight
    }

    private var findCover: CGFloat { ofThread && store.find.shown ? FindBar.cover : 0 }

    private var facesColumn: CGFloat { ofThread && store.selectedGroup != nil ? ChatBubble.facesColumn : 0 }

    func makeCoordinator() -> Coordinator { Coordinator() }

    final class Coordinator {
        var model: TranscriptModel?
    }
}

extension View {
    /// Puts the open thread's transcript behind the view, which holds the composer, and under
    /// the safe area of `edges`, the keyboard too: it lifts the composer and leaves the
    /// transcript as tall as it was. The transcript leaves room for the composer and fades out
    /// from the middle of its box down to its own bottom, wherever the two are.
    /// With `ofAgent` it is the transcript of the agent shown in the thread's place, with
    /// `sideChat` the side chat's.
    func transcriptBehind(of store: AppStore, ofAgent: Bool = false, sideChat: SideChat? = nil, inPanel: Bool = false, shown: Bool, under edges: Edge.Set) -> some View {
        backgroundPreferenceValue(ComposerPlace.self) { place in
            if shown {
                GeometryReader { safe in
                    GeometryReader { proxy in
                        let transcript = { (ofAgent: Bool) in
                            TranscriptRepresentable(
                                store: store,
                                ofAgent: ofAgent,
                                sideChat: sideChat,
                                inPanel: inPanel,
                                topInset: edges.contains(.top) ? safe.safeAreaInsets.top : 0,
                                bottomInset: place.room.map {
                                    proxy.size.height - proxy[$0].minY + TranscriptView.composerGap - TranscriptView.overlayGap
                                } ?? 0,
                                bottomFade: place.box.map { proxy.size.height - proxy[$0].midY } ?? 0,
                                keyboardHeight: Platform.keyboardHeight(under: safe.frame(in: .global))
                            )
                        }
                        // Each is a view of its own, joined to its own model.
                        if ofAgent { transcript(true) } else { transcript(false) }
                        if !ofAgent, sideChat == nil, store.transcriptIsLoading {
                            Spinner()
                                .foregroundStyle(Color.themeMutedForeground)
                                .frame(width: proxy.size.width, height: place.room.map { proxy[$0].minY })
                                .frame(maxHeight: .infinity, alignment: .top)
                        }
                    }
                    .ignoresSafeArea(.all, edges: edges)
                }
            }
        }
    }
}

#if os(macOS)
extension TranscriptRepresentable: NSViewRepresentable {
    func makeNSView(context: Context) -> TranscriptView { make(context.coordinator) }

    func updateNSView(_ view: TranscriptView, context: Context) {
        view.putAway(context.environment.putAway)
        update(view)
    }

    /// The transcript takes the room it is given; asking AppKit instead lays out every row it shows.
    func sizeThatFits(_ proposal: ProposedViewSize, nsView: TranscriptView, context: Context) -> CGSize? {
        CGSize(width: proposal.width ?? 0, height: proposal.height ?? 0)
    }

    static func dismantleNSView(_ view: TranscriptView, coordinator: Coordinator) {
        coordinator.model?.detach(owner: view)
    }
}
#else
extension TranscriptRepresentable: UIViewRepresentable {
    func makeUIView(context: Context) -> TranscriptView { make(context.coordinator) }

    func updateUIView(_ view: TranscriptView, context: Context) { update(view) }

    static func dismantleUIView(_ view: TranscriptView, coordinator: Coordinator) {
        coordinator.model?.detach(owner: view)
    }
}
#endif
