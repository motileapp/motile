import Foundation
import os

/// Where a transcript was left: the row at the top of its viewport, and how far the viewport's
/// top is below the row's.
struct TranscriptPlace: Equatable {
    let rowID: String
    let delta: CGFloat

    init(rowID: String, delta: CGFloat) {
        self.rowID = rowID
        self.delta = delta
    }

    init?(json: [String: Any]?) {
        guard let json, let rowID = json["row_id"] as? String else { return nil }
        self.init(rowID: rowID, delta: CGFloat((json["delta"] as? NSNumber)?.doubleValue ?? 0))
    }

    var json: [String: Any] { ["row_id": rowID, "delta": Double(delta)] }
}

/// The threads whose rows a transcript shows, which the events of the others aren't decoded for.
enum ShownThreads {
    private static let shown = OSAllocatedUnfairLock<[ObjectIdentifier: String]>(initialState: [:])

    static func set(_ threadID: String?, by transcript: AnyObject) {
        shown.withLock { $0[ObjectIdentifier(transcript)] = threadID }
    }

    static func contains(_ threadID: String) -> Bool {
        shown.withLock { $0.values.contains(threadID) }
    }
}

/// The rows of the open thread, kept in step with the core, and passed on to the view that draws
/// them. The view registers itself with `attach`; until it has, the rows wait here.
final class TranscriptModel {
    struct Hooks {
        /// The view shows the rows at the place, or at the end without one. What the user opened in
        /// them stays open in the `sameThread`.
        let reset: (_ rows: [RowModel], _ at: TranscriptPlace?, _ sameThread: Bool) -> Void
        /// Whether the user opened the message on its way.
        let pendingIsOpen: () -> Bool
        /// Where the view shows the rows, or nil at the end.
        let place: () -> TranscriptPlace?
        /// Whether the view is far enough above the end for the thread to open there again.
        let isFarFromEnd: () -> Bool
        /// The view keeps what it shows until the next reset.
        let keep: () -> Void
        let splice: (Int, Int, [RowModel]) -> Void
        /// The rows of the message on its way, shown after the core's: the message, with the time
        /// above it when it starts a chat's run of messages anew.
        let pending: ([RowModel]) -> Void
        let activity: (Activity) -> Void
        let recolor: (String, CodeContent) -> Void
        /// Whether the thread has turns before the first row.
        let earlier: (Bool) -> Void
        /// Whether the thread has caught up with its server.
        let live: (Bool) -> Void
        /// Where finding starts in what the view shows below the bars, the find bar's `cover` too.
        let findFrom: (_ cover: CGFloat) -> FindFrom?
        /// What finding in the thread found in the rows, by row.
        let found: ([String: FoundMarks]) -> Void
        /// The view scrolls to the row, and to that part of its text, and lights what it says.
        let reveal: (String, NSRange?, RevealLight?) -> Void
    }

    private(set) var threadID: String? {
        didSet { ShownThreads.set(threadID, by: self) }
    }
    private(set) var rows: [RowModel] = []
    /// Where the rows are shown when a view next shows them.
    private var place: TranscriptPlace?
    /// Whether the view that last showed the rows was far from the end when it went.
    private var wasFarFromEnd = false
    /// Where the core last kept the thread's place, so that a viewport settling there isn't kept again.
    private var keptPlace: TranscriptPlace??
    private(set) var activity = Activity()
    private var hasEarlier = false
    private(set) var live = false
    /// The rows the thread opens with haven't come.
    private(set) var awaitsRows = false
    /// The thread has rows, which its server has yet to send.
    private var loads = false
    /// The view still shows the rows of the thread that was open before.
    private var keepsRows = false
    private var pending: [RowModel] = []
    /// In a chat, when a message sent from then on gets the time above it, as the core says.
    private var timeAfter: Double?
    /// The text of the message on its way.
    private var pendingText: String?
    private var hooks: Hooks?
    private var owner: ObjectIdentifier?
    private(set) var found: [String: FoundMarks] = [:]
    /// The row to scroll to once a view shows the rows.
    private var revealing: (String, NSRange?, RevealLight?)?

    deinit { ShownThreads.set(nil, by: self) }

    /// The open thread's rows are in and there are none. Not before, so that a chat's welcome
    /// doesn't flash.
    var isEmpty: Bool { !isLoading && rows.isEmpty && pending.isEmpty }
    /// The thread's rows are still to come.
    var isLoading: Bool { awaitsRows || loads }
    var hasPending: Bool { !pending.isEmpty }

    /// The turns that changed files, the first one first.
    var turns: [TurnChange] {
        rows.compactMap { row in
            guard case .changes(let content) = row.kind else { return nil }
            return TurnChange(id: row.itemID, at: content.at, files: content.files)
        }
    }

    func attach(_ hooks: Hooks, owner: AnyObject) {
        self.hooks = hooks
        self.owner = ObjectIdentifier(owner)
        hooks.live(live)
        hooks.reset(rows, place, false)
        hooks.pending(pending)
        hooks.activity(activity)
        hooks.earlier(hasEarlier)
        hooks.found(found)
        if let (rowID, range, lit) = revealing {
            revealing = nil
            hooks.reveal(rowID, range, lit)
        }
    }

    /// Lets go of the view, unless another one has attached since.
    func detach(owner: AnyObject) {
        guard self.owner == ObjectIdentifier(owner) else { return }
        if !keepsRows, let hooks { (place, wasFarFromEnd) = (hooks.place(), hooks.isFarFromEnd()) }
        hooks = nil
        self.owner = nil
    }

    /// Starts showing another thread, or none. Its rows follow from the core. With `keepingRows`
    /// the view shows the rows it has until they do, so that it isn't empty in between.
    func begin(threadID: String?, live: Bool = false, keepingRows: Bool = false) {
        self.threadID = threadID
        rows = []
        place = nil
        keptPlace = nil
        pending = []
        timeAfter = nil
        found = [:]
        revealing = nil
        activity = Activity()
        hasEarlier = false
        setLive(live)
        awaitsRows = keepingRows
        loads = false
        keepsRows = keepingRows
        guard !keepingRows else {
            hooks?.keep()
            return
        }
        showState()
    }

    /// The thread's rows take long, or with `failed` aren't coming: the view lets go of the ones it kept.
    func dropKeptRows(failed: Bool = false) {
        if failed { awaitsRows = false }
        guard keepsRows else { return }
        keepsRows = false
        showState()
    }

    /// Where the thread opens again: nil, its end, when the view isn't far from it. Where it opened
    /// stays, as how far the end is can only be told once the rows below have been laid out.
    private var placeToKeep: TranscriptPlace? {
        guard let place = hooks.map({ $0.place() }) ?? place else { return nil }
        let opened = keptPlace == .some(place)
        let isFar = hooks?.isFarFromEnd() ?? wasFarFromEnd
        return opened || isFar ? place : nil
    }

    /// Tells `keep` where the thread opens again as the view leaves its rows, nil at the end. It
    /// isn't told before they came.
    func leave(_ keep: (TranscriptPlace?) -> Void) {
        guard threadID != nil, !awaitsRows else { return }
        keep(placeToKeep)
    }

    /// Tells `keep` where the thread opens again once the view settled, nil at the end, when that changed.
    func settled(_ keep: (_ threadID: String, TranscriptPlace?) -> Void) {
        guard let threadID, !awaitsRows, !rows.isEmpty, hooks != nil else { return }
        let place = placeToKeep
        guard keptPlace != .some(place) else { return }
        keptPlace = .some(place)
        keep(threadID, place)
    }

    private func showState() {
        hooks?.reset(rows, nil, false)
        hooks?.activity(activity)
    }

    /// The message on screen now belongs to a thread; its rows are about to arrive.
    func adopt(threadID: String) {
        self.threadID = threadID
    }

    func apply(
        reset: Bool, start: Int, remove: Int, rows new: [RowModel], earlier: Bool, at: TranscriptPlace? = nil, timeAfter: Double? = nil,
        loading: Bool = false
    ) {
        // A thread opens with a reset: what comes before it was sent while it was last open.
        guard reset || !awaitsRows else { return }
        awaitsRows = false
        loads = reset ? loading : loads && new.isEmpty
        hasEarlier = earlier
        self.timeAfter = timeAfter
        defer { hooks?.earlier(earlier) }
        // The server has the message now, so the copy shown while it travelled goes. The view lets
        // go of its own with these rows, so that the message doesn't move. Rows put in front are
        // earlier turns.
        let inFront = !reset && start == 0 && remove == 0 && !rows.isEmpty
        let sent = !pending.isEmpty && !inFront && new.contains(where: \.isSentMessage)
        if reset {
            // The rows of a new thread come around its first message, which stays where the user reads it.
            let comesAround = !keepsRows && rows.isEmpty && hooks?.pendingIsOpen() == true
            if sent { pending = [] }
            rows = new
            place = at
            keptPlace = .some(at)
            guard !comesAround else {
                hooks?.splice(0, 0, new)
                return
            }
            hooks?.reset(new, at, !keepsRows)
            if !pending.isEmpty { hooks?.pending(pending) }
            guard keepsRows else { return }
            keepsRows = false
            hooks?.activity(activity)
            return
        }
        guard start >= 0, remove >= 0, start + remove <= rows.count else { return }
        if sent { pending = [] }
        rows.replaceSubrange(start..<(start + remove), with: new)
        hooks?.splice(start, remove, new)
    }

    /// Shows the message on its way, cut from the start when it will be once the server has it.
    func setPending(_ text: String?, attachments: [AttachedFile] = [], queued: Bool = false, skills: [SkillSpan] = [], switchesTo: HandoffEnd? = nil) {
        pendingText = text
        pending = text.map { text in
            let now = Date().timeIntervalSince1970
            // In a chat it comes under the time as it will once the server has it, so that the time
            // doesn't push it up then. A queued message waits under the work, without one.
            let timed = !queued && timeAfter.map { now >= $0 } == true
            let collapsible = !queued && CoreBridge.collapses(text)
            // In a chat, under the end of a turn's work or a line it keeps no gap of its own either, as the core's row won't.
            let underLine = timed || (timeAfter != nil && rows.last?.keepsRoomBelow == true)
            let afterOwn = !timed && rows.last?.isUsersOwn == true
            let message = RowModel.pending(
                text: text, attachments: attachments, queued: queued, skills: skills, collapsible: collapsible, underLine: underLine,
                afterOwn: afterOwn, switchesTo: switchesTo
            )
            guard timed else { return [message] }
            return [RowModel(id: RowModel.pendingID + "/time", itemID: RowModel.pendingID, kind: .time("Today \(Time.clock(now))")), message]
        } ?? []
        hooks?.pending(pending)
    }

    /// Shows the skills of the message on its way as chips, while it is still the one shown.
    func setPendingSkills(_ skills: [SkillSpan], of text: String, attachments: [AttachedFile], queued: Bool, switchesTo: HandoffEnd? = nil) {
        guard !skills.isEmpty, !pending.isEmpty, pendingText == text else { return }
        setPending(text, attachments: attachments, queued: queued, skills: skills, switchesTo: switchesTo)
    }

    /// While the view keeps the rows of the thread open before, what this one's agent does waits
    /// to be shown with its rows.
    func setActivity(_ activity: Activity) {
        self.activity = activity
        guard !keepsRows else { return }
        hooks?.activity(activity)
    }

    func setLive(_ live: Bool) {
        self.live = live
        if live { loads = false }
        hooks?.live(live)
    }

    /// A program row changed: it is shown as `make` makes it from the row it was.
    func replace(rowID: String, with make: (RowModel) -> RowModel?) {
        guard let index = rows.lastIndex(where: { $0.id == rowID }), let row = make(rows[index]) else { return }
        rows[index] = row
        hooks?.splice(index, 1, [row])
    }

    /// Where finding starts in what the view shows, under a find bar that covers `cover`.
    func findFrom(cover: CGFloat) -> FindFrom? { hooks?.findFrom(cover) }

    func setFound(_ found: [String: FoundMarks]) {
        self.found = found
        hooks?.found(found)
    }

    func reveal(rowID: String, range: NSRange?, lit: RevealLight? = nil) {
        guard let hooks else {
            revealing = (rowID, range, lit)
            return
        }
        hooks.reveal(rowID, range, lit)
    }

    func apply(spans: [NSNumber], rowID: String) {
        guard let row = rows.last(where: { $0.id == rowID }), case .code(let content) = row.kind else { return }
        content.apply(spans: spans)
        hooks?.recolor(rowID, content)
    }
}
