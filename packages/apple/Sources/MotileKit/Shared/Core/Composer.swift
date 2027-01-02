import Foundation
import SwiftUI

/// Where the client goes once the core has a message.
enum AfterSending {
    case stay
    case nextThread
    case newThread
}

/// Which composer a view is part of: the one of the open thread or draft, or the one of the side
/// chat the right panel shows. Both are the same composer, each writing in its own thread.
enum ComposerScope: Equatable {
    case main
    case sideChat(SideChat)

    var sideChat: SideChat? {
        guard case .sideChat(let sideChat) = self else { return nil }
        return sideChat
    }

    static func == (one: ComposerScope, other: ComposerScope) -> Bool {
        switch (one, other) {
        case (.main, .main): true
        case (.sideChat(let one), .sideChat(let other)): one === other
        default: false
        }
    }
}

extension EnvironmentValues {
    @Entry var composerScope = ComposerScope.main
}

extension AppStore {
    /// The thread the composer writes in. A side chat that hasn't started has its parent's settings.
    func composerThread(_ scope: ComposerScope) -> ThreadInfo? {
        guard let sideChat = scope.sideChat else { return selectedThread }
        return anyThread(sideChat.threadID) ?? sideChat.settings
    }

    /// The draft the composer starts a thread from.
    func composerDraft(_ scope: ComposerScope) -> ThreadDraft? {
        scope.sideChat == nil ? selectedDraft : nil
    }

    func composerActivity(_ scope: ComposerScope) -> Activity {
        scope.sideChat?.activity ?? activity
    }

    /// What the composer's text and attachments are kept under.
    func composerKey(_ scope: ComposerScope) -> String {
        scope.sideChat?.threadID ?? draftKey
    }

    /// The transcript over the composer.
    func transcript(_ scope: ComposerScope) -> TranscriptModel {
        scope.sideChat?.transcript ?? transcript
    }

    /// The questions the composer's agent asks, which its text answers.
    func asking(_ scope: ComposerScope) -> Approval? {
        guard let sideChat = scope.sideChat else { return asking }
        guard let approval = sideChat.activity.approvals.first, !approval.questions.isEmpty else { return nil }
        return approval
    }

    func draft(_ scope: ComposerScope) -> String {
        guard scope.sideChat != nil else { return draft }
        if let asking = asking(scope) { return typedAnswer(asking) }
        return drafts[composerKey(scope)] ?? ""
    }

    func setDraft(_ text: String, in scope: ComposerScope) {
        guard scope.sideChat != nil else { return draft = text }
        if let asking = asking(scope) { return writeAnswer(text, to: asking) }
        setText(text, for: composerKey(scope))
    }

    func attachments(_ scope: ComposerScope) -> [Attachment] {
        attachmentsByKey[composerKey(scope)] ?? []
    }

    func hasMessage(_ scope: ComposerScope) -> Bool {
        !draft(scope).trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || !attachments(scope).isEmpty
    }

    func canSend(_ scope: ComposerScope) -> Bool {
        guard let sideChat = scope.sideChat else { return canSend }
        guard let server = server(sideChat.serverID), server.state == .connected else { return false }
        if let asking = asking(scope) { return canGoOn(asking) }
        // Its first message is on its way.
        guard sideChat.opened || sideChat.sending == nil else { return false }
        guard attachments(scope).allSatisfy({ $0.state == .ready && $0.serverID == server.id }) else { return false }
        return hasMessage(scope)
    }

    /// Why a message with the composer's attachments can't be sent yet.
    func attachmentsHold(_ scope: ComposerScope) -> String? {
        let attachments = attachments(scope)
        if attachments.contains(where: { if case .failed = $0.state { true } else { false } }) {
            return "Try the attachment that failed again, or remove it"
        }
        return attachments.contains { $0.state != .ready } ? "Waiting for the attachments to upload" : nil
    }

    func send(alternate: Bool = false, in scope: ComposerScope) {
        guard scope.sideChat != nil else { return send(alternate: alternate) }
        sendInSideChat(alternate: alternate)
    }

    /// Whether what is written follows up on the open thread's turn, or on what it left running, so
    /// that keys which steer or queue while a turn runs don't leave the thread as it ends.
    private var followsUp: Bool {
        guard shortcuts.shareKeys("composer.sendAndNextThread", with: ["composer.sendAlternate", "thread.steerQueuedMessage"]) else { return false }
        return followUps.contains(draftKey) || !activity.queued.isEmpty || activity.agents > 0
    }

    /// Sends what is written and opens the next thread in the sidebar, or a new one after the last.
    func sendAndShowNextThread() {
        send(then: followsUp ? .stay : .nextThread)
    }

    func stop(_ scope: ComposerScope) {
        guard let sideChat = scope.sideChat else { return stop() }
        stopNow(threadID: sideChat.threadID)
    }

    /// Has the composer take the keys.
    func focusComposer(_ scope: ComposerScope) {
        guard let sideChat = scope.sideChat else { return focusComposer() }
        sideChat.focus += 1
    }

    /// Counts up when the composer is to take the keyboard, as a press in it does.
    func composerPresses(_ scope: ComposerScope) -> Int {
        scope.sideChat?.focus ?? composerPress
    }

    /// Changes when the composer is to take the keys.
    func composerFocusKey(_ scope: ComposerScope, pressed: Int) -> String {
        guard let sideChat = scope.sideChat else { return "\(draftKey)#\(composerFocus)#\(pressed + composerPress)" }
        return "\(sideChat.threadID)#\(sideChat.focus)#\(pressed)"
    }
}
