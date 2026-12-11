import SwiftUI

/// Finding in a code view, as in the thread: what its bar shows and asks for. The view finds.
@Observable
final class CodeFind {
    private(set) var shown = false
    var query = ""
    private(set) var count = 0
    private(set) var current: Int?
    /// Asks the bar's field to take the keys and select what it has.
    private(set) var focusRequests = 0
    /// Counts the steps asked for, and whether the last one went back.
    private(set) var steps = 0
    private(set) var back = false
    /// Counts the closings, after which the view selects the current match and takes the keys.
    private(set) var closes = 0
    /// Whether the code or the bar's field has the keys, so that ⌘F finds in the code.
    var codeFocused = false
    var fieldFocused = false
    /// The text selected in the code, which the bar opens with.
    @ObservationIgnored var selectedText: () -> String? = { nil }

    var hasKeys: Bool { codeFocused || fieldFocused }

    /// "3/41", or "0/0" when nothing matches.
    var label: String {
        guard !query.trimmingCharacters(in: .whitespaces).isEmpty else { return "" }
        guard let current, count > 0 else { return "0/0" }
        return "\(current + 1)/\(count)"
    }

    var request: CodeFindRequest {
        CodeFindRequest(query: shown ? query : nil, steps: steps, back: back, closes: closes)
    }

    /// Opens the bar with the text selected in the code, or with what it had.
    func open() {
        if let selected = FindQuery.from(selectedText()) { query = selected }
        shown = true
        focusRequests += 1
    }

    /// Goes to the next match, or with `back` the one before. The bar opens first when it is closed.
    func step(back: Bool) {
        guard shown else { return open() }
        self.back = back
        steps += 1
    }

    func close() {
        guard shown else { return }
        shown = false
        count = 0
        current = nil
        closes += 1
    }

    fileprivate func found(count: Int, current: Int?) {
        guard shown else { return }
        if self.count != count { self.count = count }
        if self.current != current { self.current = current }
    }
}

/// What the bar asks of the view: the query while it shows, and the steps and closings so far.
struct CodeFindRequest: Equatable {
    let query: String?
    let steps: Int
    let back: Bool
    let closes: Int
}

/// Runs a code view's finding: searches its document off the main thread, keeps the current
/// match, lights it and brings it into view, opening its file when it is closed.
final class CodeFinder {
    private let sheet: CodeSheet
    weak var find: CodeFind?
    /// What shows of the sheet, in its coordinates.
    var visible: () -> CGRect = { .zero }
    var scroll: (CGPoint) -> Void = { _ in }
    var redraw: () -> Void = {}
    var openFile: (String) -> Void = { _ in }
    var takeKeys: () -> Void = {}
    private var request = CodeFindRequest(query: nil, steps: 0, back: false, closes: 0)
    private var searched: (query: String, document: CodeDocument)?
    private var generation = 0
    /// The current match is in a file that was asked to open, and comes into view once it is.
    private var waitsForFile = false
    /// The steps asked for while the query's matches were still being searched, back ones
    /// negative, taken once they are.
    private var heldSteps = 0

    init(sheet: CodeSheet) {
        self.sheet = sheet
    }

    func update(_ new: CodeFindRequest) {
        let old = request
        request = new
        if new.closes != old.closes { closed() }
        guard new.query != nil else { return }
        if new.query != old.query { search() }
        guard new.steps != old.steps else { return }
        let steps = (new.steps - old.steps) * (new.back ? -1 : 1)
        guard searched?.query == new.query else { return heldSteps += steps }
        move(by: steps)
    }

    /// Finds again in a document that took the place of the one searched, or brings the current
    /// match into view once its file has opened.
    func laidOut() {
        guard let query = request.query else { return }
        if searched?.query != query || searched?.document !== sheet.document {
            search()
        } else if waitsForFile {
            reveal()
        }
    }

    private func search() {
        guard let document = sheet.document, let query = request.query else { return }
        generation += 1
        let generation = generation
        let searching = Searching(document: document, query: query)
        DispatchQueue.global(qos: .userInitiated).async { [weak self] in
            let matches = CodeSheet.find(searching.query, in: searching.document)
            DispatchQueue.main.async {
                guard let self, self.generation == generation, self.sheet.document === searching.document else { return }
                self.searched = (searching.query, searching.document)
                self.sheet.setMatches(matches)
                self.sheet.currentMatch = self.sheet.firstMatch(from: self.top)
                let held = self.heldSteps
                self.heldSteps = 0
                guard held == 0 else { return self.move(by: held) }
                self.report()
                self.reveal()
                self.redraw()
            }
        }
    }

    /// Moves the current match by `steps`, back when negative, round from either end.
    private func move(by steps: Int) {
        let count = sheet.matches.count
        guard count > 0 else { return }
        let current = sheet.currentMatch ?? (steps < 0 ? 0 : count - 1)
        sheet.currentMatch = ((current + steps) % count + count) % count
        report()
        reveal()
        redraw()
    }

    /// Leaves the current match selected, and the keys with the code.
    private func closed() {
        generation += 1
        sheet.selectCurrentMatch()
        sheet.setMatches([])
        searched = nil
        waitsForFile = false
        heldSteps = 0
        redraw()
        takeKeys()
    }

    private func report() {
        let (count, current) = (sheet.matches.count, sheet.currentMatch)
        DispatchQueue.main.async { [weak find] in find?.found(count: count, current: current) }
    }

    /// The top of what shows under the heading pinned there in a diff.
    private var top: CGFloat {
        visible().minY + (sheet.document?.headed == true ? CodeSheet.headingHeight : 0)
    }

    /// Brings the current match into view a little under the top, unless it shows, and opens its
    /// file when it is closed.
    private func reveal() {
        guard let index = sheet.currentMatch, index < sheet.matches.count, let document = sheet.document else { return }
        let match = sheet.matches[index]
        guard let frame = sheet.frame(of: match) else {
            let path = document.files[match.file].path
            guard sheet.collapsed.contains(path) else { return }
            waitsForFile = true
            return openFile(path)
        }
        waitsForFile = false
        let shown = visible()
        var point = shown.origin
        if frame.minY < top || frame.maxY > shown.maxY - CodeSheet.lineHeight {
            point.y = frame.minY - (top - shown.minY) - shown.height / 4
        }
        if frame.minX < shown.minX + sheet.gutter + 8 || frame.maxX > shown.maxX - 8 {
            point.x = max(0, frame.minX - sheet.gutter - shown.width / 3)
        }
        guard point != shown.origin else { return }
        scroll(point)
    }
}

/// A document searched off the main thread, which nothing changes meanwhile.
private struct Searching: @unchecked Sendable {
    let document: CodeDocument
    let query: String
}

/// A code view with its find bar over it, at the right, so that the bar never hides a line.
struct CodePane: View {
    @Environment(AppStore.self) private var store
    let document: CodeDocument
    var collapsed: Set<String> = []
    var reveal: (path: String, count: Int)?
    var lines: CodeLines?
    var marks = CodeMarks()
    /// The finding a button outside the pane opens, else the pane's own.
    var find: CodeFind?
    var onToggle: (String) -> Void = { _ in }
    var onOpenFile: (String) -> Void = { _ in }
    var onViewed: (String) -> Void = { _ in }
    var onComment: (CodeSheet.Place) -> Void = { _ in }
    var onMedia: (CodeFile) -> Void = { _ in }
    var onOpenMedia: (CodeFile) -> Void = { _ in }
    @State private var ownFind = CodeFind()

    var body: some View {
        let find = self.find ?? ownFind
        VStack(spacing: 0) {
            if find.shown {
                HStack {
                    Spacer(minLength: 0)
                    FindCard(
                        placeholder: document.headed ? "Search in changes" : "Search in file",
                        query: Binding(get: { find.query }, set: { find.query = $0 }),
                        label: find.label, count: find.count, focusRequests: find.focusRequests,
                        step: { find.step(back: $0) }, close: { find.close() }, escapes: true,
                        onFocus: { find.fieldFocused = $0 })
                }
                .padding(.vertical, FindBar.gap)
                .padding(.horizontal, FindBar.gap)
            }
            CodeViewRepresentable(
                document: document, collapsed: collapsed, reveal: reveal, lines: lines, marks: marks, find: find, findRequest: find.request,
                onToggle: onToggle, onOpenFile: onOpenFile, onViewed: onViewed, onComment: onComment, onMedia: onMedia, onOpenMedia: onOpenMedia)
        }
        .onChange(of: find.hasKeys, initial: true) {
            if find.hasKeys {
                store.codeFindWithKeys = find
            } else if store.codeFindWithKeys === find {
                store.codeFindWithKeys = nil
            }
        }
        .onDisappear {
            if store.codeFindWithKeys === find { store.codeFindWithKeys = nil }
        }
    }
}

/// What finding opens with from a selection: its first line, when it is short.
enum FindQuery {
    static func from(_ selected: String?) -> String? {
        guard let selected, (selected as NSString).length <= 200 else { return nil }
        let line = selected.split(whereSeparator: \.isNewline).first.map(String.init) ?? ""
        let trimmed = line.trimmingCharacters(in: .whitespaces)
        return trimmed.isEmpty ? nil : trimmed
    }
}
