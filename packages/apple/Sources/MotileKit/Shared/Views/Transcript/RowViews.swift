import MotileShared
import Foundation
import SwiftUI
import QuartzCore

#if os(macOS)
import AppKit
#else
import UIKit
#endif

/// What a row needs from the transcript around it.
protocol RowOwner: AnyObject {
    func rowWillSelect(_ view: RowView)
    func rowToggledExpansion(id: String)
    /// Opens or closes a group or a fold, whose rows the core adds and removes.
    func toggleRow(id: String)
    func isExpanded(id: String) -> Bool
    /// Opens or closes a part of an open row, such as a long command.
    func partToggled(id: String, rowID: String)
    func copyReply(endingAt rowID: String)
    /// Hands over the file of an image or a video, or nothing when it can't be had.
    func media(id: String, done: @escaping (URL?) -> Void)
    /// Hands over a file an agent sent, or why it can't be had.
    func fetchFile(id: String, done: @escaping (Result<URL, Error>) -> Void)
    /// Stops fetching the file, whose `fetchFile` then fails.
    func cancelFetch(id: String)
    /// Opens the images and videos in the viewer, on the one at `index`.
    func view(_ media: [ViewedMedia], at index: Int)
    /// Opens an HtmlView's page over the window.
    func expand(_ page: ExpandedPage)
    /// Gives the agent a queued message now, or takes it back into the composer.
    func sendQueued(messageID: String)
    func cancelQueued(messageID: String)
    /// Opens or closes a folder among a turn's changed files, in the row `rowID`.
    func toggleFolder(id: String, rowID: String)
    /// Shows what the turn that ended with the item changed, with the file at `path` in view.
    func openDiff(turn itemID: String, path: String?)
    /// Signs the agent's account `accountID` in again.
    func signIn(accountID: String)
    /// Opens the thread's server's screen.
    func openScreen()
    /// Shows what the agent did that the item's tool call started.
    func openAgent(itemID: String)
    /// Opens the thread an agent the thread's agent started works in.
    func openThread(id: String)
    /// Opens a thread on another server, which the client may not have yet.
    func openThread(id: String, on serverID: String)
    /// Opens the chat of the bot that answered what an agent asked it.
    func openBot(id: String)
    /// Opens the thread a chip in a message links to.
    func openThreadLink(_ link: ThreadLink)
    /// Brings the reply a quote's or an answer's chip in a message points at into sight.
    func openQuoteLink(_ quote: QuoteLink)
    /// Whether the messages and the replies can be quoted and answered in the draft: not in an agent's.
    var quotesReplies: Bool { get }
    /// Whether a turn's reply offers to fork the thread after it.
    var forksReplies: Bool { get }
    func fork(after itemID: String)
    /// A bot's or a group's chat, whose messages sit as close as a messenger's.
    var chat: Bool { get }
    /// Quotes the words of the message or the reply the row shows in the draft.
    func quote(_ words: String, rowID: String)
    /// Answers the message the row shows, or the reply of the turn it ends, in the draft.
    func reply(to rowID: String)
    /// Whether a side chat can start that quotes words of the messages, and starts it.
    var quotesInSideChats: Bool { get }
    func sideChat(quoting words: String, rowID: String)
    /// Whether words of the messages can be highlighted, and changes a row's highlights.
    var highlights: Bool { get }
    func highlight(_ change: HighlightChange, rowID: String)
    /// The pointer let go of a selection in the row's text, or the row's selection went.
    func rowSelected(_ view: RowView)
    func rowDeselected(_ view: RowView)
    /// Opens the file a chip in a reply points at, in the home folder of the group chat's member
    /// that wrote it.
    func openFileLink(_ link: FileLink, botID: String?)
    /// What a thread's chip says of it on hover.
    func summary(of link: ThreadLink) -> String?
    /// What the avatar beside a message the user didn't write opens.
    func senderCard(avatar: MessageAvatar, sender: MessageSender) -> AnyView?
    /// Opens what a model's or a server's chip opens: the card to hang under it, or nothing to
    /// hang where its sheet opens instead.
    func openMention(_ mention: ChipMention) -> AnyView?
    /// Whether a file that couldn't be fetched can be asked for again: not from a removed server.
    var fetchesAgain: Bool { get }
    /// The user did something to a node of the program in the row.
    func programEvent(rowID: String, node: String, event: JSON)
    /// Opens a page of the chat's bot, or of the group chat's member that saved it.
    func openPage(slug: String, botID: String?)
    /// The row's height changed without the core: it is measured again.
    func rowResized(id: String)
    /// A gap row shows: the turns it stands for are fetched.
    func loadGap(id: String)
}

/// The base of every row. A row is as wide as the transcript's column; `layout(width:)` places
/// its parts for that width and says how tall it is.
/// Words selected in a row's text, with where the selection's first and last lines are in the row,
/// each only as far as the selection goes on it.
struct TextSelection {
    let words: String
    /// What highlighting it does.
    let highlight: HighlightChange?
    let first: CGRect
    let last: CGRect
    /// Where the pointer let go of it.
    let focus: CGPoint?
}

extension PlatformView {
    /// The transcript's column the view lies in, which its row is as wide as, across `view` or, with
    /// none, the window.
    func transcriptColumn(in view: PlatformView?) -> ClosedRange<CGFloat>? {
        let row = sequence(first: self, next: \.superview).first { $0 is RowView }
        guard let row else { return nil }
        let column = row.convert(row.bounds, to: view)
        return column.minX ... column.maxX
    }
}

class RowView: FlippedView {
    weak var owner: RowOwner?
    /// A row centred across the transcript, or drawn across it, as a line is: in a group chat it
    /// reaches over the faces' room as well, so that it stays in the middle of the column.
    var spansFaces: Bool { false }
    /// The kind of row it was made for, which only rows of that kind take again once it is recycled.
    fileprivate(set) var reuseKey = ""
    private(set) var rowID = ""
    private(set) var itemID = ""
    private(set) var nested = false
    /// Set when the row grew while its reply streams: the next layout fades the new part in.
    var fadesGrowth = false

    /// In a chat, the part of a message's bubble the row is, drawn around what it shows.
    private(set) var chatBubble: ChatBubble?
    private var chrome: BubbleChrome?
    /// Where the message's bubble is in the row, or the part of it the row is.
    var bubbleFrame: CGRect? { chatBubble == nil ? nil : chatBubbleFrame }
    private var chatBubbleFrame = CGRect.zero
    /// In a chat it is right under the time or a line, which keeps the room above it.
    private(set) var underLine = false
    private(set) var inFold = false
    /// In a chat it ends a turn's work and keeps the speaker's gap under its words itself.
    private(set) var gapBelow = false
    /// In a chat it is a line across, which stands further apart.
    private(set) var apart = false
    /// In a group chat, the name of the member whose line it is on.
    private(set) var atName: String?

    func configure(_ row: RowModel) {
        rowID = row.id
        itemID = row.itemID
        nested = row.nested
        chatBubble = row.bubble
        underLine = row.underLine
        inFold = row.inFold
        gapBelow = row.gapBelow
        apart = row.apart
        atName = row.atName
        chrome?.isHidden = chatBubble == nil
        guard let bubble = chatBubble else { return }
        let chrome = chrome ?? {
            let chrome = BubbleChrome()
            #if os(macOS)
            addSubview(chrome, positioned: .below, relativeTo: nil)
            #else
            insertSubview(chrome, at: 0)
            #endif
            self.chrome = chrome
            return chrome
        }()
        chrome.show(bubble)
    }

    /// Lays out what the row shows in a column `width` wide and says how tall the row is. In a
    /// chat's bubble what it shows lies inside the bubble's padding, which its part of the bubble
    /// is drawn around.
    final func place(width: CGFloat) -> CGFloat {
        guard let bubble = chatBubble else {
            let inset = Self.foldInset(inFold, atName: atName != nil)
            shift(to: CGPoint(x: -inset, y: 0))
            return layout(width: width - inset)
        }
        let inner = bubbleWidth(ChatBubble.widest(width), bubble: bubble)
        let padding = ChatBubble.padding
        let oneLine = isOneLine(bubble)
        let top = bubble.above + bubble.top(oneLine: oneLine)
        shift(to: CGPoint(x: -padding, y: -top))
        let height = top + layout(width: inner) + bubble.bottom(oneLine: oneLine) + stampBelow(bubble)
        let row = CGRect(x: -padding, y: -top, width: width, height: height)
        let box = CGRect(x: -padding, y: bubble.above - top, width: inner + padding * 2, height: height - bubble.above)
        chatBubbleFrame = box
        chrome?.layout(bubble, box: box, row: row, oneLine: oneLine)
        return height
    }

    /// How wide what the row shows is in its bubble, whose inside is at most `widest`: as wide as
    /// a bubble may be, unless its text hugs it.
    func bubbleWidth(_ widest: CGFloat, bubble: ChatBubble) -> CGFloat { widest }

    /// The room the message's time adds under what the row shows, in its bubble's last part.
    func stampBelow(_ bubble: ChatBubble) -> CGFloat { bubble.joinsBelow ? 0 : bubble.stampBelowBox }

    /// Whether its bubble is one line of text, its time beside it.
    func isOneLine(_ bubble: ChatBubble) -> Bool { false }

    /// Moves what the row shows by its bounds' origin, so that it lies inside its bubble: at an
    /// origin of (-10, -20) a view at (0, 0) shows 10 right of the row's edge and 20 under its top.
    private func shift(to origin: CGPoint) {
        guard bounds.origin != origin else { return }
        #if os(macOS)
        setBoundsOrigin(origin)
        #else
        bounds.origin = origin
        #endif
    }

    func layout(width: CGFloat) -> CGFloat { 0 }

    /// What finding in the thread found in the row, drawn over its text.
    func mark(_ marks: FoundMarks?) {}

    /// Lights the edge of the image or the video once its picture is there, as Show in Chat does,
    /// and then says it lit.
    func light(media id: String, then lit: @escaping () -> Void) { lit() }

    /// Another reveal came: a ring that still waits for its picture here doesn't light.
    func forgetLighting() {}

    /// Where that part of the text the core sent is, in the row.
    func rect(of range: NSRange) -> CGRect? { nil }

    /// Where the first whole line at or below `y` in the row starts in the text the core sent.
    func textOffset(below y: CGFloat) -> Int { 0 }

    /// The row left the screen: its view goes to the pool or away.
    func recycled() {}

    /// The transcript scrolled or laid its rows out again.
    func viewportMoved() {}

    /// Drops the card of the model or the server whose chip is at `part` of `view`, or puts it away.
    func openMentionCard(_ mention: ChipMention, from view: PlatformView?, part: CGRect, closed: @escaping () -> Void) {
        guard let view, let card = owner?.openMention(mention) else { return closed() }
        HungDropdown.shared.toggle(from: view, part: part, content: card, closed: closed)
    }

    func clearSelection() {}

    /// The words selected in the row's text, and where its first and its last line are in the row.
    var selectedWords: TextSelection? { nil }

    /// Where what the row shows is, without the room that keeps it from the rows around it.
    var shownFrame: CGRect { bounds }

    /// The room a card, a code box or a picture keeps above and below it: its own in a thread, a
    /// bubble's in a chat, and none inside a bubble, whose part keeps it.
    func margins(above: CGFloat, below: CGFloat) -> (above: CGFloat, below: CGFloat) {
        if chatBubble != nil { return (0, 0) }
        return Self.margins(above: above, below: below, chat: owner?.chat == true, underLine: underLine)
    }

    /// The room outside a bubble, in a thread or a chat.
    static func margins(above: CGFloat, below: CGFloat, chat: Bool, underLine: Bool) -> (above: CGFloat, below: CGFloat) {
        chat ? (underLine ? 0 : ProseRowView.runGap, 0) : (above, below)
    }

    /// How wide a box that would take the column is: in a chat as wide as the widest bubble, and
    /// inside a bubble as wide as its inside.
    func boxWidth(_ width: CGFloat) -> CGFloat {
        chatBubble == nil ? Self.boxWidth(width, chat: owner?.chat == true) : width
    }

    /// How wide a box outside a bubble is, in a thread or a chat.
    static func boxWidth(_ width: CGFloat, chat: Bool) -> CGFloat {
        chat ? max(0, width - ChatBubble.besides) : width
    }

    /// What the row says about its message, like when it was sent, is shown or faded out.
    var showsMeta = false

    /// The work of a chat's open fold starts where the fold's words do, as far in as a bubble's text,
    /// or under the member's name the fold stands beside.
    private static func foldInset(_ inFold: Bool, atName: Bool) -> CGFloat {
        guard inFold else { return 0 }
        return atName ? MemberRowView.aloneNameX : ChatBubble.padding
    }

    /// How tall the row is in a column `width` wide, as its view lays it out closed. It runs off
    /// the main thread. A queued message is only estimated: it is always among the last rows.
    class func height(_ row: RowModel, width: CGFloat) -> CGFloat {
        measure(row, width: width).height
    }

    /// The row's `height`, with how a message the user sent fits its bubble, for its view to lay it out by.
    class func measure(_ row: RowModel, width: CGFloat) -> (height: CGFloat, message: MessageFit?) {
        let column = columnWidth(row, width: width)
        guard row.bubble == nil, case .user = row.kind else { return (heightInColumn(row, width: column), nil) }
        return UserRowView.measureMessage(row, width: column)
    }

    /// What the row would be without measuring its text, until it has been measured.
    class func estimatedHeight(_ row: RowModel, width: CGFloat) -> CGFloat {
        estimateInColumn(row, width: columnWidth(row, width: width))
    }

    private static func columnWidth(_ row: RowModel, width: CGFloat) -> CGFloat {
        width - foldInset(row.inFold, atName: row.atName != nil)
    }

    private class func heightInColumn(_ row: RowModel, width: CGFloat) -> CGFloat {
        if let bubble = row.bubble { return bubbleHeight(row, bubble: bubble, width: width) }
        switch row.kind {
        case .user:
            return UserRowView.measureMessage(row, width: width).height
        case .prose(let text, _):
            return TextMeasure.height(of: text, width: width) + ProseRowView.room(gapBelow: row.gapBelow) + row.above
        case .error(let text, let signIn):
            return TextMeasure.height(of: text, width: width - ErrorRowView.textInset) + ErrorRowView.padding(signIn: signIn)
        case .ui(let content):
            return ProgramRowView.height(content, width: width, chat: row.chat, underLine: row.underLine)
        case .code, .tool, .thinking, .group, .fold, .agent, .agents, .media, .file, .changes, .turnEnd, .handoff, .compaction, .fork, .routine, .page, .member, .time, .serverNote, .showScreen, .foldEnd, .moved, .queued, .gap,
            .unknown:
            return estimateInColumn(row, width: width)
        }
    }

    /// How tall a part of a chat's bubble is: the room above it, its padding, and what it shows
    /// as wide as the bubble's inside, measured as its view lays it out.
    private class func bubbleHeight(_ row: RowModel, bubble: ChatBubble, width: CGFloat) -> CGFloat {
        let widest = ChatBubble.widest(width)
        if case .prose(let text, _) = row.kind {
            let fit = ChatBubble.Fit(bubble, text: text, widest: widest)
            return bubble.above + bubble.top(oneLine: fit.oneLine) + TextMeasure.height(of: text, width: fit.textWidth) + bubble.bottom(oneLine: fit.oneLine) + fit.stampBelow
        }
        let stampBelow = bubble.joinsBelow ? 0 : bubble.stampBelowBox
        let shown: CGFloat = switch row.kind {
        case .ui(let content):
            ProgramRowView.contentHeight(content, width: widest)
        case .code(let content):
            CodeRowView.boxHeight(lines: content.lineCount)
        case .media(let content):
            content.box(width: widest).height
        case .file:
            FileRowView.boxHeight
        default:
            estimateInColumn(row, width: widest)
        }
        return bubble.above + bubble.top(oneLine: false) + shown + bubble.bottom(oneLine: false) + stampBelow
    }

    private class func estimateInColumn(_ row: RowModel, width: CGFloat) -> CGFloat {
        switch row.kind {
        case .user(let text, let attachments, _, let collapsible, _, _):
            let full = estimatedTextHeight(text.length, width: width * 0.75)
            let shown = collapsible ? min(full, UserRowView.cutHeight + UserRowView.moreHeight) : full
            return shown + 34 + UserRowView.footHeight + AttachedFilesView.height(attachments, width: width)
        case .prose(let text, _):
            guard let bubble = row.bubble else {
                return estimatedTextHeight(text.length, width: width) + ProseRowView.room(gapBelow: row.gapBelow) + row.above
            }
            return estimatedTextHeight(text.length, width: ChatBubble.widest(width)) + bubble.above + bubble.top(oneLine: false) + bubble.bottom(oneLine: false)
        case .time:
            return TimeRowView.height
        case .code(let content):
            return CodeRowView.height(lines: content.lineCount)
        case .ui(let content):
            return ProgramRowView.height(content, width: width, chat: row.chat, underLine: row.underLine)
        case .tool, .thinking, .group, .fold:
            return ToolRowView.height(row)
        case .agent(let content):
            return row.above + AgentRowView.height(content)
        case .agents:
            return row.above + AgentRowView.rowHeight
        case .media(let content):
            return MediaRowView.height(content, width: width)
        case .file:
            return FileRowView.height
        case .page:
            return PageCardRowView.height
        case .member(let member):
            return MemberRowView.height(member, underLine: row.underLine)
        case .error(let text, let signIn):
            return estimatedTextHeight(text.length, width: width - ErrorRowView.textInset) + ErrorRowView.padding(signIn: signIn)
        case .changes(let content):
            return ChangesRowView.height(entries: content.entries.count)
        case .turnEnd:
            return TurnEndRowView.height
        case .handoff:
            return HandoffRowView.height
        case .compaction:
            return CompactionRowView.height(apart: row.apart)
        case .serverNote(let note):
            return ServerNoteRowView.height(label: note.label, width: width, apart: row.apart)
        case .showScreen:
            return ShowScreenRowView.height
        case .foldEnd:
            return row.above + FoldRule.height
        case .fork(let fork):
            return NoteLineRowView.height(label: fork.label, width: width, link: true, apart: row.apart)
        case .moved(let moved):
            return NoteLineRowView.height(label: moved.label, width: width, link: true, apart: row.apart)
        case .routine(let run):
            return NoteLineRowView.height(label: run.label, width: width, chevron: run.folds, apart: row.apart)
        case .gap:
            return GapRowView.height
        case .queued(let content):
            let attachments = AttachedFilesView.height(content.attachments, width: width)
            let room = row.underLine ? 48 - QueuedRowView.room : 48
            return estimatedTextHeight(content.text.length, width: width * 0.75) + room + QueuedRowView.footHeight + attachments
        case .unknown:
            return 0
        }
    }

    private static func estimatedTextHeight(_ length: Int, width: CGFloat) -> CGFloat {
        let perLine = max(20, width / 7.2)
        return ceil(CGFloat(length) / perLine + 0.5) * Theme.proseLineHeight
    }

    /// A view for the row's kind, which it keeps the reuse key of.
    static func make(for row: RowModel) -> RowView {
        let view = view(for: row)
        view.reuseKey = reuseKey(for: row)
        return view
    }

    private static func view(for row: RowModel) -> RowView {
        switch row.kind {
        case .user: return UserRowView()
        case .prose: return ProseRowView()
        case .code: return CodeRowView()
        case .ui: return ProgramRowView()
        case .tool, .thinking, .group, .fold: return ToolRowView()
        case .agent: return AgentRowView()
        case .agents: return AgentsRowView()
        case .media: return MediaRowView()
        case .file: return FileRowView()
        case .error: return ErrorRowView()
        case .changes: return ChangesRowView()
        case .turnEnd: return TurnEndRowView()
        case .handoff: return HandoffRowView()
        case .compaction: return CompactionRowView()
        case .serverNote: return ServerNoteRowView()
        case .showScreen: return ShowScreenRowView()
        case .foldEnd: return FoldEndRowView()
        case .moved: return MovedRowView()
        case .fork: return ForkRowView()
        case .routine: return RoutineRowView()
        case .page: return PageCardRowView()
        case .member: return MemberRowView()
        case .time: return TimeRowView()
        case .gap: return GapRowView()
        case .queued: return QueuedRowView()
        case .unknown: return RowView()
        }
    }

    static func reuseKey(for row: RowModel) -> String {
        switch row.kind {
        case .user: return "user"
        case .prose: return "prose"
        case .code: return "code"
        case .ui: return "program"
        case .tool, .thinking, .group, .fold: return "tool"
        case .agent: return "agent"
        case .agents: return "agents"
        case .media: return "media"
        case .file: return "file"
        case .error: return "error"
        case .changes: return "changes"
        case .turnEnd: return "turnEnd"
        case .handoff: return "handoff"
        case .compaction: return "compaction"
        case .serverNote: return "serverNote"
        case .showScreen: return "showScreen"
        case .foldEnd: return "foldEnd"
        case .moved: return "moved"
        case .fork: return "fork"
        case .routine: return "routine"
        case .page: return "page"
        case .member: return "member"
        case .time: return "time"
        case .gap: return "gap"
        case .queued: return "queued"
        case .unknown: return "unknown"
        }
    }
}

/// How a message fits its bubble in a column `width` wide. The bubble is as wide as its text, up
/// to the widest it may be, and the files stand above the text with their own room around them.
struct BubbleFit {
    /// From the bubble's sides to what it shows.
    static let padding: CGFloat = 16
    /// From the bubble's top and bottom to a box it shows.
    static let verticalPadding: CGFloat = 14

    let hasText: Bool
    let files: CGSize
    private(set) var innerWidth: CGFloat
    /// What the text is laid out in: as wide as the bubble, or the little wider its last letters'
    /// advance needs.
    private(set) var textWidth: CGFloat
    let top: CGFloat
    let between: CGFloat
    /// The room a chat's message's time adds under it, or under the button of a cut message.
    private(set) var stampBelow: CGFloat
    /// Whether the bubble is one line of text, its time beside it, which keeps less room around it.
    let oneLine: Bool

    /// The widest a message's bubble may be in a column `width` wide: all of it but an avatar's
    /// room at its left, up to most of the widest column.
    static func widest(_ width: CGFloat) -> CGFloat {
        max(0, min(Theme.contentWidth * 0.8, width - UserRowView.avatarSide - UserRowView.avatarGap))
    }

    init(text: NSAttributedString, attachments: [AttachedFile], width: CGFloat, least: CGFloat, footed: Bool) {
        let widest = Self.widest(width) - Self.padding * 2
        let files = AttachedFilesView.size(attachments, width: widest)
        self = Self.read(text) { system in
            BubbleFit(text: system, natural: system?.usedWidths(forWidth: widest), files: files, widest: widest, least: least, stamp: nil, footed: footed)
        }
    }

    /// Hands over `text` to be measured, or nothing when there is none.
    fileprivate static func read<Result>(_ text: NSAttributedString, _ work: (TextSystem?) -> Result) -> Result {
        text.length > 0 ? TextMeasure.read(text, work) : work(nil)
    }

    /// `natural` is how wide the text is when it wraps at `widest`, the most the bubble's inside may
    /// be. A message with a `stamp` shows it at its bottom end.
    fileprivate init(text: TextSystem?, natural: (ink: CGFloat, advance: CGFloat)?, files: CGSize, widest: CGFloat, least: CGFloat, stamp: BubbleStamp?, footed: Bool) {
        let natural = natural ?? (0, 0)
        hasText = text != nil
        self.files = files
        let inner = min(widest, max(natural.ink, files.width, least))
        between = files.height > 0 && hasText ? 8 : 0
        if let stamp, text == nil {
            innerWidth = min(widest, max(inner, stamp.width))
            textWidth = innerWidth
            stampBelow = BubbleStamp.belowBox
        } else if let stamp, let text {
            let lastLineEnd = text.lastLineEnd(forWidth: max(inner, natural.advance))
            let fit = stamp.fit(lastLineEnd: lastLineEnd, inner: inner, widest: widest, grows: true)
            innerWidth = fit.inner
            textWidth = max(fit.inner, natural.advance)
            stampBelow = fit.below
        } else {
            innerWidth = inner
            textWidth = max(inner, natural.advance)
            stampBelow = 0
        }
        let alone = !footed && files.height == 0 && stampBelow == 0
        oneLine = if alone, let text { ChatText.isOneLine(text, width: textWidth) } else { false }
        top = files.height > 0 ? Self.verticalPadding : ChatText.top(oneLine: oneLine)
    }

    /// From the text's last line to the bubble's bottom.
    var textBottom: CGFloat { ChatText.bottom(oneLine: oneLine) }

    /// The bubble of a cut message, or of one that is `open`, with room for the time beside its button.
    fileprivate func holding(_ stamp: BubbleStamp, besideButton open: Bool, widest: CGFloat) -> BubbleFit {
        let beside = stamp.fit(besideButton: open, inner: innerWidth, widest: widest)
        var fit = self
        fit.innerWidth = beside.inner
        fit.textWidth = max(textWidth, beside.inner)
        fit.stampBelow = beside.below
        return fit
    }
}

/// How a message the user sent fits its bubble and where it is cut. It is worked out when its row is
/// measured and kept on the row, so that its view needn't lay out all of the text again.
struct MessageFit {
    let bubble: BubbleFit
    /// The bubble once a cut message is open, whose button is narrower.
    let opened: BubbleFit
    /// Where the text is cut and how tall all of it is, when it is long enough to be cut.
    let cut: (height: CGFloat, whole: CGFloat)?
    /// What it was worked out for, beside the row's own text and files.
    private let widest: CGFloat
    private let stamp: String?

    func fits(width: CGFloat, stamp: BubbleStamp?) -> Bool {
        widest == BubbleFit.widest(width) && self.stamp == stamp?.words
    }

    /// A `collapsible` message is at least as wide as the button that shows the rest of it.
    init(text: NSAttributedString, attachments: [AttachedFile], width: CGFloat, collapsible: Bool, stamp: BubbleStamp?) {
        self = Self.measure(text: text, attachments: attachments, width: width, collapsible: collapsible, stamps: [stamp]) { fits, _ in fits[0] }
    }

    /// Works out a fit for each of `stamps` from one layout of the text, which it hands over with them.
    static func measure<Result>(
        text: NSAttributedString, attachments: [AttachedFile], width: CGFloat, collapsible: Bool, stamps: [BubbleStamp?], _ work: ([MessageFit], TextSystem?) -> Result
    ) -> Result {
        let widest = BubbleFit.widest(width)
        let inside = widest - BubbleFit.padding * 2
        let files = AttachedFilesView.size(attachments, width: inside)
        let least = max(12, collapsible ? UserRowView.moreWidth : 0)
        return BubbleFit.read(text) { text in
            let natural = text?.usedWidths(forWidth: inside)
            let plain = BubbleFit(text: text, natural: natural, files: files, widest: inside, least: least, stamp: nil, footed: false)
            let cut = collapsible ? text.flatMap { UserRowView.cut($0, width: plain.textWidth) } : nil
            let fits = stamps.map { stamp in
                guard let stamp else { return MessageFit(bubble: plain, opened: plain, cut: cut, widest: widest, stamp: nil) }
                guard cut != nil else {
                    let bubble = BubbleFit(text: text, natural: natural, files: files, widest: inside, least: least, stamp: stamp, footed: false)
                    return MessageFit(bubble: bubble, opened: bubble, cut: nil, widest: widest, stamp: stamp.words)
                }
                let closed = plain.holding(stamp, besideButton: false, widest: inside)
                let opened = plain.holding(stamp, besideButton: true, widest: inside)
                return MessageFit(bubble: closed, opened: opened, cut: cut, widest: widest, stamp: stamp.words)
            }
            return work(fits, text)
        }
    }

    private init(bubble: BubbleFit, opened: BubbleFit, cut: (height: CGFloat, whole: CGFloat)?, widest: CGFloat, stamp: String?) {
        self.bubble = bubble
        self.opened = opened
        self.cut = cut
        self.widest = widest
        self.stamp = stamp
    }
}

final class UserRowView: RowView {
    private let bubble = SurfaceView()
    private let clip = FlippedView()
    private let fade = EdgeFade()
    private let text = RowTextView.make()
    private var found = FoundText()
    /// The row it shows, which keeps how its message fits its bubble.
    private weak var row: RowModel?
    private var more: ExpandButton!
    private let attachments = AttachedFilesView(surface: .bubbleBox)
    private let meta = MessageMeta(trailing: true, tooltip: "Copy message")
    /// In a chat, when it was sent, at the bubble's bottom end.
    private let stamp = TextLabel(font: BubbleStamp.font, color: Theme.mutedStrongerForeground)
    private var sentAt: Double = 0
    private let avatarView = MessageAvatarView()
    private var files: [AttachedFile] = []
    private var collapsible = false
    private var avatar = MessageAvatar.none
    private var sender = MessageSender(json: [:])
    private var pending = false

    override var bubbleFrame: CGRect? { bubble.frame }

    override var showsMeta: Bool {
        didSet { meta.shown = showsMeta }
    }

    override init(frame: CGRect) {
        super.init(frame: frame)
        bubble.fill = Theme.bubble
        bubble.radius = ChatBubble.radius
        addSubview(bubble)
        bubble.addSubview(clip)
        clip.addSubview(text)
        #if os(macOS)
        clip.wantsLayer = true
        clip.layer?.masksToBounds = true
        #else
        clip.clipsToBounds = true
        #endif
        more = ExpandButton { [weak self] in
            guard let self else { return }
            self.owner?.rowToggledExpansion(id: self.rowID)
        }
        bubble.addSubview(more)
        bubble.addSubview(attachments)
        bubble.addSubview(stamp)
        addSubview(avatarView)
        avatarView.onOpen = { [weak self] in
            guard let self else { return nil }
            if let bot = self.sender.bot { return self.owner?.openMention(.member(MemberMention(face: bot))) }
            return self.owner?.senderCard(avatar: self.avatar, sender: self.sender)
        }
        addSubview(meta)
        meta.onCopy = { [weak self] in
            guard let self else { return }
            Platform.copy(self.text.content.withSkillNames)
        }
        text.onSelect = { [weak self] in
            guard let self else { return }
            self.owner?.rowWillSelect(self)
        }
        text.onThreadLink = { [weak self] link in self?.owner?.openThreadLink(link) }
        text.onQuoteLink = { [weak self] quote in self?.owner?.openQuoteLink(quote) }
        text.onAttachmentLink = { [weak self] link in self?.attachments.open(link) }
        text.onFileLink = { [weak self] link in self?.owner?.openFileLink(link, botID: self?.chatBubble?.member?.botID) }
        text.onMentionLink = { [weak self] mention, place, closed in self?.openMentionCard(mention, from: self?.text, part: place, closed: closed) }
        #if os(macOS)
        text.onSelected = { [weak self] in
            guard let self, !self.pending else { return }
            self.owner?.rowSelected(self)
        }
        text.onDeselected = { [weak self] in
            guard let self else { return }
            self.owner?.rowDeselected(self)
        }
        #endif
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    #if os(macOS)
    override var selectedWords: TextSelection? {
        let range = text.selectedRange()
        let lines = text.lineRects(of: range).map { convert($0, from: text) }
        guard let first = lines.first, let last = lines.last, let storage = text.textStorage else { return nil }
        let words = TextSystem.withLineBreaks(storage.attributedSubstring(from: range).withSkillNames)
        return TextSelection(words: words, highlight: storage.highlightChange(of: range), first: first, last: last, focus: text.releasePoint.map { convert($0, from: text) })
    }
    #endif

    override func viewportMoved() {
        HungDropdown.shared.follow(avatarView)
        HungDropdown.shared.follow(text)
    }

    override func configure(_ row: RowModel) {
        super.configure(row)
        guard case .user(let content, let files, let at, let collapsible, let avatar, let sender) = row.kind else { return }
        self.row = row
        above = row.above
        below = row.below
        meta.show(Time.stamp(at))
        sentAt = at
        found.show(content, in: text)
        text.describeThreads { [weak self] in self?.owner?.summary(of: $0) }
        self.files = files
        self.collapsible = collapsible
        self.avatar = avatar
        self.sender = sender
        avatarView.show(avatar, bot: sender.bot)
        avatarView.isHidden = avatar == .none && sender.bot == nil
        more.dim()
        text.isHidden = content.length == 0
        pending = row.id == RowModel.pendingID
        let quotes = owner?.quotesReplies == true && !pending
        text.onQuote = quotes ? { [weak self] words in
            guard let self else { return }
            self.owner?.quote(words, rowID: self.rowID)
        } : nil
        text.onSideChat = quotes && owner?.quotesInSideChats == true ? { [weak self] words in
            guard let self else { return }
            self.owner?.sideChat(quoting: words, rowID: self.rowID)
        } : nil
        text.onHighlight = quotes && owner?.highlights == true ? { [weak self] change in
            guard let self else { return }
            self.owner?.highlight(change, rowID: self.rowID)
        } : nil
        meta.onReply = quotes ? { [weak self] in
            guard let self else { return }
            self.owner?.reply(to: self.rowID)
        } : nil
        attachments.show(files, owner: owner, shownIn: pending ? nil : ShownIn(item: row.itemID, row: row.id))
        dimIfSlow(sentAt: at)
    }

    /// How long a message is on its way before it shows as not yet taken: a send that goes
    /// through in that time lands as it is, without a flash.
    static let slowSend: TimeInterval = 1
    private var dimming: DispatchWorkItem?

    private func dimIfSlow(sentAt: Double) {
        dimming?.cancel()
        bubble.opacity = 1
        guard pending else { return }
        let wait = Self.slowSend - (Date().timeIntervalSince1970 - sentAt)
        guard wait > 0 else {
            bubble.opacity = 0.6
            return
        }
        let dim = DispatchWorkItem { [weak self] in self?.bubble.opacity = 0.6 }
        dimming = dim
        DispatchQueue.main.asyncAfter(deadline: .now() + wait, execute: dim)
    }

    private static let margin: CGFloat = 14
    /// The room it keeps above it in a chat: a run's under another message of its sender's.
    private var above: CGFloat = 0
    /// The room it keeps under it in a chat, over a reply that starts with work.
    private var below: CGFloat = 0
    /// The room under the bubble for when the message was sent and the button that copies it.
    static let footHeight = metaGap + MessageMeta.height + 25
    private static let metaGap: CGFloat = 4

    static func chatAbove(_ json: JSON) -> CGFloat {
        json.bool("after_own") ? ProseRowView.runGap : ProseRowView.speakerGap
    }

    /// In a chat a message sits as close to the others as a reply's bubble, with no foot: the times
    /// stand between the messages.
    static func height(_ fit: BubbleFit, shown: Shown, chatAbove: CGFloat? = nil) -> CGFloat {
        if let chatAbove { return chatAbove + bubbleHeight(fit, shown: shown) }
        return margin + bubbleHeight(fit, shown: shown) + footHeight
    }

    private static func bubbleHeight(_ fit: BubbleFit, shown: Shown) -> CGFloat {
        let more = shown.more ? moreHeight : 0
        let bottom: CGFloat = if shown.more { ExpandButton.below } else if fit.hasText { fit.textBottom } else { BubbleFit.verticalPadding }
        return fit.top + fit.files.height + fit.between + shown.textHeight + more + bottom + fit.stampBelow
    }

    /// The text as the bubble shows it: a long message cut, unless it is open, with the button that
    /// shows the rest or hides it again.
    struct Shown {
        let textHeight: CGFloat
        let more: Bool

        init(textHeight: CGFloat, cutHeight: CGFloat?, open: Bool) {
            more = cutHeight != nil
            self.textHeight = open ? textHeight : cutHeight ?? textHeight
        }
    }

    /// Where a text `width` wide is cut, and how tall all of it is, if it has the lines to be cut.
    fileprivate static func cut(_ text: TextSystem, width: CGFloat) -> (height: CGFloat, whole: CGFloat)? {
        let tops = text.lineTops(cutLines + 2, forWidth: width)
        guard tops.count == cutLines + 2 else { return nil }
        return (tops[cutLines], text.height(forWidth: width))
    }

    /// How tall the row is in a thread, and how its message fits its bubble, in a chat with its time.
    static func measureMessage(_ row: RowModel, width: CGFloat) -> (height: CGFloat, message: MessageFit?) {
        guard case .user(let text, let attachments, let at, let collapsible, _, _) = row.kind else { return (0, nil) }
        let stamps = row.chat ? [nil, BubbleStamp(at)] : [nil]
        let (fits, textHeight) = MessageFit.measure(text: text, attachments: attachments, width: width, collapsible: collapsible, stamps: stamps) { fits, text in
            (fits, fits[0].cut?.whole ?? text?.height(forWidth: fits[0].bubble.textWidth) ?? 0)
        }
        let shown = Shown(textHeight: textHeight, cutHeight: fits[0].cut?.height, open: false)
        return (height(fits[0].bubble, shown: shown) + row.below, fits.last)
    }

    /// A cut message shows nine lines, cut where the next one starts, and is only cut when that
    /// hides more than one.
    private static let cutLines = 9
    /// How tall a cut message is when its lines are all one paragraph.
    static let cutHeight = linesHeight(cutLines + 1) - linesHeight(1)
    /// The cut text fades out over its last two and a half lines, so that it plainly goes on.
    private static let cutFade = (linesHeight(2) + linesHeight(3)) / 2
    private static let moreInset = ExpandButton.inset
    private static let moreGap: CGFloat = 8
    static let moreHeight = moreGap + ExpandButton.size.height
    /// The text's width that leaves room for the button's light at either side.
    static let moreWidth = ExpandButton.litWidth - 2 * (BubbleFit.padding - moreInset)

    /// The avatar beside a message the user didn't write is a circle as tall as a message of one line.
    static let avatarSide = ChatText.top(oneLine: true) + ChatText.bottom(oneLine: true) + linesHeight(1)
    static let avatarGap = scaled(4)

    private static func linesHeight(_ count: Int) -> CGFloat {
        let lines = Array(repeating: "M", count: count).joined(separator: "\u{2028}")
        return TextMeasure.height(of: Typesetter.chat(lines, color: Theme.foreground), width: 1000)
    }

    override func layout(width: CGFloat) -> CGFloat {
        let padding = BubbleFit.padding
        let chat = owner?.chat == true
        let sent = chat ? BubbleStamp(sentAt) : nil
        let message = messageFit(width: width, stamp: sent)
        let open = owner?.isExpanded(id: rowID) ?? false
        let fit = open ? message.opened : message.bubble
        let textHeight = layOutText(message, fit: fit, open: open)
        let shown = Shown(textHeight: textHeight, cutHeight: message.cut?.height, open: open)
        let bubbleSize = CGSize(width: fit.innerWidth + padding * 2, height: Self.bubbleHeight(fit, shown: shown))
        let chatAbove = chat ? (underLine ? 0 : above) : nil
        let top = chatAbove ?? Self.margin
        bubble.frame = CGRect(x: width - bubbleSize.width, y: top, width: bubbleSize.width, height: bubbleSize.height)
        let side = Self.avatarSide
        avatarView.frame = CGRect(x: bubble.frame.minX - Self.avatarGap - side, y: top, width: side, height: side)
        meta.isHidden = chat
        attachments.frame = CGRect(x: padding, y: fit.top, width: fit.innerWidth, height: fit.files.height)
        attachments.layout(width: fit.innerWidth)
        let highlightRoom = shown.textHeight < textHeight ? 0 : text.highlightRoom
        clip.frame = CGRect(
            x: padding - RowTextView.overhang, y: fit.top + fit.files.height + fit.between, width: fit.textWidth + 2 * RowTextView.overhang,
            height: shown.textHeight + highlightRoom
        )
        text.place(CGRect(x: RowTextView.overhang, y: 0, width: fit.textWidth, height: textHeight))
        layoutMore(shown, open: open)
        layoutStamp(sent, shown: shown, fit: fit)
        meta.frame = CGRect(x: 0, y: bubble.frame.maxY + Self.metaGap, width: width, height: MessageMeta.height)
        return Self.height(fit, shown: shown, chatAbove: chatAbove) + below
    }

    /// How the message fits its bubble, as kept on its row for this width and time. With what
    /// finding found drawn over it, the text is not the row's own.
    private func messageFit(width: CGFloat, stamp: BubbleStamp?) -> MessageFit {
        let own = found.marks == nil
        if own, let kept = row?.message, kept.fits(width: width, stamp: stamp) { return kept }
        let fit = MessageFit(text: text.content, attachments: files, width: width, collapsible: collapsible, stamp: stamp)
        if own { row?.message = fit }
        return fit
    }

    /// Lays out as much of the text as shows, and says how tall all of it is. UIKit lays out all of
    /// a text view's text whatever it is asked for.
    private func layOutText(_ message: MessageFit, fit: BubbleFit, open: Bool) -> CGFloat {
        let width = fit.textWidth
        #if os(macOS)
        if let cut = message.cut, !open {
            text.layOut(downTo: cut.height, forWidth: width)
            return cut.whole
        }
        #endif
        return fit.hasText ? text.height(forWidth: width) : 0
    }

    /// The time at the bubble's bottom end, on the line of a cut message's button where that has room.
    private func layoutStamp(_ sent: BubbleStamp?, shown: Shown, fit: BubbleFit) {
        stamp.isHidden = sent == nil
        guard let sent else { return }
        stamp.string = sent.words
        let height = bubble.frame.height
        let besideButton = shown.more && fit.stampBelow == 0
        let baseline = besideButton ? height - ExpandButton.below - ExpandButton.size.height + ExpandButton.baseline : height - BubbleStamp.baselineAbove(oneLine: fit.oneLine)
        sent.place(stamp, end: bubble.frame.width - BubbleFit.padding, baseline: baseline)
    }

    /// The button under a long message, and the fade over the end of its text while it is cut.
    /// The button takes the strip from the text down to the bubble's edge, as tall as a finger needs.
    private func layoutMore(_ shown: Shown, open: Bool) {
        more.isHidden = !shown.more
        let cut = shown.more && !open
        #if os(macOS)
        clip.layer?.mask = cut ? fade : nil
        #else
        clip.layer.mask = cut ? fade : nil
        #endif
        fade.update(frame: clip.bounds, above: 0, below: cut ? Self.cutFade : 0, length: Self.cutFade)
        guard shown.more else { return }
        more.open = open
        let bottom = clip.frame.maxY + Self.moreHeight + ExpandButton.below
        let height = max(bottom - clip.frame.maxY, Platform.minimumPress)
        more.frame = CGRect(x: 0, y: bottom - height, width: bubble.frame.width, height: height)
    }

    override func mark(_ marks: FoundMarks?) { found.mark(marks, in: text) }

    override func light(media id: String, then lit: @escaping () -> Void) { attachments.light(media: id, then: lit) }

    override func forgetLighting() { attachments.forgetLighting() }

    override func rect(of range: NSRange) -> CGRect? {
        found.rect(of: range, in: text).map { convert($0, from: text) }
    }

    override func textOffset(below y: CGFloat) -> Int {
        found.offset(below: convert(CGPoint(x: 0, y: y), to: text).y, in: text)
    }

    /// Whether that part of the text is past where a long message is cut.
    func hides(_ range: NSRange) -> Bool {
        guard collapsible, !(owner?.isExpanded(id: rowID) ?? false), let rect = found.rect(of: range, in: text) else { return false }
        return rect.maxY > clip.bounds.height
    }

    override func clearSelection() { text.clearSelection() }


    override func recycled() {
        dimming?.cancel()
        guard HungDropdown.shared.isOpen(from: avatarView) else { return }
        HungDropdown.shared.close()
    }
}

/// The circle beside a message the user didn't write, in the bubble's colour, with the logo of the
/// agent that sent it in the agent's colour, the server's in the text's colour, or the face of the
/// bot that asked it in the bot's. It is a button that drops a card of who sent it, or of the bot,
/// and is lit while the pointer is on it or the card is open.
final class MessageAvatarView: FlippedView {
    private var avatar = MessageAvatar.none
    private var bot: GroupFace?
    /// What the card shows, asked for each time it opens.
    var onOpen: (() -> AnyView?)?
    private var hovered = false { didSet { if hovered != oldValue { redraw() } } }
    private var open = false { didSet { if open != oldValue { redraw() } } }

    override init(frame: CGRect) {
        super.init(frame: frame)
        #if os(iOS)
        backgroundColor = .clear
        isOpaque = false
        #endif
        onHover = { [weak self] point in self?.hovered = point != nil }
        onPress = { [weak self] _ in self?.toggle() }
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    func show(_ avatar: MessageAvatar, bot: GroupFace?) {
        guard avatar != self.avatar || bot != self.bot else { return }
        self.avatar = avatar
        self.bot = bot
        tip = bot.map { "Asked by \($0.name)" } ?? avatar.agent.map { "Sent by \($0.name)" } ?? "Sent by your server"
        describe(tip ?? "", button: true)
        redraw()
    }

    private func toggle() {
        guard let card = onOpen?() else { return }
        HungDropdown.shared.toggle(from: self, content: card) { [weak self] in self?.open = false }
        open = HungDropdown.shared.isOpen(from: self)
    }

    override func draw(_ dirtyRect: CGRect) {
        guard bot != nil || avatar.symbol != nil else { return }
        (hovered || open ? Surface.bubble.platform(.control) : Surface.bubble.platform).setFill()
        RoundedBox.fill(bounds, radius: bounds.width / 2)
        if let bot {
            let side = PlatformImage.symbolSide(.lg)
            let place = CGRect(x: bounds.midX - side / 2, y: bounds.midY - side / 2, width: side, height: side)
            return bot.drawing.draw(in: place, color: bot.color)
        }
        guard let symbol = avatar.symbol else { return }
        TintedSymbol.draw(symbol, size: .lg, color: avatar.platformColor, in: bounds)
    }
}

/// A message that waits for the agent: what it says, how it waits, and the buttons that steer
/// the turn with it or take it back into the composer. It stands where the user's messages do,
/// dotted around instead of filled, and as close to the others in a chat.
final class QueuedRowView: RowView {
    /// The room above and below the bubble; under a row that keeps the gap above it, none above.
    /// In a chat it keeps a user's message's room above it and none below.
    static let room: CGFloat = 14
    /// The strip under the message, down to the bubble's edge, that holds the status and the buttons.
    static let footHeight: CGFloat = buttonGap + RowButton.metrics.height + buttonMargin
    private static let radius = Radius.xl
    /// The buttons are this far from the bubble's right and bottom.
    private static let buttonMargin: CGFloat = 10
    /// The room between the message and the buttons.
    private static let buttonGap: CGFloat = 18
    /// How far above the buttons a click still presses them.
    private static let buttonReach: CGFloat = 4

    /// The room above and below the model it switches to, over the dotted line it is set apart by.
    private static let switchPadding: CGFloat = 12

    private let bubble = SurfaceView()
    private let switchLabel = SwitchLabel()
    private let text = RowTextView.make()
    private let attachments = AttachedFilesView(surface: .secondary)
    private let clock = SymbolView(.clock, size: .sm)
    private let status = TextLabel(font: Theme.smallFont, color: Theme.mutedForeground)
    private var sendButton: RowButton!
    private var cancelButton: RowButton!
    private var messageID = ""
    private var attached: [AttachedFile] = []
    private var hasText = false
    private var chatAbove: CGFloat = 0

    override init(frame: CGRect) {
        super.init(frame: frame)
        bubble.stroke = Theme.borderAccent
        bubble.dotted = true
        bubble.radius = Self.radius
        addSubview(bubble)
        bubble.addSubview(switchLabel)
        bubble.addSubview(text)
        bubble.addSubview(attachments)
        bubble.addSubview(clock)
        status.wraps = true
        bubble.addSubview(status)
        sendButton = RowButton(
            title: "Steer",
            tooltip: "Send as a steer instead",
            radius: Self.radius - Self.buttonMargin,
            bordered: true,
            insets: PlatformEdgeInsets(top: Self.buttonReach, left: 3, bottom: Self.buttonMargin, right: 3)
        ) { [weak self] in
            guard let self, self.messageID != RowModel.pendingID else { return }
            self.owner?.sendQueued(messageID: self.messageID)
        }
        cancelButton = RowButton(
            title: "Edit",
            tooltip: "Edit in the composer",
            radius: Self.radius - Self.buttonMargin,
            bordered: true,
            insets: PlatformEdgeInsets(top: Self.buttonReach, left: 3, bottom: Self.buttonMargin, right: Self.buttonMargin)
        ) { [weak self] in
            guard let self, self.messageID != RowModel.pendingID else { return }
            self.owner?.cancelQueued(messageID: self.messageID)
        }
        bubble.addSubview(sendButton)
        bubble.addSubview(cancelButton)
        text.onSelect = { [weak self] in
            guard let self else { return }
            self.owner?.rowWillSelect(self)
        }
        text.onThreadLink = { [weak self] link in self?.owner?.openThreadLink(link) }
        text.onQuoteLink = { [weak self] quote in self?.owner?.openQuoteLink(quote) }
        text.onAttachmentLink = { [weak self] link in self?.attachments.open(link) }
        text.onFileLink = { [weak self] link in self?.owner?.openFileLink(link, botID: self?.chatBubble?.member?.botID) }
        text.onMentionLink = { [weak self] mention, place, closed in self?.openMentionCard(mention, from: self?.text, part: place, closed: closed) }
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override func viewportMoved() { HungDropdown.shared.follow(text) }

    override func configure(_ row: RowModel) {
        super.configure(row)
        guard case .queued(let content) = row.kind else { return }
        messageID = row.itemID
        chatAbove = row.above
        text.content = content.text
        text.describeThreads { [weak self] in self?.owner?.summary(of: $0) }
        hasText = content.text.length > 0
        text.isHidden = !hasText
        attached = content.attachments
        attachments.show(content.attachments, owner: owner)
        status.string = content.status
        switchLabel.show(content.switchesTo)
        sendButton.isHidden = content.sends == nil
        if let sends = content.sends { sendButton.rename(sends, tip: sends == "Steer" ? "Send as a steer instead" : "Send it now") }
        sendButton.dim()
        cancelButton.dim()
    }

    override func layout(width: CGFloat) -> CGFloat {
        let padding = BubbleFit.padding
        // The buttons reach the bubble's edge, so they take the padding on that side too.
        let sendWidth = sendButton.isHidden ? 0 : sendButton.width
        let buttonsWidth = sendWidth + cancelButton.width
        let statusWidth = 18 + ceil(status.string.size(withAttributes: [.font: Theme.smallFont]).width) + 8
        let footWidth = statusWidth + 10 + buttonsWidth - padding
        let least = max(footWidth, switchLabel.natural, 12)
        let fit = BubbleFit(text: text.content, attachments: attached, width: width, least: least, footed: true)
        let (innerWidth, between, files) = (fit.innerWidth, fit.between, fit.files)
        let switchHeight = switchLabel.isHidden ? 0 : switchLabel.height(within: innerWidth)
        let switchRoom = switchLabel.isHidden ? 0 : switchHeight + Self.switchPadding * 2
        let top = fit.top + switchRoom
        bubble.divider = switchLabel.isHidden ? nil : switchRoom
        switchLabel.frame = CGRect(x: padding, y: Self.switchPadding, width: innerWidth, height: switchHeight)
        let textHeight = hasText ? text.height(forWidth: fit.textWidth) : 0
        let footY = top + files.height + between + textHeight
        let bubbleWidth = innerWidth + padding * 2
        let clockSide = PlatformImage.symbolSide(.sm)
        let statusX = padding + clockSide + 4
        let statusSize = status.wrapped(within: max(0, bubbleWidth - buttonsWidth - 6 - statusX))
        let button = RowButton.metrics.height
        let footRoom = max(button, statusSize.height)
        let bubbleSize = CGSize(width: bubbleWidth, height: footY + Self.buttonGap + footRoom + Self.buttonMargin)
        let chat = owner?.chat == true
        let above = underLine ? 0 : (chat ? chatAbove : Self.room)
        bubble.frame = CGRect(x: width - bubbleSize.width, y: above, width: bubbleSize.width, height: bubbleSize.height)
        attachments.frame = CGRect(x: padding, y: top, width: innerWidth, height: files.height)
        attachments.layout(width: innerWidth)
        text.place(CGRect(x: padding, y: top + files.height + between, width: fit.textWidth, height: textHeight))

        let buttonsHeight = Self.buttonReach + button + Self.buttonMargin
        let buttonsY = bubbleSize.height - buttonsHeight
        cancelButton.frame = CGRect(x: bubbleSize.width - cancelButton.width, y: buttonsY, width: cancelButton.width, height: buttonsHeight)
        sendButton.frame = CGRect(x: cancelButton.frame.minX - sendWidth, y: buttonsY, width: sendWidth, height: buttonsHeight)
        let statusY = footY + Self.buttonGap + ((footRoom - statusSize.height) / 2).rounded()
        clock.frame = CGRect(x: padding, y: statusY, width: clockSide, height: status.lineHeight)
        status.frame = CGRect(origin: CGPoint(x: statusX, y: statusY), size: statusSize)
        return bubbleSize.height + above + (chat ? 0 : Self.room)
    }

    override func clearSelection() { text.clearSelection() }
}

/// The model a queued message switches the thread to, over the message: an arrow, the agent's logo
/// and the model's name, as the line across the transcript will name it. A long name wraps, with
/// the arrow and the logo beside its first line.
final class SwitchLabel: FlippedView {
    private static let lineHeight = scaled(16)
    private static let arrowSize = ControlSize.small.smallSymbol
    private static let arrowSide = PlatformImage.symbolSide(arrowSize)
    private static let logoSide = PlatformImage.symbolSide(ControlSize.small.symbol)
    private static let gap = ControlSize.small.gap
    private static let before = arrowSide + gap + logoSide + gap

    private var agent: Agent?
    private var words = NSAttributedString()

    /// The width it takes whole.
    var natural: CGFloat { agent == nil ? 0 : Self.before + ceil(words.size().width) }

    func height(within width: CGFloat) -> CGFloat {
        Self.lineHeight + max(0, wrapped(within: width).height - ceil(words.size().height))
    }

    private func wrapped(within width: CGFloat) -> CGSize {
        let room = ceil(words.balancedWidth(within: max(0, width - Self.before)))
        return CGSize(width: room, height: ceil(words.bounds(width: room).height))
    }

    func show(_ end: HandoffEnd?) {
        isHidden = end == nil
        agent = end?.agent
        words = end.map(HandoffRowView.label) ?? NSAttributedString()
        redraw()
    }

    override func draw(_ dirtyRect: CGRect) {
        guard let agent else { return }
        let arrow = CGRect(x: 0, y: 0, width: Self.arrowSide, height: Self.lineHeight)
        TintedSymbol.draw(.arrowRight, size: Self.arrowSize, color: Theme.mutedForeground, in: arrow)
        let logo = CGRect(x: arrow.maxX + Self.gap, y: (Self.lineHeight - Self.logoSide) / 2, width: Self.logoSide, height: Self.logoSide)
        TintedSymbol.draw(agent.symbol, side: Self.logoSide, color: agent.platformColor, in: logo)
        let top = ((Self.lineHeight - ceil(words.size().height)) / 2).rounded()
        let place = CGRect(origin: CGPoint(x: Self.before, y: top), size: wrapped(within: bounds.width))
        words.draw(with: place, options: [.usesLineFragmentOrigin, .usesFontLeading], context: nil)
    }
}

final class ProseRowView: RowView {
    /// The room a row has around its text, which is what keeps two rows apart.
    static let gap: CGFloat = 9
    /// The room above a chat's bubble: little within a run of one speaker's, more where another speaks.
    static let runGap = scaled(6)
    static let speakerGap = scaled(18)

    private let text = RowTextView.make()
    private var found = FoundText()
    private var above: CGFloat = 0
    /// What the text is laid out in inside a bubble that hugs it.
    private var textWidth: CGFloat?
    /// The room the message's time adds under the text in its bubble.
    private var stampRoom: CGFloat = 0
    private var oneLine = false
    private let headers = CodeHeaders()

    override init(frame: CGRect) {
        super.init(frame: frame)
        addSubview(text)
        text.onSelect = { [weak self] in
            guard let self else { return }
            self.owner?.rowWillSelect(self)
        }
        text.onThreadLink = { [weak self] link in self?.owner?.openThreadLink(link) }
        text.onQuoteLink = { [weak self] quote in self?.owner?.openQuoteLink(quote) }
        text.onFileLink = { [weak self] link in self?.owner?.openFileLink(link, botID: self?.chatBubble?.member?.botID) }
        text.onMentionLink = { [weak self] mention, place, closed in self?.openMentionCard(mention, from: self?.text, part: place, closed: closed) }
        #if os(macOS)
        text.onSelected = { [weak self] in
            guard let self else { return }
            self.owner?.rowSelected(self)
        }
        text.onDeselected = { [weak self] in
            guard let self else { return }
            self.owner?.rowDeselected(self)
        }
        #endif
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override func configure(_ row: RowModel) {
        super.configure(row)
        guard case .prose(let content, _) = row.kind else { return }
        found.show(content, in: text)
        text.describeThreads { [weak self] in self?.owner?.summary(of: $0) }
        text.onQuote = owner?.quotesReplies == true ? { [weak self] words in
            guard let self else { return }
            self.owner?.quote(words, rowID: self.rowID)
        } : nil
        text.onSideChat = owner?.quotesInSideChats == true ? { [weak self] words in
            guard let self else { return }
            self.owner?.sideChat(quoting: words, rowID: self.rowID)
        } : nil
        text.onHighlight = owner?.highlights == true ? { [weak self] change in
            guard let self else { return }
            self.owner?.highlight(change, rowID: self.rowID)
        } : nil
        above = row.above
    }

    #if os(macOS)
    override var selectedWords: TextSelection? {
        let range = text.selectedRange()
        let lines = text.lineRects(of: range).map { convert($0, from: text) }
        guard let first = lines.first, let last = lines.last, let storage = text.textStorage else { return nil }
        let words = TextSystem.withLineBreaks(Typesetter.words(of: storage.attributedSubstring(from: range).skillsWritten))
        return TextSelection(words: words, highlight: storage.highlightChange(of: range), first: first, last: last, focus: text.releasePoint.map { convert($0, from: text) })
    }
    #endif

    override func mark(_ marks: FoundMarks?) { found.mark(marks, in: text) }

    override func rect(of range: NSRange) -> CGRect? {
        found.rect(of: range, in: text).map { convert($0, from: text) }
    }

    override func textOffset(below y: CGFloat) -> Int {
        found.offset(below: convert(CGPoint(x: 0, y: y), to: text).y, in: text)
    }

    override var shownFrame: CGRect { text.frame }

    override func bubbleWidth(_ widest: CGFloat, bubble: ChatBubble) -> CGFloat {
        let fit = ChatBubble.Fit(bubble, text: text.content, widest: widest)
        textWidth = fit.textWidth
        stampRoom = fit.stampBelow
        oneLine = fit.oneLine
        return fit.innerWidth
    }

    override func stampBelow(_ bubble: ChatBubble) -> CGFloat { stampRoom }

    override func isOneLine(_ bubble: ChatBubble) -> Bool { oneLine }

    override func layout(width: CGFloat) -> CGFloat {
        if chatBubble != nil { return layoutInBubble(width: textWidth ?? width) }
        let before = CGSize(width: text.frame.width - 2 * RowTextView.overhang, height: text.frame.height)
        let height = text.height(forWidth: width)
        text.place(CGRect(x: 0, y: 3 + above, width: width, height: height))
        headers.place(in: text)
        if fadesGrowth, before.width == width, before.height > 0, height > before.height + 1 {
            text.fadeIn(below: before.height)
        }
        fadesGrowth = false
        return height + above + Self.room(gapBelow: gapBelow)
    }

    /// The room under prose: a gap to the next row, or the speaker's gap under its last baseline
    /// when it ends the work above a message.
    static func room(gapBelow: Bool) -> CGFloat {
        gapBelow ? 3 + speakerGap - underLastBaseline : gap
    }

    /// How far the last line of prose reaches under its baseline: its room is trimmed to the font's.
    private static let underLastBaseline = -Theme.proseFont.descender

    /// A chat's reply: its text inside its part of the bubble, which the row draws around it.
    private func layoutInBubble(width: CGFloat) -> CGFloat {
        let height = text.height(forWidth: width)
        text.place(CGRect(x: 0, y: 0, width: width, height: height))
        headers.place(in: text)
        fadesGrowth = false
        return height
    }

    override func clearSelection() { text.clearSelection() }
}

/// The language and the copy button in the top of every code box inside a text.
final class CodeHeaders {
    private var headers: [CodeHeader] = []

    func place(in text: RowTextView) {
        let boxes = text.codeBoxes()
        while headers.count < boxes.count {
            let header = CodeHeader()
            text.addSubview(header)
            headers.append(header)
        }
        for (index, header) in headers.enumerated() {
            header.isHidden = index >= boxes.count
            guard index < boxes.count else { continue }
            let box = boxes[index]
            header.show(language: box.language, code: box.code)
            header.place(CGRect(x: box.frame.minX, y: box.frame.minY, width: box.frame.width, height: CodeHeader.height))
        }
    }
}

/// The top of a code box: the language, and a button that copies the code.
final class CodeHeader: FlippedView {
    private static let buttonInset: CGFloat = 4
    static let height = IconButton.side + buttonInset * 2

    private let language = TextLabel(font: Theme.smallMono, color: Theme.mutedForeground)
    private var copyButton: IconButton!
    private var code = ""

    override init(frame: CGRect) {
        super.init(frame: frame)
        addSubview(language)
        copyButton = IconButton(symbol: .copy, tooltip: "Copy code") { [weak self] in self?.copy() }
        copyButton.surface = .secondary
        addSubview(copyButton)
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    func show(language: String, code: String) {
        self.language.string = language.isEmpty ? "text" : language
        self.code = code
    }

    func place(_ frame: CGRect) {
        self.frame = frame
        let lineHeight = scaled(15)
        language.frame = CGRect(x: 14, y: ((Self.height - lineHeight) / 2).rounded(), width: max(0, frame.width - 60), height: lineHeight)
        copyButton.frame = CGRect(x: frame.width - IconButton.side - Self.buttonInset, y: Self.buttonInset, width: IconButton.side, height: IconButton.side)
    }

    /// Only the copy button takes the pointer; the rest lets it through to the code under it,
    /// so a code row scrolls sideways from anywhere in its box.
    #if os(macOS)
    override func hitTest(_ point: NSPoint) -> NSView? {
        guard let hit = super.hitTest(point), hit.isDescendant(of: copyButton) else { return nil }
        return hit
    }
    #else
    override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? {
        guard let hit = super.hitTest(point, with: event), hit.isDescendant(of: copyButton) else { return nil }
        return hit
    }
    #endif

    private func copy() {
        Platform.copy(code)
        copyButton.set(symbol: .check)
        DispatchQueue.main.asyncAfter(deadline: .now() + 1.2) { [weak self] in
            self?.copyButton.set(symbol: .copy)
        }
    }
}

final class CodeRowView: RowView {
    private static let bottomPadding: CGFloat = 12

    private let surface = SurfaceView()
    private let header = CodeHeader()
    private let scroll = SidewaysScrollView()
    /// What scrolls: the code, under room for the header, which stays put over it.
    private let content = FlippedView()
    private let text = RowTextView.make(wraps: false)
    private var found = FoundText()
    private var marks: FoundMarks?
    private var lines = 1
    private var widestLine = 0

    static func height(lines: Int) -> CGFloat {
        boxHeight(lines: lines) + 14
    }

    static func boxHeight(lines: Int) -> CGFloat {
        CodeHeader.height + bodyHeight(lines: lines) + bottomPadding
    }

    private static func bodyHeight(lines: Int) -> CGFloat {
        LineRoom.height(lines: lines, font: Theme.codeFont, lineHeight: Theme.codeLineHeight)
    }

    override init(frame: CGRect) {
        super.init(frame: frame)
        surface.fill = Theme.backgroundSecondary
        surface.stroke = Theme.border
        surface.radius = Radius.lg
        addSubview(surface)
        surface.addSubview(scroll)
        surface.addSubview(header)
        content.addSubview(text)
        text.onSelect = { [weak self] in
            guard let self else { return }
            self.owner?.rowWillSelect(self)
        }
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override func configure(_ row: RowModel) {
        if row.id != rowID { scroll.rewind() }
        super.configure(row)
        let content: CodeContent
        guard case .code(let code) = row.kind else { return }
        content = code
        lines = content.lineCount
        header.show(language: content.language, code: content.code)
        found.show(content.attributed, in: text)
        marks = nil
        widestLine = CodeSize.of(content.code).columns
    }

    /// Only the colours changed; the layout stays.
    func recolor(_ content: CodeContent) {
        found.show(content.attributed, in: text)
        found.mark(marks, in: text)
    }

    override func mark(_ marks: FoundMarks?) {
        self.marks = marks
        found.mark(marks, in: text)
    }

    override func rect(of range: NSRange) -> CGRect? {
        found.rect(of: range, in: text).map { convert($0, from: text) }
    }

    override func textOffset(below y: CGFloat) -> Int {
        found.offset(below: convert(CGPoint(x: 0, y: y), to: text).y, in: text)
    }

    override func layout(width column: CGFloat) -> CGFloat {
        let width = boxWidth(column)
        let bodyHeight = Self.bodyHeight(lines: lines)
        let height = CodeHeader.height + bodyHeight + Self.bottomPadding
        let room = margins(above: 4, below: 10)
        surface.frame = CGRect(x: 0, y: room.above, width: width, height: height)
        header.place(CGRect(x: 0, y: 0, width: width, height: CodeHeader.height))
        scroll.frame = CGRect(x: 0, y: 0, width: width, height: height)
        let advance = Theme.codeFont.letterWidth
        let textWidth = max(width - 28, CGFloat(widestLine) * advance + 8)
        text.sideInset = 14
        text.frame = CGRect(x: 0, y: CodeHeader.height, width: textWidth + 28, height: bodyHeight)
        scroll.setContent(content, size: CGSize(width: textWidth + 28, height: CodeHeader.height + bodyHeight))
        return room.above + height + room.below
    }

    override var shownFrame: CGRect { surface.frame }

    override func clearSelection() { text.clearSelection() }
}

/// A tool call or the agent's thinking: one line, which opens to show the detail.
final class ToolRowView: RowView {
    static let rowHeight: CGFloat = Platform.scale > 1 ? 36 : 28
    /// What the row keeps from a paragraph above it, so that the two are a paragraph apart.
    static let afterProse: CGFloat = 8
    /// The room above and under what an open row shows, in its box.
    private static let detailPadding: CGFloat = 8
    private var above: CGFloat = 0
    /// The room the row's model asks for above it, which a chat's fold trades for its own.
    private var rowAbove: CGFloat = 0
    private let rule = SurfaceView()
    /// When a fold's turn started, at its right, seen while the pointer is over the row. A chat's
    /// fold has none: its answer's bubble says when it was sent.
    private let stamp = TextLabel(font: Theme.smallFont, color: Theme.mutedStrongerForeground)
    /// The least room between a fold's header and its time.
    private static let stampGap: CGFloat = 8
    private var folds = false
    private var underBubble = false
    /// How much closer a chat's fold stands to its answer's bubble right above it. A closed fold
    /// keeps it under its words instead, so that what comes after it stays where it was.
    static let closerToAnswer: CGFloat = 4

    static func height(_ row: RowModel) -> CGFloat {
        if case .fold(let fold) = row.kind, row.atName != nil { return besideNameHeight(open: fold.open) }
        guard !row.gapBelow else { return chatAbove(row) + titleBaseline + ProseRowView.speakerGap }
        guard case .fold = row.kind else { return rowHeight + row.above }
        return rowHeight + row.above + FoldRule.height
    }

    /// Where the title's baseline stands in the row, under the room above it.
    private static let titleBaseline: CGFloat = {
        let box = scaled(18)
        return (1 + (line - box) / 2).rounded() + (box - (titleFont.ascender - titleFont.descender)) / 2 + titleFont.ascender
    }()

    /// The same in a fold beside a member's name. It is whole, as the name's is, so that the two rows
    /// land on pixels alike and their words stay level.
    static let besideNameBaseline = titleBaseline.rounded(.up)

    private static func besideNameHeight(open: Bool) -> CGFloat {
        open ? rowHeight + besideNameBaseline - titleBaseline : MemberRowView.closedFoldHeight
    }

    /// The room above a row in a chat: a fold's words stand where a bubble would, the others keep their own.
    private static func chatAbove(_ row: RowModel) -> CGFloat {
        guard case .fold = row.kind else { return row.above }
        let gap = row.underLine ? 0 : ProseRowView.speakerGap
        return max(0, (gap - titleBaseline + titleFont.capHeight).rounded(.up))
    }

    /// The header reaches past the row's sides by as much room as its icon has above it, so
    /// that what it lights up stands out while the icon lines up with the text.
    static let line = rowHeight - 2
    static let bleed = (line - iconSide) / 2
    static let iconSize = IconSize.md
    static let iconSide = PlatformImage.symbolSide(iconSize)
    /// Where the title starts, after the icon.
    static let titleX = iconSide + 8
    static let chevronSide = PlatformImage.symbolSide(.xs)
    private let header = FlippedView()
    private let highlight = SurfaceView()
    static let titleFont = Theme.proseFont
    /// Digits of one width, so that the words after a running turn's time stay where they are.
    private static let liveFont = PlatformFont.uiDigits(.md)
    private static let targetFont = PlatformFont.monospacedSystemFont(ofSize: TextSize.md.points - 1, weight: .regular)

    private let icon = SymbolView(tint: Theme.mutedStrongerForeground)
    private let title = TextLabel(font: ToolRowView.titleFont, color: Theme.mutedStrongerForeground)
    private let shine = ShimmerLabel.make(ToolRowView.titleFont)
    private let chevron = SymbolView(tint: Theme.mutedStrongerForeground)
    /// How long a call that still runs has been running.
    private let elapsed = TextLabel(font: .uiDigits(.md), color: Theme.mutedStrongerForeground)
    private var startedAt: Double?
    /// The running turn a chat's fold stands for, whose words count its seconds.
    private var live: LiveTurn?
    /// How wide the title may be, set as the row is laid out.
    private var titleRoom: CGFloat = 0
    private var timer: Timer?
    private let detailSurface = SurfaceView()
    private let detail = RowTextView.make()
    private let detailHeaders = CodeHeaders()
    private var parts: [ToolPart] = []
    private var partViews: [ToolPartView] = []
    /// The row the parts were last shown for, whose boxes stay where they were scrolled to.
    private var partsRowID = ""
    private var detailText: (() -> NSAttributedString)?
    private var imageBoxes: [MediaBox] = []
    private var shownImages: [MediaContent] = []
    private var hasDetail = false
    private var loadedDetail = false
    private var running = false
    /// For a group or a fold: whether it is open. Their rows are the core's, not a detail here.
    private var open: Bool?

    override var showsMeta: Bool {
        didSet {
            guard showsMeta != oldValue else { return }
            stamp.fade(to: showsMeta ? 1 : 0, duration: 0.12)
        }
    }

    override init(frame: CGRect) {
        super.init(frame: frame)
        highlight.radius = 6
        rule.fill = Theme.border
        addSubview(rule)
        addSubview(stamp)
        addSubview(header)
        header.addSubview(highlight)
        header.addSubview(icon)
        header.addSubview(title)
        header.addSubview(shine)
        header.addSubview(chevron)
        header.addSubview(elapsed)

        detailSurface.fill = Theme.backgroundSecondary
        detailSurface.radius = 8
        detailSurface.clipsContent()
        detailSurface.isHidden = true
        addSubview(detailSurface)
        detailSurface.addSubview(detail)
        detail.onSelect = { [weak self] in
            guard let self else { return }
            self.owner?.rowWillSelect(self)
        }
        detail.onThreadLink = { [weak self] link in self?.owner?.openThreadLink(link) }
        detail.onQuoteLink = { [weak self] quote in self?.owner?.openQuoteLink(quote) }
        detail.onFileLink = { [weak self] link in self?.owner?.openFileLink(link, botID: self?.chatBubble?.member?.botID) }
        header.onHover = { [weak self] point in
            guard let self else { return }
            self.highlight.fill = point != nil && self.hasDetail ? Theme.backgroundAccentLarger : .clear
        }
        header.onPress = { [weak self] _ in
            guard let self, self.hasDetail else { return }
            guard self.open == nil else {
                self.owner?.toggleRow(id: self.rowID)
                return
            }
            self.owner?.rowToggledExpansion(id: self.rowID)
        }
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    deinit { timer?.invalidate() }

    override func configure(_ row: RowModel) {
        super.configure(row)
        loadedDetail = false
        highlight.fill = .clear
        open = nil
        startedAt = nil
        live = nil
        folds = false
        shownImages = []
        parts = []
        switch row.kind {
        case .tool(let tool):
            icon.show(tool.symbol, size: Self.iconSize)
            // A call whose server is out of reach has no start: it may not run anymore.
            running = tool.status == .running && tool.startedAt != nil
            startedAt = tool.startedAt
            if tool.asked.isEmpty {
                setTitle(tool.verb, target: tool.target, failed: tool.status == .failed)
            } else {
                setTitle(questions: tool.verb, answer: tool.target, skipped: tool.status == .failed)
            }
            hasDetail = tool.hasDetail
            detailText = { tool.answers() }
            parts = tool.parts
            shownImages = tool.images
        case .thinking(let thought, _):
            icon.show(.brain, size: Self.iconSize)
            running = false
            setTitle("Thought")
            hasDetail = thought.length > 0
            detailText = { thought }
        case .group(let group):
            icon.show(ToolContent.symbol(for: group.icon), size: Self.iconSize)
            running = group.running
            startedAt = group.startedAt
            setTitle(group.title, target: group.target, failed: group.failed)
            hasDetail = true
            detailText = nil
            open = group.open
        case .fold(let fold):
            folds = true
            stamp.string = Time.stamp(fold.at)
            live = fold.live
            running = fold.live.map { !$0.waits } ?? false
            setTitle(fold.live?.label ?? fold.label)
            hasDetail = true
            detailText = nil
            open = fold.open
        default:
            break
        }
        rowAbove = row.above
        underBubble = row.underBubble
        icon.isHidden = folds
        stamp.opacity = showsMeta ? 1 : 0
        shine.sweeps = running
        keepTime()
    }

    /// Counts the seconds of a call or a turn that still runs, for as long as the row is on screen.
    private func keepTime() {
        timer?.invalidate()
        timer = nil
        elapsed.isHidden = startedAt == nil
        if let live, live.since != nil, !live.waits {
            timer = Time.everySecond { [weak self] timer in
                guard let self, self.superview != nil else { return timer.invalidate() }
                self.setTitle(live.label)
                self.fitTitle()
                self.fitHeader()
            }
            return
        }
        guard let startedAt else { return }
        elapsed.string = Time.elapsed(since: startedAt)
        timer = Time.everySecond { [weak self] timer in
            guard let self, self.superview != nil else { return timer.invalidate() }
            self.elapsed.string = Time.elapsed(since: startedAt)
            self.fitHeader()
        }
    }

    /// A running call's title is all muted, so the band shows on every part of it.
    private func setTitle(_ words: String, target: String = "", failed: Bool = false) {
        let text = NSMutableAttributedString(
            string: target.isEmpty ? words : words + " ",
            attributes: [.font: live == nil ? Self.titleFont : Self.liveFont, .foregroundColor: Theme.mutedStrongerForeground]
        )
        let targetColor = failed ? Theme.destructive : running ? Theme.mutedStrongerForeground : Theme.mutedForeground
        text.append(NSAttributedString(string: target, attributes: [.font: Self.targetFont, .foregroundColor: targetColor]))
        show(text)
    }

    /// The questions muted and their answers in the text's own colour, which stand out.
    private func setTitle(questions: String, answer: String, skipped: Bool) {
        let text = NSMutableAttributedString(
            string: answer.isEmpty ? questions : questions + "  ",
            attributes: [.font: Self.titleFont, .foregroundColor: Theme.mutedStrongerForeground]
        )
        let answerColor = skipped ? Theme.mutedForeground : Theme.foreground
        text.append(NSAttributedString(string: answer, attributes: [.font: Self.titleFont, .foregroundColor: answerColor]))
        show(text)
    }

    private func show(_ text: NSMutableAttributedString) {
        // Without this a title too long for the row wraps, and loses its last words unseen.
        let cut = NSMutableParagraphStyle()
        cut.lineBreakMode = .byTruncatingTail
        text.addAttribute(.paragraphStyle, value: cut, range: NSRange(location: 0, length: text.length))
        title.attributed = text
        title.breaks = .byTruncatingTail
        guard running else { return }
        text.addAttribute(.foregroundColor, value: Theme.foreground, range: NSRange(location: 0, length: text.length))
        shine.attributed = text
        shine.breaks = .byTruncatingTail
    }

    override func layout(width: CGFloat) -> CGFloat {
        // Whether the rows are a chat's is read here and not when the row is configured: a
        // transcript can take a chat's rows a moment before it learns that they are a chat's.
        let chat = owner?.chat == true
        // In a chat the fold stands under the answer, which needs no rule apart from it, and its
        // answer's bubble says when it was sent.
        rule.isHidden = !folds || chat
        stamp.isHidden = !folds || !Platform.hoverReveals || chat
        let chatFold = folds && chat
        let expanded = open == nil && hasDetail && (owner?.isExpanded(id: rowID) ?? false)
        // The rows of an open group stand in from the group's own.
        // A chat's fold under an answer starts its words where the bubble's text does; the Mac's
        // field draws them a little in from its side.
        let wordsIn = (title.natural.width - title.attributed.size().width) / 2
        let besideName = chatFold ? atName.map(MemberRowView.besideName) : nil
        let inset: CGFloat = nested ? 24 : chatFold ? (besideName ?? ChatBubble.padding) - wordsIn : 0
        let width = width - inset
        let bleed = Self.bleed
        let middle = { (height: CGFloat) in (1 + (Self.line - height) / 2).rounded() }
        let timeWidth: CGFloat = startedAt == nil ? 0 : scaled(66)
        titleRoom = max(0, width - (live == nil ? 60 + timeWidth : Self.chevronSide + 2))
        // A fold heads its turn, so its words start where the icons of the turn's work do.
        title.frame = CGRect(x: folds ? bleed : bleed + Self.titleX, y: middle(scaled(18)), width: 0, height: scaled(18))
        fitTitle()
        let baseline = title.frame.minY + title.baselineFromTop
        // In a chat a fold's words stand as far below its answer's bubble as the working line's do,
        // and right under a line, where a bubble would.
        let chatAbove = (underLine ? 0 : ProseRowView.speakerGap) - baseline + Self.titleFont.capHeight
        let closer = chatFold && underBubble ? Self.closerToAnswer : 0
        above = besideName != nil ? Self.besideNameBaseline - baseline : chatFold ? max(0, chatAbove.rounded(.up) - closer) : rowAbove
        header.frame = CGRect(x: inset - bleed, y: above, width: header.frame.width, height: Self.rowHeight)
        icon.frame = CGRect(x: bleed, y: middle(Self.iconSide), width: Self.iconSide, height: Self.iconSide)
        chevron.isHidden = !hasDetail
        chevron.show(open ?? expanded ? .chevronDown : .chevronRight, size: .xs)
        chevron.frame.origin.y = middle(Self.chevronSide)
        let elapsedX = hasDetail ? chevron.frame.maxX + 6 : title.frame.maxX + 2
        elapsed.frame = CGRect(x: elapsedX, y: middle(scaled(18)), width: 0, height: scaled(18))
        fitHeader()

        detailSurface.isHidden = !expanded
        rule.frame = CGRect(x: 0, y: Self.rowHeight + above + FoldRule.gap, width: width, height: 1)
        let stampWidth = stamp.natural.width
        let stampX = max(width - stampWidth, header.frame.maxX + Self.stampGap)
        stamp.frame = CGRect(x: stampX, y: above + middle(scaled(16)), width: stampWidth, height: scaled(16))
        guard besideName == nil else { return Self.besideNameHeight(open: open == true) }
        // The end of a turn's work in a chat keeps the gap under its words, as far as the next
        // speaker's bubble stands from one above it.
        let gap = gapBelow ? ProseRowView.speakerGap + closer : 0
        guard !gapBelow || expanded else { return above + baseline + gap }
        let closedCloser = open == false ? closer : 0
        guard expanded else { return Self.rowHeight + above + closedCloser + (rule.isHidden ? 0 : FoldRule.height) }
        if !loadedDetail {
            detail.content = detailText?() ?? NSAttributedString()
            detail.describeThreads { [weak self] in self?.owner?.summary(of: $0) }
            showParts()
            showImages()
            loadedDetail = true
        }
        // The box starts where the title's words do.
        let detailX = Self.titleX + wordsIn.rounded()
        let inner = width - detailX - 24
        let textHeight = detail.content.length > 0 ? detail.height(forWidth: inner) : 0
        let padding = Self.detailPadding
        detail.place(CGRect(x: 12, y: padding, width: inner, height: textHeight))
        detailHeaders.place(in: detail)
        var bottom = padding + textHeight
        var top: CGFloat = 0
        for (index, view) in partViews.enumerated() {
            let height = view.layout(width: width - detailX, open: owner?.isExpanded(id: partID(index)) ?? false)
            view.frame = CGRect(x: 0, y: top, width: width - detailX, height: height)
            top += height
        }
        // A part keeps its own room above and under it.
        if !partViews.isEmpty { bottom = top - padding }
        for (box, image) in zip(imageBoxes, shownImages) {
            let size = image.box(width: inner)
            let top = bottom > padding ? bottom + 10 : bottom
            box.frame = CGRect(x: 12, y: top, width: size.width, height: size.height)
            bottom = top + size.height
        }
        let detailHeight = bottom - padding
        detailSurface.frame = CGRect(x: inset + detailX, y: Self.rowHeight + above + 3, width: width - detailX, height: detailHeight + 2 * padding)
        return Self.rowHeight + above + 3 + detailHeight + 2 * padding + (gapBelow ? gap : 6)
    }

    override func clearSelection() {
        detail.clearSelection()
        partViews.forEach { $0.clearSelection() }
    }

    private func partID(_ index: Int) -> String { "\(rowID)/part/\(index)" }

    private func showParts() {
        while partViews.count > parts.count { partViews.removeLast().removeFromSuperview() }
        while partViews.count < parts.count { addPartView() }
        let fresh = partsRowID != rowID
        partsRowID = rowID
        for (view, part) in zip(partViews, parts) {
            view.show(part, follows: running, fresh: fresh)
        }
    }

    private func addPartView() {
        let view = ToolPartView()
        let index = partViews.count
        view.onSelect = { [weak self, weak view] in
            guard let self else { return }
            self.owner?.rowWillSelect(self)
            for other in self.partViews where other !== view { other.clearSelection() }
        }
        view.onToggle = { [weak self] in
            guard let self else { return }
            self.owner?.partToggled(id: self.partID(index), rowID: self.rowID)
        }
        partViews.append(view)
        detailSurface.addSubview(view)
    }

    /// A box for each image its result showed the agent, under the text.
    private func showImages() {
        while imageBoxes.count > shownImages.count { imageBoxes.removeLast().removeFromSuperview() }
        while imageBoxes.count < shownImages.count {
            let box = MediaBox()
            box.radius = Radius.sm
            imageBoxes.append(box)
            detailSurface.addSubview(box)
        }
        for (box, image) in zip(imageBoxes, shownImages) {
            box.show(image, owner: owner)
        }
    }

    /// What its line says, which the demo driver finds it by.
    var words: String { title.attributed.string }

    /// Opens or closes it, as a press on its line does.
    func press() { header.onPress?(.zero) }

    /// The title is as wide as its words, as far as they fit, with the chevron after it.
    private func fitTitle() {
        title.frame.size.width = min(title.naturalWidth + 4, titleRoom)
        shine.frame = title.frame
        chevron.frame = CGRect(x: title.frame.maxX + 2, y: chevron.frame.minY, width: Self.chevronSide, height: Self.chevronSide)
    }

    /// The header ends as far past the last thing on it as it starts before the icon, and a point
    /// further past the chevron, whose 9 points are drawn in the middle of its frame.
    private func fitHeader() {
        elapsed.frame.size.width = elapsed.isHidden ? 0 : elapsed.natural.width
        let end = !elapsed.isHidden ? elapsed.frame.maxX : hasDetail ? chevron.frame.midX + 5.5 : title.frame.maxX
        header.frame.size.width = (end + Self.bleed).rounded()
        highlight.frame = CGRect(x: 0, y: 1, width: header.frame.width, height: Self.line)
    }
}

/// An error on its tint with its sign before it: the transcript's error row, and a program's
/// errors under it.
final class ErrorBox {
    /// The room beside the text, and the room above and under it.
    static let textInset: CGFloat = 36 + 14
    static let padding: CGFloat = 20

    let text = RowTextView.make()
    private let surface = SurfaceView()
    private let icon = SymbolView(.circleAlert, size: .md, tint: Theme.destructive)

    init(in view: PlatformView) {
        surface.fill = Theme.destructiveTint
        surface.radius = Radius.lg
        view.addSubview(surface)
        surface.addSubview(icon)
        surface.addSubview(text)
    }

    static func message(_ text: String) -> NSAttributedString {
        Typesetter.plain(text, color: Theme.destructive, size: .sm)
    }

    static func height(_ message: NSAttributedString, width: CGFloat) -> CGFloat {
        TextMeasure.height(of: message, width: width - textInset) + padding
    }

    var isHidden: Bool {
        get { surface.isHidden }
        set { surface.isHidden = newValue }
    }

    /// Lays the box out from `y`, as wide as `width`, with `under` more room under its text: its
    /// height.
    func layout(y: CGFloat, width: CGFloat, under: CGFloat = 0) -> CGFloat {
        let inner = width - Self.textInset
        let height = text.height(forWidth: inner)
        surface.frame = CGRect(x: 0, y: y, width: width, height: height + Self.padding + under)
        icon.frame = CGRect(x: 12, y: 10, width: PlatformImage.symbolSide(.md), height: 18)
        text.place(CGRect(x: Self.textStart, y: 10, width: inner, height: height))
        return height + Self.padding + under
    }

    /// Where the text starts in the box.
    static let textStart: CGFloat = 36

    /// Puts `view` in the box, over its tint.
    func add(_ view: PlatformView) {
        surface.addSubview(view)
    }
}

final class ErrorRowView: RowView {
    static let textInset = ErrorBox.textInset
    /// The room the sign-in button takes under the text: the gap above it and its height.
    private static let buttonRoom = 10 + RowButton.metrics.height

    /// The box's height, besides its text, and the room above and under it.
    static func padding(signIn: String?) -> CGFloat {
        ErrorBox.padding + 14 + (signIn == nil ? 0 : buttonRoom)
    }

    private lazy var box = ErrorBox(in: self)
    private var found = FoundText()
    private var signIn: String?
    private var signInButton: RowButton!

    override init(frame: CGRect) {
        super.init(frame: frame)
        box.text.onSelect = { [weak self] in
            guard let self else { return }
            self.owner?.rowWillSelect(self)
        }
        signInButton = RowButton(
            title: "Sign In Again",
            tooltip: "Sign the agent's account in again",
            radius: RowButton.metrics.radius,
            solid: true,
            insets: PlatformEdgeInsets(top: 0, left: 0, bottom: 0, right: 0)
        ) { [weak self] in
            guard let self, let signIn = self.signIn else { return }
            self.owner?.signIn(accountID: signIn)
        }
        box.add(signInButton)
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override func configure(_ row: RowModel) {
        super.configure(row)
        guard case .error(let message, let signIn) = row.kind else { return }
        found.show(message, in: box.text)
        self.signIn = signIn
        signInButton.isHidden = signIn == nil
        signInButton.dim()
    }

    override func mark(_ marks: FoundMarks?) { found.mark(marks, in: box.text) }

    override func rect(of range: NSRange) -> CGRect? {
        found.rect(of: range, in: box.text).map { convert($0, from: box.text) }
    }

    override func textOffset(below y: CGFloat) -> Int {
        found.offset(below: convert(CGPoint(x: 0, y: y), to: box.text).y, in: box.text)
    }

    override func layout(width: CGFloat) -> CGFloat {
        let under = signIn == nil ? 0 : Self.buttonRoom
        let height = box.layout(y: 4, width: width, under: under)
        let button = RowButton.metrics.height
        signInButton.frame = CGRect(x: ErrorBox.textStart, y: height - ErrorBox.padding / 2 - button, width: signInButton.width, height: button)
        return height + 14
    }

    override func clearSelection() { box.text.clearSelection() }
}

/// What a turn changed: how many files and lines, and the files under their folders. A click on
/// a file opens what the turn changed in it in a tab of the panel.
final class ChangesRowView: RowView {
    fileprivate static let headHeight: CGFloat = scaled(40)
    /// An entry's light is 2pt shorter than the entry, with this size's corners.
    #if os(macOS)
    fileprivate static let highlight = ControlSize.small
    fileprivate static let entryHeight = highlight.height + 2
    #else
    fileprivate static let highlight = ControlSize.regular
    fileprivate static let entryHeight = highlight.height
    #endif
    private static let topMargin: CGFloat = 12
    private static let bottomPadding: CGFloat = 6
    private static let radius = Radius.lg
    /// The button's highlight is this far from the top and the right, so that its words end as far
    /// from the edge as the title starts.
    private static let buttonMargin = 14 - RowButton.padding

    private let surface = SurfaceView()
    private let list = ChangesListView()
    private var openButton: RowButton!

    static func height(entries: Int) -> CGFloat {
        topMargin + headHeight + CGFloat(entries) * entryHeight + bottomPadding + 14
    }

    override init(frame: CGRect) {
        super.init(frame: frame)
        surface.fill = Theme.backgroundSecondary
        surface.stroke = Theme.border
        surface.radius = Self.radius
        addSubview(surface)
        surface.addSubview(list)
        openButton = RowButton(
            title: "Open Diff",
            tooltip: "Show what this turn changed",
            radius: Self.radius - Self.buttonMargin,
            hover: Theme.backgroundSecondaryAccent,
            insets: PlatformEdgeInsets(top: Self.buttonMargin, left: 2, bottom: Self.buttonMargin, right: Self.buttonMargin)
        ) { [weak self] in
            guard let self else { return }
            self.owner?.openDiff(turn: self.itemID, path: nil)
        }
        surface.addSubview(openButton)
        list.onClick = { [weak self] entry in
            guard let self else { return }
            guard entry.folder else {
                self.owner?.openDiff(turn: self.itemID, path: entry.path)
                return
            }
            self.owner?.toggleFolder(id: entry.id, rowID: self.rowID)
        }
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override func configure(_ row: RowModel) {
        super.configure(row)
        guard case .changes(let content) = row.kind else { return }
        list.content = content
        openButton.dim()
    }

    override func mark(_ marks: FoundMarks?) { list.marks = marks }

    override func rect(of range: NSRange) -> CGRect? {
        guard let entries = list.content?.entries else { return nil }
        var start = 0
        for (index, entry) in entries.enumerated() {
            let end = start + entry.name.length
            if range.location <= end {
                let y = Self.topMargin + Self.headHeight + CGFloat(index) * Self.entryHeight
                return CGRect(x: 0, y: y, width: bounds.width, height: Self.entryHeight)
            }
            start = end + 1
        }
        return nil
    }

    override func layout(width: CGFloat) -> CGFloat {
        let entries = list.content?.entries.count ?? 0
        let height = Self.headHeight + CGFloat(entries) * Self.entryHeight + Self.bottomPadding
        surface.frame = CGRect(x: 0, y: Self.topMargin, width: width, height: height)
        list.frame = CGRect(x: 0, y: 0, width: width, height: height)
        openButton.frame = CGRect(x: width - openButton.width, y: 0, width: openButton.width, height: Self.headHeight)
        return height + Self.topMargin + 14
    }

    /// Draws the head and the entries, and lights the entry under the pointer.
    private final class ChangesListView: FlippedView {
        var content: ChangesContent? {
            didSet {
                hovered = nil
                redraw()
            }
        }
        var marks: FoundMarks? {
            didSet {
                guard marks != oldValue else { return }
                redraw()
            }
        }
        var onClick: ((ChangesContent.Entry) -> Void)?
        private var hovered: Int?
        private let headHeight = ChangesRowView.headHeight
        private let entryHeight = ChangesRowView.entryHeight
        private let highlight = ChangesRowView.highlight

        override init(frame: CGRect) {
            super.init(frame: frame)
            onPress = { [weak self] point in
                guard let self, let content = self.content, let index = self.entry(at: point) else { return }
                self.onClick?(content.entries[index])
            }
            onHover = { [weak self] point in
                guard let self else { return }
                self.light(point.flatMap { self.entry(at: $0) })
            }
        }

        required init?(coder: NSCoder) { fatalError("not used") }

        override func draw(_ dirtyRect: CGRect) {
            guard let content else { return }
            let titleSize = content.title.size()
            content.title.draw(at: CGPoint(x: 14, y: ((headHeight - titleSize.height) / 2).rounded()))
            let found = marks?.split(content.entries.map { $0.name.length })
            for (index, entry) in content.entries.enumerated() {
                let row = CGRect(x: 0, y: headHeight + CGFloat(index) * entryHeight, width: bounds.width, height: entryHeight)
                guard row.intersects(dirtyRect) else { continue }
                var x = 12 + CGFloat(entry.depth) * 16
                if hovered == index {
                    let start = (entry.folder ? x : x + 16) - 6
                    let light = CGRect(x: start, y: row.minY + 1, width: row.maxX - 6 - start, height: entryHeight - 2)
                    Theme.backgroundSecondaryAccent.setFill()
                    RoundedBox.fill(light, radius: highlight.radius)
                }
                if entry.folder {
                    let chevron = CGRect(x: x, y: row.minY, width: 12, height: row.height)
                    TintedSymbol.draw(entry.open ? .chevronDown : .chevronRight, size: .xs, color: Theme.mutedStrongerForeground, in: chevron)
                }
                x += 16
                let symbol: Symbol = entry.folder ? .folder : FileSymbol.symbol(for: entry.path)
                TintedSymbol.draw(symbol, size: .sm, color: Theme.mutedForeground, in: CGRect(x: x, y: row.minY, width: 16, height: row.height))
                x += 24
                let counts = entry.counts.size()
                let countsX = bounds.width - 14 - counts.width
                entry.counts.draw(at: CGPoint(x: countsX, y: row.minY + ((row.height - counts.height) / 2).rounded()))
                let height = ceil(entry.name.size().height)
                let name = CGRect(x: x, y: row.minY + ((row.height - height) / 2).rounded(), width: max(0, countsX - 12 - x), height: height)
                FoundLabel.draw(entry.name, found: found?[index] ?? [], in: name)
            }
        }

        private func entry(at point: CGPoint) -> Int? {
            guard let content, point.y >= headHeight else { return nil }
            let index = Int((point.y - headHeight) / entryHeight)
            return index < content.entries.count ? index : nil
        }

        override func takesPress(at point: CGPoint) -> Bool {
            entry(at: point) != nil
        }

        private func light(_ index: Int?) {
            guard index != hovered else { return }
            hovered = index
            redraw()
        }
    }
}

/// Closes a turn: ways to copy the reply, answer it and fork the thread after it, and when it ended.
final class TurnEndRowView: RowView {
    static let roomBelow: CGFloat = 10
    static let height = MessageMeta.height + roomBelow

    private let meta = MessageMeta(trailing: false, tooltip: "Copy reply")

    override var showsMeta: Bool {
        didSet { meta.shown = showsMeta }
    }

    override init(frame: CGRect) {
        super.init(frame: frame)
        addSubview(meta)
        meta.onCopy = { [weak self] in
            guard let self else { return }
            self.owner?.copyReply(endingAt: self.rowID)
        }
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override func configure(_ row: RowModel) {
        super.configure(row)
        guard case .turnEnd(let end) = row.kind else { return }
        meta.onReply = owner?.quotesReplies == true ? { [weak self] in
            guard let self else { return }
            self.owner?.reply(to: self.rowID)
        } : nil
        meta.onFork = owner?.forksReplies == true ? { [weak self] in
            guard let self else { return }
            self.owner?.fork(after: self.itemID)
        } : nil
        meta.show(end.stamp)
    }

    override func layout(width: CGFloat) -> CGFloat {
        meta.frame = CGRect(x: 0, y: 0, width: width, height: MessageMeta.height)
        return Self.height
    }
}

/// An agent the thread's agent started, or what it was told of one: its avatar, its title and word,
/// then what it runs on and does or said, and how long it worked. A click opens it: its thread, or
/// what it did, or the chat of the bot that answered. In the card of an open group it lies on the card.
final class AgentRowView: RowView {
    static let rowHeight = scaled(50)
    private static let avatarGap = scaled(10)
    /// How far a row in a group's card stands in from the card's sides.
    private static let cardPadding = scaled(8)
    /// How far the light reaches past the row's sides, so that the avatar lines up with the text.
    private static let bleed = scaled(6)
    /// How far the light stands in from the row's top and bottom, half the room between two lights.
    private static let lightGap: CGFloat = 2
    /// How far in from the card's border a row in it lights, on every side.
    private static let cardLight = scaled(4)
    /// The room above a group's card and under it, which its border stands in from by what the
    /// light leaves at the card's ends.
    private static let cardAbove = scaled(4) + cardLight - lightGap
    private static let cardBelow = scaled(10) + cardLight - lightGap

    static func height(_ content: AgentContent) -> CGFloat {
        rowHeight + (content.card == .first ? cardAbove : 0) + (content.card == .last ? cardBelow : 0)
    }

    /// In a chat, outside a fold, the row lines up with the bubbles: it is as wide as theirs, its
    /// light is their box, and what it shows stands in as far as their text.
    static func linesUp(_ row: RowView) -> Bool { row.owner?.chat == true && !row.inFold }

    /// Holds the card, of which it shows only the row's own part.
    private let cardClip = FlippedView()
    private let card = SurfaceView()
    private let highlight = SurfaceView()
    private let avatar = AgentAvatarView()
    private let title = TextLabel(font: .ui(.sm, weight: .medium), color: Theme.foreground)
    private let role = TextLabel(font: .ui(.xs), color: Theme.mutedStrongerForeground)
    private let label = TextLabel(font: .ui(.xs, weight: .medium), color: Theme.mutedForeground)
    private let line = TextLabel(font: .ui(.xs), color: Theme.mutedForeground)
    private let time = TextLabel(font: .uiDigits(.xs), color: Theme.mutedStrongerForeground)
    private let chevron = SymbolView(tint: Theme.mutedStrongerForeground)
    private var content: AgentContent?
    private var above: CGFloat = 0
    private var timer: Timer?

    override init(frame: CGRect) {
        super.init(frame: frame)
        card.fill = Theme.card
        card.stroke = Theme.borderCard
        card.radius = Radius.lg
        highlight.radius = Radius.md
        cardClip.addSubview(card)
        [cardClip, highlight, avatar, title, role, label, line, time, chevron].forEach { addSubview($0) }
        #if os(macOS)
        cardClip.wantsLayer = true
        cardClip.layer?.masksToBounds = true
        #else
        cardClip.clipsToBounds = true
        #endif
        onHover = { [weak self] point in
            guard let self, self.content?.opens == true else { return }
            // A row of a card lights in the card's own accent, inside the card's border.
            let light = self.content?.card == nil ? Theme.backgroundAccentLarger : Theme.cardAccent
            self.highlight.fill = point != nil ? light : .clear
        }
        onPress = { [weak self] _ in
            guard let self, let content = self.content, content.opens else { return }
            if let bot = content.bot { return self.owner?.openBot(id: bot.botID) ?? () }
            if let thread = content.thread, let server = content.serverID { return self.owner?.openThread(id: thread, on: server) ?? () }
            if let thread = content.thread { return self.owner?.openThread(id: thread) ?? () }
            self.owner?.openAgent(itemID: self.itemID)
        }
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    deinit { timer?.invalidate() }

    override func configure(_ row: RowModel) {
        super.configure(row)
        guard case .agent(let content) = row.kind else { return }
        self.content = content
        above = row.above
        highlight.fill = .clear
        avatar.agent = content.agent
        avatar.state = content.state
        avatar.bot = content.bot
        cardClip.isHidden = content.card == nil
        title.string = content.title
        role.string = content.role ?? ""
        role.isHidden = content.role == nil
        label.string = content.label
        label.color = content.state.flagged ? content.state.platformColor : Theme.mutedForeground
        label.isHidden = !content.flagged
        line.attributed = content.line(font: .ui(.xs), color: content.state == .failed ? Theme.destructive : Theme.mutedForeground)
        chevron.show(.chevronRight, size: .xs)
        chevron.isHidden = !content.opens
        keepTime()
    }

    /// Counts the seconds of an agent that works, for as long as the row is on screen.
    private func keepTime() {
        timer?.invalidate()
        timer = nil
        guard let content else { return }
        if let at = content.at {
            time.string = Time.stamp(at)
            return
        }
        guard [.working, .waiting].contains(content.state) else {
            time.string = content.durationMs.map { Time.duration(milliseconds: $0) } ?? ""
            return
        }
        time.string = Time.elapsed(since: content.startedAt)
        timer = Time.everySecond { [weak self] timer in
            guard let self, self.superview != nil else { return timer.invalidate() }
            self.time.string = Time.elapsed(since: content.startedAt)
            self.layoutNow()
        }
    }

    override func layoutNow() {
        _ = layout(width: bounds.width)
    }

    override func layout(width: CGFloat) -> CGFloat {
        guard let content else { return Self.rowHeight }
        let height = Self.rowHeight
        let place = content.card
        let linesUp = Self.linesUp(self)
        let span = linesUp ? boxWidth(width) : width
        let inset = place != nil ? Self.cardPadding : linesUp ? ChatBubble.padding : 0
        let cardY = place == .first ? Self.cardAbove : 0
        let y = above + cardY
        // A card's rows are one card: each draws the part of it that is its own.
        let overhang = Radius.lg + 1
        let ends = Self.cardLight - Self.lightGap
        let top: CGFloat = place == .first ? cardY - ends : -overhang
        let bottom: CGFloat = place == .last ? cardY + height + ends : cardY + height + overhang
        cardClip.frame = CGRect(x: 0, y: above, width: span, height: Self.height(content))
        card.frame = CGRect(x: 0, y: top, width: span, height: bottom - top)
        // In a card the light keeps as far from the card's border as from the next row's light.
        let lit = place != nil ? Self.cardLight : linesUp ? 0 : -Self.bleed
        highlight.frame = CGRect(x: lit, y: y + Self.lightGap, width: span - lit * 2, height: height - Self.lightGap * 2)
        let side = AgentAvatarDrawing.side
        avatar.frame = CGRect(x: inset, y: y + ((height - side) / 2).rounded(), width: side, height: side)
        let textX = inset + side + Self.avatarGap
        let right = span - inset
        let chevronSide = PlatformImage.symbolSide(.xs)
        chevron.frame = CGRect(x: right - chevronSide, y: y + ((height - chevronSide) / 2).rounded(), width: chevronSide, height: chevronSide)
        let timeWidth = time.string.isEmpty ? 0 : time.naturalWidth + 4
        let timeY = y + ((height - scaled(16)) / 2).rounded()
        time.frame = CGRect(x: chevron.frame.minX - 6 - timeWidth, y: timeY, width: timeWidth, height: scaled(16))
        let room = time.frame.minX - 12 - textX
        let lineHeight = scaled(18)
        let titleY = y + (height / 2 - lineHeight + 1).rounded()
        var x = textX
        for (view, gap) in [(title, CGFloat(6)), (role, 6), (label, 0)] where !view.isHidden {
            let width = min(view.naturalWidth + 4, max(0, textX + room - x))
            view.frame = CGRect(x: x, y: titleY, width: width, height: lineHeight)
            x += width + gap
        }
        line.frame = CGRect(x: textX, y: y + (height / 2 + 1).rounded(), width: max(0, room), height: scaled(16))
        return above + Self.height(content)
    }
}

/// Agents started one after the other: their avatars side by side, how many and how they are
/// doing, and how long they have worked. A click opens it into a card of their rows.
final class AgentsRowView: RowView {
    private static let bleed = scaled(6)
    private static let step = AgentAvatarDrawing.step(AgentAvatarDrawing.side)

    private let highlight = SurfaceView()
    private var avatars: [AgentAvatarView] = []
    private let title = TextLabel(font: .ui(.sm, weight: .semibold), color: Theme.foreground)
    private let summary = TextLabel(font: .ui(.xs), color: Theme.mutedForeground)
    private let time = TextLabel(font: .uiDigits(.xs), color: Theme.mutedStrongerForeground)
    private let chevron = SymbolView(tint: Theme.mutedStrongerForeground)
    private var content: AgentsContent?
    private var above: CGFloat = 0
    private var timer: Timer?

    override init(frame: CGRect) {
        super.init(frame: frame)
        highlight.radius = Radius.md
        [highlight, title, summary, time, chevron].forEach { addSubview($0) }
        onHover = { [weak self] point in
            guard let self else { return }
            self.highlight.fill = point != nil ? Theme.backgroundAccentLarger : .clear
        }
        onPress = { [weak self] _ in
            guard let self else { return }
            self.owner?.toggleRow(id: self.rowID)
        }
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    deinit { timer?.invalidate() }

    override func configure(_ row: RowModel) {
        super.configure(row)
        guard case .agents(let content) = row.kind else { return }
        self.content = content
        above = row.above
        highlight.fill = .clear
        showAvatars(content)
        title.string = content.title
        summary.attributed = Self.summary(content.summary)
        chevron.show(content.open ? .chevronDown : .chevronRight, size: .xs)
        keepTime()
    }

    /// Keeps the avatars it has, which redraw only what changed, while there are as many.
    private func showAvatars(_ content: AgentsContent) {
        let count = content.avatars.count + (content.more > 0 ? 1 : 0)
        if avatars.count != count {
            avatars.forEach { $0.removeFromSuperview() }
            avatars = (0..<count).map { _ in AgentAvatarView() }
            // The first lies over the second, so it is added last.
            avatars.reversed().forEach { addSubview($0) }
        }
        for (index, avatar) in content.avatars.enumerated() {
            let view = avatars[index]
            view.agent = avatar.agent
            // Side by side they leave how they are doing to the summary.
            view.state = content.avatars.count > 1 ? nil : avatar.state
            view.cut = index > 0
            view.more = false
        }
        guard content.more > 0, let view = avatars.last else { return }
        view.agent = nil
        view.state = nil
        view.more = true
        view.cut = !content.avatars.isEmpty
    }

    /// Each count in its state's colour, between muted dots.
    private static func summary(_ counts: [(text: String, state: AgentState)]) -> NSAttributedString {
        let text = NSMutableAttributedString()
        for (index, count) in counts.enumerated() {
            if index > 0 {
                text.append(NSAttributedString(string: " · ", attributes: [.font: PlatformFont.ui(.xs), .foregroundColor: Theme.mutedStrongerForeground]))
            }
            text.append(NSAttributedString(string: count.text, attributes: [.font: PlatformFont.ui(.xs), .foregroundColor: count.state.platformColor]))
        }
        return text
    }

    private func keepTime() {
        timer?.invalidate()
        timer = nil
        guard let content else { return }
        guard let startedAt = content.startedAt else {
            time.string = content.durationMs.map { Time.duration(milliseconds: $0) } ?? ""
            return
        }
        time.string = Time.elapsed(since: startedAt)
        timer = Time.everySecond { [weak self] timer in
            guard let self, self.superview != nil else { return timer.invalidate() }
            self.time.string = Time.elapsed(since: startedAt)
            self.layoutNow()
        }
    }

    override func layoutNow() {
        _ = layout(width: bounds.width)
    }

    override func layout(width: CGFloat) -> CGFloat {
        let height = AgentRowView.rowHeight
        let side = AgentAvatarDrawing.side
        let linesUp = AgentRowView.linesUp(self)
        let span = linesUp ? boxWidth(width) : width
        let inset = linesUp ? ChatBubble.padding : 0
        let lit = linesUp ? 0 : -Self.bleed
        let top = above
        highlight.frame = CGRect(x: lit, y: top + 2, width: span - lit * 2, height: height - 4)
        let y = top + ((height - side) / 2).rounded()
        for (index, avatar) in avatars.enumerated() {
            avatar.frame = CGRect(x: inset + CGFloat(index) * Self.step, y: y, width: side, height: side)
        }
        let end = avatars.last.map { $0.frame.maxX } ?? inset
        let textX = end + scaled(10)
        let chevronSide = PlatformImage.symbolSide(.xs)
        chevron.frame = CGRect(x: span - inset - chevronSide, y: top + ((height - chevronSide) / 2).rounded(), width: chevronSide, height: chevronSide)
        let timeWidth = time.string.isEmpty ? 0 : time.naturalWidth + 4
        time.frame = CGRect(x: chevron.frame.minX - 6 - timeWidth, y: top + ((height - scaled(16)) / 2).rounded(), width: timeWidth, height: scaled(16))
        let room = max(0, time.frame.minX - 12 - textX)
        title.frame = CGRect(x: textX, y: top + (height / 2 - scaled(18) + 1).rounded(), width: room, height: scaled(18))
        summary.frame = CGRect(x: textX, y: top + (height / 2 + 1).rounded(), width: room, height: scaled(16))
        return top + height
    }
}

/// The way back to the thread whose agent started this one: a line across, broken by a round
/// button. The transcript shows it above its first row and under its last.
final class LineageView: FlippedView {
    static let height = ControlSize.large.height

    private static let size = ControlSize.regular
    private static let lineGap = ControlSize.regular.padding
    /// The arrow's square leaves room around its ink, so it needs little more from the words.
    private static let arrowGap: CGFloat = 4
    private static let label = "Go Back to Parent Thread"

    private let leading = SurfaceView()
    private let trailing = SurfaceView()
    private let pill = SurfaceView()
    private let symbol = SymbolView(.cornerLeftUp, size: size.symbol, tint: Theme.foreground)
    private let words = TextLabel(font: .ui(size.textSize, weight: .medium), color: Theme.foreground)

    var action: (() -> Void)?

    override init(frame: CGRect) {
        super.init(frame: frame)
        leading.fill = Theme.border
        trailing.fill = Theme.border
        pill.radius = Self.size.height / 2
        pill.stroke = Theme.borderAccent
        [leading, trailing, pill, symbol, words].forEach { addSubview($0) }
        words.string = Self.label
        words.breaks = .byTruncatingTail
        describe(Self.label, button: true)
        light(false)
        onHover = { [weak self] point in
            guard let self else { return }
            self.light(point.map { self.pill.frame.contains($0) } ?? false)
        }
        onPress = { [weak self] point in
            guard let self, self.pill.frame.contains(point) else { return }
            self.action?()
        }
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override var frame: CGRect {
        didSet { placeParts() }
    }

    private func light(_ lit: Bool) {
        pill.fill = lit ? Theme.borderAccent : Theme.backgroundAccent
    }

    private func placeParts() {
        let size = Self.size
        let side = PlatformImage.symbolSide(size.symbol)
        // Lucide leaves an eighth of the arrow's square empty on each side; its ink starts at the padding.
        let lead = size.padding - side / 8
        let ends = lead + side + Self.arrowGap + size.padding
        let room = max(0, bounds.width - Self.lineGap * 2 - ends)
        // The field draws its words inset on both sides, which the pill leaves out.
        let inset = max(0, (words.natural.width - ceil(words.attributed.size().width)) / 2)
        let wordsWidth = min(words.natural.width, room + inset * 2)
        let width = ends + wordsWidth - inset * 2
        let x = ((bounds.width - width) / 2).rounded()
        let y = ((bounds.height - size.height) / 2).rounded()
        pill.frame = CGRect(x: x, y: y, width: width, height: size.height)
        let symbolX = x + lead
        symbol.frame = CGRect(x: symbolX, y: y + ((size.height - side) / 2).rounded(), width: side, height: side)
        let wordsHeight = words.natural.height
        words.frame = CGRect(x: symbolX + side + Self.arrowGap - inset, y: y + (size.height - wordsHeight) / 2, width: wordsWidth, height: wordsHeight)
        let lineY = (bounds.height / 2).rounded()
        leading.frame = CGRect(x: 0, y: lineY, width: max(0, x - Self.lineGap), height: 1)
        let after = x + width + Self.lineGap
        trailing.frame = CGRect(x: after, y: lineY, width: max(0, bounds.width - after), height: 1)
    }
}

/// The thread a side chat asks about: a line across, broken by "Context from" and the thread's
/// title, cut when it is long. The transcript shows it above its first row.
final class ContextFromView: FlippedView {
    private static let size = ControlSize.regular
    private static let lineGap = ControlSize.regular.padding
    private static let symbolGap = ControlSize.regular.gap
    /// The shortest the line is on either side, however long the title.
    private static let shortestLine: CGFloat = 24

    private let leading = SurfaceView()
    private let trailing = SurfaceView()
    private let symbol = SymbolView(.messagesSquare, size: size.symbol, tint: Theme.mutedForeground)
    private let words = TextLabel(font: .ui(size.textSize), color: Theme.mutedForeground)

    var title = "" {
        didSet {
            guard title != oldValue else { return }
            let text = NSMutableAttributedString(string: "Context from ", attributes: [.font: PlatformFont.ui(Self.size.textSize), .foregroundColor: Theme.mutedForeground])
            text.append(NSAttributedString(string: title, attributes: [.font: PlatformFont.ui(Self.size.textSize, weight: .medium), .foregroundColor: Theme.foreground]))
            words.attributed = text
            describe("Context from \(title)")
            placeParts()
        }
    }

    override init(frame: CGRect) {
        super.init(frame: frame)
        leading.fill = Theme.border
        trailing.fill = Theme.border
        words.breaks = .byTruncatingTail
        [leading, trailing, symbol, words].forEach { addSubview($0) }
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override var frame: CGRect {
        didSet { placeParts() }
    }

    private func placeParts() {
        let side = PlatformImage.symbolSide(Self.size.symbol)
        let ends = side + Self.symbolGap
        let room = max(0, bounds.width - (Self.lineGap + Self.shortestLine) * 2 - ends)
        // The field draws its words inset on both sides, which the group leaves out.
        let inset = max(0, (words.natural.width - ceil(words.attributed.size().width)) / 2)
        let wordsWidth = min(words.natural.width, room + inset * 2)
        let width = ends + wordsWidth - inset * 2
        let x = ((bounds.width - width) / 2).rounded()
        symbol.frame = CGRect(x: x, y: ((bounds.height - side) / 2).rounded(), width: side, height: side)
        let wordsHeight = words.natural.height
        words.frame = CGRect(x: x + ends - inset, y: (bounds.height - wordsHeight) / 2, width: wordsWidth, height: wordsHeight)
        let lineY = (bounds.height / 2).rounded()
        leading.frame = CGRect(x: 0, y: lineY, width: max(0, x - Self.lineGap), height: 1)
        let after = x + width + Self.lineGap
        trailing.frame = CGRect(x: after, y: lineY, width: max(0, bounds.width - after), height: 1)
    }
}

/// Where the thread went on with another agent or account: a line across, broken by the model it
/// left and the one it went on with.
final class HandoffRowView: RowView {
    override var spansFaces: Bool { true }

    static let height = CompactionRowView.height

    /// The agents' logos, and the gateway's symbol after the model of an account that runs through it.
    private static let logoSize = ControlSize.regular.symbol
    private static let logoSide = PlatformImage.symbolSide(logoSize)
    private static let arrowSize = ControlSize.regular.smallSymbol
    private static let labelGap = ControlSize.regular.gap
    private static let arrowGap = ControlSize.small.padding
    private static let lineGap = ControlSize.regular.padding

    private var content: HandoffContent?
    private var marks: FoundMarks?

    override func configure(_ row: RowModel) {
        super.configure(row)
        guard case .handoff(let content) = row.kind else { return }
        self.content = content
        redraw()
    }

    override func mark(_ marks: FoundMarks?) {
        guard marks != self.marks else { return }
        self.marks = marks
        redraw()
    }

    /// The matches in an end's label, from those in its model's name and its account's.
    private static func found(in label: NSAttributedString, account: String?, _ model: [FoundRange], _ inAccount: [FoundRange]) -> [FoundRange] {
        let accountStart = label.length - ((account ?? "") as NSString).length
        return model + inAccount.map { (NSRange(location: $0.range.location + accountStart, length: $0.range.length), $0.current) }
    }

    override func layout(width: CGFloat) -> CGFloat { Self.height }

    /// The model, the gateway's symbol where the account runs through it, and the account after a
    /// muted dot, as the model picker shows them.
    static func label(_ end: HandoffEnd) -> NSAttributedString {
        let text = { (string: String, color: PlatformColor) in
            NSAttributedString(string: string, attributes: [.font: Theme.smallFont, .foregroundColor: color])
        }
        let label = NSMutableAttributedString(attributedString: text(end.label, Theme.foreground))
        if end.gateway {
            GatewayMark.append(to: label, font: Theme.smallFont, color: Theme.foreground, size: logoSize, pinned: end.pinned)
        }
        guard let account = end.account else { return label }
        label.append(text(" · ", Theme.mutedStrongerForeground))
        label.append(text(account, Theme.foreground))
        return label
    }

    /// The widths of the two labels: as wide as they are where they fit, else the shorter one whole
    /// and the other what is left, or each half.
    private static func fitted(_ from: CGFloat, _ to: CGFloat, in room: CGFloat) -> (CGFloat, CGFloat) {
        let room = max(0, room)
        guard from + to > room else { return (from, to) }
        let half = (room / 2).rounded(.down)
        if from <= half { return (from, room - from) }
        if to <= half { return (room - to, to) }
        return (half, half)
    }

    override func draw(_ dirtyRect: CGRect) {
        guard let content else { return }
        let from = Self.label(content.from)
        let to = Self.label(content.to)
        let arrowSide = PlatformImage.symbolSide(Self.arrowSize)
        let fixed = (Self.logoSide + Self.labelGap) * 2 + Self.arrowGap * 2 + arrowSide
        let room = bounds.width - Self.lineGap * 4 - fixed
        let (fromWidth, toWidth) = Self.fitted(ceil(from.size().width), ceil(to.size().width), in: room)
        let middle = fixed + fromWidth + toWidth
        let midY = bounds.height / 2
        var x = ((bounds.width - middle) / 2).rounded()

        Theme.border.setFill()
        let lineY = midY.rounded()
        CGRect(x: 0, y: lineY, width: max(0, x - Self.lineGap), height: 1).fillCurrent()
        let rightLine = x + middle + Self.lineGap
        CGRect(x: rightLine, y: lineY, width: max(0, bounds.width - rightLine), height: 1).fillCurrent()

        let length = { (string: String?) in ((string ?? "") as NSString).length }
        let ends = [content.from, content.to]
        let found = marks?.split(ends.flatMap { [length($0.label), length($0.account)] }) ?? []
        let foundIn = { (end: Int, label: NSAttributedString) -> [FoundRange] in
            guard found.count == 4 else { return [] }
            return Self.found(in: label, account: ends[end].account, found[end * 2], found[end * 2 + 1])
        }
        let drawEnd = { (end: HandoffEnd, label: NSAttributedString, width: CGFloat, found: [FoundRange]) in
            let side = Self.logoSide
            let logo = CGRect(x: x, y: midY - side / 2, width: side, height: side)
            TintedSymbol.draw(end.agent.symbol, side: side, color: end.agent.platformColor, in: logo)
            x += Self.logoSide + Self.labelGap
            let height = ceil(label.size().height)
            FoundLabel.draw(label, found: found, in: CGRect(x: x, y: (midY - height / 2).rounded(), width: width, height: height))
            x += width
        }
        drawEnd(content.from, from, fromWidth, foundIn(0, from))
        x += Self.arrowGap
        let arrow = CGRect(x: x, y: 0, width: arrowSide, height: bounds.height)
        TintedSymbol.draw(.arrowRight, size: Self.arrowSize, color: Theme.mutedStrongerForeground, in: arrow)
        x += arrowSide + Self.arrowGap
        drawEnd(content.to, to, toWidth, foundIn(1, to))
    }
}

/// Where the agent summarized its conversation: a line across, broken by a symbol and how far the
/// context shrank.
/// Turns the client doesn't have yet, which it fetches as the row shows. The row comes again with
/// another id while turns are still missing, and fetches again.
final class GapRowView: RowView {
    override var spansFaces: Bool { true }

    static let height = ControlSize.large.height

    private static let side = ControlSize.regular.symbolSide

    private let spinner = SpinnerView(size: ControlSize.regular.symbol)
    private var fetched: String?

    override init(frame: CGRect) {
        super.init(frame: frame)
        addSubview(spinner)
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override func configure(_ row: RowModel) {
        super.configure(row)
        guard fetched != row.id else { return }
        fetched = row.id
        owner?.loadGap(id: row.id)
    }

    override func recycled() {
        fetched = nil
    }

    override func layout(width: CGFloat) -> CGFloat {
        let origin = CGPoint(x: ((width - Self.side) / 2).rounded(), y: ((Self.height - Self.side) / 2).rounded())
        spinner.frame = CGRect(origin: origin, size: CGSize(width: Self.side, height: Self.side))
        return Self.height
    }
}

/// When a chat's messages go on, small and centred, as a messenger shows it, as tall as a line
/// across the chat.
final class TimeRowView: RowView {
    override var spansFaces: Bool { true }

    private static let font = PlatformFont.ui(.xs, weight: .medium)
    private static let lineHeight = ceil(font.ascender - font.descender)
    static let height = CompactionRowView.height(apart: true)

    private let label = TextLabel(font: font, color: Theme.mutedForeground)

    override init(frame: CGRect) {
        super.init(frame: frame)
        label.centered = true
        addSubview(label)
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override func configure(_ row: RowModel) {
        super.configure(row)
        guard case .time(let text) = row.kind else { return }
        label.string = text
    }

    override func layout(width: CGFloat) -> CGFloat {
        label.frame = CGRect(x: 0, y: ((Self.height - Self.lineHeight) / 2).rounded(), width: width, height: Self.lineHeight)
        return Self.height
    }
}

final class CompactionRowView: RowView {
    override var spansFaces: Bool { true }

    /// The height of every line across the transcript, with room above and below to set it apart.
    static let height = ControlSize.large.height + scaled(8)
    /// What a line across a chat adds above it and below it.
    static let apartRoom = scaled(4)

    static func height(apart: Bool) -> CGFloat {
        height + (apart ? apartRoom * 2 : 0)
    }

    private static let lineGap = ControlSize.regular.padding
    private static let symbolSize = ControlSize.regular.symbol
    private static let symbolGap = ControlSize.regular.gap

    private var label: String?
    private var marks: FoundMarks?

    override func configure(_ row: RowModel) {
        super.configure(row)
        guard case .compaction(let label) = row.kind else { return }
        self.label = label
        redraw()
    }

    override func mark(_ marks: FoundMarks?) {
        guard marks != self.marks else { return }
        self.marks = marks
        redraw()
    }

    override func layout(width: CGFloat) -> CGFloat { Self.height(apart: apart) }

    override func draw(_ dirtyRect: CGRect) {
        guard let label else { return }
        let text = NSAttributedString(string: label, attributes: [.font: Theme.smallFont, .foregroundColor: Theme.mutedStrongerForeground])
        let symbolSide = PlatformImage.symbolSide(Self.symbolSize)
        let fixed = symbolSide + Self.symbolGap
        let room = max(0, bounds.width - Self.lineGap * 4 - fixed)
        let size = text.size()
        let width = min(ceil(size.width), room)
        let height = ceil(size.height)
        let x = ((bounds.width - fixed - width) / 2).rounded()

        Theme.border.setFill()
        let lineY = (bounds.height / 2).rounded()
        CGRect(x: 0, y: lineY, width: max(0, x - Self.lineGap), height: 1).fillCurrent()
        let rightLine = x + fixed + width + Self.lineGap
        CGRect(x: rightLine, y: lineY, width: max(0, bounds.width - rightLine), height: 1).fillCurrent()

        let symbol = CGRect(x: x, y: 0, width: symbolSide, height: bounds.height)
        TintedSymbol.draw(.scrollText, size: Self.symbolSize, color: Theme.mutedStrongerForeground, in: symbol)
        let found = marks?.split([text.length]).first ?? []
        FoundLabel.draw(text, found: found, in: CGRect(x: x + fixed, y: ((bounds.height - height) / 2).rounded(), width: width, height: height))
    }
}

/// A line across, broken by a symbol, a label and a chevron, which light together as a tool call's
/// line does and take the pointer. A link's stand in a box of its colour, as a thread's chip does,
/// with an arrow for the chevron, and the line keeps as far from that box as from the words of the
/// others. Its label wraps rather than push the line off either side; then it starts each line at
/// its start, with the symbol and the chevron beside its first line.
class NoteLineRowView: RowView {
    override var spansFaces: Bool { true }

    private static let lineGap = ControlSize.regular.padding
    private static let symbolSize = ControlSize.regular.symbol
    private static let symbolSide = PlatformImage.symbolSide(symbolSize)
    private static let symbolGap = ControlSize.regular.gap
    /// As tall as a tool call's light, reaching as far past the symbols as above them.
    private static let lightHeight = ToolRowView.rowHeight - 2
    private static let bleed = ((lightHeight - symbolSide) / 2).rounded()
    /// The shortest the line gets on each side before the label wraps.
    private static let shortestLine = scaled(24)
    private static let lineHeight = ceil(label("A", color: Theme.foreground).size().height)

    /// From the symbols to the line: a link's box, which always shows, stands between them.
    private static func reach(link: Bool) -> CGFloat {
        lineGap + (link ? bleed : 0)
    }

    static func height(label: String, width: CGFloat, chevron: Bool = true, link: Bool = false, apart: Bool = false) -> CGFloat {
        let text = size(of: Self.label(label, color: Theme.foreground), width: width, chevron: chevron, link: link).height
        return CompactionRowView.height(apart: apart) + max(0, text - lineHeight)
    }

    private static func label(_ label: String, color: PlatformColor, centered: Bool = true) -> NSMutableAttributedString {
        let paragraph = NSMutableParagraphStyle()
        paragraph.alignment = centered ? .center : .natural
        paragraph.lineBreakMode = .byWordWrapping
        return NSMutableAttributedString(string: label, attributes: [.font: Theme.smallFont, .foregroundColor: color, .paragraphStyle: paragraph])
    }

    /// The label's room leaves the lines' shortest on both sides, its symbol, and its chevron
    /// where it has one. Balanced, it wraps in as many lines, as alike in length as they can be.
    private static func size(of text: NSAttributedString, width: CGFloat, chevron: Bool, link: Bool, balanced: Bool = false) -> CGSize {
        let room = max(0, width - (shortestLine + reach(link: link)) * 2 - (symbolSide + symbolGap) * (chevron ? 2 : 1))
        let wrap = balanced ? text.balancedWidth(within: room) : room
        let box = text.boundingRect(with: CGSize(width: wrap, height: .greatestFiniteMagnitude), options: [.usesLineFragmentOrigin], context: nil)
        return CGSize(width: min(ceil(box.width), wrap), height: ceil(box.height))
    }

    /// From its symbol to its chevron, which takes the pointer.
    private let header = FlippedView()
    private var marks: FoundMarks?
    private var lit = false
    private var measured: (label: String, width: CGFloat, chevron: Bool, size: CGSize)?

    var label: String { "" }
    var symbol: Symbol { .server }
    /// Nil where pressing it does nothing.
    var chevron: Symbol? { .chevronRight }
    var color: PlatformColor { Theme.mutedStrongerForeground }
    var link: Bool { false }
    func press() {}

    override init(frame: CGRect) {
        super.init(frame: frame)
        addSubview(header)
        header.onHover = { [weak self] point in
            guard let self, self.chevron != nil, self.lit != (point != nil) else { return }
            self.lit = point != nil
            self.redraw()
        }
        header.onPress = { [weak self] _ in
            guard self?.chevron != nil else { return }
            self?.press()
        }
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    func describeHeader(_ words: String) {
        header.describe(words, button: true)
    }

    override func recycled() {
        lit = false
    }

    override func mark(_ marks: FoundMarks?) {
        guard marks != self.marks else { return }
        self.marks = marks
        redraw()
    }

    override func layout(width: CGFloat) -> CGFloat {
        let height = Self.height(label: label, width: width, chevron: chevron != nil, link: link, apart: apart)
        header.frame = light(width: width, height: height)
        return height
    }

    private func text(centered: Bool) -> NSMutableAttributedString {
        let text = Self.label(label, color: color, centered: centered)
        for (range, current) in marks?.split([text.length]).first ?? [] where NSMaxRange(range) <= text.length {
            text.addAttribute(.backgroundColor, value: current ? Theme.findCurrent : Theme.findMatch, range: range)
            if current { text.addAttribute(.foregroundColor, value: Theme.findCurrentForeground, range: range) }
        }
        return text
    }

    /// The room its symbol takes beside the label, and its chevron where it has one.
    private var fixed: CGFloat {
        (Self.symbolSide + Self.symbolGap) * (chevron == nil ? 1 : 2)
    }

    /// Where the label starts and how large it is, in a row of the width.
    private func labelFrame(width: CGFloat) -> (x: CGFloat, size: CGSize) {
        let size = labelSize(width: width)
        return (((width - fixed - size.width) / 2).rounded(), size)
    }

    private func labelSize(width: CGFloat) -> CGSize {
        let label = label
        let chevron = chevron != nil
        if let measured, measured.label == label, measured.width == width, measured.chevron == chevron { return measured.size }
        let size = Self.size(of: Self.label(label, color: Theme.foreground), width: width, chevron: chevron, link: link, balanced: true)
        measured = (label, width, chevron, size)
        return size
    }

    private func light(width: CGFloat, height: CGFloat) -> CGRect {
        let (x, size) = labelFrame(width: width)
        let lightHeight = Self.lightHeight + max(0, size.height - Self.lineHeight)
        return CGRect(x: x - Self.bleed, y: ((height - lightHeight) / 2).rounded(), width: fixed + size.width + Self.bleed * 2, height: lightHeight)
    }

    override func draw(_ dirtyRect: CGRect) {
        guard !label.isEmpty else { return }
        let color = color
        let (x, size) = labelFrame(width: bounds.width)
        let wraps = size.height > Self.lineHeight
        let text = text(centered: !wraps)

        Theme.border.setFill()
        let lineY = (bounds.height / 2).rounded()
        let reach = Self.reach(link: link)
        CGRect(x: 0, y: lineY, width: max(0, x - reach), height: 1).fillCurrent()
        let rightLine = x + fixed + size.width + reach
        CGRect(x: rightLine, y: lineY, width: max(0, bounds.width - rightLine), height: 1).fillCurrent()

        let box = light(width: bounds.width, height: bounds.height)
        if link {
            Theme.thinned(color, lit ? .colorTintChart : .colorTint).setFill()
            RoundedBox.fill(box, radius: 6)
            Theme.thinned(color, .colorTintChart).setStroke()
            RoundedBox.stroke(box.insetBy(dx: 0.5, dy: 0.5), radius: 5.5)
        } else if lit {
            Theme.backgroundAccentLarger.setFill()
            RoundedBox.fill(box, radius: 6)
        }
        let textX = x + Self.symbolSide + Self.symbolGap
        let textRect = CGRect(x: textX, y: ((bounds.height - size.height) / 2).rounded(), width: size.width, height: size.height)
        let (symbolY, symbolHeight) = wraps ? (textRect.minY, Self.lineHeight) : (0, bounds.height)
        TintedSymbol.draw(symbol, size: Self.symbolSize, color: color, in: CGRect(x: x, y: symbolY, width: Self.symbolSide, height: symbolHeight))
        text.draw(with: textRect, options: [.usesLineFragmentOrigin], context: nil)
        guard let chevron else { return }
        let chevronRect = CGRect(x: textX + size.width + Self.symbolGap, y: symbolY, width: Self.symbolSide, height: symbolHeight)
        TintedSymbol.draw(chevron, size: Self.symbolSize, color: color, in: chevronRect)
    }
}

/// A message the server sent the agent by itself, which opens onto what the agent read.
final class ServerNoteRowView: NoteLineRowView {
    private var note: ServerNote?

    override var label: String { note?.label ?? "" }
    override var symbol: Symbol { note?.symbol ?? .server }
    override var chevron: Symbol? { note?.open == true ? .chevronDown : .chevronRight }
    override var color: PlatformColor {
        switch note?.tone {
        case .success: Theme.success
        case .warning: Theme.warning
        default: Theme.foreground
        }
    }

    override func press() {
        owner?.toggleRow(id: rowID)
    }

    override func configure(_ row: RowModel) {
        super.configure(row)
        guard case .serverNote(let note) = row.kind else { return }
        self.note = note
        describeHeader("\(note.label). \(note.open ? "Hide" : "Show") what the agent read")
        redraw()
    }
}

/// The button at the top of an open note of the server's screen, which shows the screen.
final class ShowScreenRowView: RowView {
    static let height = RowButton.metrics.height + 8

    private var button: RowButton!

    override init(frame: CGRect) {
        super.init(frame: frame)
        button = RowButton(
            title: "Show",
            tooltip: "Show it on the server's screen",
            radius: RowButton.metrics.radius,
            solid: true,
            fill: Theme.warning,
            onFill: Theme.warningForeground,
            insets: PlatformEdgeInsets(top: 0, left: 0, bottom: 0, right: 0)
        ) { [weak self] in
            self?.owner?.openScreen()
        }
        addSubview(button)
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override func configure(_ row: RowModel) {
        super.configure(row)
        button.dim()
    }

    override func layout(width: CGFloat) -> CGFloat {
        button.frame = CGRect(x: 0, y: 4, width: button.width, height: RowButton.metrics.height)
        return Self.height
    }
}

/// The line under a fold, and under what an open one shows.
enum FoldRule {
    /// The room above the line, and under it.
    static let gap: CGFloat = 4
    static let height = gap * 2 + 1
}

/// The line under what an open fold, server's note or quiet routine shows, over what follows.
final class FoldEndRowView: RowView {
    private let rule = SurfaceView()
    private var above: CGFloat = 0

    override init(frame: CGRect) {
        super.init(frame: frame)
        rule.fill = Theme.border
        addSubview(rule)
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override func configure(_ row: RowModel) {
        super.configure(row)
        above = row.above
    }

    override func layout(width: CGFloat) -> CGFloat {
        rule.frame = CGRect(x: 0, y: above + FoldRule.gap, width: width, height: 1)
        return above + FoldRule.height
    }
}

/// Where the thread went on on another server, or came from, which opens the thread there.
final class MovedRowView: NoteLineRowView {
    private var moved: MovedThread?

    override var label: String { moved?.label ?? "" }
    override var symbol: Symbol { .arrowRightLeft }
    override var chevron: Symbol? { .arrowUpRight }
    override var color: PlatformColor { Theme.process }
    override var link: Bool { true }

    override func press() {
        guard let moved else { return }
        owner?.openThread(id: moved.threadID, on: moved.serverID)
    }

    override func configure(_ row: RowModel) {
        super.configure(row)
        guard case .moved(let moved) = row.kind else { return }
        self.moved = moved
        describeHeader("\(moved.label). Open it there")
        redraw()
    }
}

/// Which thread this one was forked from, or which fork of it was merged back. It opens that thread.
final class ForkRowView: NoteLineRowView {
    private var fork: ForkLine?

    override var label: String { fork?.label ?? "" }
    override var symbol: Symbol { fork?.merged == true ? .gitMerge : .gitFork }
    override var chevron: Symbol? { .arrowUpRight }
    override var color: PlatformColor { Theme.process }
    override var link: Bool { true }

    override func press() {
        guard let link = fork.flatMap({ URL(string: $0.url) }).flatMap(ThreadLink.init(url:)) else { return }
        owner?.openThreadLink(link)
    }

    override func configure(_ row: RowModel) {
        super.configure(row)
        guard case .fork(let fork) = row.kind else { return }
        self.fork = fork
        describeHeader("\(fork.label). Open that thread")
        redraw()
    }
}

/// A run of a bot's routine: its name, when it started and how it went. A quiet run opens onto
/// what the bot did.
final class RoutineRowView: NoteLineRowView {
    private var run: RoutineRun?

    override var label: String { run?.label ?? "" }
    override var symbol: Symbol { .repeat }
    override var chevron: Symbol? {
        guard let run, run.folds else { return nil }
        return run.open ? .chevronDown : .chevronRight
    }
    override var color: PlatformColor { run?.outcome == "failed" ? Theme.warning : Theme.mutedForeground }

    override func press() {
        owner?.toggleRow(id: rowID)
    }

    override func configure(_ row: RowModel) {
        super.configure(row)
        guard case .routine(let run) = row.kind else { return }
        self.run = run
        describeHeader(run.folds ? "\(run.label). \(run.open ? "Hide" : "Show") what it did" : run.label)
        redraw()
    }
}

/// Under a message or a reply: a button that copies it, one that answers it and one that forks the
/// thread after it where they can be, and when it was sent, in that order from the side the message is on. Where there is a
/// pointer it is only seen while the pointer is over its message.
final class MessageMeta: FlippedView {
    static let height = IconButton.side
    /// Between the buttons, side by side, and the time.
    static let gap = scaled(4)

    var onCopy: (() -> Void)?
    /// Answers the message or the reply, with a button of its own beside the copy button.
    var onReply: (() -> Void)? {
        didSet {
            guard (onReply == nil) != (replyButton == nil) else { return }
            replyButton?.removeFromSuperview()
            replyButton = onReply == nil ? nil : makeButton(.reply, "Reply") { [weak self] in self?.onReply?() }
            layoutNow()
        }
    }
    /// Forks the thread after the reply, with a button after the others.
    var onFork: (() -> Void)? {
        didSet {
            guard (onFork == nil) != (forkButton == nil) else { return }
            forkButton?.removeFromSuperview()
            forkButton = onFork == nil ? nil : makeButton(.gitFork, "Fork from here") { [weak self] in self?.onFork?() }
            layoutNow()
        }
    }
    var shown = !Platform.hoverReveals {
        didSet {
            guard shown != oldValue else { return }
            reveal()
        }
    }

    private let trailing: Bool
    private let time = TextLabel(font: Theme.smallFont, color: Theme.mutedStrongerForeground)
    private var button: IconButton?
    private var replyButton: IconButton?
    private var forkButton: IconButton?
    private var copied = false

    init(trailing: Bool, tooltip: String) {
        self.trailing = trailing
        super.init(frame: .zero)
        addSubview(time)
        let button = IconButton(symbol: .copy, tooltip: tooltip) { [weak self] in self?.copy() }
        button.quiet = true
        self.button = button
        addSubview(button)
        opacity = shown ? 1 : 0
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    func show(_ stamp: String) {
        time.string = stamp
        layoutNow()
    }

    private func makeButton(_ symbol: Symbol, _ tooltip: String, press: @escaping () -> Void) -> IconButton {
        let button = IconButton(symbol: symbol, tooltip: tooltip, action: press)
        button.quiet = true
        addSubview(button)
        return button
    }

    override var frame: CGRect {
        didSet { layoutNow() }
    }

    override func layoutNow() {
        guard let button else { return }
        let side = IconButton.side
        let lineHeight = scaled(16)
        let lineY = ((side - lineHeight) / 2).rounded()
        // The label draws its words a little in from its sides (on the Mac), so it is as wide as
        // it needs to be and stands out by that much, to keep the gap between words and buttons.
        let natural = time.natural.width
        let words = ceil(time.string.size(withAttributes: [.font: Theme.smallFont]).width)
        let room = max(0, (natural - words) / 2)
        let after = [replyButton, forkButton].compactMap { $0 }
        let buttons = side * CGFloat(after.count + 1)
        let timeWidth = min(natural, max(0, bounds.width - buttons - Self.gap + room))
        guard trailing else {
            button.frame = CGRect(x: 0, y: 0, width: side, height: side)
            for (index, button) in after.enumerated() {
                button.frame = CGRect(x: side * CGFloat(index + 1), y: 0, width: side, height: side)
            }
            time.frame = CGRect(x: buttons + Self.gap - room, y: lineY, width: timeWidth, height: lineHeight)
            return
        }
        // A message's is a reply's mirrored: copy at the side its message is on, then reply, then the time.
        button.frame = CGRect(x: bounds.width - side, y: 0, width: side, height: side)
        for (index, button) in after.enumerated() {
            button.frame = CGRect(x: bounds.width - side * CGFloat(index + 2), y: 0, width: side, height: side)
        }
        time.frame = CGRect(x: bounds.width - buttons - Self.gap + room - timeWidth, y: lineY, width: timeWidth, height: lineHeight)
    }

    /// The check mark that says it was copied stays to be seen, also when the pointer has left.
    private func copy() {
        onCopy?()
        copied = true
        button?.set(symbol: .check)
        DispatchQueue.main.asyncAfter(deadline: .now() + 1.2) { [weak self] in
            guard let self else { return }
            self.copied = false
            self.button?.set(symbol: .copy)
            self.reveal()
        }
    }

    private func reveal() {
        fade(to: shown || copied ? 1 : 0, duration: 0.12)
    }
}

/// Shown under the transcript while the agent is at work or waits for an approval.
final class WorkingView: FlippedView {
    /// Digits of one width, so the line doesn't change size with every second.
    private static let font = PlatformFont.uiDigits(.md)

    private let text = TextLabel(font: WorkingView.font, color: Theme.mutedStrongerForeground)
    private let shine = ShimmerLabel.make(WorkingView.font)
    private var timer: Timer?
    private var activity = Activity()

    override init(frame: CGRect) {
        super.init(frame: frame)
        addSubview(text)
        addSubview(shine)
        placeText()
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    /// In a chat its words start where a bubble's text does, as the fold of a finished turn's do.
    var chat = false {
        didSet { placeText() }
    }

    /// Where its words start instead, beside the name of the member at work.
    var besideName: CGFloat? {
        didSet { placeText() }
    }

    override var frame: CGRect {
        didSet { placeText() }
    }

    /// Where its words' baseline and capitals are, from its top.
    var baseline: CGFloat { text.frame.minY + text.baselineFromTop }
    var capTop: CGFloat { baseline - Self.font.capHeight }

    private func placeText() {
        let wordsIn = (text.natural.width - text.attributed.size().width) / 2
        let inset = besideName.map { $0 - wordsIn } ?? (chat ? ChatBubble.padding - wordsIn : 0)
        text.frame = CGRect(x: inset, y: 3, width: bounds.width - inset, height: scaled(18))
        shine.frame = text.frame
    }

    func update(_ activity: Activity) {
        self.activity = activity
        let asking = activity.approvals.first?.ask
        isHidden = !activity.running
        shine.sweeps = activity.running && asking == nil
        timer?.invalidate()
        timer = nil
        guard activity.running, !activity.outOfReach, asking == nil else {
            if activity.running, let asking { show(asking.waiting) }
            return
        }
        refresh()
        timer = Time.everySecond { [weak self] _ in self?.refresh() }
    }

    private func refresh() {
        let verb = activity.compacting ? "Compacting" : activity.thinking ? "Thinking" : "Working"
        guard let started = activity.workingSince else {
            show("\(verb)…")
            return
        }
        show("\(verb) for \(Time.elapsed(since: started))")
    }

    private func show(_ words: String) {
        text.string = words
        shine.string = words
        placeText()
    }
}
