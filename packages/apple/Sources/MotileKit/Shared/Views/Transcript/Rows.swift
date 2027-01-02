import Foundation
import os

#if os(macOS)
import AppKit
#else
import UIKit
#endif

/// How wide the transcript's column is, for measuring rows on the thread that decodes them, and
/// how large its window is.
enum TranscriptColumn {
    private static let shared = OSAllocatedUnfairLock<CGFloat>(initialState: 0)
    private static let sharedWindow = OSAllocatedUnfairLock<CGSize>(initialState: CGSize(width: 1200, height: 800))

    static var width: CGFloat {
        get { shared.withLock { $0 } }
        set { shared.withLock { $0 = newValue } }
    }

    static var window: CGSize {
        get { sharedWindow.withLock { $0 } }
        set { sharedWindow.withLock { $0 = newValue } }
    }
}

/// What stands beside a message the user didn't write: the logo of the agent that sent it.
enum MessageAvatar: String {
    case none, claude, codex, antigravity, opencode

    var symbol: Symbol? {
        switch self {
        case .none: nil
        case .claude: Agent.claude.symbol
        case .codex: Agent.codex.symbol
        case .antigravity: Agent.antigravity.symbol
        case .opencode: Agent.opencode.symbol
        }
    }

    var platformColor: PlatformColor {
        switch self {
        case .none: Theme.foreground
        case .claude: Agent.claude.platformColor
        case .codex: Agent.codex.platformColor
        case .antigravity: Agent.antigravity.platformColor
        case .opencode: Agent.opencode.platformColor
        }
    }

    var agent: Agent? {
        switch self {
        case .claude: .claude
        case .codex: .codex
        case .antigravity: .antigravity
        case .opencode: .opencode
        case .none: nil
        }
    }
}

/// What the card an avatar opens says of who sent the message: the thread whose agent sent it
/// and the account it ran on then, and what it did, or the bot that asked it.
struct MessageSender {
    let threadID: String
    let account: String
    /// Nil for the agent's default.
    let model: String?
    /// "" for the model's default; nil where it wasn't recorded.
    let effort: String?
    let note: String
    /// The server the sending thread is on, when it is another one, by id, and its name.
    let serverID: String?
    let server: String?
    /// The bot that asked it with ask_bot, whose face is its avatar and opens its card.
    let bot: GroupFace?

    init(json: JSON, bot: JSON? = nil) {
        threadID = json.string("thread_id")
        account = json.string("account")
        model = json.optionalString("model")
        effort = json.optionalString("effort")
        note = json.string("note")
        serverID = json.optionalString("server_id")
        server = json.optionalString("server")
        self.bot = bot.map(GroupFace.init(json:))
    }
}

/// A line for a message the server sent the agent: "The server restarted · Told the agent to continue".
struct ServerNote {
    /// Work the server set going again, a dialog that may hold the agent up, or news.
    enum Tone: String {
        case success, warning, muted
    }

    let label: String
    let icon: String
    let tone: Tone
    let open: Bool

    init(json: JSON) {
        label = json.string("label")
        icon = json.string("icon")
        tone = Tone(rawValue: json.string("tone")) ?? .muted
        open = json.bool("open")
    }

    var symbol: Symbol {
        switch icon {
        case "restart": .refreshCw
        case "limit": .gauge
        case "pull_request": .gitPullRequest
        case "dialog": .appWindow
        case "continue": .play
        default: .server
        }
    }
}

/// A routine's run as its line in the chat shows it.
struct RoutineRun: Equatable {
    let name: String
    let at: Double
    /// "done", "nothing_new", "failed" or "skipped"; nil while it runs.
    let outcome: String?
    /// "1m 40s", "No change", "Failed", "Skipped", or empty while it runs.
    let detail: String
    let folds: Bool
    let open: Bool

    init(json: JSON) {
        name = json.string("name")
        at = json.double("at")
        outcome = json.optionalString("outcome")
        detail = json.string("detail")
        folds = json.bool("folds")
        open = json.bool("open")
    }

    /// "Check the deploys · 9:00 · 1m 40s": its name, when it started, and how it went.
    var label: String {
        let how = outcome == nil ? "Running" : detail
        return [name, Time.stamp(at), how].filter { !$0.isEmpty }.joined(separator: " · ")
    }
}

/// One row of the transcript, decoded from the core's JSON. Its text is laid out for display
/// here, off the main thread, so showing a row costs the main thread nothing but drawing.
final class RowModel {
    enum Kind {
        /// `collapsible` when it is long enough to be shown cut, with a button that shows the rest.
        case user(text: NSAttributedString, attachments: [AttachedFile], at: Double, collapsible: Bool, avatar: MessageAvatar, sender: MessageSender)
        /// `uncoloured` when code inside it still waits for highlighting.
        case prose(NSAttributedString, uncoloured: Bool)
        case code(CodeContent)
        /// A program the core runs, drawn from the tree it resolved.
        case ui(UiContent)
        case tool(ToolContent)
        case thinking(NSAttributedString, uncoloured: Bool)
        case media(MediaContent)
        case file(SentFile)
        case group(GroupContent)
        case fold(FoldContent)
        /// `signIn` is the account whose sign-in stopped working, which the row signs in again.
        case error(NSAttributedString, signIn: String?)
        case changes(ChangesContent)
        case turnEnd(TurnEnd)
        case handoff(HandoffContent)
        /// The agent summarized its conversation; the core's label says how far the context shrank.
        case compaction(String)
        /// The thread was forked from another one, or a fork of it was merged back; the row opens it.
        case fork(ForkLine)
        /// A run of one of a bot's routines, first in its run's turn. A quiet one folds the rest under it.
        case routine(RoutineRun)
        /// A page the bot saved, as a card that opens it.
        case page(PageCard)
        case member(MemberLine)
        /// When a chat's messages go on after a while or on another day.
        case time(String)
        /// A message the server sent the agent by itself, which opens onto what the agent read.
        case serverNote(ServerNote)
        /// The button at the top of an open note of the server's screen.
        case showScreen
        /// The line under what an open fold, server's note or quiet routine shows, over what follows.
        case foldEnd
        /// The thread went on on another server, or came from one; the row opens it there.
        case moved(MovedThread)
        /// An agent the thread's agent started, or what it was told of one.
        case agent(AgentContent)
        /// Agents started one after the other, as one row that opens into a card of them.
        case agents(AgentsContent)
        case queued(QueuedContent)
        /// Turns this client doesn't have yet, between the rows above and below it.
        case gap
        /// A row this client doesn't know how to show, which takes no room.
        case unknown
    }

    let id: String
    let itemID: String
    /// The row belongs to the group above it, which is open.
    let nested: Bool
    let kind: Kind
    /// The space it keeps from the row above it.
    let above: CGFloat
    /// The space it keeps under it: a chat's message, from a reply that starts with work.
    let below: CGFloat
    /// In a chat, the part of a message's bubble it is.
    let bubble: ChatBubble?
    /// In a chat, a message right under the time or a line, which keeps the room above it.
    let underLine: Bool
    /// In a chat, the work of the open fold under an answer, which starts where the fold's words do.
    let inFold: Bool
    /// In a chat, the end of a turn's work, which keeps the speaker's gap under its words itself.
    let gapBelow: Bool
    /// In a chat, a line across, which stands further apart from the rows around it.
    let apart: Bool
    /// It is a chat's, whose rows outside a bubble keep a chat's room around them.
    let chat: Bool
    /// In a chat, a fold right under its answer's bubble, which stands closer to it.
    var underBubble = false
    /// In a group chat, the name of the member whose line it is on: the member's own row, or its
    /// turn's fold, which stands beside the name. What the fold shows has it too.
    let atName: String?
    /// The fold of a chat's running turn, its working line.
    var isLiveFold: Bool {
        guard case .fold(let fold) = kind else { return false }
        return fold.live != nil
    }

    /// In a chat, whether what comes under it keeps no gap of its own: the time, a line across, or
    /// the end of a turn's work.
    var keepsRoomBelow: Bool {
        switch kind {
        case .time, .compaction, .routine, .serverNote: true
        default: gapBelow
        }
    }

    /// How tall the row is in a column of that width. It is set while the row is decoded, and
    /// after that only on the main thread.
    var measured: (width: CGFloat, height: CGFloat)?
    /// How a message the user sent fits its bubble, for the last width it was worked out for. It is
    /// set as `measured` is.
    var message: MessageFit?

    init(id: String, itemID: String, kind: Kind, underLine: Bool = false, above: CGFloat = 0) {
        self.id = id
        self.itemID = itemID
        nested = false
        self.kind = kind
        self.above = above
        below = 0
        bubble = nil
        self.underLine = underLine
        inFold = false
        gapBelow = false
        apart = false
        atName = nil
        chat = false
    }

    /// The row with what it shows changed, measured in a column `width` wide as a decoded row is:
    /// in its bubble or its fold, as its view lays it out.
    init(_ row: RowModel, kind: Kind, width: CGFloat) {
        id = row.id
        itemID = row.itemID
        nested = row.nested
        above = row.above
        below = row.below
        bubble = row.bubble
        underLine = row.underLine
        inFold = row.inFold
        gapBelow = row.gapBelow
        apart = row.apart
        atName = row.atName
        chat = row.chat
        underBubble = row.underBubble
        self.kind = kind
        guard width > 0 else { return }
        measured = (width, RowView.height(self, width: width))
    }

    init?(json: JSON, chat: Bool) {
        self.chat = chat
        id = json.string("id")
        itemID = json.string("item")
        nested = json.bool("nested")
        underLine = json.bool("under_line")
        inFold = json.bool("in_fold")
        gapBelow = json.bool("gap_below")
        apart = json.bool("apart")
        atName = json.optionalString("at_name")
        underBubble = json.string("kind") == "fold" && json.bool("under_bubble")
        let bubble = json.object("bubble").map { [underLine] in ChatBubble(json: $0, text: json.string("kind") == "prose", underLine: underLine) }
        self.bubble = bubble
        above = if let bubble {
            bubble.above
        } else if json.bool("under_bubble"), json.string("kind") != "fold" {
            ProseRowView.runGap
        } else if ["user", "queued"].contains(json.string("kind")) {
            UserRowView.chatAbove(json)
        } else {
            Typesetter.spaceAbove(json)
        }
        below = json.bool("work_below") ? ProseRowView.speakerGap : 0
        switch json.string("kind") {
        case "user":
            let attachments = json.objects("attachments").map(AttachedFile.init(json:))
            let avatar = MessageAvatar(rawValue: json.string("avatar")) ?? .none
            let sender = MessageSender(json: json.object("sender") ?? [:], bot: json.object("sender_bot"))
            kind = .user(text: Typesetter.message(json), attachments: attachments, at: json.double("at"), collapsible: json.bool("collapsible"), avatar: avatar, sender: sender)
        case "prose":
            kind = .prose(Typesetter.prose(json, look: bubble != nil ? .bubble : .reply), uncoloured: Typesetter.isUncoloured(json))
        case "code":
            kind = .code(CodeContent(language: json.string("language"), code: json.string("code"), spans: json["spans"] as? [NSNumber]))
        case "ui":
            kind = .ui(UiContent(json: json, rowID: json.string("id")))
        case "tool":
            kind = .tool(ToolContent(json: json))
        case "thinking":
            kind = .thinking(Typesetter.prose(json, look: .thought), uncoloured: Typesetter.isUncoloured(json))
        case "media":
            kind = .media(MediaContent(json: json))
        case "file":
            kind = .file(SentFile(json: json))
        case "group":
            kind = .group(GroupContent(json: json))
        case "fold":
            kind = .fold(FoldContent(json: json))
        case "error":
            kind = .error(ErrorBox.message(json.string("message")), signIn: json.optionalString("sign_in"))
        case "changes":
            kind = .changes(ChangesContent(json: json))
        case "turn_end":
            kind = .turnEnd(TurnEnd(json: json))
        case "handoff":
            kind = .handoff(HandoffContent(json: json))
        case "compaction":
            kind = .compaction(json.string("label"))
        case "fork":
            kind = .fork(ForkLine(label: json.string("label"), url: json.string("url"), merged: json.bool("merged")))
        case "routine":
            kind = .routine(RoutineRun(json: json))
        case "page":
            kind = .page(PageCard(slug: json.string("slug"), title: json.string("title"), text: json.string("text"), botID: json.optionalString("bot_id")))
        case "member":
            kind = .member(MemberLine(json: json))
        case "time":
            kind = .time(json.string("label"))
        case "server_note":
            kind = .serverNote(ServerNote(json: json))
        case "show_screen":
            kind = .showScreen
        case "fold_end":
            kind = .foldEnd
        case "moved":
            kind = .moved(MovedThread(json: json))
        case "agent":
            kind = .agent(AgentContent(json: json))
        case "agents":
            kind = .agents(AgentsContent(json: json))
        case "queued":
            kind = .queued(QueuedContent(json: json))
        case "gap":
            kind = .gap
        default:
            kind = .unknown
        }
        let width = TranscriptColumn.width
        guard width > 0 else { return }
        let measure = RowView.measure(self, width: width)
        measured = (width, measure.height)
        message = measure.message
    }

    /// A message on its way to the server, shown as it will be once the server has it: waiting
    /// when sent while the agent works, and `underLine` where the core's row will be.
    static func pending(
        text: String, attachments: [AttachedFile], queued: Bool, skills: [SkillSpan] = [], collapsible: Bool = false, underLine: Bool = false,
        afterOwn: Bool = false, switchesTo: HandoffEnd? = nil
    ) -> RowModel {
        let typeset = NSMutableAttributedString(attributedString: Typesetter.chat(text, color: queued ? Theme.mutedForeground : Theme.foreground))
        SkillChip.set(skills.filter { !$0.kind.marksAttachment } + AttachmentMarks.spans(in: text, files: attachments.map(\.name)), in: typeset)
        let above = afterOwn ? ProseRowView.runGap : ProseRowView.speakerGap
        guard !queued else {
            let content = QueuedContent(text: typeset, attachments: attachments, switchesTo: switchesTo)
            return RowModel(id: pendingID, itemID: pendingID, kind: .queued(content), underLine: underLine, above: above)
        }
        let kind = Kind.user(
            text: typeset, attachments: attachments, at: Date().timeIntervalSince1970, collapsible: collapsible, avatar: .none,
            sender: MessageSender(json: [:]))
        return RowModel(id: pendingID, itemID: pendingID, kind: kind, underLine: underLine, above: above)
    }

    static let pendingID = "pending"

    /// The plain text of the row, for copying a whole reply.
    var plainText: String? {
        switch kind {
        case .prose(let text, _): TextSystem.withLineBreaks(Typesetter.words(of: text.skillsWritten))
        case .code(let content): "```\(content.language)\n\(content.code)\n```"
        case .ui(let content): "```\(content.code.language)\n\(content.code.code)\n```"
        default: nil
        }
    }

    /// The row has code that came without highlighting.
    var needsHighlight: Bool {
        switch kind {
        case .code(let content): !content.highlighted
        case .prose(_, let uncoloured), .thinking(_, let uncoloured): uncoloured
        default: false
        }
    }

    var isUser: Bool {
        if case .user = kind { return true }
        return false
    }

    /// The row is a message's bubble, or a part of one.
    var isBubble: Bool { isUser || bubble != nil }

    /// A message the user wrote, rather than an agent or a bot, sent or queued.
    var isUsersOwn: Bool {
        if case .queued = kind { return true }
        guard case .user(_, _, _, _, let avatar, let sender) = kind else { return false }
        return avatar == .none && sender.threadID.isEmpty && sender.bot == nil
    }

    /// What a message says, as it was written.
    var messageText: String? {
        switch kind {
        case .user(let text, _, _, _, _, _): text.withSkillNames
        case .queued(let content): content.text.withSkillNames
        default: nil
        }
    }

    var isQueued: Bool {
        if case .queued = kind { return true }
        return false
    }

    var isTime: Bool {
        if case .time = kind { return true }
        return false
    }

    /// The row is a message the server has: one in the transcript, or one that waits for the agent.
    var isSentMessage: Bool { isUser || isQueued }
}

/// A program row: its tree, which `ui_patch` events change, what keeps it from running, and its
/// source, which shows while it has no tree.
struct UiContent {
    let code: CodeContent
    let tree: UiNode?
    let errors: [String]
    let complete: Bool
    /// The thread's server is too old to run the program's tools.
    let limited: Bool
    let cache: ProgramCache
    let generation: Int
    let rowID: String

    init(json: JSON, rowID: String) {
        self.rowID = rowID
        code = CodeContent(language: "openui-lang", code: json.string("source"), spans: [])
        let errors = json.strings("errors")
        cache = ProgramStore.remember(rowID: rowID, tree: json["tree"] as? JSON, errors: errors)
        generation = cache.current
        tree = (json["tree"] as? JSON).flatMap(UiNode.init(json:))
        self.errors = errors
        complete = json.bool("complete")
        limited = json.bool("limited")
    }

    /// The content after a patch, with its tree read and laid out by `UiContent.prepare`, in the
    /// cache's generation of that patch: a later patch's boxes are never laid out from this tree.
    init(_ content: UiContent, tree: UiNode?, errors: [String], cache: ProgramCache, generation: Int) {
        rowID = content.rowID
        code = content.code
        complete = content.complete
        limited = content.limited
        self.cache = cache
        self.generation = generation
        self.tree = tree
        self.errors = errors
    }

    /// The program laid out in a column `width` wide.
    func box(width: CGFloat) -> ProgramBox? {
        tree.map { Self.box($0, width: width, rowID: rowID, cache: cache, generation: generation) }
    }

    private static func box(_ tree: UiNode, width: CGFloat, rowID: String, cache: ProgramCache, generation: Int) -> ProgramBox {
        let env = ProgramEnv(column: width, window: TranscriptColumn.window, row: rowID, cache: cache, generation: generation)
        return ProgramLayout.layout(tree, width: width, env: env)
    }

    /// Reads a patched tree and lays it out in a column `width` wide, off the main thread: the
    /// cache keeps the boxes, so measuring the row on the main thread takes them as they are.
    static func prepare(_ tree: JSON?, width: CGFloat, rowID: String, cache: ProgramCache, generation: Int) -> UiNode? {
        let node = tree.flatMap(UiNode.init(json:))
        if let node, width > 0 { _ = box(node, width: width, rowID: rowID, cache: cache, generation: generation) }
        return node
    }
}

final class CodeContent {
    let language: String
    let code: String
    let lineCount: Int
    private(set) var highlighted: Bool
    private(set) var attributed: NSAttributedString

    init(language: String, code: String, spans: [NSNumber]?) {
        self.language = language
        self.code = code
        lineCount = CodeSize.of(code).lines
        highlighted = spans != nil
        attributed = Typesetter.code(code, spans: spans ?? [])
    }

    func apply(spans: [NSNumber]) {
        highlighted = true
        attributed = Typesetter.code(code, spans: spans)
    }
}

struct ToolContent {
    enum Status: String {
        case running, succeeded, failed
    }

    let name: String
    let icon: String
    let verb: String
    let target: String
    let status: Status
    /// What opening the row shows, but for the questions and the images.
    let parts: [ToolPart]
    /// When it started, while it runs.
    let startedAt: Double?
    /// The questions it asked the user, each with its answer: `nil` until there is one, or when
    /// it was skipped.
    let asked: [(question: String, answer: String?)]
    /// The images its result showed the agent, drawn as a reply's are.
    let images: [MediaContent]
    /// The parts are only their start; opening the row fetches the rest.
    let cut: Bool

    init(json: JSON) {
        name = json.string("name")
        icon = json.string("icon")
        verb = json.string("verb")
        target = json.string("target")
        status = Status(rawValue: json.string("status")) ?? .succeeded
        parts = json.objects("parts").map(ToolPart.init(json:))
        startedAt = json.optionalDouble("started_at")
        asked = json.objects("asked").map { ($0.string("question"), $0.optionalString("answer")) }
        images = json.objects("images").map(MediaContent.init(json:))
        cut = json.bool("cut")
    }

    var symbol: Symbol { Self.symbol(for: icon) }

    static func symbol(for icon: String) -> Symbol {
        switch icon {
        case "terminal": .squareTerminal
        case "file": .fileText
        case "edit": .pencil
        case "search": .search
        case "web": .globe
        case "agent": .bot
        case "watch": .eye
        case "screen": .monitor
        case "question": .messageCircleQuestionMark
        case "todo": .listChecks
        default: .wrench
        }
    }

    var hasDetail: Bool { !parts.isEmpty || !asked.isEmpty || !images.isEmpty }

    /// Each question over its answer, which stands in under it.
    func answers() -> NSAttributedString {
        let result = NSMutableAttributedString()
        for (index, pair) in asked.enumerated() {
            let answer = pair.answer ?? (status == .failed ? "Skipped" : nil)
            let question = (index > 0 ? "\n" : "") + pair.question
            result.append(Self.answerLine(question, color: Theme.mutedForeground, indent: 0, after: answer == nil ? 10 : 2))
            guard let answer else { continue }
            let color = pair.answer == nil ? Theme.mutedStrongerForeground : Theme.foreground
            result.append(Self.answerLine("\n" + answer, color: color, indent: 12, after: 10))
        }
        return result
    }

    private static func answerLine(_ text: String, color: PlatformColor, indent: CGFloat, after: CGFloat) -> NSAttributedString {
        let style = NSMutableParagraphStyle()
        style.lineSpacing = 3
        style.paragraphSpacing = after
        style.firstLineHeadIndent = indent
        style.headIndent = indent
        return NSAttributedString(string: text, attributes: [.font: PlatformFont.ui(.sm), .foregroundColor: color, .paragraphStyle: style])
    }
}

/// Tool calls that followed one another, as one row that opens into them.
struct GroupContent {
    let title: String
    let target: String
    let icon: String
    let running: Bool
    let failed: Bool
    let open: Bool
    /// When the latest of them that still runs started.
    let startedAt: Double?

    init(json: JSON) {
        startedAt = json.optionalDouble("started_at")
        title = json.string("title")
        target = json.string("target")
        icon = json.string("icon")
        running = json.bool("running")
        failed = json.bool("failed")
        open = json.bool("open")
    }
}

/// Stands for what a finished turn did before its last message, or in a chat for what its running
/// turn has done so far, and opens into it.
struct FoldContent {
    let label: String
    let open: Bool
    /// When the turn started.
    let at: Double
    /// The turn still runs: the row is the chat's working line.
    let live: LiveTurn?

    init(json: JSON) {
        let (stopped, durationMs) = (json.bool("stopped"), (json["duration_ms"] as? NSNumber)?.intValue)
        // A turn cut off before its end was known may have failed, so its fold doesn't say that it is done.
        label = !stopped && durationMs == nil ? "Worked" : TurnEnd.label(stopped: stopped, durationMs: durationMs)
        open = json.bool("open")
        at = json.double("at")
        live = json.object("live").map(LiveTurn.init(json:))
    }
}

/// What the working line of a chat's running turn says, in the core's words.
struct LiveTurn {
    let words: String
    let since: Double?
    /// It waits for the user, so nothing on it moves.
    let waits: Bool
    /// The call it is at, "Running report.py", or empty.
    let now: String

    init(json: JSON) {
        words = json.string("words")
        since = json.optionalDouble("since")
        waits = json.bool("waits")
        now = json.string("now")
    }

    /// "Working for 12s · Running report.py".
    var label: String {
        guard !waits else { return words }
        let time = since.map { "\(words) for \(Time.elapsed(since: $0))" } ?? "\(words)…"
        return now.isEmpty ? time : "\(time) · \(now)"
    }
}

/// What a finished turn changed in the thread's folder: its files under their folders. The row's
/// item is the one that ends the turn.
struct ChangesContent {
    struct Entry {
        /// What opens and closes a folder.
        let id: String
        let path: String
        let depth: Int
        let folder: Bool
        let open: Bool
        let name: NSAttributedString
        let counts: NSAttributedString
    }

    let files: Int
    let at: Double
    let title: NSAttributedString
    let entries: [Entry]

    private static let nameStyle: NSParagraphStyle = {
        let style = NSMutableParagraphStyle()
        style.lineBreakMode = .byTruncatingMiddle
        return style
    }()

    init(json: JSON) {
        files = json.int("files")
        at = json.double("at")
        let title = NSMutableAttributedString(
            string: files == 1 ? "1 changed file" : "\(files) changed files",
            attributes: [.font: PlatformFont.ui(.sm, weight: .medium), .foregroundColor: Theme.foreground])
        if json.int("added") + json.int("removed") > 0 {
            title.append(NSAttributedString(string: "   "))
            title.append(LineCountText.text(added: json.int("added"), removed: json.int("removed")))
        }
        self.title = title
        entries = json.objects("entries").map { entry in
            let folder = entry.bool("folder")
            let counted = entry.int("added") + entry.int("removed") > 0
            // A file without lines to count, as an image, says how it changed instead.
            let counts =
                counted
                ? LineCountText.text(added: entry.int("added"), removed: entry.int("removed"))
                : folder ? NSAttributedString() : LineCountText.change(entry.string("change"))
            let name = NSAttributedString(
                string: entry.string("name"),
                attributes: [
                    .font: Theme.smallMono, .foregroundColor: folder ? Theme.mutedForeground : Theme.foreground, .paragraphStyle: Self.nameStyle,
                ])
            return Entry(
                id: entry.string("id"), path: entry.string("path"), depth: entry.int("depth"), folder: folder, open: entry.bool("open"),
                name: name, counts: counts)
        }
    }
}

/// A message that waits to be given to the agent. The row's item is the message.
struct QueuedContent {
    let text: NSAttributedString
    let attachments: [AttachedFile]
    /// How it waits: queued or held, or until the turn ends as it switches the model.
    let status: String
    /// The model it switches the thread to.
    let switchesTo: HandoffEnd?
    /// What the button that gives it to the agent now says, unless it has to wait for the turn.
    let sends: String?

    /// One on its way to the server, which waits there behind the turn that runs.
    init(text: NSAttributedString, attachments: [AttachedFile], switchesTo: HandoffEnd?) {
        self.text = text
        self.attachments = attachments
        self.switchesTo = switchesTo
        status = switchesTo == nil ? "Queued" : "Switches when this turn ends"
        sends = switchesTo == nil ? "Steer" : nil
    }

    init(json: JSON) {
        text = Typesetter.message(json, color: Theme.mutedForeground)
        attachments = json.objects("attachments").map(AttachedFile.init(json:))
        status = json.string("status")
        switchesTo = json.object("switches_to").map(HandoffEnd.init(json:))
        sends = json.optionalString("sends")
    }
}

struct TurnEnd {
    let durationMs: Int?
    let costUSD: Double?
    let isError: Bool
    let stopped: Bool
    /// The turn's fold says how long it took, so the end of the turn doesn't.
    let folded: Bool
    let at: Double

    init(json: JSON) {
        durationMs = (json["duration_ms"] as? NSNumber)?.intValue
        costUSD = json.optionalDouble("cost_usd")
        isError = json.bool("is_error")
        stopped = json.bool("stopped")
        folded = json.bool("folded")
        at = json.double("at")
    }

    /// When the turn ended and, unless its fold says so, how long it took.
    var stamp: String {
        guard !folded, stopped || durationMs != nil else { return Time.stamp(at) }
        return "\(Time.stamp(at)) · \(label)"
    }

    var label: String { Self.label(stopped: stopped, durationMs: durationMs) }

    static func label(stopped: Bool, durationMs: Int?) -> String {
        let duration = durationMs.map { Time.duration(milliseconds: $0) }
        switch (stopped, duration) {
        case (true, let duration?): return "You stopped after \(duration)"
        case (true, nil): return "You stopped this response"
        case (false, let duration?): return "Worked for \(duration)"
        case (false, nil): return "Done"
        }
    }
}

/// An agent as its row shows it: its avatar, its title and word, what it does or said and what it
/// runs on, and how long it worked.
struct AgentContent {
    /// Where the row is in the card of an open group.
    enum Card: String {
        case first, middle, last
    }

    let title: String
    let role: String?
    let state: AgentState
    let label: String
    /// The label is shown beside the title, as what the user is to look at.
    let flagged: Bool
    let detail: String
    let agent: Agent?
    /// "Opus 5.5 · work".
    let runsOn: String
    /// It runs through the account's gateway, which the gateway's symbol after the model says.
    let gateway: Bool
    /// It is pinned to the gateway's account it names, which a pin after the gateway's symbol says.
    let pinned: Bool
    let startedAt: Double
    let durationMs: Int?
    /// When the thread's agent was told, for what it was told.
    let at: Double?
    /// The thread it works in, which the row opens. Without one the row shows what it did.
    let thread: String?
    /// It has a thread or something it did to open.
    let opens: Bool
    /// The other server `thread` is on, by id, and its name.
    let serverID: String?
    let server: String?
    /// The bot that answered what it was asked, whose face it shows and whose chat it opens.
    let bot: GroupFace?
    let card: Card?

    init(json: JSON) {
        title = json.string("title")
        role = json.optionalString("role")
        state = AgentState(rawValue: json.string("state")) ?? .done
        label = json.string("label")
        flagged = json.bool("flagged")
        detail = json.string("detail")
        agent = json.optionalString("agent").flatMap(Agent.init(rawValue:))
        runsOn = json.string("runs_on")
        gateway = json.bool("gateway")
        pinned = json.bool("pinned")
        startedAt = json.double("started_at")
        durationMs = (json["duration_ms"] as? NSNumber)?.intValue
        at = json.optionalDouble("at")
        thread = json.optionalString("thread")
        opens = json.bool("opens")
        serverID = json.optionalString("server_id")
        server = json.optionalString("server")
        bot = json.object("bot").map(GroupFace.init(json:))
        card = json.optionalString("card").flatMap(Card.init(rawValue:))
    }

    /// What the second line says after what it runs on: what it does or said.
    var said: String {
        detail.isEmpty && runsOn.isEmpty ? label : detail
    }

    /// The second line: what it runs on, with the gateway's symbol after the model where it runs
    /// through the gateway, then what it does or said.
    func line(font: PlatformFont, color: PlatformColor) -> NSAttributedString {
        let words = { (text: String) in NSAttributedString(string: text, attributes: [.font: font, .foregroundColor: color]) }
        let parts = (runsOn.isEmpty ? [] : runsOn.components(separatedBy: " · ")) + (server.map { ["On \($0)"] } ?? [])
        let named = gateway ? Array(parts.prefix(1)) : parts
        let rest = (gateway ? Array(parts.dropFirst()) : []) + (said.isEmpty ? [] : [said])
        let line = NSMutableAttributedString(attributedString: words(named.joined(separator: " · ")))
        if gateway {
            GatewayMark.append(to: line, font: font, color: color, pinned: pinned)
        }
        if !rest.isEmpty {
            line.append(words((named.isEmpty && !gateway ? "" : " · ") + rest.joined(separator: " · ")))
        }
        return line
    }
}

/// Agents started one after the other: their avatars, how many, and how they are doing.
struct AgentsContent {
    let title: String
    let summary: [(text: String, state: AgentState)]
    let avatars: [(agent: Agent?, state: AgentState)]
    let more: Int
    let startedAt: Double?
    let durationMs: Int?
    let open: Bool

    init(json: JSON) {
        title = json.string("title")
        summary = json.objects("summary").map { ($0.string("text"), AgentState(rawValue: $0.string("state")) ?? .done) }
        avatars = json.objects("avatars").map {
            ($0.optionalString("agent").flatMap(Agent.init(rawValue:)), AgentState(rawValue: $0.string("state")) ?? .done)
        }
        more = json.int("more")
        startedAt = json.optionalDouble("started_at")
        durationMs = (json["duration_ms"] as? NSNumber)?.intValue
        open = json.bool("open")
    }
}

/// Which thread this one was forked from, or which fork of it was merged back.
struct ForkLine {
    let label: String
    /// Opens the other thread.
    let url: String
    let merged: Bool
}

/// The thread went on with another agent or account: the model before and the one after.
struct HandoffContent {
    let from: HandoffEnd
    let to: HandoffEnd

    init(json: JSON) {
        from = HandoffEnd(json: json.object("from"))
        to = HandoffEnd(json: json.object("to"))
    }
}

extension NSAttributedString.Key {
    /// The paragraph is in a quote; the value is its `QuoteBars`.
    static let motileQuote = NSAttributedString.Key("motile.quote")
    /// The paragraph is a horizontal rule.
    static let motileRule = NSAttributedString.Key("motile.rule")
    /// A blank line that takes no room, after a paragraph's break in what the user typed.
    static let motileBlank = NSAttributedString.Key("motile.blank")
    /// A line of a chat bubble's text, held to `ChatText`'s height and baseline.
    static let motileChatLine = NSAttributedString.Key("motile.chatLine")
    /// The paragraph is a code block inside a list or a quote; the value is its `CodeBox`.
    static let motileCode = NSAttributedString.Key("motile.code")
    /// The marker and the tab a list's item starts with.
    static let motileListMarker = NSAttributedString.Key("motile.listMarker")
    /// The marker and the tab a list's item that reads from right to left starts with, which are drawn
    /// at the left rather than laid out before its text; the value is how far from the text's left.
    static let motileMarker = NSAttributedString.Key("motile.marker")
    /// The text is of a list's item, a quote or its code with lines that read from right to left, which `Typesetter.turn` set;
    /// the value is the paragraph style it had, as other apps expect it.
    static let motileTurned = NSAttributedString.Key("motile.turned")
    /// The text is a shell command, whose lines break between its words.
    static let motileShellWords = NSAttributedString.Key("motile.shellWords")
    /// Finding in the thread matched the text; the value says whether it is the current match.
    static let motileFound = NSAttributedString.Key("motile.found")
    /// Highlighted words; the value is the highlight's id.
    static let motileHighlight = NSAttributedString.Key("motile.highlight")
}

/// Turns the core's rows into attributed strings. Safe to call from any thread.
/// The text of the bubbles, the user's and the bots' alike. Its lines and paragraphs are as far
/// apart as a reply's, and its bubble has as much room above the first line's tallest letters as
/// below the last line's baseline: a little less in a bubble of one line, which is then a pill as
/// tall as the faces beside the bubbles.
enum ChatText {
    static let font = Theme.proseFont
    /// A line's baseline and how far it reaches below it, on the screen's pixels, which `RowLayout`
    /// holds every chat line to.
    static let ascent = onPixels(font.ascender)
    static let descent = onPixels(-font.descender)
    static let lineHeight = ascent + descent
    /// A reply's, so that a bubble reads as a thread's reply does.
    static let lineSpacing = Typesetter.proseLineSpacing
    /// How tall TextKit makes a line of the font by itself.
    #if os(macOS)
    static let textKitLineHeight = NSLayoutManager().defaultLineHeight(for: font)
    #else
    static let textKitLineHeight = font.lineHeight
    #endif
    static func inkPadding(oneLine: Bool) -> CGFloat { scaled(oneLine ? 13 : 14) }
    /// From the bubble's top to the text's, and from the text's bottom to the bubble's. The top
    /// rounds down, so that a line that can't sit right in the middle sits a little high, which
    /// the eye takes for the middle, and not low.
    static func top(oneLine: Bool) -> CGFloat { onPixels(inkPadding(oneLine: oneLine) - (ascent - tallest), .down) }
    static func bottom(oneLine: Bool) -> CGFloat { inkPadding(oneLine: oneLine) - descent }
    private static let tallest = inkHeight(font)
    /// From the baseline down to the next line's top.
    static let belowBaseline = descent + lineSpacing

    #if os(iOS)
    /// The screen's pixels to a point, which the app sets before it lays out any text.
    static var pixelsPerPoint: CGFloat = 3
    #endif

    /// Rounded to the screen's pixels: a point on the Mac, a half or a third of one on iOS. A
    /// padding rounds `.up`, so that the letters' first row of pixels is the padding's last.
    static func onPixels(_ value: CGFloat, _ rule: FloatingPointRoundingRule = .toNearestOrAwayFromZero) -> CGFloat {
        #if os(macOS)
        value.rounded(rule)
        #else
        (value * pixelsPerPoint).rounded(rule) / pixelsPerPoint
        #endif
    }

    /// How far the tallest letters (l, h, d) reach above the baseline, past the capitals.
    static func inkHeight(_ font: PlatformFont) -> CGFloat {
        var letter: UniChar = 0x6C
        var glyph: CGGlyph = 0
        CTFontGetGlyphsForCharacters(font as CTFont, &letter, &glyph, 1)
        return CTFontGetBoundingRectsForGlyphs(font as CTFont, .horizontal, &glyph, nil, 1).maxY
    }

    /// Whether `text` laid out `width` wide is one line. A table's line never is.
    static func isOneLine(_ text: NSAttributedString, width: CGFloat) -> Bool {
        !hasTable(text) && TextMeasure.lineTops(of: text, count: 2, width: width).count == 1
    }

    static func isOneLine(_ text: TextSystem, width: CGFloat) -> Bool {
        !hasTable(text.storage) && text.lineTops(2, forWidth: width).count == 1
    }

    private static func hasTable(_ text: NSAttributedString) -> Bool {
        var table = false
        text.enumerateAttribute(.motileTable, in: NSRange(location: 0, length: text.length)) { value, _, stop in
            table = value != nil
            stop.pointee = ObjCBool(table)
        }
        return table
    }
}

/// How prose is set: its fonts and colours, and the room between its lines and paragraphs.
struct ProseLook {
    let font: PlatformFont
    let bold: PlatformFont
    let italic: PlatformFont
    let boldItalic: PlatformFont
    let color: PlatformColor
    /// Bold text's, inline code's and headings'.
    let strong: PlatformColor
    let lineSpacing: CGFloat
    let blockGap: CGFloat
    /// Whether headings are larger than the text.
    let headings: Bool
    let codeFill: PlatformColor
    let inBubble: Bool
    /// The font its lists' markers show in.
    private let markerFont: PlatformFont
    private let widestDigit: Character
    private let markerWidths = NSCache<NSString, NSNumber>()

    private init(
        size: TextSize, color: PlatformColor, strong: PlatformColor = Theme.foreground, lineSpacing: CGFloat = Typesetter.proseLineSpacing,
        blockGap: CGFloat = Typesetter.blockGap, headings: Bool = true, codeFill: PlatformColor = Theme.backgroundSecondary, inBubble: Bool = false,
        markerSize: TextSize? = nil
    ) {
        font = .ui(size)
        bold = .ui(size, weight: .semibold)
        italic = font.italicised
        boldItalic = bold.italicised
        self.color = color
        self.strong = strong
        self.lineSpacing = lineSpacing
        self.blockGap = blockGap
        self.headings = headings
        self.codeFill = codeFill
        self.inBubble = inBubble
        let markerFont = PlatformFont.ui(markerSize ?? size)
        self.markerFont = markerFont
        widestDigit = "0123456789".max { String($0).width(in: markerFont) < String($1).width(in: markerFont) } ?? "0"
    }

    /// Every digit counts as the widest, so that the texts of "10." and "11." start under each other.
    func width(ofMarker marker: String) -> CGFloat {
        let widest = String(marker.map { $0.isNumber ? widestDigit : $0 })
        if let known = markerWidths.object(forKey: widest as NSString) { return CGFloat(known.doubleValue) }
        let width = widest.width(in: markerFont)
        markerWidths.setObject(NSNumber(value: Double(width)), forKey: widest as NSString)
        return width
    }

    static let reply = ProseLook(size: .md, color: Theme.proseForeground)
    static let bubble = ProseLook(size: .md, color: Theme.foreground, inBubble: true)
    /// A reply's, whose fonts `PullRequestText` makes smaller once it is set.
    static let panel = ProseLook(size: .md, color: Theme.proseForeground, markerSize: .sm)
    /// Small and muted, in the box under its row.
    static let thought = ProseLook(
        size: .sm, color: Theme.mutedForeground, strong: Theme.mutedForeground, lineSpacing: 5, blockGap: 8, headings: false,
        codeFill: Theme.backgroundSecondaryAccent
    )
}

extension String {
    fileprivate func width(in font: PlatformFont) -> CGFloat {
        (self as NSString).size(withAttributes: [.font: font]).width
    }
}

enum Typesetter {
    static let inlineCodeBackground = Theme.inlineCode

    /// Moves the text around inline code as far from it as its box reaches past it. A chip keeps the
    /// room it has of its own.
    static func makeRoom(aroundCode codes: [NSRange], in text: NSMutableAttributedString) {
        guard !codes.isEmpty else { return }
        let string = text.string as NSString
        func add(_ room: CGFloat, after index: Int) {
            guard text.attribute(.motileSkill, at: index, effectiveRange: nil) == nil else { return }
            text.addAttribute(.kern, value: room, range: string.rangeOfComposedCharacterSequence(at: index))
        }
        func addRooms(around code: NSRange) {
            let newline: unichar = 0x0A
            if code.location > 0, string.character(at: code.location - 1) != newline { add(RowTextView.overhang, after: code.location - 1) }
            if NSMaxRange(code) < string.length, string.character(at: NSMaxRange(code)) != newline { add(RowTextView.overhang, after: NSMaxRange(code) - 1) }
        }
        guard string.rangeOfCharacter(from: TextSystem.rightToLeft).length > 0 else { return codes.forEach(addRooms) }
        for (line, codes) in Dictionary(grouping: codes, by: { string.lineRange(for: $0) }) {
            guard string.rangeOfCharacter(from: TextSystem.rightToLeft, range: line).length > 0 else {
                codes.forEach(addRooms)
                continue
            }
            for (index, room) in rooms(around: codes, in: line, of: text, string) { add(room, after: index) }
        }
    }

    /// The room each letter keeps at its right, where a kern goes, for the code in a line with letters
    /// that read from right to left, which stand in another order than they are written in.
    private static func rooms(around codes: [NSRange], in line: NSRange, of text: NSAttributedString, _ string: NSString) -> [Int: CGFloat] {
        let space: unichar = 0x20
        // Without the line's break, beside which code needs no room.
        var end = 0
        string.getLineStart(nil, end: nil, contentsEnd: &end, for: line)
        let words = NSRange(location: line.location, length: end - line.location)
        let pieces = pieces(of: words, around: codes, of: text, string)
        var rooms: [Int: CGFloat] = [:]
        for (left, right) in zip(pieces, pieces.dropFirst()) where left.code != right.code {
            // Room beside a space is as good on either side of it, and the space before code stays
            // beside it where the code breaks.
            let spaced = right.code == nil && right.turned && string.character(at: right.first) == space
            let index = spaced ? right.first : left.last
            rooms[index, default: 0] += RowTextView.overhang
        }
        return rooms
    }

    /// Has the letters of every script of either direction itself, so that finding out which way a line
    /// reads, which takes no font in particular, doesn't look for them in others.
    private static let readingFont = PlatformFont(name: "ArialMT", size: 14) ?? Theme.proseFont

    /// The line cut where code or the way it reads changes, its pieces as they stand from left to
    /// right: the letters at either end of each, and which code it is.
    private static func pieces(
        of line: NSRange, around codes: [NSRange], of text: NSAttributedString, _ string: NSString
    ) -> [(first: Int, last: Int, code: Int?, turned: Bool)] {
        var marker = NSRange()
        let marked = text.attribute(.motileMarker, at: line.location, longestEffectiveRange: &marker, in: line) != nil
        let start = marked ? NSMaxRange(marker) : line.location
        let rest = NSRange(location: start, length: NSMaxRange(line) - start)
        let words = NSMutableAttributedString(string: string.substring(with: rest), attributes: [.font: readingFont])
        // A link reads apart from the words around it.
        for key in [NSAttributedString.Key.writingDirection, .link] {
            text.enumerateAttribute(key, in: rest) { value, range, _ in
                guard let value else { return }
                words.addAttribute(key, value: value, range: NSRange(location: range.location - start, length: range.length))
            }
        }
        let runs = CTLineGetGlyphRuns(CTLineCreateWithAttributedString(words)) as? [CTRun] ?? []
        return runs.flatMap { run in
            let range = CTRunGetStringRange(run)
            let turned = CTRunGetStatus(run).contains(.rightToLeft)
            let end = start + range.location + range.length
            var pieces: [(first: Int, last: Int, code: Int?, turned: Bool)] = []
            var from = start + range.location
            while from < end {
                let code = codes.firstIndex { NSLocationInRange(from, $0) }
                let to = min(end, code.map { NSMaxRange(codes[$0]) } ?? codes.map(\.location).filter { $0 > from }.min() ?? end)
                pieces.append(turned ? (to - 1, from, code, turned) : (from, to - 1, code, turned))
                from = to
            }
            return turned ? pieces.reversed() : pieces
        }
    }

    private static let inlineCodeBold = PlatformFont.uiMono(.xs, weight: .semibold)

    /// What a paragraph, a list, a quote and a table keep from what follows them.
    fileprivate static let blockGap: CGFloat = 12
    private static let headingGap: CGFloat = 14

    static let proseLineSpacing: CGFloat = 7
    private static let listIndent: CGFloat = 22
    private static let quoteIndent: CGFloat = 14
    /// From a paragraph's last line to the next one's first.
    static let paragraphGap = proseLineSpacing + blockGap

    private static func bodyStyle(lineSpacing: CGFloat, paragraphSpacing: CGFloat) -> NSParagraphStyle {
        let style = NSMutableParagraphStyle()
        style.lineSpacing = lineSpacing
        style.paragraphSpacing = paragraphSpacing
        return style
    }

    /// A reply is cut into rows, and its rows are as far apart as its paragraphs: a paragraph
    /// after another, and a tool row after a paragraph or before one.
    static func spaceAbove(_ json: JSON) -> CGFloat {
        let after = json.string("after")
        guard !after.isEmpty else { return 0 }
        guard json.string("kind") == "prose" else {
            return after == "prose" || after == "media" ? ToolRowView.afterProse : 0
        }
        let heading = json.objects("paras").first?.string("kind") == "heading" ? headingGap : 0
        switch after {
        case "prose", "media", "work": return proseLineSpacing + blockGap - ProseRowView.gap + heading
        case "table": return blockGap - ProseRowView.gap + heading
        default: return heading
        }
    }

    /// The list, quote or table a paragraph is part of.
    private static func block(_ para: JSON) -> String {
        switch para.string("kind") {
        case "list_item": quotes(around: para).isEmpty ? "list" : "quote"
        case "quote": "quote"
        case "cell": "table \(para.int("table"))"
        default: ""
        }
    }

    /// For each quote the paragraph is in, how many lists that quote is in.
    private static func quotes(around para: JSON) -> [Int] {
        guard para.string("kind") == "list_item" else {
            return para.string("kind") == "quote" ? Array(repeating: 0, count: para.int("depth")) : []
        }
        return (para["quotes"] as? [NSNumber] ?? []).map(\.intValue)
    }

    /// How many of the quotes the paragraph is in are around its marker too, rather than what its item starts with.
    private static func quotesAroundMarker(of para: JSON) -> Int {
        let quotes = quotes(around: para)
        guard para.bool("marker") else { return quotes.count }
        return quotes.count { $0 < max(1, para.int("depth")) }
    }

    /// The bars beside the paragraph at `index`, whose text starts `overrun` further in for a wide marker.
    private static func quoteBars(beside index: Int, of paras: [JSON], overrun: CGFloat = 0) -> QuoteBars {
        let quotes = quotes(around: paras[index])
        let around = quotesAroundMarker(of: paras[index])
        let lefts = quotes.enumerated().map { level, lists in
            CGFloat(level) * quoteIndent + CGFloat(lists) * listIndent + 1 + (level < around ? 0 : overrun)
        }
        let above = index > 0 ? Self.quotes(around: paras[index - 1]) : []
        let joined = zip(above, quotes.prefix(around)).prefix { $0 == $1 }.count
        return QuoteBars(lefts: lefts, joined: joined, index: index)
    }

    private static let monoStyle: NSParagraphStyle = {
        let style = NSMutableParagraphStyle()
        style.minimumLineHeight = Theme.codeLineHeight
        style.maximumLineHeight = Theme.codeLineHeight
        style.lineBreakMode = .byCharWrapping
        return style
    }()

    private static let codeStyle: NSParagraphStyle = {
        let style = NSMutableParagraphStyle()
        style.minimumLineHeight = Theme.codeLineHeight
        style.maximumLineHeight = Theme.codeLineHeight
        style.lineBreakMode = .byClipping
        // Wide enough that code indented with tabs keeps its columns.
        style.defaultTabInterval = 4 * 7.5
        style.tabStops = []
        return style
    }()

    static func plain(_ text: String, color: PlatformColor, size: TextSize = .md) -> NSAttributedString {
        let style = NSMutableParagraphStyle()
        style.lineSpacing = 5
        style.paragraphSpacing = 6
        return NSAttributedString(
            string: text,
            attributes: [.font: PlatformFont.ui(size), .foregroundColor: color, .paragraphStyle: style]
        )
    }

    /// The text of a bubble the user sent.
    static func chat(_ text: String, color: PlatformColor) -> NSAttributedString {
        let result = NSMutableAttributedString(
            string: text,
            attributes: [
                .font: ChatText.font, .foregroundColor: color, .motileChatLine: true,
                .paragraphStyle: bodyStyle(lineSpacing: proseLineSpacing, paragraphSpacing: blockGap),
            ]
        )
        breakAsMarkdown(result)
        return result
    }

    /// A line break the user typed only breaks the line, and blank lines break the paragraph once,
    /// as in a reply. The characters stay, so that the core's ranges still match.
    private static func breakAsMarkdown(_ text: NSMutableAttributedString) {
        let string = text.string as NSString
        var index = 0
        while index < string.length {
            guard string.character(at: index) == 10 else {
                index += 1
                continue
            }
            var end = index + 1
            while end < string.length, string.character(at: end) == 10 { end += 1 }
            if end - index == 1 {
                text.replaceCharacters(in: NSRange(location: index, length: 1), with: "\u{2028}")
            } else {
                text.addAttribute(.motileBlank, value: true, range: NSRange(location: index + 1, length: end - index - 1))
            }
            index = end
        }
    }

    static func message(_ json: JSON, color: PlatformColor = Theme.foreground) -> NSAttributedString {
        let result = NSMutableAttributedString(attributedString: chat(json.string("text"), color: color))
        link(result, json)
        highlight(result, json)
        SkillChip.set(json.objects("skills").map(SkillSpan.init(json:)), in: result)
        return result
    }

    private static func highlight(_ text: NSMutableAttributedString, _ json: JSON) {
        for mark in json.objects("highlights") {
            let range = NSRange(location: mark.int("start"), length: mark.int("len"))
            guard range.location >= 0, range.length > 0, NSMaxRange(range) <= text.length else { continue }
            text.addAttribute(.motileHighlight, value: mark.string("id"), range: range)
        }
    }

    /// The font of a message's text, which its skills' chips are as tall as.
    static let messageFont = Theme.proseFont

    private static func link(_ text: NSMutableAttributedString, _ json: JSON) {
        for link in json.objects("links") {
            let range = NSRange(location: link.int("start"), length: link.int("len"))
            guard range.location >= 0, range.length > 0, NSMaxRange(range) <= text.length, let url = URL(string: link.string("url")) else { continue }
            text.addAttributes([.link: url, .foregroundColor: Theme.primary, .underlineColor: Theme.primary], range: range)
        }
    }

    static func mono(_ text: String, color: PlatformColor, spans: [NSNumber] = []) -> NSAttributedString {
        let result = NSMutableAttributedString(
            string: text, attributes: [.font: Theme.smallMono, .foregroundColor: color, .paragraphStyle: monoStyle])
        colour(result, spans: spans, in: NSRange(location: 0, length: result.length))
        return result
    }

    /// What a command printed, in the terminal's colours: `styles` is the start, the length, the text's
    /// and the background's colour and the style of each run, a colour one more than the terminal's.
    static func printed(_ text: String, color: PlatformColor, styles: [NSNumber]) -> NSAttributedString {
        let result = NSMutableAttributedString(attributedString: mono(text, color: color))
        for index in stride(from: 0, to: styles.count - 4, by: 5) {
            let range = NSRange(location: styles[index].intValue, length: styles[index + 1].intValue)
            guard NSMaxRange(range) <= result.length else { continue }
            let style = UInt8(clamping: styles[index + 4].intValue)
            let has = { (flag: UInt8) in style & flag != 0 }
            var foreground = styles[index + 2].intValue > 0 ? TerminalPalette.named(styles[index + 2].intValue - 1) : color
            var background = styles[index + 3].intValue > 0 ? TerminalPalette.named(styles[index + 3].intValue - 1) : nil
            if has(TerminalLine.Run.inverse) { (foreground, background) = (background ?? Theme.backgroundSecondary, foreground) }
            if has(TerminalLine.Run.dim) { foreground = foreground.withAlphaComponent(0.6) }
            var attributes: [NSAttributedString.Key: Any] = [.foregroundColor: foreground]
            if let background { attributes[.backgroundColor] = background }
            if has(TerminalLine.Run.bold) { attributes[.font] = boldMono }
            if has(TerminalLine.Run.italic) { attributes[.obliqueness] = 0.2 }
            if has(TerminalLine.Run.underline) { attributes[.underlineStyle] = NSUnderlineStyle.single.rawValue }
            if has(TerminalLine.Run.strikethrough) { attributes[.strikethroughStyle] = NSUnderlineStyle.single.rawValue }
            result.addAttributes(attributes, range: range)
        }
        return result
    }

    private static let boldMono = PlatformFont.uiMono(.xs, weight: .semibold)

    /// Removed lines in red and added lines in green.
    static func diff(_ text: String) -> NSAttributedString {
        let result = NSMutableAttributedString()
        for (index, line) in text.split(separator: "\n", omittingEmptySubsequences: false).enumerated() {
            let color = line.hasPrefix("+") ? Theme.syntax[10] : line.hasPrefix("-") ? Theme.syntax[11] : Theme.foreground
            result.append(mono((index == 0 ? "" : "\n") + line, color: color))
        }
        return result
    }

    static func code(_ code: String, color: PlatformColor = Theme.foreground, spans: [NSNumber] = []) -> NSAttributedString {
        let result = NSMutableAttributedString(
            string: code,
            attributes: [.font: Theme.codeFont, .foregroundColor: color, .paragraphStyle: codeStyle]
        )
        colour(result, spans: spans, in: NSRange(location: 0, length: result.length))
        return result
    }

    /// A command, or what else a tool acts on, wrapped between its words.
    static func command(_ command: String, spans: [NSNumber]) -> NSAttributedString {
        let result = NSMutableAttributedString(
            string: command,
            attributes: [.font: Theme.inlineCodeFont, .foregroundColor: Theme.foreground, .paragraphStyle: commandStyle, .motileShellWords: true]
        )
        colour(result, spans: spans, in: NSRange(location: 0, length: result.length))
        return result
    }

    private static let commandStyle: NSParagraphStyle = {
        let style = NSMutableParagraphStyle()
        style.minimumLineHeight = Theme.codeLineHeight
        style.maximumLineHeight = Theme.codeLineHeight
        return style
    }()

    /// Colours the code in `range` with its spans, which count from the start of the range.
    private static func colour(_ text: NSMutableAttributedString, spans: [NSNumber], in range: NSRange) {
        var index = 0
        while index + 2 < spans.count {
            let span = NSRange(location: range.location + spans[index].intValue, length: spans[index + 1].intValue)
            let color = spans[index + 2].intValue
            index += 3
            guard NSMaxRange(span) <= NSMaxRange(range), color > 0, color < Theme.syntax.count else { continue }
            text.addAttribute(.foregroundColor, value: Theme.syntax[color], range: span)
        }
    }

    /// Where the text of a list's item starts on each of its lines: at the list's indent, or at the
    /// next of the stops an indent apart when its marker ends past it.
    private static func textStart(after marker: CGFloat, indent: CGFloat) -> CGFloat {
        guard marker > indent else { return indent }
        return ((marker / listIndent).rounded(.down) + 1) * listIndent
    }

    /// Sets a list's item, a quote or its code with lines that read from right to left, whose head the text
    /// system has at the right: its indents change sides, and the `marker` an item starts with is drawn.
    /// Every line broken in it becomes a paragraph, as each reads its own way.
    private static func turn(_ item: NSRange, of string: NSString, marker: Int, in text: NSMutableAttributedString) {
        guard let style = text.attribute(.paragraphStyle, at: item.location, effectiveRange: nil) as? NSParagraphStyle else { return }
        var lines: [NSRange] = []
        while case let start = lines.last.map(NSMaxRange) ?? item.location, start < NSMaxRange(item) {
            let rest = NSRange(location: start, length: NSMaxRange(item) - start)
            let end = string.rangeOfCharacter(from: .newlines, range: rest)
            lines.append(end.length > 0 ? NSRange(location: start, length: NSMaxRange(end) - start) : rest)
        }
        let turned = lines.map(string.readsRightToLeft)
        guard turned.contains(true) else { return }
        text.addAttribute(.motileTurned, value: style, range: item)
        for (index, line) in lines.enumerated() {
            guard let own = style.mutableCopy() as? NSMutableParagraphStyle else { continue }
            if index > 0 { (own.firstLineHeadIndent, own.paragraphSpacingBefore) = (style.headIndent, 0) }
            if index < lines.count - 1, string.character(at: NSMaxRange(line) - 1) == 0x2028 {
                own.paragraphSpacing = 0
                text.replaceCharacters(in: NSRange(location: NSMaxRange(line) - 1, length: 1), with: "\n")
            }
            if turned[index] {
                if index == 0, marker > 0 {
                    text.addAttribute(.motileMarker, value: style.firstLineHeadIndent, range: NSRange(location: line.location, length: marker))
                }
                own.tailIndent = -style.headIndent
                own.headIndent = -style.tailIndent
                own.firstLineHeadIndent = own.headIndent
            }
            text.addAttribute(.paragraphStyle, value: own, range: line)
        }
    }

    /// The text for another app, when `turn` set any of it: with the paragraphs as they were.
    static func unturned(_ text: NSAttributedString) -> NSAttributedString? {
        let result = NSMutableAttributedString(attributedString: text)
        var turned = false
        text.enumerateAttribute(.motileTurned, in: NSRange(location: 0, length: text.length)) { value, item, _ in
            guard let style = value as? NSParagraphStyle else { return }
            turned = true
            text.enumerateAttribute(.paragraphStyle, in: item) { own, line, _ in
                guard (own as? NSParagraphStyle)?.paragraphSpacing == 0 else { return }
                result.mutableString.replaceOccurrences(of: "\n", with: "\u{2028}", options: .literal, range: line)
            }
            result.addAttribute(.paragraphStyle, value: style, range: item)
        }
        return turned ? result : nil
    }

    /// Whether code inside the prose still waits for highlighting.
    static func isUncoloured(_ json: JSON) -> Bool {
        json.objects("paras").contains { $0.string("kind") == "pre" && $0["spans"] as? [NSNumber] == nil }
    }

    static func prose(_ json: JSON, look: ProseLook = .reply) -> NSAttributedString {
        let (lineSpacing, blockGap) = (look.lineSpacing, look.blockGap)
        let result = NSMutableAttributedString(
            string: json.string("text"),
            attributes: [.font: look.font, .foregroundColor: look.color, .paragraphStyle: bodyStyle(lineSpacing: lineSpacing, paragraphSpacing: blockGap)]
        )
        let length = result.length
        let string = json.string("text") as NSString
        lazy var turns = string.rangeOfCharacter(from: TextSystem.rightToLeft).length > 0
        if look.inBubble { result.addAttribute(.motileChatLine, value: true, range: NSRange(location: 0, length: length)) }
        func clamp(_ start: Int, _ len: Int) -> NSRange? {
            guard start >= 0, len > 0, start + len <= length else { return nil }
            return NSRange(location: start, length: len)
        }

        var tables = TableSetter()
        var codeBlocks = 0
        var codes: [NSRange] = []
        var items: [(range: NSRange, marker: Int)] = []
        var headingRanges: [(NSRange, PlatformFont)] = []
        let paras = json.objects("paras")
        for (index, para) in paras.enumerated() {
            // The last paragraph has no line break; its style still has to reach the end.
            guard let range = clamp(para.int("start"), para.int("len")) else { continue }
            let kind = para.string("kind")
            switch kind {
            case "heading":
                let font = look.headings ? Theme.heading(para.int("level")) : look.bold
                let style = NSMutableParagraphStyle()
                style.lineSpacing = 3
                style.paragraphSpacingBefore = range.location == 0 ? 0 : headingGap
                style.paragraphSpacing = 8
                result.addAttributes([.font: font, .foregroundColor: look.strong, .paragraphStyle: style], range: range)
                result.removeAttribute(.motileChatLine, range: range)
                headingRanges.append((range, font))
            case "list_item":
                let depth = CGFloat(max(1, para.int("depth")))
                let quotes = quotes(around: para)
                let around = CGFloat(quotesAroundMarker(of: para)) * quoteIndent
                let inner = CGFloat(quotes.count) * quoteIndent - around
                var overrun: CGFloat = 0
                let style = NSMutableParagraphStyle()
                style.lineSpacing = lineSpacing
                style.paragraphSpacing = 6
                style.headIndent = around + depth * listIndent
                var marker = 0
                if para.bool("marker") {
                    style.firstLineHeadIndent = around + (depth - 1) * listIndent + 4
                    let tab = (range.location..<NSMaxRange(range)).first { string.character(at: $0) == 0x09 }
                    marker = tab.map { $0 + 1 - range.location } ?? 0
                    // A bullet, a checkbox and a number of one digit always end before the indent.
                    if marker > 3 {
                        let width = look.width(ofMarker: string.substring(with: NSRange(location: range.location, length: marker - 1)))
                        let start = textStart(after: style.firstLineHeadIndent + width, indent: style.headIndent)
                        overrun = start - style.headIndent
                        style.headIndent = start
                    }
                }
                style.headIndent += inner
                if !para.bool("marker") { style.firstLineHeadIndent = style.headIndent }
                style.tabStops = [NSTextTab(textAlignment: .left, location: style.headIndent)]
                style.defaultTabInterval = listIndent
                result.addAttribute(.paragraphStyle, value: style, range: range)
                if marker > 0 { result.addAttribute(.motileListMarker, value: true, range: NSRange(location: range.location, length: marker)) }
                if turns { items.append((range, marker)) }
                if !quotes.isEmpty {
                    let bars = quoteBars(beside: index, of: paras, overrun: overrun)
                    result.addAttributes([.foregroundColor: Theme.mutedForeground, .motileQuote: bars], range: range)
                }
            case "quote":
                let depth = para.int("depth")
                let bars = quoteBars(beside: index, of: paras)
                let style = NSMutableParagraphStyle()
                style.lineSpacing = lineSpacing
                style.paragraphSpacing = 8
                style.headIndent = CGFloat(depth) * quoteIndent
                style.firstLineHeadIndent = style.headIndent
                result.addAttributes(
                    [.paragraphStyle: style, .foregroundColor: Theme.mutedForeground, .motileQuote: bars],
                    range: range
                )
                if turns { items.append((range, 0)) }
            case "pre":
                let indent = CGFloat(para.int("depth")) * listIndent
                let style = NSMutableParagraphStyle()
                style.minimumLineHeight = Theme.codeLineHeight
                style.maximumLineHeight = Theme.codeLineHeight
                style.lineBreakMode = .byCharWrapping
                style.defaultTabInterval = 4 * 7.5
                style.tabStops = []
                let block = CodeBoxes.make(language: para.string("language"), index: codeBlocks, indent: indent, fill: look.codeFill, style: style)
                codeBlocks += 1
                result.addAttributes(
                    [.paragraphStyle: style, .font: Theme.codeFont, .foregroundColor: Theme.foreground, .motileCode: block],
                    range: range
                )
                result.removeAttribute(.motileChatLine, range: range)
                if indent > 0, turns { items.append((range, 0)) }
                colour(result, spans: para["spans"] as? [NSNumber] ?? [], in: range)
            case "rule":
                let style = NSMutableParagraphStyle()
                style.paragraphSpacing = 10
                style.paragraphSpacingBefore = 4
                result.addAttributes([.paragraphStyle: style, .motileRule: NSNumber(value: true)], range: range)
                result.removeAttribute(.motileChatLine, range: range)
            case "cell":
                let style = NSMutableParagraphStyle()
                style.lineSpacing = 3
                style.alignment = [NSTextAlignment.left, .center, .right][min(2, max(0, para.int("align")))]
                tables.set(para, style: style)
                result.addAttributes([.paragraphStyle: style, .font: PlatformFont.ui(.sm)], range: range)
                result.removeAttribute(.motileChatLine, range: range)
                if para.bool("header") {
                    let bold = PlatformFont.ui(.sm, weight: .semibold)
                    result.addAttributes([.font: bold, .foregroundColor: look.strong], range: range)
                    headingRanges.append((range, bold))
                }
            default:
                break
            }
        }

        // A list, a quote and a table only keep their own paragraphs apart; what follows one
        // brings the rest of the gap.
        for (index, para) in paras.enumerated().dropFirst() where para.string("kind") != "pre" {
            let ended = block(paras[index - 1])
            guard !ended.isEmpty, ended != block(para),
                let range = clamp(para.int("start"), para.int("len")),
                let last = clamp(paras[index - 1].int("start"), paras[index - 1].int("len")),
                let above = result.attribute(.paragraphStyle, at: last.location, effectiveRange: nil) as? NSParagraphStyle,
                let current = result.attribute(.paragraphStyle, at: range.location, effectiveRange: nil) as? NSParagraphStyle,
                let style = current.mutableCopy() as? NSMutableParagraphStyle
            else { continue }
            style.paragraphSpacingBefore += blockGap - above.paragraphSpacing
            result.addAttribute(.paragraphStyle, value: style, range: range)
        }
        for item in items { turn(item.range, of: string, marker: item.marker, in: result) }

        for run in json["runs"] as? [[NSNumber]] ?? [] {
            guard run.count == 3, let range = clamp(run[0].intValue, run[1].intValue) else { continue }
            let style = run[2].intValue
            let (bold, italic, code) = (style & 1 != 0, style & 2 != 0, style & 4 != 0)
            let heading = headingRanges.first { NSLocationInRange(range.location, $0.0) }?.1
            if code {
                let font = bold || heading != nil ? inlineCodeBold : Theme.inlineCodeFont
                result.addAttributes([.font: font, .foregroundColor: look.strong, .backgroundColor: inlineCodeBackground], range: range)
                codes.append(range)
            } else if let heading {
                if italic { result.addAttribute(.font, value: heading.italicised, range: range) }
            } else if bold || italic {
                let font = bold && italic ? look.boldItalic : bold ? look.bold : look.italic
                result.addAttribute(.font, value: font, range: range)
                if bold { result.addAttribute(.foregroundColor, value: look.strong, range: range) }
            }
            if style & 8 != 0 {
                result.addAttribute(.strikethroughStyle, value: NSUnderlineStyle.single.rawValue, range: range)
            }
        }

        highlight(result, json)
        SkillChip.mark(json.objects("chips").map(SkillSpan.init(json:)), in: result)
        link(result, json)
        makeRoom(aroundCode: codes, in: result)
        return tables.finished(result, paras: paras)
    }

    /// The text with what finding in the thread found set off: each match on its box, the
    /// current one in its own colour. Nothing that changes the layout.
    static func found(_ text: NSAttributedString, _ marks: FoundMarks) -> NSAttributedString {
        let result = NSMutableAttributedString(attributedString: text)
        var inTables: [Int: [(range: NSRange, current: Bool)]] = [:]
        for (index, range) in marks.ranges.enumerated() {
            let current = index == marks.current
            if let place = tablePlace(holding: range, in: text) {
                inTables[place.location, default: []].append((range, current))
                continue
            }
            guard let shown = shownRange(range, in: text), NSMaxRange(shown) <= result.length else { continue }
            markFound(shown, current: current, in: result)
        }
        for (location, found) in inTables {
            var place = NSRange()
            guard let table = text.attribute(.motileTable, at: location, effectiveRange: &place) as? TableContent else { continue }
            result.addAttribute(.motileTable, value: table.marked(found), range: place)
        }
        return result
    }

    static func markFound(_ range: NSRange, current: Bool, in text: NSMutableAttributedString) {
        text.addAttribute(.motileFound, value: current, range: range)
        if current { text.addAttribute(.foregroundColor, value: Theme.findCurrentForeground, range: range) }
    }

    /// The line that keeps the place of the table a range of the text the core sent is in.
    private static func tablePlace(holding range: NSRange, in text: NSAttributedString) -> NSRange? {
        var holding: NSRange?
        text.enumerateAttribute(.motileTable, in: NSRange(location: 0, length: text.length)) { value, place, stop in
            guard let table = value as? TableContent, NSLocationInRange(range.location, table.source) else { return }
            holding = place
            stop.pointee = true
        }
        return holding
    }

    /// Where a range of the text the core sent is in the text as it shows. A table keeps one line
    /// in place of its cells, so what follows it moves up, and what is in it is on that line.
    static func shownRange(_ range: NSRange, in text: NSAttributedString) -> NSRange? {
        var shift = 0
        var inTable: NSRange?
        text.enumerateAttribute(.motileTable, in: NSRange(location: 0, length: text.length)) { value, place, stop in
            guard let table = value as? TableContent else { return }
            if NSMaxRange(range) <= table.source.location {
                stop.pointee = true
            } else if range.location >= NSMaxRange(table.source) {
                shift += table.source.length - place.length
            } else {
                inTable = place
                stop.pointee = true
            }
        }
        return inTable ?? NSRange(location: range.location - shift, length: range.length)
    }

    /// Where a place in the text as it shows is in the text the core sent, as `shownRange` turned
    /// round. A place in a table's line is the table's start.
    static func sentLocation(_ location: Int, in text: NSAttributedString) -> Int {
        var shift = 0
        var sent: Int?
        text.enumerateAttribute(.motileTable, in: NSRange(location: 0, length: text.length)) { value, place, stop in
            guard let table = value as? TableContent else { return }
            if location < place.location {
                stop.pointee = true
            } else if location < NSMaxRange(place) {
                sent = table.source.location
                stop.pointee = true
            } else {
                shift += table.source.length - place.length
            }
        }
        return sent ?? location + shift
    }

    /// The text as it is copied: what a table stands for instead of what holds its place.
    static func words(of text: NSAttributedString) -> String {
        TableSetter.words(of: text)
    }
}

