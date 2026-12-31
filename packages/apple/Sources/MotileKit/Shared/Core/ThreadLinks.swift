import Foundation
import MotileShared

/// A thread a message names: a Markdown link to `motile://thread/<server>/<thread>`, which the
/// composer and the transcript show as a chip that opens the thread.
extension ThreadLink {
    static func mayBeIn(_ text: String) -> Bool { text.contains("](motile://thread/") }

    /// The link a message writes for the thread: its title, on one line without what would end the
    /// link, to its address.
    static func written(for thread: ThreadInfo) -> String {
        let flat = String(thread.title.map { "[]\\".contains($0) || $0.isNewline ? " " : $0 })
        let words = flat.split(whereSeparator: \.isWhitespace).map(String.init)
        let label = words.isEmpty ? "Thread" : words.joined(separator: " ")
        return "[\(label)](motile://thread/\(thread.serverID)/\(thread.id))"
    }

    /// The address a written link goes to: `motile://thread/…` of `[title](motile://thread/…)`.
    static func address(in written: String) -> String? {
        guard written.hasSuffix(")"), let open = written.range(of: "](motile://thread/", options: .backwards) else { return nil }
        return String(written[written.index(open.lowerBound, offsetBy: 2)..<written.index(before: written.endIndex)])
    }
}

extension AppStore {
    /// A link to a bot or a group as a link to its chat, which is what opens. One not known here
    /// keeps its id, which opens nothing.
    func chatLink(_ link: ThreadLink) -> ThreadLink {
        if !link.groupId.isEmpty { return ThreadLink(serverId: link.serverId, threadId: groups[link.groupId]?.chatID ?? link.groupId) }
        guard !link.botId.isEmpty else { return link }
        return ThreadLink(serverId: link.serverId, threadId: bots[link.botId]?.chatID ?? link.botId)
    }

    /// Opens the thread a chip links to: a side chat of the open thread in its tab beside it, any
    /// other thread in its place.
    func openLinked(_ link: ThreadLink) {
        let link = chatLink(link)
        guard let thread = anyThread(link.threadId), link.serverId.isEmpty || thread.serverID == link.serverId || threads[link.threadId] != nil else {
            errorMessage = "That thread isn't on any of your servers."
            return
        }
        if thread.isSideChat, thread.parentID == selectedThread?.id, startsSideChats { return openSideChat(thread.id) }
        closeSettings()
        reveal(thread.id)
        if rightPanel.coversThread || rightPanel.isMaximized { rightPanel.isOpen = false }
    }

    /// What a thread's chip says of it on hover: its title, its project and server, its agent and
    /// model, and what it does now.
    func summary(of link: ThreadLink) -> String? {
        let link = chatLink(link)
        if let bot = bot(ofChat: link.threadId) {
            return [bot.name, bot.subtitle(server: server(bot.serverID)?.shortName)].filter { !$0.isEmpty }.joined(separator: "\n")
        }
        if let group = group(ofChat: link.threadId) { return [group.title, group.subtitle].joined(separator: "\n") }
        guard let thread = anyThread(link.threadId) else { return nil }
        let place = [project(thread.projectID)?.name, server(thread.serverID)?.shortName].compactMap { $0 }
        let state = thread.needsApproval ? "Waiting for you" : thread.working ? "Working" : thread.monitoring ? "Monitoring" : thread.archivedAt != nil ? "Archived" : "Done"
        return [thread.title, place.joined(separator: " · "), "\(thread.ran.agent.name) · \(modelLabel(of: thread))", state]
            .filter { !$0.isEmpty }
            .joined(separator: "\n")
    }

    /// The thread a written link goes to, if it is on one of the servers.
    func threadOfLink(_ written: String) -> ThreadInfo? {
        guard let url = ThreadLink.address(in: written).flatMap(URL.init(string:)), let link = ThreadLink(url: url) else { return nil }
        return anyThread(chatLink(link).threadId)
    }

    /// What a thread's chip shows before its name: the icon of the thread's project once it is read,
    /// else the project's symbol. Nil for a thread on none of the servers.
    func chipIcon(ofThread address: String) -> SkillChip.Icon? {
        guard let url = URL(string: address), let link = ThreadLink(url: url).map(chatLink), let thread = anyThread(link.threadId) else { return nil }
        let project = project(thread.projectID)
        guard let path = project?.iconPath else { return .symbol(project?.menuSymbol ?? .folder) }
        if let image = ImageFiles.shared.cached(path) { return .picture(image) }
        Task { _ = await ImageFiles.shared.load(path) }
        return .symbol(project?.menuSymbol ?? .folder)
    }

    /// Opens the thread a link from outside the app names, once it is known.
    func openFromOutside(_ asked: ThreadLink) {
        let link = chatLink(asked)
        let server = link.serverId.isEmpty ? anyThread(link.threadId)?.serverID ?? "" : link.serverId
        openThread(serverId: server, threadId: link.threadId, compose: asked.compose)
    }

    /// Writes the thread's link at the end of the draft, for its agent to read.
    func appendLink(to thread: ThreadInfo, inDraft key: String, then: @escaping () -> Void) {
        appendLink(ThreadLink.written(for: thread), inDraft: key, then: then)
    }

    /// Puts a link after the draft, its chips read first so that the composer shows it as a chip at
    /// once, never as it is written, and is as tall as the chip.
    func appendLink(_ link: String, inDraft key: String, then: @escaping () -> Void) {
        let draft = drafts[key] ?? ""
        let space = draft.isEmpty || draft.last?.isWhitespace == true ? "" : " "
        let text = draft + space + link + " "
        readSkillSpans(in: text, files: attachmentNames(key), thread: selectedThread?.id) { [weak self] spans, _ in
            guard let self else { return }
            self.chippedDraft = (text, spans)
            self.setText(text, for: key)
            then()
        }
    }
}
