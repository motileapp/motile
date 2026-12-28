import Foundation

/// Words of a message the user or an agent highlighted.
struct ThreadHighlight: Identifiable {
    let id: String
    let itemID: String
    /// The words, to copy.
    let text: String
    /// The words as they look in the chat.
    let excerpt: NSAttributedString
    /// The agent or the bot that highlighted it, or neither for the user.
    let agent: Agent?
    let bot: GroupFace?
    let author: String
    let at: Double

    init(json: JSON) {
        id = json.string("id")
        itemID = json.string("item_id")
        text = json.string("text")
        excerpt = PullRequestText.sized(Typesetter.prose(json.object("excerpt") ?? [:], look: .panel))
        agent = MessageAvatar(rawValue: json.string("avatar"))?.agent
        bot = json.object("bot").map(GroupFace.init(json:))
        author = json.string("author")
        at = json.double("at")
    }
}

/// A thread's highlights as the core last sent them, the latest first: those loaded so far.
struct ThreadHighlights {
    let highlights: [ThreadHighlight]
    /// How many the thread has in all.
    let total: Int
    /// They are the server's, not only what this device kept.
    let loaded: Bool
    let error: String?

    init(json: JSON) {
        highlights = json.objects("highlights").map(ThreadHighlight.init(json:))
        total = json.int("total")
        loaded = json.bool("loaded")
        error = json.optionalString("error")
    }

    /// How many to have loaded with that one in sight: a page more whenever fewer than ten are left.
    static func wanted(from index: Int) -> Int {
        let page = 30
        return ((index + 10) / page + 1) * page
    }
}

/// What a selection's Highlight does: it highlights the words, or removes their highlights when all
/// of them are highlighted.
enum HighlightChange: Equatable {
    /// `start` is about where the words start in the row's text, in UTF-16 units.
    case add(words: String, start: Int)
    case remove(ids: [String])

    var title: String {
        switch self {
        case .add: "Highlight"
        case .remove: "Remove Highlight"
        }
    }

    var symbol: Symbol {
        switch self {
        case .add: .highlighter
        case .remove: .trash2
        }
    }
}

extension NSAttributedString {
    func highlightChange(of range: NSRange) -> HighlightChange? {
        let selected = attributedSubstring(from: range)
        guard selected.string.contains(where: { !$0.isWhitespace }) else { return nil }
        var ids: [String] = []
        var all = true
        selected.enumerateAttribute(.motileHighlight, in: NSRange(location: 0, length: selected.length)) { value, part, _ in
            if let id = value as? String {
                if !ids.contains(id) { ids.append(id) }
            } else if (selected.string as NSString).substring(with: part).contains(where: { !$0.isWhitespace }) {
                all = false
            }
        }
        if all { return .remove(ids: ids) }
        let before = attributedSubstring(from: NSRange(location: 0, length: range.location))
        return .add(words: Typesetter.words(of: selected.skillsWritten), start: before.skillsWritten.length)
    }

    /// The whole of the highlight at the index.
    func highlightRange(at index: Int) -> NSRange? {
        guard index < length else { return nil }
        var range = NSRange()
        guard attribute(.motileHighlight, at: index, longestEffectiveRange: &range, in: NSRange(location: 0, length: length)) != nil else { return nil }
        return range
    }
}

extension AppStore {
    func takeThreadHighlights(_ event: JSON) -> (() -> Void)? {
        let threadID = event.string("thread_id")
        guard ShownThreads.contains(threadID) else { return nil }
        let highlights = ThreadHighlights(json: event)
        return { [weak self] in
            guard let self, ShownThreads.contains(threadID) else { return }
            self.threadHighlights[threadID] = highlights
        }
    }

    /// Has the core send the thread's latest `count` highlights, now and whenever they change.
    func listHighlights(_ threadID: String, count: Int) {
        core.send("list_highlights", ["thread_id": threadID, "count": count])
    }

    /// Highlights words of the message or the reply the row shows, or removes their highlights.
    func highlight(_ change: HighlightChange, ofRow rowID: String) {
        guard let threadID = transcript.threadID, let row = transcript.rows.last(where: { $0.id == rowID }) else { return }
        switch change {
        case .add(let words, let start):
            let fields: JSON = ["thread_id": threadID, "item_id": row.itemID, "row_id": rowID, "text": words, "start": start]
            core.send("add_highlight", fields) { [weak self] in self?.alertFailure($0) }
        case .remove(let ids):
            for id in ids { removeHighlight(id, itemID: row.itemID, of: threadID) }
        }
    }

    func removeHighlight(_ id: String, itemID: String, of threadID: String) {
        core.send("remove_highlight", ["thread_id": threadID, "item_id": itemID, "highlight_id": id]) { [weak self] in self?.alertFailure($0) }
    }

    /// Brings the highlight into sight in the chat, and lights it for a while.
    func showInChat(_ highlight: ThreadHighlight, of threadID: String) {
        uncoverThread()
        core.send("reveal_highlight", fields(highlight, threadID))
    }

    /// Answers the highlight in the open thread's draft.
    func reply(to highlight: ThreadHighlight, of threadID: String) {
        core.send("highlight_link", fields(highlight, threadID)) { [weak self] result in self?.appendToDraft(result) }
    }

    private func alertFailure(_ result: Result<JSON, CoreBridge.CoreError>) {
        guard case .failure(let error) = result else { return }
        alert(error)
    }

    private func fields(_ highlight: ThreadHighlight, _ threadID: String) -> JSON {
        ["thread_id": threadID, "item_id": highlight.itemID, "highlight_id": highlight.id]
    }
}
