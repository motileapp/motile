#if os(macOS)
import AppKit
import SwiftUI

/// Puts a terminal in SwiftUI.
struct TerminalViewRepresentable: NSViewRepresentable {
    let terminals: TerminalsModel
    let terminalID: String
    let target: PanelTarget

    func makeNSView(context: Context) -> TerminalView { TerminalView(terminals: terminals) }

    func updateNSView(_ view: TerminalView, context: Context) {
        view.show(terminalID, target: target)
    }

    static func dismantleNSView(_ view: TerminalView, coordinator: ()) {
        view.stop()
    }
}

/// A terminal's history and screen in a scroll view that keeps to the bottom while the user hasn't
/// scrolled up. Only the lines on screen are drawn.
final class TerminalView: NSView {
    fileprivate let terminals: TerminalsModel
    private let scrollView = NSScrollView()
    private let canvas = TerminalCanvas()
    private let viewer = UUID()
    fileprivate private(set) var terminalID: String?
    private var target: PanelTarget?
    /// The user hasn't scrolled up, so new lines bring the view down with them.
    private var followsBottom = true

    init(terminals: TerminalsModel) {
        self.terminals = terminals
        super.init(frame: .zero)
        scrollView.drawsBackground = false
        scrollView.hasVerticalScroller = true
        scrollView.autohidesScrollers = true
        scrollView.scrollerStyle = .overlay
        scrollView.automaticallyAdjustsContentInsets = false
        scrollView.documentView = canvas
        scrollView.contentView.postsBoundsChangedNotifications = true
        addSubview(scrollView)
        canvas.owner = self
        NotificationCenter.default.addObserver(
            self, selector: #selector(scrolled), name: NSView.boundsDidChangeNotification, object: scrollView.contentView)
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    deinit {
        NotificationCenter.default.removeObserver(self)
    }

    override var isFlipped: Bool { true }

    func show(_ terminalID: String, target: PanelTarget) {
        if self.terminalID != terminalID {
            stop()
            self.terminalID = terminalID
            followsBottom = true
        }
        self.target = target
        watch()
    }

    func stop() {
        guard let terminalID else { return }
        terminals.unwatch(viewer, terminalID: terminalID)
        self.terminalID = nil
    }

    override func layout() {
        super.layout()
        scrollView.frame = bounds
        watch()
        changed()
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window == nil { terminals.focused = false }
        watch()
    }

    /// Asks for the terminal at the size the view has room for.
    private func watch() {
        guard let terminalID, let target, scrollView.contentSize.width > 0 else { return }
        let grid = canvas.sheet.grid(for: scrollView.contentSize)
        terminals.watch(viewer, terminalID: terminalID, target: target, cols: grid.cols, rows: grid.rows) { [weak self] in self?.changed() }
        // After the launcher it was opened from has given the keyboard back.
        if terminals.focusing == terminalID, window != nil {
            terminals.focusing = nil
            DispatchQueue.main.async { [weak self] in
                guard let self, let window = self.window else { return }
                window.makeFirstResponder(self.canvas)
            }
        }
    }

    private func changed() {
        guard let terminalID else { return }
        let screen = terminals.screen(terminalID)
        canvas.sheet.screen = screen
        let height = canvas.sheet.height(in: scrollView.contentSize.height)
        let size = NSSize(width: scrollView.contentSize.width, height: height)
        let following = followsBottom
        if canvas.frame.size != size { canvas.setFrameSize(size) }
        if following { scrollToBottom() }
        canvas.needsDisplay = true
    }

    fileprivate func scrollToBottom() {
        let y = max(0, canvas.frame.height - scrollView.contentSize.height)
        scrollView.contentView.scroll(to: NSPoint(x: 0, y: y))
        scrollView.reflectScrolledClipView(scrollView.contentView)
        followsBottom = true
    }

    @objc private func scrolled() {
        let bottom = scrollView.contentView.bounds.maxY
        followsBottom = bottom >= canvas.frame.height - canvas.sheet.cell.height / 2
    }

    /// What the user typed goes to the shell, which shows it at the bottom.
    fileprivate func typed() {
        canvas.sheet.selection = nil
        scrollToBottom()
        canvas.needsDisplay = true
    }
}

/// Draws the terminal, and takes the keys, the pointer and the scrolls.
private final class TerminalCanvas: NSView, NSTextInputClient, NSMenuItemValidation {
    let sheet = TerminalSheet(fontSize: TextSize.xs.points)
    weak var owner: TerminalView?
    private var marked = ""
    /// What of a smooth scroll hasn't made a line yet, for a program that scrolls itself.
    private var unscrolled: CGFloat = 0
    /// Keys that mean something to the shell beyond the text they type.
    private static let commands: Set<String> = [
        "Enter", "NumpadEnter", "Tab", "Backspace", "Escape", "ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight", "Home", "End",
        "PageUp", "PageDown", "Delete", "Insert", "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12",
    ]

    override var isFlipped: Bool { true }
    override var acceptsFirstResponder: Bool { true }

    override func becomeFirstResponder() -> Bool {
        sheet.focused = true
        terminals?.focused = true
        needsDisplay = true
        return true
    }

    override func resignFirstResponder() -> Bool {
        sheet.focused = false
        terminals?.focused = false
        needsDisplay = true
        return true
    }

    override func viewDidChangeEffectiveAppearance() {
        needsDisplay = true
    }

    override func draw(_ dirtyRect: NSRect) {
        guard let context = NSGraphicsContext.current?.cgContext else { return }
        sheet.draw(dirtyRect, in: context)
    }

    private var terminalID: String? { owner?.terminalID }
    private var terminals: TerminalsModel? { owner?.terminals }

    // MARK: Keys

    override func keyDown(with event: NSEvent) {
        guard let terminalID, let terminals else { return super.keyDown(with: event) }
        let flags = event.modifierFlags
        guard !flags.contains(.command) else { return super.keyDown(with: event) }
        if !hasMarkedText(), let code = ScreenKeys.code(macKey: event.keyCode), Self.commands.contains(code) || flags.contains(.control) {
            terminals.key(terminalID, code, shift: flags.contains(.shift), control: flags.contains(.control), alt: flags.contains(.option))
            owner?.typed()
            return
        }
        interpretKeyEvents([event])
    }

    func insertText(_ string: Any, replacementRange: NSRange) {
        let text = (string as? NSAttributedString)?.string ?? string as? String ?? ""
        marked = ""
        guard let terminalID, !text.isEmpty else { return }
        terminals?.type(terminalID, text)
        owner?.typed()
    }

    override func doCommand(by selector: Selector) {}

    func setMarkedText(_ string: Any, selectedRange: NSRange, replacementRange: NSRange) {
        marked = (string as? NSAttributedString)?.string ?? string as? String ?? ""
    }

    func unmarkText() { marked = "" }
    func hasMarkedText() -> Bool { !marked.isEmpty }
    func markedRange() -> NSRange { marked.isEmpty ? NSRange(location: NSNotFound, length: 0) : NSRange(location: 0, length: (marked as NSString).length) }
    func selectedRange() -> NSRange { NSRange(location: NSNotFound, length: 0) }
    func validAttributesForMarkedText() -> [NSAttributedString.Key] { [] }
    func attributedSubstring(forProposedRange range: NSRange, actualRange: NSRangePointer?) -> NSAttributedString? { nil }
    func characterIndex(for point: NSPoint) -> Int { NSNotFound }

    /// Where the cursor is, for the window that composes text.
    func firstRect(forCharacterRange range: NSRange, actualRange: NSRangePointer?) -> NSRect {
        let cursor = sheet.screen.cursor
        let rect = NSRect(
            x: TerminalSheet.inset + CGFloat(cursor.col) * sheet.cell.width, y: sheet.top(ofLine: sheet.screen.cursorLine),
            width: sheet.cell.width, height: sheet.cell.height)
        return window?.convertToScreen(convert(rect, to: nil)) ?? rect
    }

    // MARK: Copying and pasting

    @objc func copy(_ sender: Any?) {
        guard sheet.hasSelection else { return }
        Platform.copy(sheet.selectedText)
    }

    @objc func paste(_ sender: Any?) {
        guard let terminalID, let text = NSPasteboard.general.string(forType: .string), !text.isEmpty else { return }
        terminals?.paste(terminalID, text)
        owner?.typed()
    }

    override func selectAll(_ sender: Any?) {
        sheet.selectAll()
        needsDisplay = true
    }

    func validateMenuItem(_ item: NSMenuItem) -> Bool {
        switch item.action {
        case #selector(copy(_:)): sheet.hasSelection
        case #selector(paste(_:)): NSPasteboard.general.string(forType: .string) != nil
        default: true
        }
    }

    override func menu(for event: NSEvent) -> NSMenu? {
        let menu = NSMenu()
        menu.addItem(withTitle: "Copy", action: #selector(copy(_:)), keyEquivalent: "")
        menu.addItem(withTitle: "Paste", action: #selector(paste(_:)), keyEquivalent: "")
        menu.addItem(.separator())
        menu.addItem(withTitle: "Select All", action: #selector(selectAll(_:)), keyEquivalent: "")
        return menu
    }

    // MARK: The pointer

    override func mouseDown(with event: NSEvent) {
        window?.makeFirstResponder(self)
        let cell = sheet.cell(at: convert(event.locationInWindow, from: nil))
        if event.clickCount == 2 {
            sheet.selectWord(at: cell)
        } else {
            sheet.selection = (cell, cell)
        }
        needsDisplay = true
    }

    override func mouseDragged(with event: NSEvent) {
        guard let from = sheet.selection?.from else { return }
        sheet.selection = (from, sheet.cell(at: convert(event.locationInWindow, from: nil)))
        autoscroll(with: event)
        needsDisplay = true
    }

    override func scrollWheel(with event: NSEvent) {
        guard sheet.screen.scrollsItself, let terminalID else { return super.scrollWheel(with: event) }
        unscrolled -= event.hasPreciseScrollingDeltas ? event.scrollingDeltaY / sheet.cell.height : event.scrollingDeltaY
        let lines = Int(unscrolled)
        guard lines != 0 else { return }
        unscrolled -= CGFloat(lines)
        let at = sheet.screenCell(at: convert(event.locationInWindow, from: nil))
        terminals?.scroll(terminalID, row: at.row, col: at.col, lines: lines)
    }
}
#endif
