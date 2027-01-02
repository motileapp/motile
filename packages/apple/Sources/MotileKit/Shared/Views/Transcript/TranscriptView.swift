import MotileShared
import Foundation
import SwiftUI
import QuartzCore
import os

#if os(macOS)
import AppKit
#else
import UIKit
#endif

/// The transcript: a scrolling column of rows of which only the ones on screen exist as views.
///
/// Every row has a height, measured off the main thread before the row is scrolled to. A row's
/// views are made when it scrolls in and reused when it scrolls out, so a thread of any length
/// costs what is on screen. When heights above the viewport change, as they do with the width,
/// the scroll position is corrected in the same pass, so nothing on screen moves.
final class TranscriptView: FlippedView, RowOwner {
    /// Rows that came into view with code that isn't highlighted.
    var onNeedHighlight: (([String]) -> Void)?
    /// The rows in and near the viewport, whenever they change.
    var onRowsInView: (([String]) -> Void)?
    var onToggleRow: ((String) -> Void)?
    /// A row needs the file of an image or a video; it is called back with it.
    var onNeedMedia: ((String, @escaping (URL?) -> Void) -> Void)?
    /// A row needs a file an agent sent, and is called back with it or with why it can't be had.
    var onFetchFile: ((String, @escaping (Result<URL, Error>) -> Void) -> Void)?
    var onCancelFetch: ((String) -> Void)?
    var onViewMedia: (([ViewedMedia], Int) -> Void)?
    var onExpandPage: ((ExpandedPage) -> Void)?
    /// A queued message is to be given to the agent now, or taken back.
    var onSendQueued: ((String) -> Void)?
    var onCancelQueued: ((String) -> Void)?
    /// Asks for the turns before the first row, and is called back once they are among the rows.
    var onNeedEarlier: ((@escaping () -> Void) -> Void)?
    /// Asks for the thread's first turns; they come as a splice before `done`.
    var onNeedStart: ((@escaping () -> Void) -> Void)?
    /// Lets go of the turns before the last rows, that many, and is called back once they are gone.
    var onTrimEarlier: ((Int, @escaping () -> Void) -> Void)?
    /// Fetches the turns of the gap row with the id.
    var onLoadGap: ((String) -> Void)?
    /// Fetches the whole input and output of the item's tool call, which came cut.
    var onLoadToolCall: ((String) -> Void)?
    var onLeaveToolCall: ((String) -> Void)?
    /// The diff of the turn that ended with the item is to be shown, with a file in view.
    var onOpenDiff: ((String, String?) -> Void)?
    var onSignIn: ((String) -> Void)?
    var onOpenScreen: (() -> Void)?
    /// What the agent did that the item's tool call started is to be shown.
    var onOpenAgent: ((String) -> Void)?
    var onOpenThread: ((String) -> Void)?
    var onOpenThreadOn: ((String, String) -> Void)?
    var onOpenBot: ((String) -> Void)?
    var onOpenThreadLink: ((ThreadLink) -> Void)?
    var onOpenPage: ((String, String?) -> Void)?
    /// Brings the reply a quote's or an answer's chip points at into sight.
    var onOpenQuoteLink: ((QuoteLink) -> Void)?
    /// Quotes the words of a row's reply in the draft, and answers a turn's reply there. Nil where
    /// replies can't be quoted.
    var onQuote: ((String, String) -> Void)?
    var onReply: ((String) -> Void)?
    /// Forks the thread after the turn that ended with the item, while `offersForks` says it can.
    var onFork: ((String) -> Void)?
    var offersForks: () -> Bool = { false }
    /// Starts a side chat that quotes the words of a row's reply, while `startsSideChats` says it can.
    var onSideChat: ((String, String) -> Void)?
    var startsSideChats: () -> Bool = { false }
    /// Highlights words of a row's message, or removes their highlights.
    var onHighlight: ((HighlightChange, String) -> Void)?
    var onOpenFileLink: ((FileLink, String?) -> Void)?
    var describeThread: ((ThreadLink) -> String?)?
    /// A row asked for was brought into sight.
    var onRevealed: ((String) -> Void)?
    var makeSenderCard: ((MessageAvatar, MessageSender) -> AnyView)?
    var onMention: ((ChipMention) -> AnyView?)?
    /// Whether a file that couldn't be fetched can be asked for again.
    var canFetchAgain: (() -> Bool)?
    /// What the user did to a node of a program: the row, the node and the event.
    var onProgramEvent: ((String, String, JSON) -> Void)?
    /// Whether rows are measured for this view's width as they are decoded. Only one transcript
    /// can have that; another measures its rows when they arrive.
    var measuresAhead = true

    /// Room left under the last row for what floats over the transcript's end.
    var bottomInset: CGFloat = 0 {
        didSet {
            guard !keepsRows, bottomInset != shownBottomInset else { return }
            let old = shownBottomInset
            shownBottomInset = bottomInset
            if opening {
                updateVisible(glides: false)
            } else {
                // More room under the rows, as for the keyboard, is glided to, from near the end too.
                if bottomInset > old, !userScrolling, endY - scroller.offsetY < Self.nearEnd { pinned = true }
                facesGlide = true
                updateVisible(follows: false)
                land()
            }
            jumpButton.frame.origin.y = jumpButtonY
            layoutFade()
        }
    }
    private var shownBottomInset: CGFloat = 0

    /// How much of the bottom the keyboard takes, which `bottomInset` or the view's height counts.
    var keyboardHeight: CGFloat = 0

    /// How far up from the view's bottom the rows fade out: nothing at the bottom, all there
    /// from this height on.
    var bottomFade: CGFloat = 0 {
        didSet {
            guard bottomFade != oldValue else { return }
            layoutFade()
        }
    }

    static let jumpButtonGap: CGFloat = 10

    /// The room between the last row and the composer.
    static let composerGap: CGFloat = 80
    /// How close under the top bar the composer and what lies on it may come, which is less
    /// than `composerGap` so that a tall strip has room before it scrolls.
    static let overlayGap: CGFloat = 16

    /// A page has no composer, so its jump buttons sit closer to the bars.
    static let pageJumpButtonGap: CGFloat = 4
    private var jumpGap: CGFloat { startsAtTop ? Self.pageJumpButtonGap : Self.jumpButtonGap }

    /// Above the composer, which starts `composerGap` into the inset.
    private var jumpButtonY: CGFloat {
        bounds.height - shownBottomInset + Self.composerGap - jumpGap - Self.jumpButtonSide
    }

    static let jumpButtonSide: CGFloat = Platform.scale > 1 ? 38 : 32

    /// Under the top bar, as far from it as the jump to the end is from the composer.
    private var topButtonY: CGFloat { topInset + jumpGap }

    /// What covers the top of the transcript, like a bar the rows scroll under.
    var topInset: CGFloat = 0 {
        didSet {
            guard topInset != oldValue else { return }
            updateVisible()
            layoutFade()
            topButton.frame.origin.y = topButtonY
        }
    }

    /// Whether something lies over the top of the rows, like the find bar or a toast, which the
    /// way to the top gives way to.
    var topTaken = false {
        didSet {
            guard topTaken != oldValue else { return }
            updateJumpButton()
        }
    }

    /// What the find bar covers under `topInset`. It floats over the rows, which don't move for
    /// it unless they start at the top, where they make room for it; a match is only scrolled
    /// clear of it.
    var findCover: CGFloat = 0 {
        didSet {
            guard findCover != oldValue else { return }
            guard scroller.offsetY > 0.5 else { return updateVisible(glides: false) }
            let moved = findCover - oldValue
            updateVisible(anchor: currentAnchor().map { Anchor(id: $0.id, delta: $0.delta + moved) }, glides: false)
        }
    }

    /// Room above the first row, which the transcript fades out in, the find bar's, and the way
    /// back to the thread that started this one once the first row is the thread's first.
    private var topPadding: CGFloat { fadePadding + findCover + topLineage }
    private var fadePadding: CGFloat { (inPanel ? Theme.panelComposerPadding : Self.topFade) + topInset }
    /// How far below the top bar the rows fade in, where it doesn't blur them.
    static let topFade: CGFloat = 20

    /// It shows in the panel, closer to the sides and the top, as the panel's composer is.
    var inPanel = false {
        didSet {
            guard inPanel != oldValue else { return }
            updateVisible()
        }
    }

    /// It opens at its first row, as a bot's page does, instead of following the end.
    var startsAtTop = false {
        didSet { pinned = !startsAtTop }
    }

    /// A bot's or a group's chat, whose messages sit as close as a messenger's, in a narrower column.
    var chat = false {
        didSet {
            guard chat != oldValue else { return }
            layoutWidth = 0
            layoutNow()
        }
    }

    /// The room left of a group chat's rows, where its members' faces stand beside their bubbles.
    var facesColumn: CGFloat = 0 {
        didSet {
            guard facesColumn != oldValue else { return }
            layoutWidth = 0
            layoutNow()
        }
    }

    /// The thread whose agent started this one, which a line above the first row and under the
    /// last leads back to.
    var startedBy: String? {
        didSet {
            guard !keepsRows, startedBy != shownStartedBy else { return }
            shownStartedBy = startedBy
            updateVisible()
        }
    }
    private var shownStartedBy: String?

    /// What the thread's agent works towards, which a line under the last row shows.
    var goal: ThreadGoal? {
        didSet {
            guard !keepsRows, goal != shownGoal else { return }
            showGoal()
            updateVisible()
        }
    }
    private var shownGoal: ThreadGoal?
    private var goalOpen = false
    private var goalHeight: CGFloat = 0
    var onClearGoal: (() -> Void)?

    private func showGoal() {
        if goal?.detail != shownGoal?.detail { goalOpen = false }
        shownGoal = goal
        goalLine.isHidden = goal == nil
        goal.map(goalLine.show)
    }

    /// The title of the thread a side chat asks about, which a line above the first row names.
    var contextFrom: String? {
        didSet {
            guard contextFrom != oldValue else { return }
            contextTop.title = contextFrom ?? ""
            updateVisible()
        }
    }

    /// The rows of the thread that was open before stay, with the room under them and the way
    /// back to its parent, until the next thread's rows replace them all in one pass.
    private var keepsRows = false
    /// The rows of a thread just opened, in the pass that opened it: its composer's room comes
    /// after them and is taken at once, not glided to.
    private var opening = false

    private var topLineage: CGFloat { (shownStartedBy != nil || contextFrom != nil) && !hasEarlier ? LineageView.height : 0 }
    private var endLineage: CGFloat { shownStartedBy == nil ? 0 : LineageView.height }
    private static let overscan: CGFloat = 400
    private static let pooledPerKind = 10
    /// As tall as the row that ends a turn, which takes the working line's place.
    private static let workingHeight = TurnEndRowView.height
    /// How close to the end a scroll has to come for the view to follow the end again.
    private static let pinDistance: CGFloat = 1
    /// How close to the end the viewport has to be to go to the end when the keyboard opens.
    private static let nearEnd: CGFloat = 80
    /// How many pages above the end the viewport has to be for the thread to open there again.
    private static let keepsPlaceAfterPages: CGFloat = 0.5

    /// How far the end has to be below the viewport for the jump button to show.
    private var jumpDistance: CGFloat { max(100, viewportHeight / 4) }
    /// How far up from the end the viewport has to be for the way to the top to show.
    private var topDistance: CGFloat { viewportHeight * 3 }

    private let scroller = TranscriptScroller()
    private var document: FlippedView { scroller.document }
    private let working = WorkingView()
    private let goalLine = GoalLineView()
    private let lineageTop = LineageView()
    private let lineageEnd = LineageView()
    private let contextTop = ContextFromView()
    private let jumpButton = SurfaceView()
    private let topButton = SurfaceView()
    private var topArrow: SymbolView?
    /// Which of the two shows over a page, instead of the chat's rules.
    private var pageJumps = PageJumps()
    private var pageMovedAt: TimeInterval = 0
    private var pageResting = false
    /// Whether the pointer is on one of the two, which keeps it.
    private var jumpHovered = false
    /// In the way to the top while it waits for the turns before what is here.
    #if os(iOS)
    private let topSpinner = SpinnerView(size: .lg)
    #else
    private let topSpinner = SpinnerView(size: ControlSize.regular.symbol)
    #endif
    /// Fades the rows out under the top bar, unless the system blurs them there, and from the
    /// composer's middle down. The jump buttons are not under it, and neither is the scroll bar,
    /// which `edge` keeps whole.
    private let fade = CAGradientLayer()
    private let edge = CALayer()
    private let fadeMask = CALayer()

    private var rows: [RowModel] = []
    /// How many of the last rows are the message on its way: it, and the time above it in a chat.
    private var pendingCount = 0
    private var hasPending: Bool { pendingCount > 0 }
    private var heights: [CGFloat] = []
    private var measured: [Bool] = []
    /// `offsets[i]` is where row `i` starts; the last entry is where the rows end.
    private var offsets: [CGFloat] = [0]
    private var views: [String: RowView] = [:]
    /// The faces of a group chat's members, by the row of the bubble each stands beside.
    private var faces: [String: RunFaceView] = [:]
    private var sparedFaces: [RunFaceView] = []
    /// The composer moved: the faces glide with it, rather than jump.
    private var facesGlide = false
    /// Views whose content or width changed since they were last laid out.
    private var stale: Set<String> = []
    private var pool: [String: [RowView]] = [:]
    private var expanded: Set<String> = []
    /// What finding in the thread found, by row.
    private var found: [String: FoundMarks] = [:]
    /// The match to scroll to once the view has a size.
    private var revealing: (rowID: String, range: NSRange?, lit: RevealLight?)?
    /// The row whose image or video a reveal waits to ring once its picture is there.
    private weak var lightingRow: RowView?
    /// Counts the reveals asked for, so that one waiting for its row isn't made after a later one.
    private var reveals = 0
    /// The outline of a message its chip brought into sight, and the message's item, until it fades:
    /// on its bubble's edge, or around a reply that has none.
    private let outline = SurfaceView()
    private var outlined: String?
    /// The words a quote's chip lit in a row, until they fade.
    private var litMarks: (rowID: String, marks: FoundMarks)?
    #if os(macOS)
    /// What a selection of a reply can do, over it, and the row whose selection it is.
    private let selectionBar = SelectionBar()
    private var selectedRowID: String?
    private var selectionBarMonitor: Any?
    #endif
    private var requestedHighlight: Set<String> = []
    private var activity = Activity()
    /// Whether the thread has caught up with its server. What it had before that is simply
    /// there when the thread opens; only what arrives after it streams in.
    var live = false
    /// The row that ended the turn the server still reports as running.
    private var endOfRunningTurn: String?

    /// Whether the view follows the end of the transcript as it grows. It then rests on the end
    /// whenever the user isn't scrolling.
    private var pinned = true {
        didSet { if pinned != oldValue { placeMoved() } }
    }
    /// Asked where the viewport rests a moment after it moved, to keep it for the next launch.
    var onPlaceSettled: (() -> Void)?
    private var placeSettling = false
    /// Whether the user's fingers, or the momentum they gave it, are moving the viewport.
    private var userScrolling = false
    /// Where the end was when the user pulled the viewport past it; the scroll view bounces
    /// back to there by itself.
    private var bounceEnd: CGFloat?
    private var updating = false
    /// Where the viewport was after the last scroll, to tell which way the next one goes.
    private var lastScrollY: CGFloat = 0
    /// Moves the viewport to the end with every frame while a reply streams.
    private var glide: CADisplayLink?
    /// Whether the thread has turns before the first row. They are asked for when the viewport
    /// comes within `earlierDistance` of the first row, and let go when it rests on the end
    /// with more than `trimDistance` above it.
    private var hasEarlier = false
    private var loadingEarlier = false
    /// Whether the way to the top waits for every earlier turn before it goes there.
    private var loadingStart = false {
        didSet {
            topArrow?.isHidden = loadingStart
            topSpinner.isHidden = !loadingStart
        }
    }
    /// Counts the ways to the top, so that an answer to one from before another thread showed isn't taken for the last's.
    private var starts = 0
    private var trimming = false
    /// Where the viewport was when rows came in front of it while it bounced at the top.
    private var heldAnchor: Anchor?
    /// Where the transcript was left, which the viewport goes to once it has a size.
    private var placed: Anchor?
    /// The row a reveal brought into sight, which stays where it was put while the turns around it
    /// load, until the user scrolls.
    private var revealedAnchor: Anchor?
    /// Rows that just arrived in a streaming reply; they fade in.
    private var fresh: Set<String> = []
    /// The lines of group chat members whose bubbles took their place, which stay until those
    /// bubbles are there, so that nothing blinks between.
    private var leaving: [RowView] = []
    /// The anchor and the first row of the splices waiting to be laid out.
    private var spliced: (anchor: Anchor?, start: Int)?
    /// The group or fold that was just clicked. It stays where it is while its rows come and go.
    private var toggled: Anchor?
    private var layoutWidth: CGFloat = 0
    /// Where the pointer is over the transcript, and the row whose time and copy button it shows:
    /// the message under it, or the end of the reply under it.
    private var pointerAt: CGPoint?
    private var metaRowID: String?
    private static let measuring = DispatchQueue(label: "app.motile.heights", qos: .userInitiated)
    /// Stops the measuring that is under way, when rows or the width it measures for are gone.
    private var measuringStopped: OSAllocatedUnfairLock<Bool>?

    private struct Anchor {
        let id: String
        /// How far the viewport's top is below the top of the row.
        let delta: CGFloat

        func moved(from old: String, to new: String) -> Anchor { id == old ? Anchor(id: new, delta: delta) : self }
    }

    override init(frame: CGRect) {
        super.init(frame: frame)
        addSubview(scroller)
        fade.colors = [PlatformColor.clear, .black, .black, .clear].map(\.cgColor)
        edge.backgroundColor = PlatformColor.black.cgColor
        fadeMask.addSublayer(fade)
        fadeMask.addSublayer(edge)
        scroller.fadeMask = fadeMask
        document.addSubview(working)
        working.isHidden = true
        document.addSubview(goalLine)
        goalLine.isHidden = true
        goalLine.onClear = { [weak self] in self?.onClearGoal?() }
        goalLine.onSelect = { [weak self] in
            self?.hideSelectionBar()
            self?.views.values.forEach { $0.clearSelection() }
        }
        goalLine.onToggle = { [weak self] in
            self?.goalOpen.toggle()
            self?.updateVisible()
        }
        for lineage in [lineageTop, lineageEnd] {
            lineage.isHidden = true
            lineage.action = { [weak self] in
                guard let self, let parent = self.shownStartedBy else { return }
                self.onOpenThread?(parent)
            }
            document.addSubview(lineage)
        }
        contextTop.isHidden = true
        document.addSubview(contextTop)
        outline.stroke = Theme.findCurrent
        outline.lineWidth = Self.outlineWidth
        outline.isHidden = true
        // Over the bubbles, whose views come after it.
        #if os(macOS)
        outline.wantsLayer = true
        outline.layer?.zPosition = 1
        #else
        outline.layer.zPosition = 1
        #endif
        #if os(iOS)
        outline.isUserInteractionEnabled = false
        #endif
        document.addSubview(outline)

        dress(jumpButton, symbol: .arrowDown, tip: "Scroll to end") { [weak self] in self?.scrollToEnd() }
        topArrow = dress(topButton, symbol: .arrowUp, tip: "Scroll to top") { [weak self] in self?.scrollToStart() }
        topSpinner.tint = Theme.foreground
        topSpinner.frame = topArrow?.frame ?? .zero
        topSpinner.isHidden = true
        topArrow?.superview?.addSubview(topSpinner)
        #if os(macOS)
        selectionBar.isHidden = true
        FloatingViews.add(selectionBar)
        addSubview(selectionBar)
        #endif

        if Platform.hoverReveals {
            onHover = { [weak self] point in
                guard let self else { return }
                self.pointerAt = point.flatMap { self.isOnFloating($0) ? nil : $0 }
                self.updateMetaRow()
            }
        }
        scroller.onScroll = { [weak self] in self?.scrolled() }
        scroller.onUserScroll = { [weak self] began in
            if began { self?.userScrollBegan() } else { self?.userScrollEnded() }
        }
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    deinit {
        measuringStopped?.withLock { $0 = true }
        #if os(macOS)
        if let monitor = selectionBarMonitor { NSEvent.removeMonitor(monitor) }
        #endif
        glide?.invalidate()
    }

    // MARK: Geometry

    private var fullColumnWidth: CGFloat {
        let padding = inPanel ? Theme.panelComposerPadding + Theme.composerReach : Theme.contentPadding
        return max(200, min(bounds.width - padding * 2, Theme.contentWidth))
    }

    private var columnWidth: CGFloat { fullColumnWidth - facesColumn }

    private var columnX: CGFloat {
        ((bounds.width - fullColumnWidth) / 2).rounded() + facesColumn
    }

    private var viewportHeight: CGFloat { scroller.viewportHeight }
    /// What the viewport shows of the document, between the top bar and the composer.
    private var viewportRect: CGRect {
        CGRect(x: 0, y: scroller.offsetY + topInset, width: bounds.width, height: max(0, viewportHeight - topInset - shownBottomInset))
    }

    private var earlierDistance: CGFloat { viewportHeight * 3 }
    private var trimDistance: CGFloat { viewportHeight * 12 }

    /// Where the viewport's top is when it shows the end.
    /// On a whole point, so that the rows rest on whole pixels at the end.
    private var endY: CGFloat { max(0, (scroller.documentSize.height - viewportHeight).rounded(.down)) }

    /// Whether the line that says the agent is at work shows under the rows. The row that ends
    /// a turn replaces it right away, a moment before the server says that the agent stopped,
    /// unless agents it started work on. An agent that only monitors is shown by the composer
    /// instead, and so is one whose server is out of reach.
    private var showsWorking: Bool {
        guard activity.running, !activity.outOfReach, !showsLiveFold else { return false }
        // In a group chat it waits for the line of the member who answers, to stand beside its name.
        if facesColumn > 0, workingIndex > 0, case .user = rows[workingIndex - 1].kind { return false }
        return activity.agents > 0 || endOfRunningTurn == nil || rows.last?.id != endOfRunningTurn
    }

    /// Whether the fold of a chat's running turn is its working line. Only the calls an open one
    /// shows and the messages that wait come after it.
    private var showsLiveFold: Bool {
        chat && rows.dropLast(pendingCount).last { !$0.isQueued && !$0.inFold }?.isLiveFold == true
    }

    /// The row the working line goes above: the first of the messages that wait for the agent,
    /// which are the last rows, the one on its way to the server among them. Without them it goes
    /// under every row.
    private var workingIndex: Int {
        let end = rows.count - (hasPending && rows.last?.isQueued == false ? pendingCount : 0)
        var index = end
        while index > 0, rows[index - 1].isQueued { index -= 1 }
        return index == end ? rows.count : index
    }

    /// How far below the rows the working line stands: in a chat, its words where the next bubble
    /// would stand, a speaker's gap below the last one, or right under a row that keeps its own.
    private var workingTop: CGFloat {
        guard chat else { return 2 }
        if let (index, member) = workingBesideName {
            return MemberRowView.nameBaseline(member, underLine: rows[index].underLine) - working.baseline - heights[index]
        }
        let above = workingIndex > 0 ? rows[workingIndex - 1] : nil
        let gap = above?.keepsRoomBelow == true ? 0 : ProseRowView.speakerGap
        return (gap - working.capTop).rounded(.up)
    }
    /// How much closer the working line stands to an answer's bubble right above it, as a fold does,
    /// keeping what comes under it where it was.
    private var workingCloser: CGFloat {
        guard chat, workingBesideName == nil, workingIndex > 0, rows[workingIndex - 1].bubble != nil else { return 0 }
        return ToolRowView.closerToAnswer
    }
    /// The line of the member at work whose name the working line stands beside, which is right
    /// above it while nothing of its turn shows.
    private var workingBesideName: (index: Int, member: MemberLine)? {
        guard chat, workingIndex > 0, case .member(let member) = rows[workingIndex - 1].kind, member.working else { return nil }
        return (workingIndex - 1, member)
    }

    private var workingRoom: CGFloat {
        guard showsWorking else { return 0 }
        guard rows.indices.contains(workingIndex), rows[workingIndex].isQueued else {
            return workingBesideName == nil ? Self.workingHeight + workingTop - 2 : 0
        }
        let queued = rows[workingIndex]
        guard chat else { return Self.workingHeight + workingTop - 2 + (queued.underLine ? QueuedRowView.room : 0) }
        // A waiting message stands a speaker's gap under the line's words, as under a fold.
        return max(0, workingTop + working.baseline + ProseRowView.speakerGap - (queued.underLine ? 0 : queued.above))
    }
    /// How far below the rows and the working line the goal's stands: in the room the working line
    /// or a turn's end keeps under it, and in a chat a speaker's gap below a bubble.
    private var goalTop: CGFloat {
        guard !endsInTurnLine else { return -TurnEndRowView.roomBelow }
        guard chat, !showsWorking, let last = rows.last, !last.keepsRoomBelow else { return 0 }
        return ProseRowView.speakerGap
    }
    private var endsInTurnLine: Bool {
        guard !showsWorking else { return workingIndex == rows.count }
        guard case .turnEnd = rows.last?.kind else { return false }
        return true
    }
    private var goalRoom: CGFloat { shownGoal == nil ? 0 : goalTop + goalHeight }
    /// The speaker's gap the last row keeps under its words, which the room under the rows takes in.
    private var lastGap: CGFloat { !showsWorking && shownGoal == nil && endLineage == 0 && rows.last?.gapBelow == true ? ProseRowView.speakerGap : 0 }

    private var contentHeight: CGFloat {
        topPadding + (offsets.last ?? 0) + workingRoom + goalRoom + endLineage + shownBottomInset - lastGap
    }

    private func layoutFade() {
        guard bounds.height > 0 else { return }
        scroller.setTopBar(height: topInset)
        let fadeTop = TranscriptScroller.blursUnderTopBar ? [0, 0] : [topInset, fadePadding]
        let fadeStart = max(fadePadding + topLineage, bounds.height - bottomFade)
        let stops = fadeTop + [fadeStart, bounds.height]
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        fadeMask.frame = bounds
        fade.frame = bounds
        let edgeWidth = TranscriptScroller.indicatorWidth
        edge.frame = CGRect(x: bounds.width - edgeWidth, y: 0, width: edgeWidth, height: bounds.height)
        fade.locations = stops.map { NSNumber(value: Double(min(1, max(0, $0 / bounds.height)))) }
        CATransaction.commit()
    }

    override func layoutNow() {
        scroller.frame = bounds
        layoutFade()
        let middle = ((bounds.width - Self.jumpButtonSide) / 2).rounded()
        jumpButton.frame.origin = CGPoint(x: middle, y: jumpButtonY)
        topButton.frame.origin = CGPoint(x: middle, y: topButtonY)
        let windowSize = self.windowSize
        let windowChanged = measuresAhead && windowSize.map { $0 != TranscriptColumn.window } == true
        guard bounds.width != layoutWidth || windowChanged else {
            updateVisible()
            return
        }
        layoutWidth = bounds.width
        if measuresAhead {
            TranscriptColumn.width = columnWidth
            if let windowSize { TranscriptColumn.window = windowSize }
        }
        // Wrapping changes with the width, and what a program takes of the window with its size,
        // so every height is an estimate again.
        let anchor = currentAnchor()
        for index in measured.indices { measured[index] = false }
        stale.formUnion(views.keys)
        updateVisible(anchor: anchor)
        measureRows()
    }

    private var windowSize: CGSize? {
        #if os(macOS)
        window?.contentLayoutRect.size
        #else
        window?.bounds.size
        #endif
    }

    private func recomputeOffsets(from start: Int) {
        if offsets.count != rows.count + 1 {
            offsets = [CGFloat](repeating: 0, count: rows.count + 1)
            var y: CGFloat = 0
            for index in rows.indices {
                offsets[index] = y
                y += heights[index]
            }
            offsets[rows.count] = y
            return
        }
        var y = offsets[start]
        for index in start..<rows.count {
            offsets[index] = y
            y += heights[index]
        }
        offsets[rows.count] = y
    }

    /// The row that contains the distance `y` from the top of the first row.
    private func index(at y: CGFloat) -> Int {
        guard !rows.isEmpty else { return 0 }
        var low = 0
        var high = rows.count - 1
        while low < high {
            let middle = (low + high + 1) / 2
            if offsets[middle] <= y { low = middle } else { high = middle - 1 }
        }
        return low
    }

    private func currentAnchor() -> Anchor? {
        pinned ? nil : placed ?? revealedAnchor ?? viewportAnchor()
    }

    /// Where the viewport shows the rows, nil while it follows the end.
    var place: TranscriptPlace? {
        currentAnchor().map { TranscriptPlace(rowID: $0.id, delta: $0.delta) }
    }

    /// Whether the viewport is far enough above the end for the thread to open there again. A page
    /// is what shows of the rows without the keyboard, which moves the end as far down as it covers.
    var isFarFromEnd: Bool {
        let page = viewportHeight - topInset - shownBottomInset + keyboardHeight
        return endY - scroller.offsetY - keyboardHeight >= page * Self.keepsPlaceAfterPages
    }

    /// Where finding starts: the first row that shows below the top bar and a find bar that covers
    /// `cover`, which may not be up yet, and where its first whole line there is in its text.
    func findFrom(cover: CGFloat) -> FindFrom? {
        guard !rows.isEmpty else { return nil }
        let top = scroller.offsetY + topInset + cover - topPadding
        let index = self.index(at: top)
        let row = rows[index]
        return FindFrom(rowID: row.id, offset: views[row.id].map { $0.textOffset(below: top - offsets[index] + $0.bounds.minY) } ?? 0)
    }

    private func viewportAnchor() -> Anchor? {
        guard !rows.isEmpty else { return nil }
        let top = scroller.offsetY - topPadding
        let index = self.index(at: top)
        return Anchor(id: rows[index].id, delta: top - offsets[index])
    }

    private func height(of row: RowModel) -> CGFloat {
        measuredHeight(of: row) ?? RowView.estimatedHeight(row, width: columnWidth)
    }

    /// The row's height when it was measured for this width. An open row and a queued message
    /// have the heights their views give them.
    private func measuredHeight(of row: RowModel) -> CGFloat? {
        guard let measured = row.measured, measured.width == columnWidth, !expanded.contains(row.id), !row.isQueued else { return nil }
        return measured.height
    }

    /// Measures the rows that weren't measured for this width, off the main thread and the last
    /// ones first, and takes their heights as they come.
    private func measureRows() {
        measuringStopped?.withLock { $0 = true }
        measuringStopped = nil
        let width = columnWidth
        let waiting = rows.filter { $0.measured?.width != width }
        guard !waiting.isEmpty, bounds.width > 0 else { return }
        let stopped = OSAllocatedUnfairLock(initialState: false)
        measuringStopped = stopped
        Self.measuring.async { [weak self] in
            var batch: [(row: RowModel, height: CGFloat, message: MessageFit?)] = []
            for (count, row) in waiting.reversed().enumerated() {
                guard !stopped.withLock({ $0 }) else { return }
                let measure = RowView.measure(row, width: width)
                batch.append((row, measure.height, measure.message))
                guard batch.count == 50 || count == waiting.count - 1 else { continue }
                let measured = batch
                batch = []
                DispatchQueue.main.async { self?.take(measured, width: width) }
            }
        }
    }

    private func take(_ measured: [(row: RowModel, height: CGFloat, message: MessageFit?)], width: CGFloat) {
        guard width == columnWidth else { return }
        for (row, height, message) in measured {
            row.measured = (width, height)
            row.message = message
        }
        let anchor = currentAnchor()
        var firstChanged: Int?
        // A row on screen has the height its view gave it.
        for index in rows.indices where views[rows[index].id] == nil {
            guard let height = measuredHeight(of: rows[index]), abs(height - heights[index]) > 0.5 else { continue }
            heights[index] = height
            firstChanged = firstChanged ?? index
        }
        guard let firstChanged else { return }
        recomputeOffsets(from: firstChanged)
        updateVisible(anchor: anchor)
    }

    /// Under a sheet that hides it, it jumps rather than move a frame at a time.
    private var reducesMotion: Bool { Platform.reducesMotion || isCovered }

    /// Something presented over it hides most of it, as a sheet at its full height on a phone does.
    private var isCovered: Bool {
        #if os(iOS)
        let own = convert(bounds, to: nil)
        var presented = window?.rootViewController?.presentedViewController
        while let controller = presented {
            presented = controller.presentedViewController
            guard let shown = controller.viewIfLoaded, !isDescendant(of: shown) else { continue }
            let hidden = shown.convert(shown.bounds, to: nil).intersection(own)
            if !hidden.isNull, hidden.width * hidden.height >= 0.75 * own.width * own.height { return true }
        }
        return false
        #else
        false
        #endif
    }

    private var animates: Bool { activity.running && live && !reducesMotion }

    // MARK: Content

    func keepRows() {
        keepsRows = true
    }

    func reset(rows new: [RowModel], at place: TranscriptPlace? = nil, sameThread: Bool = false) {
        if keepsRows {
            showKept()
            opening = true
            DispatchQueue.main.async { [weak self] in self?.opening = false }
        }
        hideSelectionBar()
        lightingRow?.forgetLighting()
        lightingRow = nil
        for id in Array(views.keys) { recycle(id) }
        if sameThread { keepExpanded() } else { (expanded, goalOpen) = ([], false) }
        rows = new
        pendingCount = 0
        heights = new.map(height(of:))
        measured = [Bool](repeating: false, count: new.count)
        offsets = []
        recomputeOffsets(from: 0)
        requestedHighlight.removeAll()
        stale.removeAll()
        endOfRunningTurn = nil
        loadingEarlier = false
        loadingStart = false
        new.forEach(completeIfOpen)
        trimming = false
        heldAnchor = nil
        revealedAnchor = nil
        spliced = nil
        toggled = nil
        fresh.removeAll()
        retireLeaving()
        stopGlide()
        pin()
        if startsAtTop { pinned = false }
        if let place, new.contains(where: { $0.id == place.rowID }) {
            pinned = false
            placed = Anchor(id: place.rowID, delta: place.delta)
        }
        updateVisible(glides: false)
        measureRows()
    }

    private func showKept() {
        keepsRows = false
        shownStartedBy = startedBy
        showGoal()
        shownBottomInset = bottomInset
        jumpButton.frame.origin.y = jumpButtonY
        layoutFade()
    }

    func splice(start: Int, remove: Int, rows new: [RowModel]) {
        let coreCount = rows.count - pendingCount
        guard start >= 0, remove >= 0, start + remove <= coreCount else { return }
        // The rows around the clicked one can change with it, as a reply above a fold does.
        let opening = toggled.flatMap { toggled in new.contains { $0.id == toggled.id } ? toggled : nil }
        var anchor = opening ?? currentAnchor()
        let range = start..<(start + remove)
        // The server has the message now: its row takes the place of the copy shown while it
        // travelled, and as a first guess its height.
        let inFront = start == 0 && remove == 0 && coreCount > 0
        let sentHeight = hasPending && !inFront && new.contains(where: \.isSentMessage) ? heights.last : nil
        let timeHeight = sentHeight != nil && pendingCount > 1 ? heights[heights.count - 2] : nil
        if sentHeight != nil {
            if let sent = keepPendingOpen(as: new) {
                anchor = anchor?.moved(from: RowModel.pendingID, to: sent)
                spliced = spliced.map { ($0.anchor?.moved(from: RowModel.pendingID, to: sent), $0.start) }
            }
            removePending()
        }

        // A row that is replaced by one with the same id keeps its view and, as a first guess,
        // its height: it is usually the same row with more text.
        var known: [String: CGFloat] = [:]
        for index in range { known[rows[index].id] = heights[index] }
        let kept = Set(new.map(\.id))
        var lines: Set<String> = []
        for index in range where !kept.contains(rows[index].id) {
            if case .member(let member) = rows[index].kind { lines.insert(member.botID) }
            if case .member = rows[index].kind, let view = views[rows[index].id], view.frame.intersects(viewportRect) {
                views.removeValue(forKey: rows[index].id)
                stale.remove(rows[index].id)
                leaving.append(view)
                continue
            }
            recycle(rows[index].id)
        }

        // What opens shows at once; only what streams in fades. A member's bubbles that take the
        // place of its line show at once, as the line did.
        let fades = animates && opening == nil
        if fades {
            let replacesLine = { (row: RowModel) in row.bubble?.member.map { lines.contains($0.botID) } ?? false }
            fresh.formUnion(new.filter { known[$0.id] == nil && !$0.isSentMessage && !replacesLine($0) }.map(\.id))
        }
        rows.replaceSubrange(range, with: new)
        new.forEach(completeIfOpen)
        if activity.running, let last = rows.last, case .turnEnd = last.kind, kept.contains(last.id) {
            endOfRunningTurn = last.id
        }
        heights.replaceSubrange(range, with: new.map { row in
            measuredHeight(of: row) ?? known[row.id] ?? (row.isSentMessage ? sentHeight : nil) ?? (row.isTime ? timeHeight : nil)
                ?? height(of: row)
        })
        measured.replaceSubrange(range, with: [Bool](repeating: false, count: new.count))
        offsets = []
        recomputeOffsets(from: 0)
        for row in new {
            guard let view = views[row.id] else { continue }
            // The same id can become another kind of row, as when prose turns out to be code.
            guard view.reuseKey == RowView.reuseKey(for: row) else {
                recycle(row.id)
                continue
            }
            view.configure(row)
            view.mark(marks(for: row.id))
            view.fadesGrowth = fades
            stale.insert(row.id)
        }
        if opening != nil {
            // Opening a row shouldn't drag the view to the end.
            spliced = nil
            toggled = nil
            let wasPinned = pinned
            pinned = false
            updateVisible(anchor: anchor)
            pinned = wasPinned && contentHeight - (scroller.offsetY + viewportHeight) < Self.pinDistance
            updateJumpButton()
            showSpliced(anchor: anchor, start: start)
        } else if let revealing, new.contains(where: { $0.id == revealing.rowID }) {
            // The row a reveal waits for goes straight into sight, with no frame of the rows before.
            spliced = spliced.map { ($0.anchor, min($0.start, start)) } ?? (anchor, start)
            layOutSpliced()
        } else if let waiting = spliced {
            spliced = (waiting.anchor, min(waiting.start, start))
        } else {
            // Many splices come at once while a thread streams: the rows are laid out once after them.
            spliced = (anchor, start)
            DispatchQueue.main.async { [weak self] in self?.layOutSpliced() }
        }
        guard new.contains(where: { $0.measured?.width != columnWidth }) else { return }
        measureRows()
    }

    /// Lays out the rows spliced in since the last layout, with the viewport where it was.
    private func layOutSpliced() {
        guard let (anchor, start) = spliced else { return }
        spliced = nil
        let waiting = revealing
        // Rows put in front of the ones shown don't move the viewport, so there is nothing to glide to.
        updateVisible(anchor: anchor, glides: start > 0)
        if let waiting, rows.contains(where: { $0.id == waiting.rowID }) {
            reveal(rowID: waiting.rowID, range: waiting.range, lit: waiting.lit)
        }
        showSpliced(anchor: anchor, start: start)
    }

    /// What follows laying the rows out after a splice.
    private func showSpliced(anchor: Anchor?, start: Int) {
        // Only what came into view fades in; the rest is simply there when it is scrolled to.
        fresh.removeAll()
        retireLeaving()
        if start == 0, anchor != nil, scroller.offsetY < -0.5 { heldAnchor = anchor }
        trimEarlierIfFar()
        loadEarlierIfNear()
    }

    func setEarlier(_ earlier: Bool) {
        let shown = topLineage
        hasEarlier = earlier
        // Rows waiting to be laid out leave the viewport where it was; it is looked at once they are.
        guard spliced == nil else { return }
        if topLineage != shown { updateVisible() }
        updateJumpButton()
        loadEarlierIfNear()
    }

    private func loadEarlierIfNear() {
        guard hasEarlier, !loadingEarlier, !loadingStart, spliced == nil, !rows.isEmpty, bounds.width > 0 else { return }
        let y = scroller.offsetY
        // Rows that come in front while the view bounces at the top can't be scrolled past.
        guard y > -0.5, y < earlierDistance else { return }
        loadingEarlier = true
        onNeedEarlier? { [weak self] in
            self?.loadingEarlier = false
            self?.loadEarlierIfNear()
        }
    }

    private func trimEarlierIfFar() {
        guard pinned, !userScrolling, !trimming, endY > trimDistance else { return }
        let keptFrom = index(at: endY - trimDistance / 2 - topPadding)
        trimming = true
        onTrimEarlier?(rows.count - keptFrom) { [weak self] in self?.trimming = false }
    }

    /// Shows a message at the end before the server has confirmed it, with the time above it in a
    /// chat, or takes it away again.
    func setPending(_ new: [RowModel]) {
        if hasPending, new.last?.messageText != rows.last?.messageText { expanded.remove(RowModel.pendingID) }
        removePending()
        if !new.isEmpty {
            rows.append(contentsOf: new)
            heights.append(contentsOf: new.map(height(of:)))
            measured.append(contentsOf: [Bool](repeating: false, count: new.count))
            pendingCount = new.count
            pin()
        }
        offsets = []
        recomputeOffsets(from: 0)
        updateVisible()
    }

    /// The message on its way that the user opened is open, in the same view, as the row the server
    /// has it as, whose id this is.
    private func keepPendingOpen(as new: [RowModel]) -> String? {
        guard expanded.remove(RowModel.pendingID) != nil, let text = rows.last?.messageText,
              let sent = new.last(where: { $0.messageText == text })?.id else { return nil }
        expanded.insert(sent)
        views[sent] = views.removeValue(forKey: RowModel.pendingID)
        return sent
    }

    private func removePending() {
        guard hasPending else { return }
        for row in rows.suffix(pendingCount) { recycle(row.id) }
        rows.removeLast(pendingCount)
        heights.removeLast(pendingCount)
        measured.removeLast(pendingCount)
        pendingCount = 0
    }

    func setActivity(_ activity: Activity) {
        if !activity.running || activity.startedAt != self.activity.startedAt { endOfRunningTurn = nil }
        self.activity = activity
        working.update(activity)
        guard animates else { return updateVisible() }
        updateVisible(follows: false)
        land()
    }

    /// The row's code has been highlighted; shows the colours if the row is on screen.
    func recolor(rowID: String, content: CodeContent) {
        (views[rowID] as? CodeRowView)?.recolor(content)
    }

    func scrollToEnd() {
        pin()
        updateVisible()
        trimEarlierIfFar()
    }

    /// Goes to the thread's first row, with the thread's first turns fetched first. The core is asked even
    /// when they are loaded: it lets go of a reveal that still waits for the server.
    func scrollToStart() {
        guard !loadingStart else { return }
        leaveForStart()
        guard let onNeedStart else { return showStart() }
        loadingStart = true
        starts += 1
        let start = starts
        onNeedStart { [weak self] in
            guard let self, self.loadingStart, self.starts == start else { return }
            self.loadingStart = false
            self.showStart()
        }
    }

    /// Lets go of whatever else would move the viewport.
    private func leaveForStart() {
        stopGlide()
        // On the Mac, the finger that clicks has already ended the momentum.
        #if os(iOS)
        scroller.stop()
        #endif
        pinned = false
        userScrolling = false
        reveals += 1
        revealing = nil
        revealedAnchor = nil
        heldAnchor = nil
        toggled = nil
        placed = nil
    }

    private func showStart() {
        leaveForStart()
        // The first turns' splice is laid out here, or its wait would put back where the viewport was.
        let waiting = spliced
        spliced = nil
        scroll(to: 0)
        updateVisible(anchor: viewportAnchor(), follows: false)
        if let waiting { showSpliced(anchor: nil, start: waiting.start) }
        updateJumpButton()
    }

    /// Follows the end from now on, whatever the user was doing with the viewport.
    private func pin() {
        pinned = true
        revealedAnchor = nil
        userScrolling = false
        bounceEnd = nil
        placed = nil
    }

    // MARK: Rows on screen

    private func view(for row: RowModel) -> RowView {
        if let view = views[row.id] { return view }
        let key = RowView.reuseKey(for: row)
        let view: RowView
        if let reused = pool[key]?.popLast() {
            view = reused
            view.isHidden = false
        } else {
            view = RowView.make(for: row)
            view.owner = self
            document.addSubview(view)
        }
        view.configure(row)
        view.mark(marks(for: row.id))
        view.showsMeta = !Platform.hoverReveals || row.id == metaRowID
        view.opacity = 1
        if fresh.remove(row.id) != nil {
            view.opacity = 0
            view.fade(to: 1, duration: 0.35)
        }
        views[row.id] = view
        stale.insert(row.id)
        if row.needsHighlight, !requestedHighlight.contains(row.id) {
            requestedHighlight.insert(row.id)
            pendingHighlight.append(row.id)
        }
        return view
    }

    private var pendingHighlight: [String] = []
    private var rowsInView: Set<String> = []

    /// Gives the views of the rows that left the screen back first, so that the rows that came
    /// into it take those instead of new ones.
    private func recycleViews(outside first: Int, from top: CGFloat, to bottom: CGFloat) {
        var shown = Set<String>()
        var (index, y) = (first, top)
        while index < rows.count, y < bottom {
            shown.insert(rows[index].id)
            y += heights[index]
            index += 1
        }
        for id in Array(views.keys) where !shown.contains(id) { recycle(id) }
    }

    private func recycle(_ id: String) {
        guard let view = views.removeValue(forKey: id) else { return }
        stale.remove(id)
        retire(view)
    }

    private func retireLeaving() {
        leaving.forEach(retire)
        leaving.removeAll()
    }

    private func retire(_ view: RowView) {
        view.clearSelection()
        view.recycled()
        let key = view.reuseKey
        if (pool[key]?.count ?? 0) < Self.pooledPerKind {
            view.isHidden = true
            pool[key, default: []].append(view)
        } else {
            view.removeFromSuperview()
        }
    }

    /// The user scrolled. Scrolling up, by however little, stops following the end; coming down
    /// near the end follows it again. The way back from a bounce past an edge is neither.
    private func scrolled() {
        guard !updating else { return }
        revealedAnchor = nil
        let y = scroller.offsetY
        let end = endY
        let rising = y < lastScrollY - 0.5
        let falling = y > lastScrollY + 0.5
        // A window made taller also leaves the viewport past the end, without moving it. The bounce
        // comes back to the very end, not the whole point `endY` rests on.
        let last = max(0, scroller.documentSize.height - viewportHeight)
        if falling, y > last + 0.5 { bounceEnd = last }
        let bouncing = y < 0 || (bounceEnd.map { y > $0 - 0.5 } ?? false)
        if rising, !bouncing, y < end - 1 {
            pinned = false
        } else if !rising, end - y < Self.pinDistance {
            pinned = true
        }
        if let settled = bounceEnd, y < settled + 0.5 { bounceEnd = nil }
        lastScrollY = y
        var anchor = viewportAnchor()
        if let held = heldAnchor, y > -0.5 {
            anchor = held
            heldAnchor = nil
        }
        updateVisible(anchor: anchor, follows: false)
        land()
        loadEarlierIfNear()
        trimEarlierIfFar()
        placeMoved()
    }

    /// Has `onPlaceSettled` asked once the viewport has rested for a moment.
    private func placeMoved() {
        guard onPlaceSettled != nil, !placeSettling else { return }
        placeSettling = true
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.5) { [weak self] in
            guard let self else { return }
            self.placeSettling = false
            guard !self.userScrolling else { return self.placeMoved() }
            self.onPlaceSettled?()
        }
    }

    private func userScrollBegan() {
        placed = nil
        userScrolling = true
        stopGlide()
    }

    private func userScrollEnded() {
        userScrolling = false
        land()
        trimEarlierIfFar()
    }

    /// Brings a view that follows the end to rest on it, once the user has let go of it.
    private func land() {
        guard pinned, !userScrolling else { return }
        let distance = endY - scroller.offsetY
        guard distance > 0.5 else { return }
        guard distance < viewportHeight, !reducesMotion else {
            updateVisible()
            return
        }
        startGlide()
    }

    /// Makes the views for the rows in and near the viewport, measures the ones that need it,
    /// and keeps the viewport where it was: at the end if it follows the end, otherwise with
    /// `anchor` in the same place.
    private func updateVisible(anchor: Anchor? = nil, follows: Bool = true, glides: Bool = true) {
        guard !updating, bounds.width > 0 else { return }
        updating = true
        defer { updating = false }
        let anchor = anchor ?? currentAnchor()
        let width = columnWidth
        let x = columnX
        // The rows under the working line stand lower by its height.
        let firstLowered = workingIndex
        working.chat = chat
        working.besideName = workingBesideName.map { MemberRowView.besideName($0.member.name) }
        let workingRoom = self.workingRoom
        if shownGoal != nil {
            goalHeight = goalLine.layout(width: width, inset: chat ? ChatBubble.padding : 0, open: goalOpen)
        }

        var laidOut = Set<String>()
        // Measuring changes heights, which moves the viewport, which changes what is visible.
        // It settles in a pass or two.
        for _ in 0..<4 {
            position(anchor: anchor, follows: follows, glides: glides)
            let top = scroller.offsetY - topPadding - Self.overscan
            let bottom = scroller.offsetY + viewportHeight - topPadding + Self.overscan

            var index = self.index(at: top)
            var y = rows.isEmpty ? 0 : offsets[index]
            recycleViews(outside: index, from: y, to: bottom)
            var firstChanged: Int?
            var onScreen = Set<String>()
            while index < rows.count, y < bottom {
                let row = rows[index]
                let view = self.view(for: row)
                let reach = view.spansFaces ? facesColumn : 0
                if !measured[index] || stale.contains(row.id) {
                    let height = view.place(width: width + reach)
                    stale.remove(row.id)
                    laidOut.insert(row.id)
                    measured[index] = true
                    if abs(height - heights[index]) > 0.5 {
                        heights[index] = height
                        firstChanged = firstChanged ?? index
                    }
                }
                let lowered = index >= firstLowered ? workingRoom : 0
                // A chat's rows stand on whole pixels, so that a bubble's text sits where its bubble says.
                let rowY = topPadding + y + lowered
                view.frame = CGRect(x: x - reach, y: chat ? ChatText.onPixels(rowY) : rowY, width: width + reach, height: heights[index])
                onScreen.insert(row.id)
                y += heights[index]
                index += 1
            }
            for id in Array(views.keys) where !onScreen.contains(id) { recycle(id) }
            guard let firstChanged else { break }
            recomputeOffsets(from: firstChanged)
        }
        position(anchor: anchor, follows: follows, glides: glides)
        if viewportHeight > 0 { placed = nil }
        retireLeaving()

        let workingY = firstLowered < offsets.count ? offsets[firstLowered] : 0
        working.frame = CGRect(x: x, y: topPadding + workingY + workingTop - workingCloser, width: width, height: Self.workingHeight)
        working.isHidden = !showsWorking
        let rowsEnd = topPadding + (offsets.last ?? 0) + workingRoom
        goalLine.frame = CGRect(x: x, y: rowsEnd + goalTop, width: width, height: goalHeight)
        // The lines across reach over the faces' room, as the rows that span it do.
        lineageTop.frame = CGRect(x: x - facesColumn, y: topPadding - topLineage, width: width + facesColumn, height: LineageView.height)
        lineageTop.isHidden = topLineage == 0 || shownStartedBy == nil
        contextTop.frame = lineageTop.frame
        contextTop.isHidden = topLineage == 0 || contextFrom == nil
        lineageEnd.frame = CGRect(x: x - facesColumn, y: rowsEnd + goalRoom, width: width + facesColumn, height: LineageView.height)
        // The one at the end only shows while the one at the top is out of sight; its room stays,
        // so that nothing moves when it does.
        let topInSight = topLineage > 0 && lineageTop.frame.maxY > scroller.offsetY + topInset
        lineageEnd.isHidden = endLineage == 0 || topInSight
        placeFaces()
        if outlined != nil { placeOutline() }
        placeSelectionBar()
        updateJumpButton()
        updateMetaRow()
        for view in views.values { view.viewportMoved() }
        HungDropdown.shared.followSource()
        // A row laid out again starts unlit, though the pointer may still be over it.
        PlatformView.hoverAgainInside(laidOut.compactMap { views[$0] })
        if !pendingHighlight.isEmpty {
            let ids = pendingHighlight
            pendingHighlight.removeAll()
            onNeedHighlight?(ids)
        }
        let inView = Set(views.keys)
        if inView != rowsInView {
            rowsInView = inView
            onRowsInView?(Array(inView))
        }
        if let revealing, viewportHeight > 0, rows.contains(where: { $0.id == revealing.rowID }) {
            self.revealing = nil
            let waited = reveals
            DispatchQueue.main.async { [weak self] in
                guard let self, self.reveals == waited, self.rows.contains(where: { $0.id == revealing.rowID }) else { return }
                self.reveal(rowID: revealing.rowID, range: revealing.range, lit: revealing.lit)
            }
        }
    }

    /// Stands each member's face beside the last bubble of its run, as Telegram does its avatars: it
    /// rides the composer's top, as far over it as the jump to the end, held within the run's bubbles.
    private func placeFaces() {
        let glides = facesGlide
        facesGlide = false
        var shown = Set<String>()
        defer {
            for (id, face) in faces where !shown.contains(id) {
                face.closeCard()
                face.isHidden = true
                faces[id] = nil
                sparedFaces.append(face)
            }
        }
        guard facesColumn > 0, !rows.isEmpty else { return }
        let line = viewportRect.maxY + (shownBottomInset > 0 ? Self.composerGap - Self.jumpButtonGap : 0)
        let lowered = workingIndex
        let workingRoom = self.workingRoom
        let rowTop = { (index: Int) in self.topPadding + self.offsets[index] + (index >= lowered ? workingRoom : 0) }
        var index = self.index(at: viewportRect.minY - topPadding)
        while index < rows.count, rowTop(index) < line {
            guard rows[index].bubble?.member != nil else {
                index += 1
                continue
            }
            var first = index
            while first > 0, rows[first].bubble?.first != true { first -= 1 }
            var last = index
            while last + 1 < rows.count, rows[last].bubble?.last != true { last += 1 }
            index = last + 1
            guard let bubble = rows[last].bubble, bubble.showsFace, let member = bubble.member else { continue }
            let id = rows[last].id
            let face = faces[id] ?? sparedFaces.popLast() ?? {
                let face = RunFaceView()
                document.addSubview(face)
                return face
            }()
            let fresh = faces[id] == nil
            faces[id] = face
            shown.insert(id)
            if fresh {
                face.show(member.drawing, color: member.color, name: member.name)
                let mention = MemberMention(botID: member.botID, name: member.name, color: member.color)
                face.onOpen = { [weak self] in self?.openMention(.member(mention)) }
            }
            let side = ChatBubble.faceSide
            let top = rowTop(first) + (rows[first].bubble?.above ?? 0)
            let bottom = rowTop(last) + heights[last]
            let y = min(bottom - side, max(top, min(bottom, line) - side))
            let frame = CGRect(x: columnX - facesColumn, y: ChatText.onPixels(y + 0.001, .down), width: side, height: side)
            move(face, to: frame, glides: glides && !fresh)
            face.isHidden = false
        }
    }

    private func move(_ face: RunFaceView, to frame: CGRect, glides: Bool) {
        guard face.frame != frame else { return }
        #if os(iOS)
        guard glides, !reducesMotion else {
            face.frame = frame
            return
        }
        UIView.animate(withDuration: 0.3, delay: 0, options: [.beginFromCurrentState, .curveEaseOut]) { face.frame = frame }
        #else
        face.frame = frame
        #endif
    }

    /// Sizes the document and puts the viewport where it belongs.
    private func position(anchor: Anchor?, follows: Bool, glides: Bool) {
        let height = max(contentHeight, viewportHeight)
        scroller.setDocument(width: bounds.width, height: height)
        let end = height - viewportHeight
        let current = scroller.offsetY
        // Rows that got shorter pull the viewport up with them, which isn't the user scrolling up.
        lastScrollY = current
        // Past an edge the scroll view is bouncing back by itself; moving it then makes it shake.
        guard current > -0.5, bounceEnd == nil || current < end + 0.5 else { return }
        // While the user scrolls, the viewport is theirs.
        let toEnd = pinned && follows && !userScrolling
        var target = current
        if toEnd {
            target = end
        } else if let anchor, let index = rows.firstIndex(where: { $0.id == anchor.id }) {
            target = offsets[index] + anchor.delta + topPadding
        }
        target = max(0, min(target, end))
        let distance = target - current
        guard abs(distance) > 0.5 else { return }
        // A streaming reply pushes the end down a block at a time; the viewport glides after it.
        if glides, toEnd, animates || glide != nil, distance > 0, distance < viewportHeight {
            startGlide()
            return
        }
        scroll(to: target)
    }

    /// Rows are stacked without room between them and are as wide as the column for this,
    /// so the pointer never leaves a message on its way to the message's copy button.
    private func updateMetaRow() {
        guard Platform.hoverReveals else { return }
        let column = columnX..<(columnX + columnWidth)
        let id = pointerAt.flatMap { point in
            column.contains(point.x) ? metaRow(at: point.y + scroller.offsetY - topPadding) : nil
        }
        guard id != metaRowID else { return }
        if let metaRowID { views[metaRowID]?.showsMeta = false }
        metaRowID = id
        if let id { views[id]?.showsMeta = true }
    }

    /// Whether what floats over the rows is at the point.
    private func isOnFloating(_ point: CGPoint) -> Bool {
        #if os(macOS)
        let floating = [jumpButton, topButton, selectionBar] as [PlatformView]
        #else
        let floating = [jumpButton, topButton] as [PlatformView]
        #endif
        return floating.contains { !$0.isHidden && $0.frame.contains(point) }
    }

    private func metaRow(at y: CGFloat) -> String? {
        guard !rows.isEmpty, y >= 0, y < offsets[rows.count] else { return nil }
        let under = index(at: y)
        guard !rows[under].isUser else { return rows[under].id }
        if case .fold = rows[under].kind { return rows[under].id }
        for row in rows[under...] {
            guard !row.isUser else { return nil }
            if case .turnEnd = row.kind { return row.id }
        }
        return nil
    }

    /// A round button over the rows with an arrow, in glass on iOS.
    @discardableResult
    private func dress(_ button: SurfaceView, symbol: Symbol, tip: String, action: @escaping () -> Void) -> SymbolView {
        let side = Self.jumpButtonSide
        button.radius = side / 2
        button.frame = CGRect(x: 0, y: 0, width: side, height: side)
        button.isHidden = true
        button.tip = tip
        button.describe(tip, button: true)
        #if os(iOS)
        let glass = GlassView(frame: button.bounds)
        button.addSubview(glass)
        let arrow = SymbolView(symbol, size: .lg, tint: Theme.foreground)
        let arrowSide = PlatformImage.symbolSide(.lg)
        let arrowParent = glass.content
        #else
        button.fill = Theme.popover
        button.stroke = Theme.borderPopover
        button.onHover = { [weak self, weak button] point in
            button?.fill = point == nil ? Theme.popover : Theme.borderPopover
            self?.jumpHovered = point != nil
        }
        button.drop = (.md, .shadow)
        FloatingViews.add(button)
        let arrow = SymbolView(symbol, size: ControlSize.regular.symbol, tint: Theme.foreground)
        let arrowSide = ControlSize.regular.symbolSide
        let arrowParent = button
        #endif
        arrow.frame = CGRect(x: (side - arrowSide) / 2, y: (side - arrowSide) / 2, width: arrowSide, height: arrowSide)
        arrowParent.addSubview(arrow)
        button.onClick = action
        addSubview(button)
        return arrow
    }

    /// The way to the end shows once the end is out of sight, and the way to the top three screens
    /// up from the end, unless something lies over it. A page has rules of its own.
    private func updateJumpButton() {
        guard !startsAtTop else { return updatePageJumps() }
        let distance = endY - scroller.offsetY
        show(jumpButton, !pinned && !rows.isEmpty && distance >= jumpDistance)
        let atTop = !hasEarlier && scroller.offsetY < viewportHeight
        show(topButton, !topTaken && !rows.isEmpty && !atTop && distance >= topDistance)
    }

    private func updatePageJumps() {
        let moved = pageJumps.follow(offset: scroller.offsetY, content: scroller.documentSize.height, screen: viewportHeight)
        if moved { pageMovedAt = CACurrentMediaTime() }
        showPageJump()
        restPageJumps(after: PageJumps.rest)
    }

    /// Lets the way that shows go once the page has rested, and the pointer isn't on it.
    private func restPageJumps(after wait: TimeInterval) {
        guard pageJumps.shown != nil, !pageResting else { return }
        pageResting = true
        DispatchQueue.main.asyncAfter(deadline: .now() + wait) { [weak self] in
            guard let self else { return }
            self.pageResting = false
            guard !self.jumpHovered else { return self.restPageJumps(after: PageJumps.rest) }
            let left = self.pageMovedAt + PageJumps.rest - CACurrentMediaTime()
            guard left <= 0 else { return self.restPageJumps(after: left) }
            self.pageJumps.rested()
            self.showPageJump()
        }
    }

    private func showPageJump() {
        let way = rows.isEmpty || (topTaken && pageJumps.shown == .top) ? nil : pageJumps.shown
        show(topButton, way == .top)
        show(jumpButton, way == .bottom)
    }

    private func show(_ button: SurfaceView, _ shown: Bool) {
        guard shown == button.isHidden else { return }
        button.isHidden = !shown
        #if os(macOS)
        guard !shown else { return }
        button.fill = Theme.popover
        jumpHovered = false
        #endif
    }

    private func scroll(to y: CGFloat) {
        let wasUpdating = updating
        updating = true
        scroller.scroll(to: y)
        lastScrollY = scroller.offsetY
        bounceEnd = nil
        updating = wasUpdating
    }

    private func startGlide() {
        guard glide == nil else { return }
        let link = ticker(target: self, selector: #selector(glideStep))
        link.add(to: .main, forMode: .common)
        glide = link
    }

    private func stopGlide() {
        glide?.invalidate()
        glide = nil
    }

    /// Goes a little over a fifth of the way in every sixtieth of a second, whatever the display's
    /// rate, and never slower than two points in that time.
    @objc private func glideStep(_ link: CADisplayLink) {
        let y = scroller.offsetY
        let remaining = endY - y
        guard pinned, !userScrolling, remaining > 0.5 else {
            stopGlide()
            return
        }
        guard !isCovered else {
            stopGlide()
            return updateVisible()
        }
        let sixtieths = max(0.25, (link.targetTimestamp - link.timestamp) * 60)
        let step = max(2 * sixtieths, remaining * (1 - pow(0.78, sixtieths)))
        scroll(to: y + min(remaining, step))
        updateVisible(follows: false)
    }

    // MARK: Finding

    func setFound(_ found: [String: FoundMarks]) {
        guard found != self.found else { return }
        let changed = Set(found.keys).union(self.found.keys).filter { found[$0] != self.found[$0] }
        self.found = found
        for id in changed { views[id]?.mark(marks(for: id)) }
    }

    /// What finding found in the row, or else what a quote's chip lit there.
    private func marks(for id: String) -> FoundMarks? {
        found[id] ?? litMarks.flatMap { $0.rowID == id ? $0.marks : nil }
    }

    /// Outlines the reply the row starts, as an answer's chip brings it into sight: it holds, then fades.
    private func outlineReply(startingAt rowID: String) {
        guard let row = rows.first(where: { $0.id == rowID }) else { return }
        outlined = row.itemID
        outline.radius = row.isBubble ? ChatBubble.radius : Radius.lg
        outline.opacity = 1
        placeOutline()
        let item = row.itemID
        DispatchQueue.main.asyncAfter(deadline: .now() + RevealLight.hold) { [weak self] in
            guard let self, self.outlined == item else { return }
            self.outline.fade(to: 0, duration: RevealLight.fade)
            DispatchQueue.main.asyncAfter(deadline: .now() + RevealLight.fade) { [weak self] in
                guard let self, self.outlined == item else { return }
                self.outlined = nil
                self.outline.isHidden = true
            }
        }
    }

    /// How tall the rows of the reply that starts at the row are together.
    private func replyHeight(startingAt rowID: String) -> CGFloat? {
        guard let start = rows.firstIndex(where: { $0.id == rowID }), offsets.count == rows.count + 1 else { return nil }
        var end = start
        while end + 1 < rows.count, rows[end + 1].itemID == rows[start].itemID { end += 1 }
        return offsets[end + 1] - offsets[start]
    }

    private func hideSelectionBar() {
        #if os(macOS)
        selectedRowID = nil
        selectionBar.isHidden = true
        if let monitor = selectionBarMonitor { NSEvent.removeMonitor(monitor) }
        selectionBarMonitor = nil
        #endif
    }

    #if os(macOS)
    private static let selectionBarGap: CGFloat = 6
    private static let selectionBarMargin: CGFloat = 8

    /// Puts the selection bar by where the pointer let go: above the first line when the
    /// selection was drawn up or is one line, under the last one when it was drawn down, on the
    /// other side when there is no room, and inside the reply's column. It goes while the
    /// selection is out of sight.
    private func placeSelectionBar() {
        guard let id = selectedRowID else { return }
        guard let view = views[id], let selection = view.selectedWords else { return hideSelectionBar() }
        let size = selectionBar.frame.size
        let first = convert(selection.first, from: view)
        let last = convert(selection.last, from: view)
        let focus = selection.focus.map { convert($0, from: view) }
        let top = topInset + findCover
        let bottom = bounds.height - bottomInset
        guard last.maxY > top, first.minY < bottom else {
            selectionBar.isHidden = true
            return
        }
        let gap = Self.selectionBarGap
        let margin = Self.selectionBarMargin
        let drawnDown = last.minY > first.minY && (focus.map { $0.y >= last.minY } ?? false)
        let line = drawnDown ? last : first
        let above = first.minY - gap - size.height
        let below = last.maxY + gap
        let onLine = drawnDown ? last.minY - gap - size.height : first.maxY + gap
        let fits = { (y: CGFloat) in y >= top + margin && y + size.height <= bottom - margin }
        let y = (drawnDown ? [below, above] : [above, below]).first(where: fits)
            ?? max(top + margin, min(onLine, bottom - margin - size.height))
        let anchor = focus.map { max(line.minX, min($0.x, line.maxX)) } ?? line.midX
        let text = convert(view.shownFrame, from: view).insetBy(dx: RowTextView.overhang, dy: 0)
        let lowest = max(margin, text.minX)
        let highest = min(bounds.width - margin, text.maxX) - size.width
        let x = max(lowest, min(anchor - size.width / 2, highest))
        selectionBar.frame.origin = CGPoint(x: x.rounded(), y: y.rounded())
        selectionBar.isHidden = false
    }

    /// A press anywhere but on the bar, and a key, put the bar away and leave the selection. The
    /// Escape that does is taken.
    private func watchAroundSelectionBar() {
        guard selectionBarMonitor == nil else { return }
        selectionBarMonitor = NSEvent.addLocalMonitorForEvents(matching: [.leftMouseDown, .rightMouseDown, .otherMouseDown, .keyDown]) { [weak self] event in
            guard let self, self.selectedRowID != nil else { return event }
            if event.type == .keyDown {
                let shown = !self.selectionBar.isHidden
                self.hideSelectionBar()
                return shown && event.keyCode == 53 ? nil : event
            }
            if !self.isOnSelectionBar(event) { self.hideSelectionBar() }
            return event
        }
    }

    /// An event of no window, as one posted to the app is, says where it is on the screen.
    private func isOnSelectionBar(_ event: NSEvent) -> Bool {
        guard let window, !selectionBar.isHidden, event.window == nil || event.window === window else { return false }
        let inWindow = event.window == nil ? window.convertPoint(fromScreen: event.locationInWindow) : event.locationInWindow
        return selectionBar.bounds.contains(selectionBar.convert(inWindow, from: nil))
    }

    private func pressSelectionBar(_ act: (TextSelection, String) -> Void) {
        guard let id = selectedRowID, let view = views[id], let selection = view.selectedWords else { return hideSelectionBar() }
        hideSelectionBar()
        view.clearSelection()
        act(selection, id)
    }
    #else
    private func placeSelectionBar() {}
    #endif

    /// Puts the outline on the edge of its message's bubble, or around the rows of the reply it is
    /// of, past the column's sides.
    private func placeOutline() {
        guard let item = outlined, let start = rows.firstIndex(where: { $0.itemID == item }), offsets.count == rows.count + 1 else {
            outline.isHidden = true
            return
        }
        var end = start
        while end + 1 < rows.count, rows[end + 1].itemID == item { end += 1 }
        let lowered = start >= workingIndex ? workingRoom : 0
        let isBubble = rows[start].isBubble
        let shown = { [self] (index: Int) -> CGRect? in
            guard let view = views[rows[index].id], let frame = isBubble ? view.bubbleFrame : view.shownFrame else { return nil }
            return view.convert(frame, to: document)
        }
        let column = CGRect(x: columnX, y: 0, width: columnWidth, height: 0)
        // Its parts are as wide as one another; with none in sight there is nothing to outline.
        guard let sides = isBubble ? (start ... end).lazy.compactMap(shown).first : column else {
            outline.isHidden = true
            return
        }
        let reach = isBubble ? 0 : Self.outlineReach
        let sideReach = isBubble ? 0 : Self.outlineSideReach
        let top = (shown(start)?.minY ?? topPadding + offsets[start] + lowered) - reach
        let bottom = (shown(end)?.maxY ?? topPadding + offsets[end + 1] + lowered) + reach
        outline.frame = onPixels(CGRect(x: sides.minX - sideReach, y: top, width: sides.width + sideReach * 2, height: bottom - top))
        outline.isHidden = false
    }

    /// The rect with its edges on the screen's pixels, wherever the document is scrolled to, so that
    /// a line along them is sharp.
    private func onPixels(_ rect: CGRect) -> CGRect {
        #if os(macOS)
        return document.backingAlignedRect(rect, options: .alignAllEdgesNearest)
        #else
        guard let window = document.window else { return rect }
        let scale = window.traitCollection.displayScale
        let shown = document.convert(rect, to: window)
        let snap = { (value: CGFloat) in (value * scale).rounded() / scale }
        let snapped = CGRect(x: snap(shown.minX), y: snap(shown.minY), width: snap(shown.maxX) - snap(shown.minX), height: snap(shown.maxY) - snap(shown.minY))
        return document.convert(snapped, from: window)
        #endif
    }

    /// How far the outline is from what a reply without a bubble shows, above and below it.
    private static let outlineReach: CGFloat = 8
    /// And at its sides: within a phone's screen, and off the edge of the composer's box on a computer.
    private static let outlineSideReach: CGFloat = 12
    private static let outlineWidth: CGFloat = 1

    /// Lights the words a quote's or an answer's chip points at once the row is in sight, until
    /// they fade as what the sidebar's search found does.
    private func light(rowID: String, range: NSRange) {
        let marks = FoundMarks(ranges: [range], current: 0)
        if let previous = litMarks?.rowID, previous != rowID { views[previous]?.mark(found[previous]) }
        litMarks = (rowID, marks)
        views[rowID]?.mark(self.marks(for: rowID))
        DispatchQueue.main.asyncAfter(deadline: .now() + FindState.litFor) { [weak self] in
            guard let self, let lit = self.litMarks, lit.rowID == rowID, lit.marks == marks else { return }
            self.litMarks = nil
            self.views[rowID]?.mark(self.found[rowID])
        }
    }

    /// Scrolls to the row, and to that part of its text in the middle of the viewport unless it is
    /// in sight already, between the bars. A long message that hides it opens. Until the row comes,
    /// the view stops following the end, so that the turns loaded for it aren't trimmed away.
    func reveal(rowID: String, range: NSRange?, lit: RevealLight? = nil) {
        lightingRow?.forgetLighting()
        lightingRow = nil
        revealing = nil
        reveals += 1
        guard bounds.width > 0, viewportHeight > 0, rows.contains(where: { $0.id == rowID }) else {
            revealing = (rowID, range, lit)
            stopGlide()
            pinned = false
            return
        }
        // Unpinned first: laying out while pinned to the end would trim away the rows just loaded around this one.
        stopGlide()
        pinned = false
        placed = nil
        // Rows still to be laid out would put the viewport back where it was once they are.
        layOutSpliced()
        defer {
            revealedAnchor = views[rowID].map { Anchor(id: rowID, delta: scroller.offsetY - $0.frame.minY) }
            switch lit {
            case .range: if let range { light(rowID: rowID, range: range) }
            case .reply: outlineReply(startingAt: rowID)
            case .media, nil: break
            }
            // An image or a video lights once its picture is there, and only then has it been found.
            if case .media(let id) = lit, let view = views[rowID] {
                lightingRow = view
                view.light(media: id) { [weak self] in self?.onRevealed?(rowID) }
            } else {
                onRevealed?(rowID)
            }
        }
        let reach = lit == .reply ? Self.outlineReach : 0
        let covered = fadePadding + findCover + reach
        let visible = viewportHeight - covered - bottomInset - reach
        if views[rowID] == nil {
            updateVisible(anchor: Anchor(id: rowID, delta: -(covered + visible * 0.4)), follows: false)
        }
        if let range, let view = views[rowID] as? UserRowView, view.hides(range), !expanded.contains(rowID) {
            rowToggledExpansion(id: rowID)
        }
        guard let view = views[rowID] else { return }
        let height = lit == .reply ? replyHeight(startingAt: rowID) ?? view.bounds.height : view.bounds.height
        let rect = range.flatMap { view.rect(of: $0) } ?? CGRect(x: 0, y: 0, width: view.bounds.width, height: min(height, visible))
        let top = view.frame.minY + rect.minY - view.bounds.minY
        let bottom = view.frame.minY + rect.maxY - view.bounds.minY
        let shownTop = scroller.offsetY + covered
        let shownBottom = scroller.offsetY + viewportHeight - bottomInset - reach
        guard top < shownTop || bottom > shownBottom else { return updateJumpButton() }
        let y = max(0, min(endY, (top + bottom) / 2 - covered - visible / 2))
        scroll(to: y)
        // The rows that came into sight are measured now, and those above the row may change height:
        // the row stays where it was put.
        updateVisible(anchor: Anchor(id: rowID, delta: y - view.frame.minY), follows: false)
    }

    // MARK: RowOwner

    func rowWillSelect(_ view: RowView) {
        hideSelectionBar()
        goalLine.clearSelection()
        for other in views.values where other !== view { other.clearSelection() }
    }

    func rowSelected(_ view: RowView) {
        #if os(macOS)
        guard quotesReplies, let selection = view.selectedWords else { return hideSelectionBar() }
        selectedRowID = view.rowID
        var actions = [SelectionBar.Action(symbol: .quote, title: "Quote") { [weak self] in
            self?.pressSelectionBar { self?.onQuote?($0.words, $1) }
        }]
        if onSideChat != nil, startsSideChats() {
            actions.append(SelectionBar.Action(symbol: .messagesSquare, title: "Side Chat") { [weak self] in
                self?.pressSelectionBar { self?.onSideChat?($0.words, $1) }
            })
        }
        if highlights, let change = selection.highlight {
            actions.append(SelectionBar.Action(symbol: change.symbol, title: change.title) { [weak self] in
                self?.pressSelectionBar { self?.onHighlight?(change, $1) }
            })
        }
        selectionBar.show(actions)
        placeSelectionBar()
        watchAroundSelectionBar()
        #endif
    }

    func rowDeselected(_ view: RowView) {
        #if os(macOS)
        guard view.rowID == selectedRowID else { return }
        hideSelectionBar()
        #endif
    }

    func rowToggledExpansion(id: String) {
        revealedAnchor = nil
        if !expanded.insert(id).inserted { expanded.remove(id) }
        guard let index = rows.firstIndex(where: { $0.id == id }) else { return }
        completeIfOpen(rows[index])
        if !expanded.contains(id), case .tool(let tool) = rows[index].kind, tool.status == .running { onLeaveToolCall?(rows[index].itemID) }
        measured[index] = false
        // Opening a row shouldn't drag the view to the end.
        let anchor = currentAnchor() ?? Anchor(id: id, delta: scroller.offsetY - topPadding - offsets[index])
        let wasPinned = pinned
        pinned = false
        updateVisible(anchor: anchor)
        pinned = wasPinned && contentHeight - (scroller.offsetY + viewportHeight) < Self.pinDistance
        updateJumpButton()
    }

    func rowResized(id: String) {
        guard let index = rows.firstIndex(where: { $0.id == id }) else { return }
        rows[index].measured = nil
        measured[index] = false
        updateVisible()
    }

    func toggleRow(id: String) {
        guard let index = rows.firstIndex(where: { $0.id == id }) else { return }
        // At the end, what a running turn has done opens into sight and goes on there.
        if !(pinned && rows[index].isLiveFold) {
            toggled = Anchor(id: id, delta: scroller.offsetY - topPadding - offsets[index])
        }
        onToggleRow?(id)
    }

    func isExpanded(id: String) -> Bool { expanded.contains(id) }

    func loadGap(id: String) {
        onLoadGap?(id)
    }

    /// Forgets the rows that are gone, with their parts.
    private func keepExpanded() {
        let ids = Set(rows.map(\.id))
        expanded = expanded.filter { ids.contains($0.components(separatedBy: "/part/")[0]) }
    }

    func partToggled(id: String, rowID: String) {
        if !expanded.insert(id).inserted { expanded.remove(id) }
        rowResized(id: rowID)
    }

    /// An open tool row that only has the start of its input and output fetches the rest, one that
    /// runs follows what it prints, and what has no colours yet asks for them.
    private func completeIfOpen(_ row: RowModel) {
        guard expanded.contains(row.id), case .tool(let tool) = row.kind else { return }
        if tool.cut || tool.status == .running { onLoadToolCall?(row.itemID) }
        if tool.parts.contains(where: \.uncoloured) { onNeedHighlight?([row.id]) }
    }

    func media(id: String, done: @escaping (URL?) -> Void) {
        guard let onNeedMedia else { return done(nil) }
        onNeedMedia(id, done)
    }

    func fetchFile(id: String, done: @escaping (Result<URL, Error>) -> Void) {
        guard let onFetchFile else { return done(.failure(CoreBridge.CoreError(message: "Something went wrong."))) }
        onFetchFile(id, done)
    }

    func cancelFetch(id: String) { onCancelFetch?(id) }

    func view(_ media: [ViewedMedia], at index: Int) { onViewMedia?(media, index) }

    func expand(_ page: ExpandedPage) { onExpandPage?(page) }

    func sendQueued(messageID: String) { onSendQueued?(messageID) }

    func toggleFolder(id: String, rowID: String) {
        guard let index = rows.firstIndex(where: { $0.id == rowID }) else { return }
        toggled = Anchor(id: rowID, delta: scroller.offsetY - topPadding - offsets[index])
        onToggleRow?(id)
    }

    func openDiff(turn itemID: String, path: String?) { onOpenDiff?(itemID, path) }

    func signIn(accountID: String) { onSignIn?(accountID) }
    func openScreen() { onOpenScreen?() }

    func openAgent(itemID: String) { onOpenAgent?(itemID) }

    func openThread(id: String) { onOpenThread?(id) }

    func openThread(id: String, on serverID: String) { onOpenThreadOn?(id, serverID) }
    func openBot(id: String) { onOpenBot?(id) }
    func openThreadLink(_ link: ThreadLink) { onOpenThreadLink?(link) }
    func openQuoteLink(_ quote: QuoteLink) { onOpenQuoteLink?(quote) }
    var quotesReplies: Bool { onQuote != nil }
    func quote(_ words: String, rowID: String) { onQuote?(words, rowID) }
    func reply(to rowID: String) { onReply?(rowID) }
    var forksReplies: Bool { offersForks() }
    func fork(after itemID: String) { onFork?(itemID) }
    var quotesInSideChats: Bool { onSideChat != nil && startsSideChats() }
    func sideChat(quoting words: String, rowID: String) { onSideChat?(words, rowID) }
    var highlights: Bool { onHighlight != nil }
    func highlight(_ change: HighlightChange, rowID: String) { onHighlight?(change, rowID) }

    func openFileLink(_ link: FileLink, botID: String?) { onOpenFileLink?(link, botID) }

    func summary(of link: ThreadLink) -> String? { describeThread?(link) }

    func senderCard(avatar: MessageAvatar, sender: MessageSender) -> AnyView? { makeSenderCard?(avatar, sender) }

    func openMention(_ mention: ChipMention) -> AnyView? { onMention?(mention) ?? nil }

    var fetchesAgain: Bool { canFetchAgain?() ?? true }

    func programEvent(rowID: String, node: String, event: JSON) { onProgramEvent?(rowID, node, event) }
    func openPage(slug: String, botID: String?) { onOpenPage?(slug, botID) }

    func cancelQueued(messageID: String) { onCancelQueued?(messageID) }

    /// Copies the reply that ends at the given row: every stretch of prose and code back to the
    /// user's message.
    func copyReply(endingAt rowID: String) {
        guard let end = rows.firstIndex(where: { $0.id == rowID }) else { return }
        var parts: [String] = []
        var index = end - 1
        while index >= 0, !rows[index].isUser {
            if let text = rows[index].plainText { parts.append(text) }
            index -= 1
        }
        Platform.copy(parts.reversed().joined(separator: "\n\n"))
    }
}
