import Foundation
import Observation

/// A row of a terminal: runs of text of one style each, from their column.
struct TerminalLine: Equatable {
    struct Run: Equatable {
        static let bold: UInt8 = 1
        static let italic: UInt8 = 1 << 1
        static let underline: UInt8 = 1 << 2
        static let inverse: UInt8 = 1 << 3
        static let dim: UInt8 = 1 << 4
        static let strikethrough: UInt8 = 1 << 5

        let col: Int
        let text: String
        /// Below 256 one of the palette's colours, the first 16 the theme's; above, `rgb` plus 0xRRGGBB.
        let fg: Int?
        let bg: Int?
        let style: UInt8
        /// Its one character is two columns wide.
        let wide: Bool

        static let rgb = 1 << 24

        init(json: JSON) {
            col = json.int("col")
            text = json.string("text")
            fg = (json["fg"] as? NSNumber)?.intValue
            bg = (json["bg"] as? NSNumber)?.intValue
            style = UInt8(clamping: json.int("style"))
            wide = json.bool("wide")
        }

        /// How many columns it takes.
        var width: Int { wide ? 2 : text.count }

        func has(_ flag: UInt8) -> Bool { style & flag != 0 }
    }

    let runs: [Run]
    /// It goes on in the next row.
    let wrapped: Bool

    static let empty = TerminalLine(runs: [], wrapped: false)

    init(runs: [Run], wrapped: Bool) {
        self.runs = runs
        self.wrapped = wrapped
    }

    init(json: JSON) {
        runs = json.objects("runs").map(Run.init(json:))
        wrapped = json.bool("wrapped")
    }

    /// Its text from column `from` up to `to`, with blanks where no run is.
    func text(from: Int = 0, to: Int = .max) -> String {
        var text = ""
        var col = 0
        for run in runs {
            guard run.col < to else { break }
            while col < run.col {
                if col >= from { text.append(" ") }
                col += 1
            }
            for character in run.text {
                guard col < to else { break }
                if col >= from || (run.wide && col + 1 >= from) { text.append(character) }
                col += run.wide ? 2 : 1
            }
        }
        return text
    }
}

struct TerminalCursor: Equatable {
    enum Shape: String {
        case block, beam, underline, hidden
    }

    var row = 0
    var col = 0
    var shape = Shape.block

    init() {}

    init(json: JSON) {
        row = json.int("row")
        col = json.int("col")
        shape = Shape(rawValue: json.string("shape")) ?? .block
    }
}

/// What changed of a terminal, as the core's `terminal` event says.
struct TerminalChange {
    var size: (cols: Int, rows: Int)?
    var history: [TerminalLine]?
    var scrolled: [TerminalLine] = []
    var rows: [(Int, TerminalLine)] = []
    var cursor: TerminalCursor?
    var title: String?
    var alternateScreen: Bool?
    var mouse: Bool?

    init(json: JSON) {
        if let size = json["size"] as? [NSNumber], size.count == 2 {
            self.size = (size[0].intValue, size[1].intValue)
        }
        history = (json["history"] as? [JSON])?.map(TerminalLine.init(json:))
        scrolled = json.objects("scrolled").map(TerminalLine.init(json:))
        rows = json.objects("rows").map { ($0.int("row"), TerminalLine(json: $0.object("line") ?? [:])) }
        cursor = json.object("cursor").map(TerminalCursor.init(json:))
        title = json.optionalString("title")
        if let modes = json.object("modes") {
            alternateScreen = modes.bool("alternate_screen")
            mouse = modes.bool("mouse")
        }
    }
}

/// How a terminal stands, as the core's `terminal` event says, with what changed of it.
struct TerminalEvent {
    enum Status: String {
        case connecting, showing, ended, failed
    }

    let terminalID: String
    let status: Status
    let message: String?
    let change: TerminalChange?

    init(json: JSON) {
        terminalID = json.string("terminal_id")
        status = Status(rawValue: json.string("status")) ?? .failed
        message = json.optionalString("message")
        change = json.object("change").map(TerminalChange.init(json:))
    }
}

/// The lines of a terminal a view shows: its history and its screen. It changes in place, many
/// times a second, so the views that draw it are told directly instead of through observation.
final class TerminalScreen {
    static let historyLines = 5000

    private(set) var cols = 0
    private(set) var rows = 0
    private(set) var history: [TerminalLine] = []
    private(set) var screen: [TerminalLine] = []
    private(set) var cursor = TerminalCursor()
    /// A full screen program like vim has the screen, and the history isn't shown meanwhile.
    private(set) var alternateScreen = false
    /// The program takes the pointer.
    private(set) var mouse = false
    /// Goes up with every change.
    private(set) var version = 0
    /// How many lines went into the history with the last change, which moves what is scrolled up to.
    private(set) var scrolledBy = 0

    func apply(_ change: TerminalChange) {
        scrolledBy = 0
        if let size = change.size {
            cols = size.cols
            rows = size.rows
            screen = Array(repeating: .empty, count: size.rows)
        }
        if let lines = change.history {
            history = lines
        }
        if !change.scrolled.isEmpty {
            history.append(contentsOf: change.scrolled)
            scrolledBy = change.scrolled.count
            if history.count > Self.historyLines { history.removeFirst(history.count - Self.historyLines) }
        }
        for (row, line) in change.rows where row < screen.count {
            screen[row] = line
        }
        if let cursor = change.cursor { self.cursor = cursor }
        if let alternateScreen = change.alternateScreen { self.alternateScreen = alternateScreen }
        if let mouse = change.mouse { self.mouse = mouse }
        version += 1
    }

    /// The history shown above the screen: none while a full screen program has it.
    var shownHistory: Int { alternateScreen ? 0 : history.count }

    /// The lines shown, the history's first.
    var lineCount: Int { shownHistory + screen.count }

    func line(_ index: Int) -> TerminalLine {
        let history = shownHistory
        if index < history { return self.history[index] }
        let row = index - history
        return row < screen.count ? screen[row] : .empty
    }

    /// The line the cursor is on, among those shown.
    var cursorLine: Int { shownHistory + cursor.row }

    /// A program scrolls for itself: what a scroll does goes to it.
    var scrollsItself: Bool { alternateScreen || mouse }
}

/// What a terminal tab shows besides its lines: whether it shows, why not, and its title.
struct TerminalShown: Equatable {
    var status = TerminalEvent.Status.connecting
    var message: String?
    var title = ""
    /// Its lines have come.
    var hasLines = false
}

/// A terminal that is to be closed, which runs a program the user is asked about first.
struct TerminalClosing: Identifiable {
    let tab: PanelTab
    let program: String

    var id: String { tab.id }
}

/// The threads' terminals the views show: what the core says of each, which views watch them and
/// at what size, and what goes to the servers.
@Observable
final class TerminalsModel {
    @ObservationIgnored weak var store: AppStore?
    private(set) var shown: [String: TerminalShown] = [:]
    /// A terminal the user closes while it runs a program.
    var closing: TerminalClosing?
    /// A terminal's view has the keyboard.
    @ObservationIgnored var focused = false
    /// The terminal that takes the keyboard once its view is there: one the user just opened.
    @ObservationIgnored var focusing: String?
    @ObservationIgnored private(set) var screens: [String: TerminalScreen] = [:]
    /// The views that draw a terminal, by terminal, told when it changes.
    @ObservationIgnored private var drawers: [String: [UUID: () -> Void]] = [:]
    /// The terminals this device started, until their thread lists them: only they are started
    /// when a view asks for them.
    @ObservationIgnored private var created: Set<String> = []
    /// The terminals a thread has listed. One that is no longer listed was closed, or its shell ended.
    @ObservationIgnored private(set) var seen: Set<String> = []
    /// What each terminal was last asked to be shown at.
    @ObservationIgnored private var watched: [String: (cols: Int, rows: Int)] = [:]
    /// A new size waits a moment, so that a view that is resized as it moves asks once.
    @ObservationIgnored private var resizing: [String: DispatchWorkItem] = [:]

    // MARK: Tabs

    /// Starts a terminal in the thread's folder, in a new tab.
    func open(in panel: RightPanel) {
        let id = UUID().uuidString.lowercased()
        created.insert(id)
        focusing = id
        panel.open(.terminal(id))
    }

    /// The tabs as the thread's terminals have them: without those that ended, with those another
    /// device opened.
    func synced(_ tabs: [PanelTab], listed: [String]) -> [PanelTab] {
        seen.formUnion(listed)
        created.subtract(listed)
        var synced = tabs.filter { tab in
            guard case .terminal(let id) = tab else { return true }
            return listed.contains(id) || !seen.contains(id)
        }
        for id in listed where !synced.contains(.terminal(id)) {
            synced.append(.terminal(id))
        }
        return synced
    }

    /// Closes the terminal's tab and the terminal. One that runs a program is asked about first,
    /// unless `force`.
    func close(_ tab: PanelTab, force: Bool = false) {
        guard case .terminal(let id) = tab, let store, let target = store.panelTarget else { return }
        let fields: JSON = ["server_id": target.serverID, "thread_id": target.terminalOwner, "terminal_id": id, "force": force]
        store.core.send("close_terminal", fields) { [weak self] result in
            guard let self else { return }
            switch result {
            case .success(let reply):
                if let program = reply["busy"] as? String {
                    self.closing = TerminalClosing(tab: tab, program: program)
                    return
                }
                store.rightPanel.removeTab(tab)
            case .failure(let error):
                store.errorMessage = error.message
            }
        }
    }

    func confirmation(of closing: TerminalClosing) -> Confirmation {
        Confirmation(
            title: "Close the Terminal?", message: "“\(closing.program)” is still running in it.",
            answers: [Answer(title: "Close", variant: .danger) { [weak self] in self?.close(closing.tab, force: true) }])
    }

    // MARK: Watching

    /// A view shows the terminal `cols` by `rows`, and is told when it changes.
    func watch(_ viewer: UUID, terminalID: String, target: PanelTarget, cols: Int, rows: Int, changed: @escaping () -> Void) {
        drawers[terminalID, default: [:]][viewer] = changed
        guard cols > 0, rows > 0 else { return }
        let asked = watched[terminalID]
        if let asked, asked.cols == cols, asked.rows == rows { return }
        watched[terminalID] = (cols, rows)
        let send = DispatchWorkItem { [weak self] in
            guard let self, self.drawers[terminalID] != nil else { return }
            self.resizing[terminalID] = nil
            var fields: JSON = [
                "server_id": target.serverID, "thread_id": target.terminalOwner, "terminal_id": terminalID, "on": true, "cols": cols,
                "rows": rows, "create": self.created.contains(terminalID),
            ]
            if target.threadID == nil { fields["project_id"] = target.projectID }
            self.store?.core.send("watch_terminal", fields)
        }
        resizing[terminalID]?.cancel()
        resizing[terminalID] = send
        guard asked != nil else { return send.perform() }
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.12, execute: send)
    }

    /// Ends the terminals a draft opened, which its thread would have had.
    func closeAll(of key: String, on serverID: String) {
        for id in store?.rightPanel.terminals(of: key) ?? [] {
            store?.core.send("close_terminal", ["server_id": serverID, "thread_id": key, "terminal_id": id, "force": true])
        }
    }

    func unwatch(_ viewer: UUID, terminalID: String) {
        drawers[terminalID]?[viewer] = nil
        guard drawers[terminalID]?.isEmpty != false else { return }
        drawers[terminalID] = nil
        watched[terminalID] = nil
        resizing.removeValue(forKey: terminalID)?.cancel()
        screens[terminalID] = nil
        shown[terminalID] = nil
        store?.core.send("watch_terminal", ["server_id": "", "thread_id": "", "terminal_id": terminalID, "on": false])
    }

    func screen(_ terminalID: String) -> TerminalScreen {
        if let screen = screens[terminalID] { return screen }
        let screen = TerminalScreen()
        screens[terminalID] = screen
        return screen
    }

    func received(_ event: TerminalEvent) {
        let id = event.terminalID
        guard drawers[id] != nil else { return }
        var shown = self.shown[id] ?? TerminalShown()
        shown.status = event.status
        shown.message = event.message
        if let change = event.change {
            screen(id).apply(change)
            if let title = change.title { shown.title = title }
            shown.hasLines = true
            drawers[id]?.values.forEach { $0() }
        }
        if self.shown[id] != shown { self.shown[id] = shown }
        // A shell that ended takes its tab with it.
        if event.status == .ended, event.message == nil, let panel = store?.rightPanel {
            panel.removeTab(.terminal(id))
        }
    }

    /// Sends what the user did to the terminal.
    func input(_ terminalID: String, _ input: JSON) {
        store?.core.send("terminal_input", ["terminal_id": terminalID, "input": input])
    }

    func type(_ terminalID: String, _ text: String) {
        input(terminalID, ["type": "text", "text": text])
    }

    func paste(_ terminalID: String, _ text: String) {
        input(terminalID, ["type": "paste", "text": text])
    }

    func key(_ terminalID: String, _ code: String, shift: Bool = false, control: Bool = false, alt: Bool = false) {
        var modifiers: JSON = [:]
        if shift { modifiers["shift"] = true }
        if control { modifiers["control"] = true }
        if alt { modifiers["alt"] = true }
        input(terminalID, ["type": "key", "code": code, "modifiers": modifiers])
    }

    func scroll(_ terminalID: String, row: Int, col: Int, lines: Int) {
        guard lines != 0 else { return }
        input(terminalID, ["type": "scroll", "row": row, "col": col, "lines": lines])
    }
}
