#if os(iOS)
import MotileShared
import SwiftUI
import UIKit
import UniformTypeIdentifiers

/// The composer's text: grows with what is typed and takes pasted images and files. Return is a
/// line break on the screen's keyboard and sends from a keyboard with keys. A `TextArea` is the
/// same view with Return always a line break.
struct ComposerTextView: UIViewRepresentable {
    static let font = UIFont.ui(.md)
    static let verticalInset: CGFloat = 8
    static let horizontalInset: CGFloat = 2
    /// One line: a phone has no room to spare, and the composer grows with what is typed.
    static let minimumHeight = height(of: 1, in: font)
    static let maximumHeight: CGFloat = 180

    /// How tall the view is with that many lines of the font in it.
    static func height(of lines: Int, in font: UIFont) -> CGFloat {
        SkillChip.height(beside: font) * CGFloat(max(1, lines)) + verticalInset * 2
    }

    /// Every line as tall as a chip, so that a line doesn't grow when a chip comes onto it.
    static func paragraph(for font: UIFont) -> NSParagraphStyle {
        let style = NSMutableParagraphStyle()
        style.minimumLineHeight = SkillChip.height(beside: font)
        style.maximumLineHeight = style.minimumLineHeight
        return style
    }

    @Binding var text: String
    @Binding var height: CGFloat
    let placeholder: String
    /// Changes when another thread's draft is shown. The keyboard only comes when the text is tapped.
    var focusKey: String?
    /// What Return does from a keyboard with keys. Without it, Return is a line break.
    var onSubmit: (() -> Void)?
    /// The shortcuts that send some other way, and what runs one's command.
    var sendKeys: (() -> [ShortcutRule])?
    var onSendKeys: ((String) -> Void)?
    var onFiles: ([URL]) -> Void = { _ in }
    var onFileDrag: (Bool) -> Void = { _ in }
    /// What the text does with skills. Without it, a `$name` is only text.
    var skills: SkillTyping?
    var font = Self.font
    var heights = Self.minimumHeight...Self.maximumHeight
    var focused: Binding<Bool>?
    var pressed = 0
    /// What dictation hears, shown after the text until it is written into it.
    var pending = ""
    /// What dictation hears is struck through, as letting go of the microphone drops it.
    var struck = false

    /// Says whether the text has the keyboard.
    func reporting(focus: Binding<Bool>) -> ComposerTextView {
        var view = self
        view.focused = focus
        return view
    }

    /// Brings the keyboard when the number changes.
    func focusing(on pressed: Int) -> ComposerTextView {
        var view = self
        view.pressed = pressed
        return view
    }

    func makeUIView(context: Context) -> ComposerUITextView {
        let view = ComposerUITextView()
        view.delegate = context.coordinator
        view.font = font
        view.textColor = Theme.foreground
        view.tintColor = Theme.primary
        view.backgroundColor = .clear
        view.textContainerInset = UIEdgeInsets(top: Self.verticalInset, left: 0, bottom: Self.verticalInset, right: 0)
        view.textContainer.lineFragmentPadding = Self.horizontalInset
        view.showsVerticalScrollIndicator = false
        view.onSubmit = onSubmit
        view.sendKeys = sendKeys
        view.onSendKeys = onSendKeys
        view.onFiles = onFiles
        view.skills = skills
        view.placeholder = placeholder
        view.attributedText = NSAttributedString(string: text, attributes: typing)
        view.typingAttributes = typing
        context.coordinator.textView = view
        context.coordinator.picked = skills?.pick?.id
        context.coordinator.chipify(atEnd: true)
        DispatchQueue.main.async { context.coordinator.measure() }
        context.coordinator.putMarksSoon()
        return view
    }

    func updateUIView(_ view: ComposerUITextView, context: Context) {
        context.coordinator.parent = self
        context.coordinator.enabled = context.environment.isEnabled
        view.onSubmit = onSubmit
        view.sendKeys = sendKeys
        view.onSendKeys = onSendKeys
        view.onFiles = onFiles
        view.skills = skills
        view.placeholder = placeholder
        if context.coordinator.pressed != pressed {
            context.coordinator.pressed = pressed
            DispatchQueue.main.async { view.becomeFirstResponder() }
        }
        let pendingText = context.coordinator.pending
        if !context.coordinator.writing, pendingText.committed(view.written) != text {
            pendingText.clear()
            view.attributedText = NSAttributedString(string: text, attributes: typing)
            view.typingAttributes = typing
            context.coordinator.chipify(atEnd: true)
            view.showPlaceholder()
            context.coordinator.measure()
        }
        if pendingText.shown != pending {
            let colors = DictationPending.Colors(
                working: Theme.process.resolvedColor(with: view.traitCollection), settled: Theme.mutedForeground.resolvedColor(with: view.traitCollection),
                dropped: Theme.mutedStrongerForeground.resolvedColor(with: view.traitCollection))
            pendingText.show(pending, in: view.textStorage, font: font, paragraph: Self.paragraph(for: font), colors: colors) { [weak view] in view?.setNeedsDisplay() }
            if pending.isEmpty { view.typingAttributes = typing }
            view.showPlaceholder()
            context.coordinator.measure()
            if !pending.isEmpty { view.scrollToEnd() }
        }
        if pendingText.struck != struck {
            pendingText.strike(struck, in: view.textStorage)
            view.setNeedsDisplay()
        }
        let tint = pending.isEmpty ? Theme.primary : .clear
        if view.tintColor != tint { view.tintColor = tint }
        if let pick = skills?.pick, pick.id != context.coordinator.picked {
            context.coordinator.picked = pick.id
            // Out of the view update, so that the text and the height it writes are taken.
            DispatchQueue.main.async { context.coordinator.put(pick) }
        }
        if let skills, view.textStorage.nameAttachedFiles(skills.marks) { context.coordinator.measure() }
        context.coordinator.putMarksSoon()
    }

    /// Takes the width it is given: a text view that doesn't scroll asks for its text on one line.
    func sizeThatFits(_ proposal: ProposedViewSize, uiView: ComposerUITextView, context: Context) -> CGSize? {
        guard let width = proposal.width else { return nil }
        return CGSize(width: width, height: proposal.height ?? height)
    }

    /// What the draft is written in, whatever colour dictation's words had.
    private var typing: [NSAttributedString.Key: Any] {
        [.font: font, .foregroundColor: Theme.foreground, .paragraphStyle: Self.paragraph(for: font)]
    }

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    final class Coordinator: NSObject, UITextViewDelegate {
        var parent: ComposerTextView
        weak var textView: ComposerUITextView?
        /// Nothing is typed while the view is disabled, as while what it holds is saved.
        var enabled = true
        var pressed: Int
        /// The last skill picked from the menu that the text has put in.
        var picked: Int?
        let pending = DictationPending()
        /// While what was typed is written, SwiftUI can first run an update still due, which has the text from before it.
        private(set) var writing = false

        init(_ parent: ComposerTextView) {
            self.parent = parent
            pressed = parent.pressed
        }

        func textViewDidBeginEditing(_ textView: UITextView) {
            parent.focused?.wrappedValue = true
        }

        func textViewDidEndEditing(_ textView: UITextView) {
            parent.focused?.wrappedValue = false
            parent.skills?.typing("")
        }

        private func write(_ text: String) {
            writing = true
            defer { writing = false }
            parent.text = text
        }

        func textViewDidChange(_ textView: UITextView) {
            guard let view = self.textView else { return }
            write(view.written)
            parent.skills?.shown(view.written, view.attributedText.skillSpans)
            view.showPlaceholder()
            measure(deferred: false)
            let cursor = view.selectedRange.location
            let before = cursor > 0 ? (view.text as NSString).character(at: cursor - 1) : 0
            let ended = UnicodeScalar(before).map(CharacterSet.whitespacesAndNewlines.contains) ?? false
            if ended || ThreadLink.mayBeIn(view.text ?? "") {
                chipify(atEnd: false)
            }
        }

        /// Nothing is typed while dictation writes in, which keeps the keyboard up. The on-screen
        /// keyboard's Return picks from the skills' menu while it is open or on its way, and starts
        /// a new line when there is no skill to pick.
        func textView(_ textView: UITextView, shouldChangeTextIn range: NSRange, replacementText text: String) -> Bool {
            guard pending.shown.isEmpty, enabled else { return false }
            guard text == "\n", textView.markedTextRange == nil, let skills = parent.skills, skills.takesKeys() else { return true }
            skills.key(.pick(orElse: { [weak textView] in textView?.insertText("\n") }))
            return false
        }

        func textViewDidChangeSelection(_ textView: UITextView) {
            guard let skills = parent.skills else { return }
            let selection = textView.selectedRange
            let typing = textView.isFirstResponder && selection.length == 0
            skills.typing(typing ? (textView.text as NSString).substring(to: selection.location) : "")
        }

        /// Makes the text's `$name`s of skills chips, the side chat command it starts with, and the
        /// models, the servers, the bots and the threads it names: each once its word is finished, or
        /// with `atEnd` when it ends the text, and a link as soon as it is whole. Skills still on
        /// their way become chips once they came.
        func chipify(atEnd: Bool, wait: Bool = false) {
            guard let view = textView, let skills = parent.skills, SkillSpan.mayBeIn(view.text ?? "") else { return }
            if let known = skills.known(view.text ?? "") { chip(known, in: view.text ?? "", atEnd: atEnd) }
            let asked = view.text ?? ""
            skills.spans(asked, wait) { [weak self, weak view] spans, waiting in
                guard let self, let view else { return }
                guard view.text == asked else { return wait ? self.chipify(atEnd: false) : () }
                self.chip(spans, in: asked, atEnd: atEnd)
                guard waiting else { return }
                self.chipify(atEnd: atEnd, wait: true)
            }
        }

        private func chip(_ spans: [SkillSpan], in asked: String, atEnd: Bool) {
            let ended = spans.filter { $0.ended(in: asked, atEnd: atEnd) }
            guard !ended.isEmpty else { return }
            for span in ended.reversed() {
                replace(span.range, with: SkillChipAttachment(label: span.label, kind: span.kind, written: span.written, mention: span.mention, beside: parent.font), space: false)
            }
            // The text view lays the chips out after this, and only then fits its new height.
            DispatchQueue.main.async { [weak self] in self?.measure(deferred: false) }
        }

        /// Out of the view update, so that the text and the height it writes are taken.
        func putMarksSoon() {
            guard parent.skills?.hasMarks == true else { return }
            DispatchQueue.main.async { [weak self] in self?.putMarks() }
        }

        /// Puts the marks of the files just attached at the cursor, once the text is the one they are for.
        func putMarks() {
            guard let view = textView, pending.shown.isEmpty, view.written == parent.text, let marks = parent.skills?.takeMarks() else { return }
            for mark in marks {
                let place = NSRange(location: NSMaxRange(view.selectedRange), length: 0)
                let chipped = SkillChipAttachment(marking: mark, beside: parent.font).apart(at: place.location, in: (view.text ?? "") as NSString)
                chipped.addAttributes(view.typingAttributes, range: NSRange(location: 0, length: chipped.length))
                view.textStorage.replaceCharacters(in: place, with: chipped)
                view.selectedRange = NSRange(location: place.location + chipped.length, length: 0)
                textViewDidChange(view)
            }
            guard !marks.isEmpty else { return }
            DispatchQueue.main.async { [weak self] in self?.measure(deferred: false) }
        }

        /// Puts the picked skill in place of the word typed before the cursor.
        func put(_ pick: SkillPick) {
            guard let view = textView else { return }
            guard let typed = (view.text as NSString).skillWord(endingAt: view.selectedRange.location) else { return }
            replace(typed, with: SkillChipAttachment(label: pick.label, kind: pick.kind, written: pick.written, mention: pick.mention, beside: parent.font), space: true)
        }

        private func replace(_ range: NSRange, with chip: SkillChipAttachment, space: Bool) {
            guard let view = textView else { return }
            let chipped = NSMutableAttributedString(attachment: chip)
            if space { chipped.append(NSAttributedString(string: " ")) }
            chipped.addAttributes(view.typingAttributes, range: NSRange(location: 0, length: chipped.length))
            let selection = view.selectedRange
            view.textStorage.replaceCharacters(in: range, with: chipped)
            view.selectedRange = selection.moved(replacing: range, with: chipped.length)
            textViewDidChange(view)
        }

        /// Makes the composer as tall as its text, within limits. Typing grows it in the same
        /// frame as the new line, or the line is clipped until it does; during a view update the
        /// height can only change after it.
        func measure(deferred: Bool = true) {
            guard let view = textView, view.bounds.width > 0 else { return }
            let fitted = view.sizeThatFits(CGSize(width: view.bounds.width, height: .greatestFiniteMagnitude)).height
            let height = min(parent.heights.upperBound, max(parent.heights.lowerBound, ceil(fitted)))
            view.isScrollEnabled = fitted > parent.heights.upperBound
            guard abs(parent.height - height) > 0.5 else { return }
            guard deferred else {
                parent.height = height
                return
            }
            DispatchQueue.main.async { self.parent.height = height }
        }
    }
}

final class ComposerUITextView: UITextView {
    var onSubmit: (() -> Void)?
    var sendKeys: (() -> [ShortcutRule])?
    var onSendKeys: ((String) -> Void)?
    var onFiles: (([URL]) -> Void)?
    var skills: SkillTyping?

    /// What is written, with each chip as it stands in the text.
    var written: String { attributedText.withSkillNames }
    var placeholder = "" {
        didSet { placeholderLabel.text = placeholder }
    }
    private let placeholderLabel = UILabel()
    private var laidOutWidth: CGFloat = 0

    override var font: UIFont? {
        didSet { placeholderLabel.font = font }
    }

    init() {
        super.init(frame: .zero, textContainer: nil)
        placeholderLabel.font = ComposerTextView.font
        placeholderLabel.textColor = Theme.mutedStrongerForeground
        placeholderLabel.numberOfLines = 1
        placeholderLabel.lineBreakMode = .byTruncatingTail
        addSubview(placeholderLabel)
        isScrollEnabled = false
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    func showPlaceholder() {
        placeholderLabel.isHidden = !text.isEmpty
    }

    /// Keeps the last line in sight as dictation writes.
    func scrollToEnd() {
        scrollRangeToVisible(NSRange(location: textStorage.length, length: 0))
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        let inset = textContainerInset
        let padding = textContainer.lineFragmentPadding
        placeholderLabel.frame = CGRect(x: padding, y: inset.top, width: max(0, bounds.width - 2 * padding), height: ceil((font ?? ComposerTextView.font).lineHeight))
        showPlaceholder()
        guard bounds.width != laidOutWidth else { return }
        laidOutWidth = bounds.width
        (delegate as? ComposerTextView.Coordinator)?.measure()
    }

    // Return sends from a keyboard with keys; with Shift or Option it is a line break. While the
    // skills' menu is open or on its way, its keys are the menu's.
    override var keyCommands: [UIKeyCommand]? {
        guard onSubmit != nil else { return nil }
        let send = UIKeyCommand(input: "\r", modifierFlags: [], action: #selector(submit))
        let menu = [
            UIKeyCommand(input: UIKeyCommand.inputUpArrow, modifierFlags: [], action: #selector(skillUp)),
            UIKeyCommand(input: UIKeyCommand.inputDownArrow, modifierFlags: [], action: #selector(skillDown)),
            UIKeyCommand(input: "\t", modifierFlags: [], action: #selector(skillPick)),
            UIKeyCommand(input: UIKeyCommand.inputEscape, modifierFlags: [], action: #selector(skillDismiss)),
        ]
        let commands = [send] + (sendKeys?() ?? []).compactMap(keyCommand) + (skills?.takesKeys() == true ? menu : [])
        for command in commands { command.wantsPriorityOverSystemBehavior = true }
        return commands
    }

    private func keyCommand(_ rule: ShortcutRule) -> UIKeyCommand? {
        guard let input = rule.keys.keyboardShortcut?.key.character else { return nil }
        var flags: UIKeyModifierFlags = []
        if rule.keys.command { flags.insert(.command) }
        if rule.keys.control { flags.insert(.control) }
        if rule.keys.option { flags.insert(.alternate) }
        if rule.keys.shift { flags.insert(.shift) }
        return UIKeyCommand(title: "", action: #selector(sendWithKeys), input: String(input), modifierFlags: flags, propertyList: rule.command)
    }

    @objc private func sendWithKeys(_ sender: UIKeyCommand) {
        guard markedTextRange == nil, let command = sender.propertyList as? String else { return }
        onSendKeys?(command)
    }

    @objc private func submit() {
        guard markedTextRange == nil else { return }
        guard let skills, skills.takesKeys() else { return onSubmit?() ?? () }
        skills.key(.pick(orElse: onSubmit))
    }

    @objc private func skillPick() { skills?.key(.pick()) }
    @objc private func skillUp() { skills?.key(.up) }
    @objc private func skillDown() { skills?.key(.down) }
    @objc private func skillDismiss() { skills?.key(.dismiss) }

    /// A skill's chip is copied as its `$name`.
    override func copy(_ sender: Any?) {
        UIPasteboard.general.string = attributedText.attributedSubstring(from: selectedRange).withSkillNames
    }

    override func cut(_ sender: Any?) {
        guard let range = selectedTextRange else { return }
        copy(sender)
        replace(range, withText: "")
    }

    override func canPerformAction(_ action: Selector, withSender sender: Any?) -> Bool {
        if action == #selector(paste(_:)), UIPasteboard.general.hasImages || UIPasteboard.general.hasURLs { return true }
        return super.canPerformAction(action, withSender: sender)
    }

    /// A copied image is attached; anything else is pasted as plain text.
    override func paste(_ sender: Any?) {
        let pasteboard = UIPasteboard.general
        guard !pasteboard.hasStrings, pasteboard.hasImages, let image = pasteboard.image else {
            guard let text = pasteboard.string else { return }
            insertText(text)
            (delegate as? ComposerTextView.Coordinator)?.chipify(atEnd: true)
            return
        }
        let onFiles = onFiles
        DispatchQueue.global(qos: .userInitiated).async {
            guard let png = image.pngData(), let file = ImageFiles.saveForAttaching(png, type: .png) else { return }
            DispatchQueue.main.async { onFiles?([file]) }
        }
    }
}
#endif
