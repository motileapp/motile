#if os(iOS)
import MotileShared
import QuartzCore
import QuickLook
import UIKit
import UniformTypeIdentifiers

/// An entry of the menu a view opens when it is held.
struct MenuAction {
    let title: String
    let symbol: Symbol
    let run: () -> Void
}

extension UIView {
    var opacity: CGFloat {
        get { alpha }
        set { alpha = newValue }
    }

    func redraw() { setNeedsDisplay() }

    /// Has every view inside that follows the pointer say again where it is, after what it shows
    /// changed under a pointer that didn't move.
    func hoverAgainInside() {
        (self as? FlippedView)?.hoverAgain()
        for view in subviews { view.hoverAgainInside() }
    }

    static func hoverAgainInside(_ views: [UIView]) {
        for view in views { view.hoverAgainInside() }
    }

    /// What the Mac says about a view under the pointer. Nothing is said here.
    var tip: String? {
        get { nil }
        set {}
    }

    func describe(_ label: String, button: Bool = false) {
        isAccessibilityElement = true
        accessibilityLabel = label
        if button { accessibilityTraits = .button }
    }

    func describe(_ label: String, role: AccessRole, value: String? = nil, checked: Bool? = nil) {
        isAccessibilityElement = true
        accessibilityLabel = label
        accessibilityValue = value
        var traits: UIAccessibilityTraits = role == .slider ? .adjustable : .button
        if role == .checkbox { traits.insert(.toggleButton) }
        if checked == true { traits.insert(.selected) }
        accessibilityTraits = traits
    }

    func fade(to opacity: CGFloat, duration: TimeInterval) {
        UIView.animate(withDuration: duration, delay: 0, options: [.allowUserInteraction, .curveEaseOut]) { self.alpha = opacity }
    }

    /// A shadow of the size, in the colour shadow at one of its opacities, as the appearance
    /// has it now. A view applies it again when its appearance changes.
    func applyShadow(_ size: ShadowSize, _ strength: Opacity) {
        let dark = traitCollection.userInterfaceStyle == .dark
        layer.shadowColor = Theme.resolved(Theme.shadow, dark: dark).cgColor
        layer.shadowOpacity = Float(dark ? strength.dark : strength.light)
        layer.shadowRadius = size.radius
        layer.shadowOffset = CGSize(width: 0, height: size.down)
    }

    func ticker(target: Any, selector: Selector) -> CADisplayLink {
        CADisplayLink(target: target, selector: selector)
    }

    /// The view controller the view is shown by.
    var presenter: UIViewController? {
        var responder: UIResponder? = self
        while let current = responder {
            if let controller = current as? UIViewController { return controller }
            responder = current.next
        }
        return window?.rootViewController
    }
}

/// A view that can take taps, say where a finger or the pointer is on it and open a menu. The
/// Mac's twin has its origin at the top left as every view has here, which is what it is named for.
class FlippedView: UIView, UIContextMenuInteractionDelegate, UIGestureRecognizerDelegate, UIPointerInteractionDelegate {
    enum Pointer {
        case arrow, hand
    }

    /// Called with where the view was tapped. A view with one takes the taps on what is inside it.
    var onPress: ((CGPoint) -> Void)? {
        didSet {
            guard onPress != nil, !hasPointer else { return }
            hasPointer = true
            addInteraction(UIPointerInteraction(delegate: self))
        }
    }
    /// Called with where a finger or the pointer is on the view, and with nothing when it leaves.
    var onHover: ((CGPoint?) -> Void)? {
        didSet {
            guard onHover != nil, hover == nil else { return }
            let recognizer = UIHoverGestureRecognizer(target: self, action: #selector(hovered(_:)))
            addGestureRecognizer(recognizer)
            hover = recognizer
        }
    }
    /// Only the Mac's windows wait to be brought forward before they take a click.
    var takesFirstClick = false
    var menuActions: (() -> [MenuAction])? {
        didSet {
            guard menuActions != nil, !hasMenu else { return }
            hasMenu = true
            addInteraction(UIContextMenuInteraction(delegate: self))
        }
    }
    var pointer = Pointer.arrow
    /// Takes the focus of a keyboard, with the system's ring around `focusShape`. Space and Return
    /// press it unless `onKey` takes them.
    var focusable = false
    /// Called with a key it has while focused; says whether it took it.
    var onKey: ((ControlKey) -> Bool)?
    /// Called as a sideways drag that starts on the view goes. Up and down stay the scroll's.
    var onDrag: ((DragPhase, CGPoint) -> Void)? {
        didSet {
            drag?.isEnabled = onDrag != nil
            guard onDrag != nil, drag == nil else { return }
            let recognizer = UIPanGestureRecognizer(target: self, action: #selector(dragged(_:)))
            recognizer.delegate = self
            addGestureRecognizer(recognizer)
            drag = recognizer
        }
    }
    /// Called with 1 or -1 when an assistive technology steps its value.
    var onAdjust: ((Int) -> Void)?
    /// The view inside that takes its taps and passes them on to it, such as glass that answers a finger.
    weak var tapSurface: UIView?
    private var hover: UIHoverGestureRecognizer?
    private var drag: UIPanGestureRecognizer?
    private var hasMenu = false
    private var hasPointer = false
    private var pressing = false

    /// Where the focus ring goes, and its corners.
    var focusShape: (rect: CGRect, radius: CGFloat) { (bounds, 0) }

    override var canBecomeFocused: Bool { focusable }

    override func pressesBegan(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        guard focusable, isFocused, let key = presses.first?.key.flatMap(ControlKey.init) else { return super.pressesBegan(presses, with: event) }
        if onKey?(key) == true { return }
        guard key == .press, let onPress else { return super.pressesBegan(presses, with: event) }
        onPress(CGPoint(x: bounds.midX, y: bounds.midY))
    }

    override func accessibilityIncrement() {
        onAdjust?(1)
    }

    override func accessibilityDecrement() {
        onAdjust?(-1)
    }

    @objc private func dragged(_ recognizer: UIPanGestureRecognizer) {
        let point = recognizer.location(in: self)
        switch recognizer.state {
        case .began: onDrag?(.began, point)
        case .changed: onDrag?(.moved, point)
        default: onDrag?(.ended, point)
        }
    }

    override func gestureRecognizerShouldBegin(_ recognizer: UIGestureRecognizer) -> Bool {
        guard recognizer === drag, let drag else { return super.gestureRecognizerShouldBegin(recognizer) }
        let speed = drag.velocity(in: self)
        return abs(speed.x) > abs(speed.y)
    }

    /// The scroll views wait to hear that a drag isn't sideways.
    func gestureRecognizer(_ recognizer: UIGestureRecognizer, shouldBeRequiredToFailBy other: UIGestureRecognizer) -> Bool {
        recognizer === drag && other is UIPanGestureRecognizer && other.view is UIScrollView
    }

    override init(frame: CGRect) {
        super.init(frame: frame)
        isOpaque = false
        contentMode = .redraw
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    /// Places what is inside the view.
    func layoutNow() {}

    /// Has what is inside placed again before the next frame.
    func relayout() {
        setNeedsLayout()
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        layoutNow()
        guard focusable else { return }
        let shape = focusShape
        focusEffect = UIFocusHaloEffect(roundedRect: shape.rect, cornerRadius: shape.radius, curve: .continuous)
    }

    /// Whether a tap at the point is the view's.
    func takesPress(at point: CGPoint) -> Bool {
        bounds.contains(point)
    }

    /// Also true on a subview's touch area that reaches past the view, such as a small button's.
    override func point(inside point: CGPoint, with event: UIEvent?) -> Bool {
        guard !super.point(inside: point, with: event) else { return true }
        guard !clipsToBounds else { return false }
        return subviews.contains { view in
            !view.isHidden && view.alpha > 0.01 && view.isUserInteractionEnabled && view.point(inside: convert(point, to: view), with: event)
        }
    }

    override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? {
        guard onPress != nil, !isHidden, alpha > 0.01, isUserInteractionEnabled, takesPress(at: point) else {
            return super.hitTest(point, with: event)
        }
        return tapSurface ?? self
    }

    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) {
        guard onPress != nil, let point = touches.first?.location(in: self), takesPress(at: point) else {
            return super.touchesBegan(touches, with: event)
        }
        pressing = true
        onHover?(point)
    }

    override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent?) {
        guard pressing, let point = touches.first?.location(in: self) else { return super.touchesMoved(touches, with: event) }
        onHover?(takesPress(at: point) ? point : nil)
    }

    override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) {
        guard pressing, let point = touches.first?.location(in: self) else { return super.touchesEnded(touches, with: event) }
        pressing = false
        onHover?(nil)
        guard takesPress(at: point) else { return }
        onPress?(point)
    }

    override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent?) {
        guard pressing else { return super.touchesCancelled(touches, with: event) }
        pressing = false
        onHover?(nil)
    }

    fileprivate func hoverAgain() {
        guard let onHover, let hover, [.began, .changed].contains(hover.state) else { return }
        onHover(hover.location(in: self))
    }

    @objc private func hovered(_ recognizer: UIHoverGestureRecognizer) {
        switch recognizer.state {
        case .began, .changed: onHover?(recognizer.location(in: self))
        default: onHover?(nil)
        }
    }

    /// A view that takes taps keeps the system's pointer, also when it lies in text.
    func pointerInteraction(_ interaction: UIPointerInteraction, regionFor request: UIPointerRegionRequest, defaultRegion: UIPointerRegion) -> UIPointerRegion? {
        guard onPress != nil, takesPress(at: request.location) else { return nil }
        return defaultRegion
    }

    func pointerInteraction(_ interaction: UIPointerInteraction, styleFor region: UIPointerRegion) -> UIPointerStyle? {
        .system()
    }

    func contextMenuInteraction(_ interaction: UIContextMenuInteraction, configurationForMenuAtLocation location: CGPoint) -> UIContextMenuConfiguration? {
        guard takesPress(at: location), let actions = menuActions?(), !actions.isEmpty else { return nil }
        return UIContextMenuConfiguration(actionProvider: { _ in
            UIMenu(children: actions.map { action in
                UIAction(title: action.title, image: .symbol(action.symbol, size: .lg)) { _ in action.run() }
            })
        })
    }
}

extension ControlKey {
    init?(_ key: UIKey) {
        switch key.keyCode {
        case .keyboardLeftArrow: self = .left
        case .keyboardRightArrow: self = .right
        case .keyboardUpArrow: self = .up
        case .keyboardDownArrow: self = .down
        case .keyboardHome: self = .home
        case .keyboardEnd: self = .end
        case .keyboardSpacebar, .keyboardReturnOrEnter, .keypadEnter: self = .press
        default: return nil
        }
    }
}

/// A view that shows its layer, which `paint` sets up in the colours of the appearance.
class LayerView: FlippedView {
    override init(frame: CGRect) {
        super.init(frame: frame)
        registerForTraitChanges([UITraitUserInterfaceStyle.self]) { (view: Self, _: UITraitCollection) in view.repaint() }
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override func didMoveToWindow() {
        super.didMoveToWindow()
        guard window != nil else { return }
        repaint()
    }

    /// UIKit redisplays the layer when the view is resized: painting it keeps what `paint` set,
    /// where a backing store of UIKit's own would cover a picture with nothing.
    override func display(_ layer: CALayer) { paint(layer) }

    func paint(_ layer: CALayer) {}

    func repaint() { paint(layer) }

    func resolved(_ color: UIColor) -> CGColor { color.resolvedColor(with: traitCollection).cgColor }
}

/// One line of text, or more where it `wraps`.
class TextLabel: UILabel {
    convenience init(font: UIFont, color: UIColor) {
        self.init(frame: .zero)
        self.font = font
        textColor = color
        lineBreakMode = .byTruncatingTail
        numberOfLines = 1
    }

    var string: String {
        get { text ?? "" }
        set { text = newValue }
    }

    var attributed: NSAttributedString {
        get { attributedText ?? NSAttributedString() }
        set { attributedText = newValue }
    }

    var color: UIColor? {
        get { textColor }
        set { textColor = newValue }
    }

    var breaks: NSLineBreakMode {
        get { lineBreakMode }
        set { lineBreakMode = newValue }
    }

    var wraps: Bool {
        get { numberOfLines == 0 }
        set {
            numberOfLines = newValue ? 0 : 1
        }
    }

    var lineHeight: CGFloat { ceil(font.lineHeight) }

    /// The size its words take on the lines they need in `width`, each about as long as the others.
    func wrapped(within width: CGFloat) -> CGSize {
        let words = NSAttributedString(string: string, attributes: [.font: font as Any])
        let balanced = ceil(words.balancedWidth(within: width))
        let height = sizeThatFits(CGSize(width: balanced, height: .greatestFiniteMagnitude)).height
        return CGSize(width: balanced, height: ceil(height))
    }

    var centered: Bool {
        get { textAlignment == .center }
        set { textAlignment = newValue ? .center : .natural }
    }

    var naturalWidth: CGFloat { intrinsicContentSize.width }

    /// Where its words' baseline is drawn, from its top: a line shorter than the label is centred in it.
    var baselineFromTop: CGFloat { (bounds.height - font.lineHeight) / 2 + font.ascender }

    /// The size the words take, whatever width it was last given.
    var natural: CGSize {
        let size = intrinsicContentSize
        return CGSize(width: ceil(size.width), height: size.height)
    }
}

/// A bright copy of a label, laid over it and seen only through a soft band that sweeps across.
final class ShimmerLabel: TextLabel {
    static let bandWidth: CGFloat = 72
    static let period: CFTimeInterval = 2.2

    private let band = CAGradientLayer()

    var sweeps = false {
        didSet { restart() }
    }

    override var frame: CGRect {
        didSet {
            guard frame.size != oldValue.size else { return }
            restart()
        }
    }

    override var text: String? {
        didSet {
            guard text != oldValue else { return }
            restart()
        }
    }

    override var attributedText: NSAttributedString? {
        didSet { restart() }
    }

    override var isHidden: Bool {
        didSet { restart() }
    }

    static func make(_ font: UIFont) -> ShimmerLabel {
        let label = ShimmerLabel(font: font, color: Theme.emphasizedForeground)
        label.isAccessibilityElement = false
        let (edge, middle) = (Opacity.shimmerBandEdge.fixed, Opacity.shimmerBandMiddle.fixed)
        let alphas: [CGFloat] = [0, edge, middle, 1, middle, edge, 0]
        label.band.colors = alphas.map { UIColor.black.withAlphaComponent($0).cgColor }
        label.band.locations = [0, 0.15, 0.35, 0.5, 0.65, 0.85, 1]
        label.band.startPoint = CGPoint(x: 0, y: 0.5)
        label.band.endPoint = CGPoint(x: 1, y: 0.5)
        label.layer.mask = label.band
        return label
    }

    override func didMoveToWindow() {
        super.didMoveToWindow()
        restart()
    }

    private func restart() {
        band.removeAllAnimations()
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        band.frame = CGRect(x: -Self.bandWidth, y: 0, width: Self.bandWidth, height: bounds.height)
        CATransaction.commit()
        guard sweeps, window != nil, !isHidden, !Platform.reducesMotion else { return }

        let sweep = CABasicAnimation(keyPath: "position.x")
        sweep.fromValue = -Self.bandWidth / 2
        // Across the words, however much room the label has.
        sweep.toValue = min(bounds.width, intrinsicContentSize.width) + Self.bandWidth / 2
        sweep.duration = Self.period
        sweep.repeatCount = .infinity
        sweep.isRemovedOnCompletion = false
        // Every sweep starts on the same beat, so labels move together and a restart doesn't show.
        let now = band.convertTime(CACurrentMediaTime(), from: nil)
        sweep.beginTime = now - now.truncatingRemainder(dividingBy: Self.period)
        band.add(sweep, forKey: "sweep")
    }
}

/// A symbol in one colour, in the middle of its frame.
final class SymbolView: UIImageView {
    override init(frame: CGRect) {
        super.init(frame: frame)
        contentMode = .center
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    convenience init(_ symbol: Symbol? = nil, size: IconSize = .sm, tint: UIColor = Theme.mutedForeground) {
        self.init(frame: .zero)
        tintColor = tint
        if let symbol { show(symbol, size: size) }
    }

    func show(_ symbol: Symbol, size: IconSize = .sm) {
        image = .symbol(symbol, size: size)
    }

    var tint: UIColor? {
        get { tintColor }
        set { tintColor = newValue }
    }

    private var shadowSpec: (size: ShadowSize, strength: Opacity)?

    /// A shadow of the size, which follows the appearance.
    func dropShadow(_ size: ShadowSize, _ strength: Opacity) {
        if shadowSpec == nil {
            registerForTraitChanges([UITraitUserInterfaceStyle.self]) { (view: Self, _: UITraitCollection) in
                guard let spec = view.shadowSpec else { return }
                view.applyShadow(spec.size, spec.strength)
            }
        }
        shadowSpec = (size, strength)
        applyShadow(size, strength)
    }
}

/// The transcript's button: a symbol and, optionally, a title, sized and lit as `ActionButton`
/// is. Under a finger it has a background and its symbol is in the colour of text.
final class IconButton: UIButton {
    static let metrics = MotileKit.ControlSize.regular
    static let side = metrics.height
    private static let touchSide = Platform.minimumPress

    /// The layer it lies on.
    var surface = Surface.background
    /// Until it is pressed, as muted as the time beside it.
    var quiet = false { didSet { light() } }
    private var symbolSize = IconButton.metrics.symbol

    convenience init(symbol: Symbol, title: String = "", symbolSize: IconSize? = nil, tooltip: String, action: @escaping () -> Void) {
        self.init(type: .custom)
        self.symbolSize = symbolSize ?? (title.isEmpty ? Self.metrics.wordlessSymbol : Self.metrics.symbol)
        layer.cornerRadius = Self.metrics.radius
        layer.cornerCurve = .continuous
        tintColor = Theme.mutedForeground
        setTitleColor(Theme.mutedForeground, for: .normal)
        titleLabel?.font = Theme.smallFont
        accessibilityLabel = tooltip
        set(symbol: symbol, title: title)
        addAction(UIAction { _ in action() }, for: .touchUpInside)
        // The system's pointer, also over text, whose I-beam would show through it.
        isPointerInteractionEnabled = true
        pointerStyleProvider = { _, _, _ in .system() }
    }

    func set(symbol: Symbol, title: String = "") {
        let image = PlatformImage.symbol(symbol, size: symbolSize)
        setImage(image, for: .normal)
        // Without one of its own, UIKit would dim the symbol while it is pressed.
        setImage(image, for: .highlighted)
        setTitle(title.isEmpty ? nil : title, for: .normal)
    }

    override var isHighlighted: Bool {
        didSet { light() }
    }

    private func light() {
        backgroundColor = isHighlighted ? surface.platform(.control) : .clear
        tintColor = isHighlighted ? Theme.foreground : quiet ? Theme.mutedStrongerForeground : Theme.mutedForeground
    }

    override func point(inside point: CGPoint, with event: UIEvent?) -> Bool {
        let dx = min(0, (bounds.width - Self.touchSide) / 2)
        let dy = min(0, (bounds.height - Self.touchSide) / 2)
        return bounds.insetBy(dx: dx, dy: dy).contains(point)
    }
}

/// A read-only text view that the transcript sizes itself. It never scrolls.
final class RowTextView: UITextView, UITextViewDelegate {
    /// Called when the user starts selecting here, so other rows can let go of their selection.
    var onSelect: (() -> Void)?
    /// Opens the thread a chip links to.
    var onThreadLink: ((ThreadLink) -> Void)?
    /// Brings the reply a quote's or an answer's chip points at into sight.
    var onQuoteLink: ((QuoteLink) -> Void)?
    var onAttachmentLink: ((AttachmentLink) -> Void)?
    /// Opens the file a chip points at.
    var onFileLink: ((FileLink) -> Void)?
    /// Opens a link before anything else does, saying whether it did.
    var onLink: ((URL) -> Bool)?
    /// Opens the sheet of the model, the server or the member a chip names, given the chip's place in the view, and says when it closes.
    var onMentionLink: ((ChipMention, CGRect, _ closed: @escaping () -> Void) -> Void)?
    /// Quotes the words selected, or starts a side chat that quotes them, which the menu of a selection offers.
    var onQuote: ((String) -> Void)?
    var onSideChat: ((String) -> Void)?
    var onHighlight: ((HighlightChange) -> Void)?
    /// In a program, a selection started here makes the program's other texts let go of theirs.
    var inProgram = false {
        didSet {
            onSelect = inProgram ? { [weak self] in self.map { $0.programRow?.textWillSelect($0) } } : nil
        }
    }
    private var system: TextSystem!
    private var tables: [TableView] = []
    private let press = UILongPressGestureRecognizer()
    private let pressAlongside = Alongside()
    private let highlightMenu = HighlightMenuPresenter()
    /// Where the finger came down, in the window, when, and what was selected then; nil once it
    /// moved away or lifted.
    private var touchedAt: (point: CGPoint, time: TimeInterval, selection: NSRange)?
    /// When a link last opened as the finger lifted, which UIKit's own action for the tap leaves be.
    private var linkOpenedAt: TimeInterval = 0
    /// A press held this long selects, or brings up a web link's menu: it isn't a tap.
    private static let longestTap: TimeInterval = 0.5

    static func make(wraps: Bool = true, trimsLineRoom: Bool = true, lines: Int = 0) -> RowTextView {
        let system = TextSystem(trimsLineRoom: trimsLineRoom)
        system.cut(to: lines)
        let view = RowTextView(frame: .zero, textContainer: system.container)
        view.underlinesLinks()
        view.system = system
        view.isEditable = false
        view.isSelectable = true
        view.isScrollEnabled = false
        view.backgroundColor = .clear
        view.textContainerInset = .zero
        view.contentInsetAdjustmentBehavior = .never
        view.dataDetectorTypes = []
        view.linkTextAttributes = [:]
        view.textDragInteraction?.isEnabled = false
        view.delegate = view
        if !wraps { system.unwrap() }
        return view
    }

    var content: NSAttributedString {
        get { system.storage }
        set {
            system.update(to: newValue)
            chipElements = nil
            setNeedsLayout()
        }
    }

    /// The room beside the text, inside the view.
    var sideInset: CGFloat {
        get { textContainerInset.left }
        set { textContainerInset = UIEdgeInsets(top: 0, left: newValue, bottom: 0, right: newValue) }
    }

    func height(forWidth width: CGFloat) -> CGFloat {
        system.height(forWidth: width)
    }

    /// Where that part of the text is, in the view.
    func rect(of range: NSRange) -> CGRect? {
        system.rect(of: range)?.offsetBy(dx: textContainerInset.left, dy: textContainerInset.top)
    }

    /// Where the chip's box is drawn, in the view, on the line of the character at `index`.
    func chipBox(of range: NSRange, at index: Int) -> CGRect? {
        system.chipBox(of: range, at: index)?.offsetBy(dx: textContainerInset.left, dy: textContainerInset.top)
    }

    /// The first character of the first line that starts at or below `y` in the view.
    func firstCharacter(below y: CGFloat) -> Int {
        system.firstCharacter(below: y - textContainerInset.top)
    }

    /// Fades in the text under `oldHeight`, which was just added, and leaves the rest as it is.
    func fadeIn(below oldHeight: CGFloat) {
        GrowthFade.run(on: layer, size: bounds.size, below: oldHeight)
    }

    func codeBoxes() -> [(frame: CGRect, language: String, code: String)] {
        system.codeBoxes(origin: CGPoint(x: textContainerInset.left, y: textContainerInset.top))
    }

    /// Where each table goes, over the line that keeps its place.
    func tableBoxes() -> [(frame: CGRect, table: TableContent)] {
        system.tableBoxes(origin: CGPoint(x: textContainerInset.left, y: textContainerInset.top))
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        let boxes = tableBoxes()
        guard !(tables.isEmpty && boxes.isEmpty) else { return }
        tables = TableView.place(boxes, in: self, reusing: tables)
    }

    func clearSelection() {
        guard selectedRange.length > 0 else { return }
        selectedTextRange = nil
    }

    /// A selection's menu starts with Copy, then Quote where the message can be quoted, Side Chat
    /// where a side chat can start and Highlight, then the rest of the system's. Highlighted words'
    /// starts with Remove Highlight.
    func textView(_ textView: UITextView, editMenuForTextIn range: NSRange, suggestedActions: [UIMenuElement]) -> UIMenu? {
        guard let actions = actions(on: range) else { return nil }
        return UIMenu(children: actions + Self.withoutCopy(suggestedActions))
    }

    private func actions(on range: NSRange) -> [UIMenuElement]? {
        guard let onQuote, range.length > 0, NSMaxRange(range) <= system.storage.length else { return nil }
        let words = words(in: range)
        var actions = [
            UIAction(title: "Copy", image: .symbol(.copy, size: .lg)) { _ in Platform.copy(words) },
            quoteAction("Quote", symbol: .quote) { onQuote(words) },
        ]
        if let onSideChat { actions.append(quoteAction("Side Chat", symbol: .messagesSquare) { onSideChat(words) }) }
        if let onHighlight, let change = system.storage.highlightChange(of: range) {
            let action = quoteAction(change.title, symbol: change.symbol) { onHighlight(change) }
            if case .remove = change { actions.insert(action, at: 0) } else { actions.append(action) }
        }
        return actions
    }

    private func words(in range: NSRange) -> String {
        TextSystem.withLineBreaks(Typesetter.words(of: system.storage.attributedSubstring(from: range).skillsWritten))
    }

    /// The highlight drawn under the point, if any, whose menu a tap brings up.
    private func highlight(at point: CGPoint) -> NSRange? {
        guard onHighlight != nil else { return nil }
        return character(at: point).flatMap(system.storage.highlightRange(at:))
    }

    private static func withoutCopy(_ elements: [UIMenuElement]) -> [UIMenuElement] {
        elements.compactMap { element in
            if let command = element as? UICommand, command.action == #selector(UIResponderStandardEditActions.copy(_:)) { return nil }
            guard let menu = element as? UIMenu else { return element }
            return menu.replacingChildren(withoutCopy(menu.children))
        }
    }

    private func quoteAction(_ title: String, symbol: Symbol, action: @escaping () -> Void) -> UIAction {
        UIAction(title: title, image: .symbol(symbol, size: .lg)) { [weak self] _ in
            action()
            self?.clearSelection()
        }
    }

    /// A tap has opened the web link already; this one still opens it from the keyboard or VoiceOver.
    func textView(_ textView: UITextView, primaryActionFor textItem: UITextItem, defaultAction: UIAction) -> UIAction? {
        guard case .link(let url) = textItem.content else { return defaultAction }
        return UIAction { [weak self] _ in
            guard let self, CACurrentMediaTime() - self.linkOpenedAt > 1 else { return }
            self.open(url)
        }
    }

    /// The menu leaves its link selected out of sight, which the drawer would take for a selection
    /// being dragged and keep its swipes from.
    func textView(_ textView: UITextView, textItemMenuWillEndFor textItem: UITextItem, animator: any UIContextMenuInteractionAnimating) {
        animator.addCompletion { [weak self] in self?.clearSelection() }
    }

    /// Opens the link or the chip under the lifted finger at once. UIKit holds a tap on a link in
    /// selectable text until no double tap can follow, a third of a second.
    private func openLink(at point: CGPoint) {
        guard let index = character(at: point) else { return }
        if chip(at: point) != nil { return openChip(at: index) }
        guard link(at: point) != nil, let url = system.storage.attribute(.link, at: index, effectiveRange: nil) as? URL else { return }
        linkOpenedAt = CACurrentMediaTime()
        open(url)
    }

    fileprivate func openChip(at index: Int) {
        let storage = system.storage
        if let mention = storage.chipMention(at: index), let range = storage.chipRange(at: index), let place = chipBox(of: range, at: index) {
            return openCard(of: mention, at: range, place: place)
        }
        guard let url = storage.attribute(.motileChipLink, at: index, effectiveRange: nil) as? URL else { return }
        open(url)
    }

    /// VoiceOver finds each chip after the text's own links, and opens it as a tap does: UIKit
    /// doesn't take chips for links.
    override var accessibilityElements: [Any]? {
        get { chips + (super.accessibilityElements ?? []) }
        set { super.accessibilityElements = newValue }
    }

    private var chipElements: [ChipElement]?

    private var chips: [ChipElement] {
        if let chipElements { return chipElements }
        let storage = system.storage
        var chips: [ChipElement] = []
        storage.enumerateAttribute(.motileChipLink, in: NSRange(location: 0, length: storage.length)) { value, range, _ in
            guard value != nil else { return }
            let name = (storage.string as NSString).substring(with: range).trimmingCharacters(in: .whitespaces)
            chips.append(ChipElement(in: self, range: range, name: name))
        }
        chipElements = chips
        return chips
    }

    /// Opens the sheet of the model's or the server's chip whose label holds `label`. Returns whether one did.
    func openCard(labelled label: String) -> Bool {
        let storage = system.storage
        var found: (ChipMention, NSRange)?
        storage.enumerateAttribute(.motileMention, in: NSRange(location: 0, length: storage.length)) { value, range, stop in
            guard value != nil, (storage.string as NSString).substring(with: range).contains(label),
                let mention = storage.chipMention(at: range.location) else { return }
            found = (mention, range)
            stop.pointee = true
        }
        guard let (mention, range) = found, let place = chipBox(of: range, at: range.location) else { return false }
        openCard(of: mention, at: range, place: place)
        return true
    }

    /// Opens a model's, a server's or a member's chip's sheet.
    private func openCard(of mention: ChipMention, at range: NSRange, place: CGRect) {
        guard let manager = system.layout as? DecoratingLayoutManager, let onMentionLink else { return }
        manager.heldChip = range
        onMentionLink(mention, place) { [weak manager] in
            guard let manager, manager.heldChip == range else { return }
            manager.heldChip = nil
        }
    }

    func open(_ url: URL) {
        if onLink?(url) == true { return }
        if let file = FileLink(url: url) {
            onFileLink?(file)
        } else if let quote = QuoteLink(url: url) {
            onQuoteLink?(quote)
        } else if let attachment = AttachmentLink(url: url) {
            onAttachmentLink?(attachment)
        } else if let link = ThreadLink(url: url), let onThreadLink {
            onThreadLink(link)
        } else {
            Platform.open(url)
        }
    }

    /// Opens a link as the finger lifts, and underlines one the pointer rests on.
    private func underlinesLinks() {
        press.addTarget(self, action: #selector(pressed(_:)))
        press.minimumPressDuration = 0
        press.cancelsTouchesInView = false
        press.delegate = pressAlongside
        addGestureRecognizer(press)
        addGestureRecognizer(UIHoverGestureRecognizer(target: self, action: #selector(hovered(_:))))
    }

    override func gestureRecognizerShouldBegin(_ recognizer: UIGestureRecognizer) -> Bool {
        guard recognizer === press else { return super.gestureRecognizerShouldBegin(recognizer) }
        let point = recognizer.location(in: self)
        return link(at: point) != nil || chip(at: point) != nil || highlight(at: point) != nil
    }

    /// Opens the link under the finger as it lifts, or the highlight's menu. The press only begins once the text view's own
    /// gestures let go of the touch, so it isn't what lights the link.
    @objc private func pressed(_ press: UILongPressGestureRecognizer) {
        guard press.state == .ended else { return }
        defer { letGo() }
        guard let touchedAt, CACurrentMediaTime() - touchedAt.time < Self.longestTap else { return }
        // A hold that selected the words under it isn't a tap.
        guard selectedRange.length == 0 || selectedRange == touchedAt.selection else { return }
        let point = press.location(in: self)
        guard link(at: point) == nil, chip(at: point) == nil else { return openLink(at: point) }
        guard let range = highlight(at: point), let actions = actions(on: range) else { return }
        let glyphs = system.layout.glyphRange(forCharacterRange: range, actualCharacterRange: nil)
        let words = system.layout.boundingRect(forGlyphRange: glyphs, in: system.container)
        let around = words.offsetBy(dx: textContainerInset.left, dy: textContainerInset.top)
        highlightMenu.present(UIMenu(children: actions), at: point, around: around, in: self)
    }

    /// A finger lights the link or the chip it lands on at once, as the pointer does.
    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) {
        super.touchesBegan(touches, with: event)
        guard let touch = touches.first else { return }
        touchedAt = (touch.location(in: nil), CACurrentMediaTime(), selectedRange)
        light(at: touch.location(in: self))
    }

    /// A finger that moves, as one that scrolls does, lets go of the link.
    override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent?) {
        super.touchesMoved(touches, with: event)
        guard let point = touches.first?.location(in: nil), let start = touchedAt?.point,
            hypot(point.x - start.x, point.y - start.y) > 10
        else { return }
        letGo()
    }

    /// UIKit holds back the lift while a double tap may follow; the press lets go as it lifts.
    override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) {
        super.touchesEnded(touches, with: event)
        letGo()
    }

    override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent?) {
        super.touchesCancelled(touches, with: event)
        letGo()
    }

    private func letGo() {
        guard touchedAt != nil else { return }
        touchedAt = nil
        light(at: nil)
    }

    @objc private func hovered(_ hover: UIHoverGestureRecognizer) {
        let over = hover.state == .began || hover.state == .changed
        light(at: over ? hover.location(in: self) : nil)
    }

    /// Lights the thread's or the file's chip under the point, or underlines the link there, and
    /// puts out the one lit before.
    private func light(at point: CGPoint?) {
        guard let manager = system.layout as? DecoratingLayoutManager else { return }
        manager.litLink = point.flatMap(link(at:))
        manager.litChip = point.flatMap(chip(at:))
    }

    /// The link drawn under the point, if any.
    private func link(at point: CGPoint) -> NSRange? {
        character(at: point).flatMap(system.storage.linkRange(at:))
    }

    /// The thread's or the file's chip drawn under the point, if any.
    private func chip(at point: CGPoint) -> NSRange? {
        character(at: point).flatMap(system.storage.chipRange(at:))
    }

    /// The character drawn under the point, if any.
    private func character(at point: CGPoint) -> Int? {
        let layout = system.layout
        let inContainer = CGPoint(x: point.x - textContainerInset.left, y: point.y - textContainerInset.top)
        let glyph = layout.glyphIndex(for: inContainer, in: system.container)
        guard glyph < layout.numberOfGlyphs,
            layout.boundingRect(forGlyphRange: NSRange(location: glyph, length: 1), in: system.container).contains(inContainer)
        else { return nil }
        return layout.characterIndexForGlyph(at: glyph)
    }

    /// A phone has no pointer to rest on a chip: a tap opens its thread.
    func describeThreads(_ summary: (ThreadLink) -> String?) {}

    func textViewDidChangeSelection(_ textView: UITextView) {
        guard selectedRange.length > 0 else { return }
        onSelect?()
    }

    override func copy(_ sender: Any?) {
        guard selectedRange.length > 0 else { return }
        let selected = system.storage.attributedSubstring(from: selectedRange)
        UIPasteboard.general.string = TextSystem.withLineBreaks(Typesetter.words(of: selected.skillsWritten))
    }
}

/// Shows a highlight's menu where it was tapped.
private final class HighlightMenuPresenter: NSObject, UIEditMenuInteractionDelegate {
    private lazy var interaction = UIEditMenuInteraction(delegate: self)
    private var menu: UIMenu?
    private var words = CGRect.zero

    func present(_ menu: UIMenu, at point: CGPoint, around words: CGRect, in view: UIView) {
        self.menu = menu
        self.words = words
        if interaction.view == nil { view.addInteraction(interaction) }
        interaction.presentEditMenu(with: UIEditMenuConfiguration(identifier: nil, sourcePoint: point))
    }

    func editMenuInteraction(
        _ interaction: UIEditMenuInteraction, menuFor configuration: UIEditMenuConfiguration, suggestedActions: [UIMenuElement]
    ) -> UIMenu? { menu }

    func editMenuInteraction(_ interaction: UIEditMenuInteraction, targetRectFor configuration: UIEditMenuConfiguration) -> CGRect { words }
}

extension RowTextView: ProgramSelectable {}

/// Shows code that is wider than the column and scrolls it sideways.
final class SidewaysScrollView: UIScrollView {
    /// Whether it fades out at a side with more past it, which shows there is more.
    var fadesSides = false { didSet { fadeSides() } }
    /// The content moved sideways.
    var onScroll: (() -> Void)?

    override var contentOffset: CGPoint {
        didSet { if contentOffset.x != oldValue.x { onScroll?() } }
    }

    override init(frame: CGRect) {
        super.init(frame: frame)
        showsVerticalScrollIndicator = false
        alwaysBounceVertical = false
        isDirectionalLockEnabled = true
        contentInsetAdjustmentBehavior = .never
        clipsToBounds = true
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    func setContent(_ view: UIView, size: CGSize) {
        if view.superview !== self { addSubview(view) }
        view.frame = CGRect(origin: .zero, size: size)
        // Only as tall as it is shown, so that it never scrolls up or down.
        contentSize = CGSize(width: size.width, height: 1)
        let x = min(contentOffset.x, max(0, size.width - bounds.width))
        if x != contentOffset.x { setContentOffset(CGPoint(x: x, y: 0), animated: false) }
        fadeSides()
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        fadeSides()
    }

    func rewind() {
        setContentOffset(.zero, animated: false)
    }

    func scrollToEnd() {
        setContentOffset(CGPoint(x: max(0, contentSize.width - bounds.width), y: 0), animated: false)
    }

    /// Scrolls as little as brings the span of the content into sight.
    func reveal(_ span: ClosedRange<CGFloat>) {
        let shown = bounds
        let x = span.upperBound > shown.maxX ? min(span.lowerBound, span.upperBound - shown.width) : min(shown.minX, span.lowerBound)
        let offset = max(0, min(x, contentSize.width - shown.width))
        guard offset != shown.minX else { return }
        setContentOffset(CGPoint(x: offset, y: 0), animated: false)
    }

    /// The mask lies in the bounds, which move as it scrolls, so it is put where they are.
    private func fadeSides() {
        guard fadesSides else {
            layer.mask = nil
            return
        }
        let overflow = contentSize.width - bounds.width
        layer.mask = SideFade.mask(layer.mask, origin: bounds.origin, size: bounds.size, offset: contentOffset.x, overflow: overflow)
    }
}

/// Shows what is wider or taller than its box and scrolls it both ways.
final class BoxScrollView: UIScrollView {
    override init(frame: CGRect) {
        super.init(frame: frame)
        bounces = false
        isDirectionalLockEnabled = true
        contentInsetAdjustmentBehavior = .never
        clipsToBounds = true
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    private var most: CGPoint {
        CGPoint(x: max(0, contentSize.width - bounds.width), y: max(0, contentSize.height - bounds.height))
    }

    var isAtEnd: Bool { contentOffset.y >= most.y - 2 }

    func setContent(_ view: UIView, size: CGSize) {
        if view.superview !== self { addSubview(view) }
        view.frame = CGRect(origin: .zero, size: size)
        contentSize = size
        scroll(to: CGPoint(x: min(contentOffset.x, most.x), y: min(contentOffset.y, most.y)))
    }

    func rewind() { scroll(to: .zero) }

    func scrollToEnd() { scroll(to: CGPoint(x: contentOffset.x, y: most.y)) }

    private func scroll(to point: CGPoint) {
        guard point != contentOffset else { return }
        setContentOffset(point, animated: false)
    }
}

/// Shows its scroll bar only while all of it is on the screen. A thread's rows come in while the
/// drawer's card slides back over the sidebar, and a scroll bar laid out then is put where the edge
/// of the screen cuts the card, so that it stays in the middle of the thread once the card is back.
final class OnScreenIndicatorScrollView: UIScrollView {
    override func layoutSubviews() {
        showIndicatorIfOnScreen()
        super.layoutSubviews()
    }

    /// Also when a finger sets out to scroll, which moves the scroll bar before it is laid out.
    func showIndicatorIfOnScreen() {
        let shows = wholeOnScreen
        if showsVerticalScrollIndicator != shows { showsVerticalScrollIndicator = shows }
    }

    private var wholeOnScreen: Bool {
        guard let window else { return false }
        let frame = convert(bounds, to: window)
        return frame.minX >= window.bounds.minX - 1 && frame.maxX <= window.bounds.maxX + 1
    }
}

/// The scroll view the transcript's rows are in, as the transcript drives it.
final class TranscriptScroller: UIView, UIScrollViewDelegate, UIGestureRecognizerDelegate {
    let document = FlippedView()
    /// The viewport moved, by the user's hand or not.
    var onScroll: (() -> Void)?
    /// The user's fingers, or the momentum they gave it, started or stopped moving the viewport.
    var onUserScroll: ((Bool) -> Void)?

    private let scrollView = OnScreenIndicatorScrollView()
    /// Where the bar covers the transcript's top, for the system to blur the rows under it.
    private let topBar = UIView()

    /// Whether the system blurs the rows under the top bar, instead of the transcript fading them.
    static var blursUnderTopBar: Bool {
        guard #available(iOS 26, *) else { return false }
        return true
    }

    override init(frame: CGRect) {
        super.init(frame: frame)
        scrollView.contentInsetAdjustmentBehavior = .never
        scrollView.alwaysBounceVertical = true
        scrollView.showsHorizontalScrollIndicator = false
        scrollView.keyboardDismissMode = .interactive
        // A tap on the top bar is for what is there; the way to the top is a button of its own.
        scrollView.scrollsToTop = false
        // A press lights what it lands on at once, so that a quick tap shows as the pointer does.
        scrollView.delaysContentTouches = false
        scrollView.delegate = self
        // Sized with the view at once, so the transcript knows how much of it shows when it is laid out.
        scrollView.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        addSubview(scrollView)
        scrollView.addSubview(document)
        // A tap on the transcript puts the keyboard away, whatever else the tap does.
        let tap = UITapGestureRecognizer(target: self, action: #selector(tapped(_:)))
        tap.cancelsTouchesInView = false
        tap.delegate = self
        scrollView.addGestureRecognizer(tap)
        addTopBarEdge()
    }

    private func addTopBarEdge() {
        guard #available(iOS 26, *) else { return }
        scrollView.topEdgeEffect.style = .soft
        let interaction = UIScrollEdgeElementContainerInteraction()
        interaction.scrollView = scrollView
        interaction.edge = .top
        topBar.addInteraction(interaction)
        topBar.isUserInteractionEnabled = false
        topBar.autoresizingMask = [.flexibleWidth]
        addSubview(topBar)
    }

    /// Leaves be the text the finger just selected, which a press that lifts counts as a tap on.
    @objc private func tapped(_ tap: UITapGestureRecognizer) {
        var view = scrollView.hitTest(tap.location(in: scrollView), with: nil)
        while let current = view, current !== scrollView {
            if current is KeepsKeyboard { return }
            if let text = current as? UITextView, !text.isEditable, text.isFirstResponder { return }
            view = current.superview
        }
        Platform.endEditingAfterTap()
    }

    func gestureRecognizer(_ recognizer: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer) -> Bool {
        true
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    /// Fades the rows out at the viewport's edges. The scroll view's own layer moves with what
    /// it scrolls, so the mask is on the view around it.
    var fadeMask: CALayer? {
        get { layer.mask }
        set { layer.mask = newValue }
    }

    var offsetY: CGFloat { scrollView.contentOffset.y }
    var viewportHeight: CGFloat { scrollView.bounds.height }
    var documentSize: CGSize { scrollView.contentSize }

    static let indicatorWidth: CGFloat = 10

    /// How tall the bar over the transcript's top is, which the scroll indicator keeps clear of. Its
    /// room is set as the transcript lays out; left to follow the safe area, it can shrink for a frame.
    func setTopBar(height: CGFloat) {
        topBar.frame = CGRect(x: 0, y: 0, width: bounds.width, height: height)
        let safe = scrollView.safeAreaInsets
        let insets = UIEdgeInsets(top: height, left: 0, bottom: safe.bottom, right: safe.right)
        scrollView.automaticallyAdjustsScrollIndicatorInsets = false
        guard scrollView.verticalScrollIndicatorInsets != insets else { return }
        scrollView.verticalScrollIndicatorInsets = insets
    }

    func setDocument(width: CGFloat, height: CGFloat) {
        guard scrollView.contentSize.height != height || scrollView.contentSize.width != width else { return }
        scrollView.contentSize = CGSize(width: width, height: height)
        document.frame = CGRect(x: 0, y: 0, width: width, height: height)
    }

    /// Scrolls to `y` on a whole pixel, which keeps every row's lines and borders crisp, and never
    /// to a pixel past the end.
    func scroll(to y: CGFloat) {
        let scale = scrollView.traitCollection.displayScale
        guard scale > 0 else {
            scrollView.contentOffset = CGPoint(x: 0, y: y)
            return
        }
        let end = max(0, ((scrollView.contentSize.height - scrollView.bounds.height) * scale).rounded(.down) / scale)
        scrollView.contentOffset = CGPoint(x: 0, y: min((y * scale).rounded() / scale, end))
    }

    /// Ends the momentum the user's fingers gave the viewport, which goes on through a tap outside it.
    func stop() {
        scrollView.setContentOffset(scrollView.contentOffset, animated: false)
    }

    func scrollViewDidScroll(_ scrollView: UIScrollView) { onScroll?() }

    func scrollViewWillBeginDragging(_ scrollView: UIScrollView) {
        self.scrollView.showIndicatorIfOnScreen()
        onUserScroll?(true)
    }

    func scrollViewDidEndDragging(_ scrollView: UIScrollView, willDecelerate decelerate: Bool) {
        guard !decelerate else { return }
        onUserScroll?(false)
    }

    func scrollViewDidEndDecelerating(_ scrollView: UIScrollView) { onUserScroll?(false) }
}

/// What is done with the file of an image or a video outside the client.
enum MediaFiles {
    static let saveTitle = "Share"

    static func copyImage(at file: URL) {
        DispatchQueue.global(qos: .userInitiated).async {
            guard let image = UIImage(contentsOfFile: file.path) else { return }
            DispatchQueue.main.async { UIPasteboard.general.image = image }
        }
    }

    static func copySVG(_ file: URL, named name: String) {
        svgParts(file, named: name) { _, svg, png in
            var item: [String: Any] = [
                UTType.svg.identifier: svg,
                UTType.utf8PlainText.identifier: String(decoding: svg, as: UTF8.self),
            ]
            if let png { item[UTType.png.identifier] = png }
            UIPasteboard.general.items = [item]
        }
    }

    static func copyFile(_ file: URL) {
        guard let provider = NSItemProvider(contentsOf: file) else { return }
        UIPasteboard.general.setItemProviders([provider], localOnly: false, expirationDate: nil)
    }

    /// Opens the share sheet on a copy of the file that has its name, which is where it can be
    /// saved to Photos or Files.
    static func save(_ file: URL, named name: String, from view: UIView) {
        let sheet = UIActivityViewController(activityItems: [namedCopy(of: file, name: name)], applicationActivities: nil)
        sheet.popoverPresentationController?.sourceView = view
        sheet.popoverPresentationController?.sourceRect = view.bounds
        view.presenter?.present(sheet, animated: true)
    }

    /// Keeps the file in the client, where the core put it, as a messaging app does.
    static func download(_ file: URL, named name: String, done: @escaping (URL?) -> Void) {
        done(file)
    }

    static let revealTitle = "Share"

    static func reveal(_ file: URL, named name: String, from view: UIView) {
        save(file, named: name, from: view)
    }

    /// Shows the file in Quick Look, which also shares it.
    static func open(_ file: URL, named name: String, from view: UIView) {
        DispatchQueue.global(qos: .userInitiated).async {
            let named = namedCopy(of: file, name: name)
            DispatchQueue.main.async {
                let preview = QLPreviewController()
                let source = PreviewSource(file: named)
                preview.dataSource = source
                objc_setAssociatedObject(preview, &PreviewSource.key, source, .OBJC_ASSOCIATION_RETAIN)
                view.presenter?.present(preview, animated: true)
            }
        }
    }
}

/// The one file Quick Look shows. The preview keeps it, as it only holds its source weakly.
private final class PreviewSource: NSObject, QLPreviewControllerDataSource {
    static var key: UInt8 = 0
    let file: URL

    init(file: URL) {
        self.file = file
    }

    func numberOfPreviewItems(in controller: QLPreviewController) -> Int { 1 }

    func previewController(_ controller: QLPreviewController, previewItemAt index: Int) -> QLPreviewItem {
        file as NSURL
    }
}
/// Lets a gesture go on beside the others on the view and the scrolling around it.
private final class Alongside: NSObject, UIGestureRecognizerDelegate {
    func gestureRecognizer(_ recognizer: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer) -> Bool {
        true
    }
}

/// A chip in a row's text, as VoiceOver reads and opens it.
private final class ChipElement: UIAccessibilityElement {
    private let range: NSRange

    init(in text: RowTextView, range: NSRange, name: String) {
        self.range = range
        super.init(accessibilityContainer: text)
        accessibilityLabel = name
        accessibilityTraits = .link
    }

    private var text: RowTextView? { accessibilityContainer as? RowTextView }

    override var accessibilityFrameInContainerSpace: CGRect {
        get { text?.rect(of: range) ?? .zero }
        set {}
    }

    override var accessibilityFrame: CGRect {
        get { text.map { UIAccessibility.convertToScreenCoordinates(accessibilityFrameInContainerSpace, in: $0) } ?? .zero }
        set {}
    }

    override func accessibilityActivate() -> Bool {
        text?.openChip(at: range.location)
        return text != nil
    }
}
#endif
