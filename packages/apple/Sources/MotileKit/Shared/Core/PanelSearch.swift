import SwiftUI

/// A piece of a title, a path or a message, set off when it is what was searched for.
struct FoundPart: Equatable {
    let text: String
    let matched: Bool

    init(text: String, matched: Bool = false) {
        self.text = text
        self.matched = matched
    }

    init(json: JSON) {
        text = json.string("text")
        matched = json.bool("matched")
    }

    static func parts(_ json: JSON, _ key: String) -> [FoundPart] {
        json.objects(key).map(FoundPart.init(json:))
    }
}

/// What the command panel offers, as the core ranked it for what is typed.
struct PanelRanking: Equatable {
    let session: Int
    let query: String
    /// Servers may still find messages.
    let searching: Bool
    let sections: [Section]

    struct Section: Equatable {
        let title: String
        let rows: [Row]
    }

    struct Row: Equatable {
        enum Kind: String {
            case item, thread, bot, group
        }

        let kind: Kind
        /// The item's, the thread's, the bot's or the group chat's id.
        let id: String
        let title: [FoundPart]
        /// The detail with what the search found in it, when it found something there.
        let detail: [FoundPart]
        /// What else of a chat the search found: "Branch", with its parts.
        let hint: (label: String, parts: [FoundPart])?
        /// The message a chat was found by.
        let message: MessageMatch?

        init(json: JSON) {
            kind = Kind(rawValue: json.string("kind")) ?? .item
            id = json.string("id")
            title = FoundPart.parts(json, "title")
            detail = FoundPart.parts(json, "detail")
            hint = json.object("hint").map { ($0.string("label"), FoundPart.parts($0, "parts")) }
            message = json.object("message").map(MessageMatch.init(json:))
        }

        static func == (one: Row, other: Row) -> Bool {
            one.kind == other.kind && one.id == other.id && one.title == other.title && one.detail == other.detail
                && one.hint?.label == other.hint?.label && one.hint?.parts == other.hint?.parts && one.message == other.message
        }
    }

    init(json: JSON) {
        session = json.int("session")
        query = json.string("query")
        searching = json.bool("searching")
        sections = Self.sections(json)
    }

    static func sections(_ json: JSON) -> [Section] {
        json.objects("sections").map { section in
            Section(title: section.string("title"), rows: section.objects("rows").map(Row.init(json:)))
        }
    }
}

/// The answer to a question asked in the command panel, as far as it has come.
struct PanelAnswer: Equatable {
    enum Phase: String {
        case reading, searching, done, failed
    }

    let session: Int
    let question: String
    let phase: Phase
    /// What is being done, while something is.
    let status: String
    let sections: [PanelRanking.Section]
    /// The first row does something at once, so it isn't chosen by itself.
    let firstActs: Bool
    /// What wasn't searched, or why it failed.
    let note: String?

    var running: Bool { phase == .reading || phase == .searching }

    init(json: JSON) {
        session = json.int("session")
        question = json.string("question")
        phase = Phase(rawValue: json.string("phase")) ?? .done
        status = json.string("status")
        sections = PanelRanking.sections(json)
        firstActs = json.bool("first_acts")
        note = json.optionalString("note")
    }
}

/// Something the panel offers for the core to rank.
struct PanelOffer {
    enum Kind: String {
        /// What `>` narrows to.
        case command
        /// A choice of one of the panel's pages, offered only to a search.
        case suggestion
        case project
        /// A group of the settings, offered only to a search.
        case setting
    }

    let id: String
    let kind: Kind
    let section: String
    let title: String
    var keywords: [String] = []
    var detail = ""

    var json: JSON {
        ["id": id, "kind": kind.rawValue, "section": section, "title": title, "keywords": keywords, "detail": detail]
    }
}

/// The files of a thread's folder whose paths fit what is typed.
struct FoundPaths: Equatable {
    struct File: Equatable {
        let path: String
        let name: [FoundPart]
        /// The folder it is in, empty at the top of the thread's.
        let folder: [FoundPart]
    }

    let files: [File]
    let truncated: Bool

    init(json: JSON) {
        files = json.objects("files").map { File(path: $0.string("path"), name: FoundPart.parts($0, "name"), folder: FoundPart.parts($0, "folder")) }
        truncated = json.bool("truncated")
    }
}

/// The lines of a thread's folder's files that have what is typed.
struct FoundContents: Equatable {
    struct File: Equatable {
        let path: String
        let name: String
        let folder: String
        let count: Int
        let lines: [Line]
    }

    struct Line: Equatable {
        let line: Int
        let text: String
        /// Start, length and colour, in UTF-16 units, as a code block's.
        let spans: [Int]
        /// Start and end of each match, in UTF-16 units.
        let matches: [Range<Int>]
    }

    let files: [File]
    let matches: Int
    let truncated: Bool
    let invalidRegex: Bool

    init(json: JSON) {
        files = json.objects("files").map { file in
            File(
                path: file.string("path"), name: file.string("name"), folder: file.string("folder"), count: file.int("count"),
                lines: file.objects("lines").map { line in
                    let matches = (line["matches"] as? [[NSNumber]] ?? []).compactMap { pair -> Range<Int>? in
                        guard pair.count == 2, pair[0].intValue <= pair[1].intValue else { return nil }
                        return pair[0].intValue..<pair[1].intValue
                    }
                    return Line(line: line.int("line"), text: line.string("text"), spans: (line["spans"] as? [NSNumber] ?? []).map(\.intValue), matches: matches)
                })
        }
        matches = json.int("matches")
        truncated = json.bool("truncated")
        invalidRegex = json.bool("invalid_regex")
    }
}

/// How a search through a folder's files matches.
struct ContentOptions: Equatable {
    var caseSensitive = false
    var wholeWord = false
    var regex = false

    var json: JSON { ["case_sensitive": caseSensitive, "whole_word": wholeWord, "regex": regex] }
}

/// The command panel's ranking and its searches through a thread's files.
extension AppStore {
    private static var panelSessions = 0

    /// A new number for a panel that opens, never the same in two windows.
    static func newPanelSession() -> Int {
        panelSessions += 1
        return panelSessions
    }

    /// Has the core rank `offers` with the chats `chats` asks for: `panel` events answer.
    func rankPanel(session: Int, query: String, offers: [PanelOffer], chats: String) {
        var fields: JSON = ["session": session, "query": query, "items": offers.map(\.json), "chats": chats]
        if let current = selectedBot?.id ?? selectedGroup?.id ?? selectedThread?.id { fields["current"] = current }
        core.send("rank_panel", fields)
    }

    /// The row `id` was chosen after `query` was typed, so it comes first for it a while.
    func panelPicked(query: String, id: String) {
        core.send("panel_picked", ["query": query, "id": id])
    }

    /// Asks AI a question about the threads and the app: `panel_answer` events answer.
    func askPanel(session: Int, question: String, offers: [PanelOffer]) {
        var fields: JSON = ["session": session, "question": question, "items": offers.map(\.json)]
        if let current = selectedBot?.chatID ?? selectedGroup?.chatID ?? selectedThread?.id { fields["current"] = current }
        core.send("ask_panel", fields)
    }

    func stopAsking() {
        core.send("stop_asking", [:])
    }

    /// Opens a new thread with the question in its composer, for an agent to look into.
    func startNewThread(asking question: String) {
        startNewThread()
        setText(question, for: draftKey)
    }

    /// The folder Go to File and Search Project Contents look through: the open thread's, the
    /// draft's project's or the open bot's home, on a connected server.
    var fileSearchTarget: PanelTarget? {
        guard folderUnavailable == nil, let target = panelTarget, target.hasFolder, !target.projectID.isEmpty,
            server(target.serverID)?.state == .connected
        else { return nil }
        return target
    }

    func searchPaths(in target: PanelTarget, query: String, done: @escaping (Result<FoundPaths, CoreBridge.CoreError>) -> Void) {
        var fields = target.request
        fields["server_id"] = target.serverID
        fields["query"] = query
        core.send("search_paths", fields, read: FoundPaths.init(json:), reply: done)
    }

    func searchContents(
        in target: PanelTarget, query: String, options: ContentOptions, done: @escaping (Result<FoundContents, CoreBridge.CoreError>) -> Void
    ) {
        var fields = target.request
        fields["server_id"] = target.serverID
        fields["query"] = query
        fields["options"] = options.json
        core.send("search_contents", fields, read: FoundContents.init(json:), reply: done)
    }
}

extension FoundContents.Line {
    /// The line's text coloured as a code block's, with what was searched for lit as the find bar lights it.
    var shown: AttributedString {
        let length = text.utf16.count
        var colours = [Int](repeating: 0, count: length)
        for at in stride(from: 0, to: spans.count - 2, by: 3) {
            let start = spans[at], end = start + spans[at + 1]
            guard start >= 0, start <= end, end <= length else { continue }
            colours.replaceSubrange(start..<end, with: repeatElement(spans[at + 2], count: end - start))
        }
        var lit = [Bool](repeating: false, count: length)
        for match in matches where match.lowerBound >= 0 && match.upperBound <= length {
            lit.replaceSubrange(match, with: repeatElement(true, count: match.count))
        }
        var result = AttributedString()
        func add(_ text: Substring, colour: Int, lit: Bool) {
            var piece = AttributedString(text)
            if colour > 0, colour < Theme.syntax.count { piece.foregroundColor = Color(platform: Theme.syntax[colour]) }
            if lit { piece.backgroundColor = .themeFindMatch }
            result += piece
        }
        var runStart = text.startIndex
        var runKey: (Int, Bool) = (0, false)
        var offset = 0
        for index in text.indices {
            let key = offset < length ? (colours[offset], lit[offset]) : (0, false)
            if index != runStart, key != runKey {
                add(text[runStart..<index], colour: runKey.0, lit: runKey.1)
                runStart = index
            }
            if index == runStart { runKey = key }
            offset += text[index].utf16.count
        }
        if runStart < text.endIndex { add(text[runStart...], colour: runKey.0, lit: runKey.1) }
        return result
    }
}
