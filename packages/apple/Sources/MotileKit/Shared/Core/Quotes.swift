import Foundation

/// A message that another quotes or answers, or that an agent points at: a Markdown link to
/// `motile://quote/<server>/<thread>/<item>` whose text is the words quoted, or to `motile://reply/…`
/// whose text is how the message starts. The composer and the transcript show it as a chip that
/// brings the message into sight.
struct QuoteLink: Equatable {
    let isReply: Bool
    let serverID: String
    let threadID: String
    let itemID: String
    /// The link as the message writes it.
    let written: String

    init?(json: JSON) {
        let written = json.string("written")
        guard !written.isEmpty else { return nil }
        isReply = json.string("kind") == "reply"
        serverID = json.string("server_id")
        threadID = json.string("thread_id")
        itemID = json.string("item_id")
        self.written = written
    }

    /// The quote or the answer a link written in a message makes.
    init?(written: String) {
        guard written.hasSuffix(")"), let open = written.range(of: "](motile://", options: .backwards) else { return nil }
        let address = String(written[written.index(open.lowerBound, offsetBy: 2)..<written.index(before: written.endIndex)])
        guard let components = URLComponents(string: address), let host = components.host, host == "quote" || host == "reply" else { return nil }
        let parts = components.percentEncodedPath.split(separator: "/").compactMap { String($0).removingPercentEncoding }
        guard parts.count == 3 else { return nil }
        isReply = host == "reply"
        (serverID, threadID, itemID) = (parts[0], parts[1], parts[2])
        self.written = written
    }

    /// The address of its chip, which holds the link itself: two quotes of one message go to the same place.
    var url: URL? {
        var components = URLComponents()
        (components.scheme, components.host) = ("motile", isReply ? "reply" : "quote")
        components.queryItems = [URLQueryItem(name: "written", value: written)]
        return components.url
    }

    /// The quote or the answer whose chip has the address.
    init?(url: URL) {
        guard url.scheme == "motile", url.host == "quote" || url.host == "reply",
              let items = URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems,
              let written = items.first(where: { $0.name == "written" })?.value else { return nil }
        self.init(written: written)
    }

    static func mayBeIn(_ text: String) -> Bool {
        text.contains("](motile://quote/") || text.contains("](motile://reply/")
    }
}

extension AppStore {
    /// Brings the reply a quote's or an answer's chip points at into sight, its thread opened first,
    /// with the words quoted or the reply lit for a while. A side chat of the open thread shows it
    /// in its tab.
    func openQuote(_ quote: QuoteLink) {
        guard let thread = anyThread(quote.threadID) else {
            errorMessage = "That reply's thread isn't on any of your servers."
            return
        }
        if thread.isSideChat, thread.parentID == selectedThread?.id, startsSideChats { return openQuoteInSideChat(quote) }
        if transcript.threadID != thread.id {
            closeSettings()
            reveal(thread.id)
        }
        if rightPanel.coversThread || rightPanel.isMaximized { rightPanel.isOpen = false }
        revealQuote(quote)
    }

    private func openQuoteInSideChat(_ quote: QuoteLink) {
        closeSettings()
        if let sideChat, sideChat.threadID == quote.threadID, sideChat.opened { return revealQuote(quote) }
        quoteToReveal = quote
        rightPanel.open(.sideChat(quote.threadID))
    }

    func revealQuote(_ quote: QuoteLink) {
        core.send("reveal_quote", ["thread_id": quote.threadID, "written": quote.written])
    }

    /// Quotes `text` of the message or the reply the row shows in the draft beside it, for its agent to read.
    func quote(_ text: String, ofRow rowID: String, in scope: ComposerScope = .main) {
        quoteLink(text, ofRow: rowID, in: scope) { [weak self] result in self?.appendToDraft(result, in: scope) }
    }

    /// Opens a new side chat of the open thread with `text` of the message the row shows quoted in
    /// its composer, for the user to ask about.
    func sideChat(quoting text: String, ofRow rowID: String) {
        guard startsSideChats else { return }
        quoteLink(text, ofRow: rowID, in: .main) { [weak self] result in
            guard let self else { return }
            switch result {
            case .success(let answer):
                let id = UUID().uuidString.lowercased()
                self.appendLink(answer.string("link"), inDraft: id) { [weak self] in self?.openSideChat(id) }
            case .failure(let error):
                self.alert(error)
            }
        }
    }

    private func quoteLink(_ text: String, ofRow rowID: String, in scope: ComposerScope, then: @escaping CoreBridge.Reply) {
        let transcript = transcript(scope)
        guard let threadID = transcript.threadID, let thread = anyThread(threadID), let row = transcript.rows.last(where: { $0.id == rowID }) else { return }
        let fields = ["server_id": thread.serverID, "thread_id": threadID, "item_id": row.itemID, "text": text]
        core.send("quote_link", fields, reply: then)
    }

    /// Answers the message the row shows, or the reply of the turn it ends, in the draft beside it.
    func reply(to rowID: String, in scope: ComposerScope = .main) {
        guard let threadID = transcript(scope).threadID else { return }
        core.send("reply_link", ["thread_id": threadID, "row_id": rowID]) { [weak self] result in self?.appendToDraft(result, in: scope) }
    }

    func appendToDraft(_ result: Result<JSON, CoreBridge.CoreError>, in scope: ComposerScope = .main) {
        switch result {
        case .success(let answer):
            appendLink(answer.string("link"), inDraft: composerKey(scope)) { [weak self] in
                if scope == .main, Platform.panelCoversThread { self?.rightPanel.isOpen = false }
                self?.focusComposer(scope)
            }
        case .failure(let error):
            alert(error)
        }
    }
}
