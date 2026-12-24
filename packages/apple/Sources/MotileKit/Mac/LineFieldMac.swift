#if os(macOS)
import AppKit
import SwiftUI

/// The cell of every line to type in on the Mac. It keeps the text `inset` in from the field's
/// sides, as a bordered field's cell does. A borderless cell lets its editor reach past the
/// field's sides, and the field cuts off what is drawn there: the cursor after the last letter
/// of a line that scrolls, and the hook of a last f.
final class LineFieldCell: NSTextFieldCell {
    static let inset: CGFloat = 3
    /// How far past the right of the frame it is given AppKit shows a field's editor. The editor
    /// is given that much less, so that at the end of a line the cursor stays inside the line's
    /// frame, clear of what lies beside it.
    static let editorReach: CGFloat = 2

    /// Where the text and the field's editor lie in the field's bounds. AppKit places the editor
    /// by `edit` and `select` when typing starts and by `drawingRect` when the field is resized.
    static func textFrame(_ rect: NSRect) -> NSRect {
        var frame = rect.insetBy(dx: inset, dy: 0)
        frame.size.width = max(0, frame.width - editorReach)
        return frame
    }

    override func drawingRect(forBounds rect: NSRect) -> NSRect {
        Self.textFrame(super.drawingRect(forBounds: rect))
    }

    override func edit(withFrame rect: NSRect, in controlView: NSView, editor: NSText, delegate: Any?, event: NSEvent?) {
        super.edit(withFrame: Self.textFrame(rect), in: controlView, editor: editor, delegate: delegate, event: event)
    }

    override func select(
        withFrame rect: NSRect, in controlView: NSView, editor: NSText, delegate: Any?, start: Int, length: Int
    ) {
        super.select(withFrame: Self.textFrame(rect), in: controlView, editor: editor, delegate: delegate, start: start, length: length)
    }
}

/// A borderless line to type in with a `LineFieldCell`, which scrolls sideways when its text is
/// longer than it.
final class LineTextField: NSTextField {
    init() {
        super.init(frame: .zero)
        setUpLine(self, cell: LineFieldCell(textCell: ""))
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    /// How far it stands out past the frame its text lies in, on either side: its cell's inset.
    static let outset = LineFieldCell.inset

    /// A line that shows dots for what is typed, or one that shows the text.
    static func make(secure: Bool) -> NSTextField {
        secure ? LineSecureTextField() : LineTextField()
    }
}

/// `LineTextField` showing dots for what is typed. AppKit only gives a secure cell's editor to an
/// `NSSecureTextField`; in a plain field it throws, and what is typed never reaches the delegate.
final class LineSecureTextField: NSSecureTextField {
    init() {
        super.init(frame: .zero)
        setUpLine(self, cell: LineSecureFieldCell(textCell: ""))
    }

    required init?(coder: NSCoder) { fatalError("not used") }
}

private func setUpLine(_ field: NSTextField, cell: NSTextFieldCell) {
    cell.isEditable = true
    cell.isSelectable = true
    cell.isScrollable = true
    cell.usesSingleLineMode = true
    cell.lineBreakMode = .byClipping
    field.cell = cell
    field.isBordered = false
    field.isBezeled = false
    field.drawsBackground = false
    field.focusRingType = .none
    field.textColor = Theme.foreground
}

/// `LineFieldCell` for a secure field, whose editor shows dots.
final class LineSecureFieldCell: NSSecureTextFieldCell {
    override func drawingRect(forBounds rect: NSRect) -> NSRect {
        LineFieldCell.textFrame(super.drawingRect(forBounds: rect))
    }

    override func edit(withFrame rect: NSRect, in controlView: NSView, editor: NSText, delegate: Any?, event: NSEvent?) {
        super.edit(withFrame: LineFieldCell.textFrame(rect), in: controlView, editor: editor, delegate: delegate, event: event)
    }

    override func select(
        withFrame rect: NSRect, in controlView: NSView, editor: NSText, delegate: Any?, start: Int, length: Int
    ) {
        super.select(
            withFrame: LineFieldCell.textFrame(rect), in: controlView, editor: editor, delegate: delegate, start: start, length: length)
    }
}

/// The SwiftUI views' line to type in on the Mac: a `LineTextField`, which stands out past its
/// frame by its cell's inset, so that its text lies where a SwiftUI field's would. It is focused
/// with `focused`, Return does what `onReturn` says, the keys `onLineKey` names do what it says
/// first, and Esc goes on to what lies behind it.
struct LineField: View {
    @Binding var text: String
    let font: NSFont
    var secure = false

    var body: some View {
        LineFieldRepresentable(text: $text, font: font, secure: secure)
            .id(secure)
            .padding(.horizontal, -LineTextField.outset)
    }
}

private struct LineFieldRepresentable: NSViewRepresentable {
    @Binding var text: String
    let font: NSFont
    let secure: Bool

    func makeNSView(context: Context) -> NSTextField {
        let field = LineTextField.make(secure: secure)
        field.delegate = context.coordinator
        field.setContentHuggingPriority(.defaultLow, for: .horizontal)
        field.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        return field
    }

    func updateNSView(_ field: NSTextField, context: Context) {
        context.coordinator.parent = self
        if field.font != font { field.font = font }
        if !context.coordinator.writing, field.stringValue != text {
            // While it is typed in, its editor holds the text.
            if let editor = field.currentEditor() {
                editor.string = text
            } else {
                field.stringValue = text
            }
        }
        let enabled = context.environment.isEnabled
        field.isEnabled = enabled
        field.alphaValue = enabled ? 1 : Opacity.disabled.fixed
        context.coordinator.autocorrects = !context.environment.autocorrectionDisabled
        context.coordinator.onReturn = context.environment.lineReturn
        context.coordinator.onKey = context.environment.lineKey
        context.coordinator.onNavigate = context.environment.lineNavigate
    }

    func sizeThatFits(_ proposal: ProposedViewSize, nsView field: NSTextField, context: Context) -> CGSize? {
        CGSize(width: proposal.width ?? field.intrinsicContentSize.width, height: field.intrinsicContentSize.height)
    }

    func makeCoordinator() -> Coordinator { Coordinator(parent: self) }

    final class Coordinator: NSObject, NSTextFieldDelegate {
        var parent: LineFieldRepresentable
        var autocorrects = true
        var onReturn: (() -> Bool)?
        var onKey: ((KeyEquivalent) -> KeyPress.Result)?
        var onNavigate: ((NavKey, NavMode) -> Bool)?
        /// While what was typed is written, SwiftUI can first run an update still due, which has the text from before it.
        private(set) var writing = false

        /// The keys `onLineKey` can name, by what the editor would do with them.
        static let keys: [Selector: KeyEquivalent] = [
            #selector(NSResponder.moveUp(_:)): .upArrow,
            #selector(NSResponder.moveDown(_:)): .downArrow,
            #selector(NSResponder.moveLeft(_:)): .leftArrow,
            #selector(NSResponder.moveRight(_:)): .rightArrow,
            #selector(NSResponder.cancelOperation(_:)): .escape,
        ]

        /// The keys `onLineNavigate` takes, by what the editor would do with them.
        static let navigation: [Selector: NavKey] = [
            #selector(NSResponder.moveUp(_:)): .up,
            #selector(NSResponder.moveDown(_:)): .down,
            #selector(NSResponder.moveLeft(_:)): .left,
            #selector(NSResponder.moveRight(_:)): .right,
            #selector(NSResponder.scrollToBeginningOfDocument(_:)): .home,
            #selector(NSResponder.scrollPageUp(_:)): .home,
            #selector(NSResponder.scrollToEndOfDocument(_:)): .end,
            #selector(NSResponder.scrollPageDown(_:)): .end,
            #selector(NSResponder.insertNewline(_:)): .enter,
            #selector(NSResponder.cancelOperation(_:)): .escape,
            #selector(NSResponder.insertTab(_:)): .tab,
            #selector(NSResponder.insertBacktab(_:)): .tab,
        ]

        init(parent: LineFieldRepresentable) {
            self.parent = parent
        }

        /// The window's fields share one editor, so each says whether it corrects what is typed.
        func controlTextDidBeginEditing(_ notification: Notification) {
            guard let editor = (notification.object as? NSTextField)?.currentEditor() as? NSTextView else { return }
            editor.isAutomaticSpellingCorrectionEnabled = autocorrects && NSSpellChecker.isAutomaticSpellingCorrectionEnabled
            editor.isAutomaticTextReplacementEnabled = autocorrects && NSSpellChecker.isAutomaticTextReplacementEnabled
        }

        private func write(_ text: String) {
            writing = true
            defer { writing = false }
            parent.text = text
        }

        func controlTextDidChange(_ notification: Notification) {
            guard let field = notification.object as? NSTextField else { return }
            write(field.stringValue)
        }

        func control(_ control: NSControl, textView: NSTextView, doCommandBy selector: Selector) -> Bool {
            if let navigate = onNavigate, let key = Self.navigation[selector], Self.unmodified, navigate(key, Self.mode(of: textView)) { return true }
            if let key = Self.keys[selector], onKey?(key) == .handled { return true }
            switch selector {
            case #selector(NSResponder.insertNewline(_:)):
                if onReturn?() == false { ReachedFields.focus(after: control) }
                return true
            case #selector(NSResponder.cancelOperation(_:)):
                // Esc goes on to what lies behind the field, never to the editor, which would
                // offer to complete the word.
                _ = control.nextResponder?.tryToPerform(#selector(NSResponder.cancelOperation(_:)), with: control)
                return true
            default:
                return false
            }
        }

        /// Whether the key pressed is held with none of ⌘, ⌃ and ⌥, which make it a shortcut.
        private static var unmodified: Bool {
            (NSApp.currentEvent?.modifierFlags ?? []).isDisjoint(with: [.command, .control, .option])
        }

        private static func mode(of editor: NSTextView) -> NavMode {
            let length = (editor.string as NSString).length
            let selection = editor.selectedRange()
            let caret = selection.length == 0 ? selection.location : nil
            return .search(atStart: caret == 0, atEnd: caret == length, empty: length == 0)
        }
    }
}
#endif
