#if os(iOS)
import Observation
import SwiftUI
import UIKit

/// Puts a terminal in SwiftUI.
struct TerminalViewRepresentable: UIViewRepresentable {
    let terminals: TerminalsModel
    let terminalID: String
    let target: PanelTarget

    func makeUIView(context: Context) -> TerminalView { TerminalView(terminals: terminals) }

    func updateUIView(_ view: TerminalView, context: Context) {
        view.show(terminalID, target: target)
    }

    static func dismantleUIView(_ view: TerminalView, coordinator: ()) {
        view.stop()
    }
}

/// A view whose taps leave the keyboard up, which the taps that put it away, the panel's and the
/// sheets', spare.
protocol KeepsKeyboard: UIView {}

/// A terminal's history and screen. A scroll view as tall as the lines moves a canvas as large as
/// the view, which draws the lines on it, and keeps to the bottom while the user hasn't scrolled up.
/// A tap brings up the keyboard, with a bar of the keys it lacks; holding selects, and a pinch
/// changes the size of the text.
final class TerminalView: UIView, UIScrollViewDelegate, UIKeyInput, UIEditMenuInteractionDelegate, UIGestureRecognizerDelegate,
    KeepsKeyboard
{
    private static let fontSizeKey = "terminal.fontSize"

    private let terminals: TerminalsModel
    private let scrollView = UIScrollView()
    private let canvas = Canvas()
    private let sheet: TerminalSheet
    private let viewer = UUID()
    private var terminalID: String?
    private var target: PanelTarget?
    private var followsBottom = true
    private var laidOut = CGSize.zero
    private let keys = TerminalKeys()
    private lazy var keyBar: UIView = {
        let host = UIHostingController(rootView: TerminalKeyBar(keys: keys))
        host.sizingOptions = .intrinsicContentSize
        host.safeAreaRegions = []
        host.view.backgroundColor = .clear
        host.view.autoresizingMask = .flexibleWidth
        host.view.frame.size = host.view.intrinsicContentSize
        return host.view
    }()
    private lazy var editMenu = UIEditMenuInteraction(delegate: self)
    /// What of a drag hasn't made a line yet, for a program that scrolls itself.
    private var unscrolled: CGFloat = 0
    private var pinchedFrom: CGFloat = 0

    // The keyboard types what the shell is sent, as it is.
    var autocorrectionType = UITextAutocorrectionType.no
    var autocapitalizationType = UITextAutocapitalizationType.none
    var spellCheckingType = UITextSpellCheckingType.no
    var smartQuotesType = UITextSmartQuotesType.no
    var smartDashesType = UITextSmartDashesType.no
    var smartInsertDeleteType = UITextSmartInsertDeleteType.no
    var inlinePredictionType = UITextInlinePredictionType.no
    var keyboardType = UIKeyboardType.asciiCapable

    init(terminals: TerminalsModel) {
        self.terminals = terminals
        let saved = UserDefaults.standard.double(forKey: Self.fontSizeKey)
        sheet = TerminalSheet(fontSize: saved > 0 ? saved : TextSize.xs.points)
        super.init(frame: .zero)
        scrollView.delegate = self
        scrollView.contentInsetAdjustmentBehavior = .never
        scrollView.alwaysBounceVertical = true
        scrollView.keyboardDismissMode = .none
        addSubview(scrollView)
        canvas.sheet = sheet
        canvas.owner = self
        canvas.isUserInteractionEnabled = false
        addSubview(canvas)
        scrollView.addGestureRecognizer(UITapGestureRecognizer(target: self, action: #selector(tapped(_:))))
        let hold = UILongPressGestureRecognizer(target: self, action: #selector(held(_:)))
        hold.minimumPressDuration = 0.35
        scrollView.addGestureRecognizer(hold)
        let drag = UIPanGestureRecognizer(target: self, action: #selector(dragged(_:)))
        drag.delegate = self
        addGestureRecognizer(drag)
        addGestureRecognizer(UIPinchGestureRecognizer(target: self, action: #selector(pinched(_:))))
        addInteraction(editMenu)
        keys.send = { [weak self] key in self?.pressed(key) }
        registerForTraitChanges([UITraitUserInterfaceStyle.self]) { (view: Self, _: UITraitCollection) in
            view.canvas.setNeedsDisplay()
        }
    }

    required init?(coder: NSCoder) { fatalError("not used") }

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

    override func layoutSubviews() {
        super.layoutSubviews()
        scrollView.frame = bounds
        canvas.frame = bounds
        guard bounds.size != laidOut else { return }
        laidOut = bounds.size
        watch()
        changed()
    }

    override func didMoveToWindow() {
        super.didMoveToWindow()
        if window == nil { terminals.focused = false }
        watch()
    }

    /// Asks for the terminal at the size the view has room for.
    private func watch() {
        guard let terminalID, let target, bounds.width > 0 else { return }
        let grid = sheet.grid(for: bounds.size)
        terminals.watch(viewer, terminalID: terminalID, target: target, cols: grid.cols, rows: grid.rows) { [weak self] in self?.changed() }
        // After the launcher it was opened from has given the keyboard back.
        if terminals.focusing == terminalID, window != nil {
            terminals.focusing = nil
            DispatchQueue.main.async { [weak self] in _ = self?.becomeFirstResponder() }
        }
    }

    private func changed() {
        guard let terminalID else { return }
        sheet.screen = terminals.screen(terminalID)
        scrollView.isScrollEnabled = !sheet.screen.scrollsItself
        scrollView.contentSize = CGSize(width: bounds.width, height: sheet.height(in: bounds.height))
        if followsBottom { scrollToBottom() }
        canvas.setNeedsDisplay()
    }

    private func scrollToBottom() {
        scrollView.contentOffset = CGPoint(x: 0, y: max(0, scrollView.contentSize.height - bounds.height))
        followsBottom = true
    }

    func scrollViewDidScroll(_ scrollView: UIScrollView) {
        if scrollView.isDragging || scrollView.isDecelerating {
            followsBottom = scrollView.contentOffset.y >= scrollView.contentSize.height - bounds.height - sheet.cell.height / 2
        }
        canvas.setNeedsDisplay()
    }

    fileprivate func draw(in context: CGContext) {
        let offset = scrollView.contentOffset
        context.saveGState()
        context.translateBy(x: 0, y: -offset.y)
        sheet.draw(CGRect(origin: offset, size: bounds.size), in: context)
        context.restoreGState()
    }

    /// What the user typed goes to the shell, which shows it at the bottom.
    private func typed() {
        sheet.selection = nil
        scrollToBottom()
        canvas.setNeedsDisplay()
    }

    // MARK: The keyboard

    override var canBecomeFirstResponder: Bool { true }
    override var inputAccessoryView: UIView? { keyBar }

    override func becomeFirstResponder() -> Bool {
        let became = super.becomeFirstResponder()
        sheet.focused = became || isFirstResponder
        terminals.focused = sheet.focused
        canvas.setNeedsDisplay()
        return became
    }

    override func resignFirstResponder() -> Bool {
        let resigned = super.resignFirstResponder()
        sheet.focused = !resigned
        terminals.focused = sheet.focused
        canvas.setNeedsDisplay()
        return resigned
    }

    var hasText: Bool { true }

    func insertText(_ text: String) {
        guard let terminalID else { return }
        defer { typed() }
        if text == "\n" {
            return send(key: "Enter")
        }
        if keys.control || keys.alt, text.count == 1, let code = TerminalKeys.code(of: text) {
            return send(key: code, shift: text.first?.isUppercase == true)
        }
        terminals.type(terminalID, text)
    }

    func deleteBackward() {
        send(key: "Backspace")
        typed()
    }

    /// A key with the modifiers that are held, which the bar's let go of once it is sent.
    private func send(key code: String, shift: Bool = false) {
        guard let terminalID else { return }
        terminals.key(terminalID, code, shift: shift, control: keys.control, alt: keys.alt)
        keys.control = false
        keys.alt = false
    }

    private func pressed(_ key: TerminalKeys.Key) {
        guard let terminalID else { return }
        switch key {
        case .code(let code): send(key: code)
        case .text(let text): insertText(text)
        case .paste:
            guard let text = UIPasteboard.general.string, !text.isEmpty else { return }
            terminals.paste(terminalID, text)
        }
        typed()
    }

    /// A hardware keyboard's keys that mean more than the text they type.
    override func pressesBegan(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        guard let terminalID else { return super.pressesBegan(presses, with: event) }
        var unhandled = Set<UIPress>()
        for press in presses {
            guard let key = press.key, !key.modifierFlags.contains(.command),
                let code = ScreenKeys.code(hidUsage: key.keyCode.rawValue),
                TerminalKeys.commands.contains(code) || key.modifierFlags.contains(.control)
            else {
                unhandled.insert(press)
                continue
            }
            let flags = key.modifierFlags
            terminals.key(
                terminalID, code, shift: flags.contains(.shift), control: flags.contains(.control) || keys.control,
                alt: flags.contains(.alternate) || keys.alt)
            typed()
        }
        if !unhandled.isEmpty { super.pressesBegan(unhandled, with: event) }
    }

    // MARK: Touches

    @objc private func tapped(_ recognizer: UITapGestureRecognizer) {
        if sheet.hasSelection {
            sheet.selection = nil
            canvas.setNeedsDisplay()
        }
        if !isFirstResponder { _ = becomeFirstResponder() }
    }

    @objc private func held(_ recognizer: UILongPressGestureRecognizer) {
        let point = recognizer.location(in: scrollView)
        let cell = sheet.cell(at: point)
        switch recognizer.state {
        case .began:
            sheet.selectWord(at: cell)
            if !sheet.hasSelection { sheet.selection = (cell, cell) }
        case .changed:
            guard let from = sheet.selection?.from else { return }
            sheet.selection = (from, cell)
        case .ended:
            let shown = recognizer.location(in: self)
            editMenu.presentEditMenu(with: UIEditMenuConfiguration(identifier: nil, sourcePoint: shown))
        default:
            break
        }
        canvas.setNeedsDisplay()
    }

    /// A program that scrolls itself is sent a drag as scrolls; otherwise the scroll view has it.
    override func gestureRecognizerShouldBegin(_ recognizer: UIGestureRecognizer) -> Bool {
        guard recognizer is UIPanGestureRecognizer, recognizer.view === self else { return super.gestureRecognizerShouldBegin(recognizer) }
        return sheet.screen.scrollsItself
    }

    @objc private func dragged(_ recognizer: UIPanGestureRecognizer) {
        guard let terminalID else { return }
        if recognizer.state == .began { unscrolled = 0 }
        unscrolled -= recognizer.translation(in: self).y / sheet.cell.height
        recognizer.setTranslation(.zero, in: self)
        let lines = Int(unscrolled)
        guard lines != 0 else { return }
        unscrolled -= CGFloat(lines)
        let at = sheet.screenCell(at: recognizer.location(in: scrollView))
        terminals.scroll(terminalID, row: at.row, col: at.col, lines: lines)
    }

    @objc private func pinched(_ recognizer: UIPinchGestureRecognizer) {
        switch recognizer.state {
        case .began:
            pinchedFrom = sheet.fontSize
        case .changed:
            guard sheet.setFontSize(pinchedFrom * recognizer.scale) else { return }
            UserDefaults.standard.set(Double(sheet.fontSize), forKey: Self.fontSizeKey)
            watch()
            changed()
        default:
            break
        }
    }

    func editMenuInteraction(
        _ interaction: UIEditMenuInteraction, menuFor configuration: UIEditMenuConfiguration, suggestedActions: [UIMenuElement]
    ) -> UIMenu? {
        let copy = UIAction(title: "Copy") { [weak self] _ in
            guard let self else { return }
            Platform.copy(self.sheet.selectedText)
            self.sheet.selection = nil
            self.canvas.setNeedsDisplay()
        }
        let paste = UIAction(title: "Paste") { [weak self] _ in self?.pressed(.paste) }
        let selectAll = UIAction(title: "Select All") { [weak self] _ in
            self?.sheet.selectAll()
            self?.canvas.setNeedsDisplay()
        }
        return UIMenu(children: sheet.hasSelection ? [copy, paste, selectAll] : [paste, selectAll])
    }

    /// Draws the lines that are on screen, wherever the scroll view is.
    private final class Canvas: UIView {
        weak var owner: TerminalView?
        var sheet: TerminalSheet?

        override init(frame: CGRect) {
            super.init(frame: frame)
            isOpaque = false
            backgroundColor = .clear
            contentMode = .redraw
        }

        required init?(coder: NSCoder) { fatalError("not used") }

        override func draw(_ rect: CGRect) {
            guard let context = UIGraphicsGetCurrentContext() else { return }
            owner?.draw(in: context)
        }
    }
}

/// The keys the bar over the keyboard has, and the modifiers it holds for the next key.
@Observable
final class TerminalKeys {
    enum Key {
        case code(String)
        case text(String)
        case paste
    }

    /// Keys that mean something to the shell beyond the text they type.
    static let commands: Set<String> = [
        "Enter", "NumpadEnter", "Tab", "Backspace", "Escape", "ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight", "Home", "End",
        "PageUp", "PageDown", "Delete", "Insert", "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12",
    ]

    var control = false
    var alt = false
    @ObservationIgnored var send: (Key) -> Void = { _ in }

    /// The key that types a character on a US keyboard, for a character typed with control or alt.
    static func code(of text: String) -> String? {
        guard let character = text.lowercased().first, character.isASCII else { return nil }
        if character.isLetter { return "Key\(character.uppercased())" }
        if character.isNumber { return "Digit\(character)" }
        let punctuation: [Character: String] = [
            "-": "Minus", "=": "Equal", "[": "BracketLeft", "]": "BracketRight", "\\": "Backslash", ";": "Semicolon", "'": "Quote",
            "`": "Backquote", ",": "Comma", ".": "Period", "/": "Slash", " ": "Space",
        ]
        return punctuation[character]
    }
}

/// The keys a phone's keyboard lacks, over it: escape, tab, control and alt, the arrows, the
/// characters a shell needs most and paste, which scroll, and one at the end that puts the keyboard away.
private struct TerminalKeyBar: View {
    let keys: TerminalKeys

    var body: some View {
        VStack(spacing: 0) {
            PanelLine()
            HStack(spacing: 0) {
                keyRow
                ActionButton(icon: .keyboardOff, help: "Hide the keyboard", variant: .secondary, size: .regular) { Platform.endEditing() }
                    .padding(.horizontal, 6)
            }
        }
        .background(Color.themeBackgroundSecondary)
        .environment(\.surface, .secondary)
    }

    private var keyRow: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 6) {
                ActionButton("esc", size: .regular) { keys.send(.code("Escape")) }
                ActionButton("tab", size: .regular) { keys.send(.code("Tab")) }
                ActionButton("ctrl", size: .regular, selected: keys.control) { keys.control.toggle() }
                ActionButton("alt", size: .regular, selected: keys.alt) { keys.alt.toggle() }
                arrow(.arrowLeft, "Left", "ArrowLeft")
                arrow(.arrowUp, "Up", "ArrowUp")
                arrow(.arrowDown, "Down", "ArrowDown")
                arrow(.arrowRight, "Right", "ArrowRight")
                ForEach(["~", "|"], id: \.self) { character in
                    ActionButton(character, size: .regular) { keys.send(.text(character)) }
                }
                ActionButton("Paste", size: .regular) { keys.send(.paste) }
            }
            .padding(6)
        }
    }

    private func arrow(_ symbol: Symbol, _ help: String, _ code: String) -> some View {
        ActionButton(icon: symbol, help: help, variant: .secondary, size: .regular) { keys.send(.code(code)) }
            .repeating()
    }
}
#endif
