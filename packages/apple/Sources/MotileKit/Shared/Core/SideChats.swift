import Foundation
import Observation

/// A side chat the right panel shows: a thread the user started beside its parent, to ask about the
/// parent without adding to it, with its own transcript and composer. One that waits for its first
/// message is only a draft.
@Observable
final class SideChat {
    let threadID: String
    let parentID: String
    let serverID: String
    /// What it starts with until its server has it: its parent's model, effort, account and access,
    /// or what its composer changed them to.
    var settings: ThreadInfo
    @ObservationIgnored let transcript = TranscriptModel()
    var activity = Activity()
    /// Goes up when its composer is to take the keys.
    var focus = 0
    /// Its server has it, and its transcript is open.
    var opened = false
    /// Its first message is on its way.
    var sending = false

    init(threadID: String, parent: ThreadInfo) {
        self.threadID = threadID
        parentID = parent.id
        serverID = parent.serverID
        settings = parent
        settings.pick = nil
    }
}

extension AppStore {
    /// Whether the open thread can have side chats: one no agent started, on a server that knows them.
    var startsSideChats: Bool {
        guard let thread = selectedThread, thread.parentID == nil, !selectedChat, !onRemovedServer(thread) else { return false }
        return server(thread.serverID)?.sideChats == true
    }

    /// The thread's side chats its server has, the newest first.
    func sideChats(of threadID: String) -> [ThreadInfo] {
        startedThreads.values.filter { $0.isSideChat && $0.parentID == threadID }.sorted { $0.createdAt > $1.createdAt }
    }

    /// Whether the text asks a side question: `/side` or `/btw`, or with `$`, then the question.
    static func asksOnTheSide(_ text: String) -> Bool {
        text.range(of: #"^\s*[/$](side|btw)(\s|$)"#, options: .regularExpression) != nil
    }

    /// Opens a side chat of the open thread that waits for its first message in the right panel.
    func startSideChat() {
        guard startsSideChats else { return }
        openSideChat(unsentSideChat())
    }

    /// The side chat left with something written in it, or else an empty one.
    private func unsentSideChat() -> String {
        rightPanel.takeUnsentSideChat(isUnsentSideChat) ?? UUID().uuidString.lowercased()
    }

    private func isUnsentSideChat(_ threadID: String) -> Bool {
        anyThread(threadID) == nil && holdsMessage(threadID)
    }

    /// Shows the side chat as a tab of the right panel, its composer taking the keys.
    func openSideChat(_ threadID: String) {
        rightPanel.open(.sideChat(threadID))
        focusSideChat(threadID)
    }

    /// Has the side chat's composer take the keys, once the panel shows it if it doesn't yet.
    private func focusSideChat(_ threadID: String) {
        guard let sideChat, sideChat.threadID == threadID else { return sideChatToFocus = threadID }
        sideChat.focus += 1
    }

    /// The tab's title: the side chat's, once its server named it.
    func title(of tab: PanelTab) -> String {
        if case .terminal(let id) = tab, let title = terminals.shown[id]?.title, !title.isEmpty { return title }
        return tab.sideChat.flatMap { anyThread($0)?.title } ?? tab.title
    }

    /// A side chat whose turn ended since it was last shown.
    func isUnread(_ tab: PanelTab) -> Bool {
        tab.sideChat.flatMap { anyThread($0)?.unread } ?? false
    }

    /// Joins the side chat the panel came to show to its transcript, which the core opens once
    /// its server has it.
    func showSideChat(_ threadID: String) {
        guard sideChat?.threadID != threadID else { return }
        leaveSideChat()
        guard let parent = selectedThread else { return }
        takeLatest(threadID)
        let sideChat = SideChat(threadID: threadID, parent: parent)
        sideChat.transcript.begin(threadID: threadID)
        if sideChatToFocus == threadID {
            sideChatToFocus = nil
            sideChat.focus = 1
        }
        self.sideChat = sideChat
        openSideChatThread()
    }

    /// Opens the side chat's transcript once its server has it.
    func openSideChatThread() {
        guard let sideChat, !sideChat.opened, let thread = anyThread(sideChat.threadID) else { return }
        sideChat.opened = true
        sideChat.activity = Activity(thread: thread)
        sideChat.transcript.setActivity(sideChat.activity)
        core.send("open_thread", ["server_id": thread.serverID, "thread_id": thread.id])
        core.send("mark_seen", ["thread_id": thread.id])
        guard let quote = quoteToReveal, quote.threadID == thread.id else { return }
        quoteToReveal = nil
        revealQuote(quote)
    }

    /// The panel no longer shows the side chat, or any.
    func leaveSideChat(_ threadID: String? = nil) {
        guard let sideChat, threadID == nil || threadID == sideChat.threadID else { return }
        if sideChat.opened { core.send("close_thread", ["thread_id": sideChat.threadID]) }
        threadMedia[sideChat.threadID] = nil
        threadHighlights[sideChat.threadID] = nil
        self.sideChat = nil
    }

    /// Sends what is written in the side chat, with the files attached. Its first message starts it
    /// beside its parent, with the settings its composer shows.
    func sendInSideChat(alternate: Bool = false) {
        guard let sideChat else { return }
        let scope = ComposerScope.sideChat(sideChat)
        if let asking = asking(scope) { return goOn(asking) }
        guard canSend(scope) else { return }
        let text = draft(scope).trimmingCharacters(in: .whitespacesAndNewlines)
        let (key, attached) = (sideChat.threadID, attachments(scope))
        let starts = !sideChat.opened
        if !starts, let thread = anyThread(key), forks(thread), AppStore.asksToFork(text) {
            return askApart(["server_id": thread.serverID, "thread_id": key, "text": text], key: key, attached: attached)
        }
        let switchesTo = anyThread(key)?.pick?.switchesTo
        let steers = !starts && self.steers != alternate && switchesTo == nil
        var command: JSON = [
            "server_id": sideChat.serverID, "thread_id": key, "text": text, "now": steers,
            "attachments": attached.compactMap(\.path), "shown": OutgoingMessage.shown(attached.map(\.attached)),
        ]
        if starts {
            let settings = sideChat.settings
            command["side_chat_of"] = sideChat.parentID
            var newThread: JSON = [
                "id": key, "project_id": settings.projectID, "agent": settings.agent.rawValue,
                "agent_account": settings.agentAccount, "access": settings.access.rawValue, "side_chat_of": sideChat.parentID,
            ]
            newThread["model"] = settings.model
            newThread["effort"] = settings.effort
            command["new_thread"] = newThread
        }
        setText("", for: key)
        attachmentsByKey[key] = nil
        let queued = sideChat.activity.running && !steers
        sideChat.transcript.setPending(text, attachments: attached.map(\.attached), queued: queued, switchesTo: switchesTo)
        if starts {
            sideChat.sending = true
            sideChat.activity = Activity.starting
            sideChat.transcript.setActivity(sideChat.activity)
        }
        core.send("send", command) { [weak self] result in
            guard let self, case .failure(let error) = result else { return }
            self.setText(text, for: key)
            self.attachmentsByKey[key] = attached.isEmpty ? nil : attached
            sideChat.transcript.setPending(nil)
            self.errorMessage = error.message
        }
    }

    /// Opens the side chat a message of the thread started with `/side` or `/btw`.
    func openStartedSideChat(_ answer: JSON) {
        guard answer.optionalString("side_chat_of") != nil else { return }
        openSideChat(answer.string("thread_id"))
    }

    /// Links the parent's draft to the side chat, for its agent to read.
    func addToChat(_ threadID: String) {
        guard let thread = anyThread(threadID), let parent = thread.parentID else { return }
        appendLink(to: thread, inDraft: parent) { [weak self] in
            if Platform.panelCoversThread { self?.rightPanel.isOpen = false }
            self?.focusComposer()
        }
    }

    /// Deletes the side chat. Its tab shows the other side chats in its place when it is the one
    /// shown, and closes when it isn't.
    func deleteSideChat(_ threadID: String) {
        if rightPanel.tabs.active == .sideChat(threadID) {
            showSideChats(from: threadID)
        } else {
            rightPanel.close(.sideChat(threadID))
        }
        guard let thread = anyThread(threadID), !onRemovedServer(thread) else { return }
        request(thread.serverID, ["type": "delete", "thread_id": thread.id])
    }

    /// Opens the side chat in the thread's place, as a thread of its own. Its tab stays, to be
    /// there again on the way back to the thread.
    func openSideChatAsThread(_ threadID: String) {
        guard anyThread(threadID) != nil else { return }
        openStartedThread(threadID)
    }

    /// Shows the side chat that waits for its first message, over the list of the others, in the side chat's tab.
    func showSideChats(from threadID: String) {
        let draftID = unsentSideChat()
        rightPanel.replace(.sideChat(threadID), with: .sideChat(draftID))
        focusSideChat(draftID)
    }

    /// Shows an earlier side chat in the tab of the one that waits for its first message.
    func switchSideChat(from draftID: String, to threadID: String) {
        if isUnsentSideChat(draftID) { rightPanel.keepUnsentSideChat(draftID) }
        rightPanel.replace(.sideChat(draftID), with: .sideChat(threadID))
        focusSideChat(threadID)
    }

    /// The open thread's side chat that waits for the user, or else one that works, or else one that
    /// monitors, for the strip over the composer.
    var sideChatToShow: ThreadInfo? {
        guard let thread = selectedThread, thread.parentID == nil else { return nil }
        let sideChats = sideChats(of: thread.id).filter { rightPanel.tabs.active?.sideChat != $0.id || !rightPanel.isOpen }
        return sideChats.first(where: \.needsApproval) ?? sideChats.first(where: \.running) ?? sideChats.first(where: \.monitoring)
    }
}
