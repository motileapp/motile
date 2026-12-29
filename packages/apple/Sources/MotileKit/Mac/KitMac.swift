#if os(macOS)
import MotileShared
import AppKit
import QuartzCore
import UniformTypeIdentifiers

/// An entry of the menu a view opens under a right click.
struct MenuAction {
    let title: String
    let symbol: Symbol
    let run: () -> Void
}

extension NSView {
    var opacity: CGFloat {
        get { alphaValue }
        set { alphaValue = newValue }
    }

    func redraw() { needsDisplay = true }

    var tip: String? {
        get { toolTip }
        set { toolTip = newValue }
    }

    func describe(_ label: String, button: Bool = false) {
        setAccessibilityElement(true)
        if button { setAccessibilityRole(.button) }
        setAccessibilityLabel(label)
    }

    func describe(_ label: String, role: AccessRole, value: String? = nil, checked: Bool? = nil) {
        setAccessibilityElement(true)
        setAccessibilityLabel(label)
        setAccessibilityValue(value ?? checked.map { $0 ? 1 : 0 })
        switch role {
        case .button: setAccessibilityRole(.button)
        case .popUp: setAccessibilityRole(.popUpButton)
        case .checkbox: setAccessibilityRole(.checkBox)
        case .radio: setAccessibilityRole(.radioButton)
        case .slider: setAccessibilityRole(.slider)
        }
    }

    func fade(to opacity: CGFloat, duration: TimeInterval) {
        NSAnimationContext.runAnimationGroup { context in
            context.duration = duration
            animator().alphaValue = opacity
        }
    }

    /// A shadow of the size, in the colour shadow at one of its opacities, as the appearance
    /// has it now. A view applies it again when its appearance changes.
    func applyShadow(_ size: ShadowSize, _ strength: Opacity) {
        let dark = effectiveAppearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua
        let shadow = NSShadow()
        shadow.shadowColor = Theme.resolved(Theme.thinned(Theme.shadow, strength), dark: dark)
        shadow.shadowBlurRadius = size.radius
        // The offset goes the way the view's own y does.
        shadow.shadowOffset = NSSize(width: 0, height: isFlipped ? size.down : -size.down)
        self.shadow = shadow
    }

    func ticker(target: Any, selector: Selector) -> CADisplayLink {
        displayLink(target: target, selector: selector)
    }
}

/// A view whose origin is its top left corner, like the text inside it. It can take clicks, say
/// where the pointer is over it and open a menu.
class FlippedView: NSView, CursorOwner {
    enum Pointer {
        case arrow, hand
    }

    /// Called with where the view was clicked. A view with one takes the clicks on what is inside it.
    var onPress: ((CGPoint) -> Void)?
    /// Called with where the pointer is over the view, and with nothing when it leaves.
    var onHover: ((CGPoint?) -> Void)? {
        didSet { updateTrackingAreas() }
    }
    var menuActions: (() -> [MenuAction])?
    /// The cursor over a view that takes clicks.
    var pointer = Pointer.arrow
    /// Takes the keys under Full Keyboard Access, with the focus ring around `focusShape`. Space
    /// and Return press it unless `onKey` takes them.
    var focusable = false
    /// Called with a key it has while focused; says whether it took it.
    var onKey: ((ControlKey) -> Bool)?
    /// Called as a drag that starts on the view goes. A view with one drags rather than presses.
    var onDrag: ((DragPhase, CGPoint) -> Void)?
    /// Called with 1 or -1 when an assistive technology steps its value.
    var onAdjust: ((Int) -> Void)?
    /// Takes the click that brings its window forward, for what is harmless to do by accident.
    var takesFirstClick = false
    private var tracking: NSTrackingArea?
    private var coveredTip = CoveredTip()
    private var dragging = false

    override var isFlipped: Bool { true }

    /// Where the focus ring goes, and its corners.
    var focusShape: (rect: CGRect, radius: CGFloat) { (bounds, 0) }

    override var acceptsFirstResponder: Bool { focusable && NSApp.isFullKeyboardAccessEnabled }

    override var focusRingMaskBounds: NSRect { focusShape.rect }

    override func drawFocusRingMask() {
        let shape = focusShape
        NSBezierPath(roundedRect: shape.rect, xRadius: shape.radius, yRadius: shape.radius).fill()
    }

    override func keyDown(with event: NSEvent) {
        guard focusable, let key = ControlKey(event) else { return super.keyDown(with: event) }
        if onKey?(key) == true { return }
        guard key == .press, let onPress else { return super.keyDown(with: event) }
        onPress(CGPoint(x: bounds.midX, y: bounds.midY))
    }

    override func accessibilityPerformPress() -> Bool {
        guard let onPress else { return super.accessibilityPerformPress() }
        onPress(CGPoint(x: bounds.midX, y: bounds.midY))
        return true
    }

    override func accessibilityPerformIncrement() -> Bool {
        guard let onAdjust else { return super.accessibilityPerformIncrement() }
        onAdjust(1)
        return true
    }

    override func accessibilityPerformDecrement() -> Bool {
        guard let onAdjust else { return super.accessibilityPerformDecrement() }
        onAdjust(-1)
        return true
    }

    /// Places what is inside the view.
    func layoutNow() {}

    /// Has what is inside placed again before the next frame.
    func relayout() {
        needsLayout = true
    }

    override func layout() {
        super.layout()
        layoutNow()
    }

    /// Whether a click at the point is the view's.
    func takesPress(at point: CGPoint) -> Bool {
        bounds.contains(point)
    }

    override func acceptsFirstMouse(for event: NSEvent?) -> Bool {
        takesFirstClick || super.acceptsFirstMouse(for: event)
    }

    override func hitTest(_ point: NSPoint) -> NSView? {
        guard onPress != nil || onDrag != nil, !isHidden, takesPress(at: convert(point, from: superview)) else { return super.hitTest(point) }
        return self
    }

    override func mouseDown(with event: NSEvent) {
        let point = convert(event.locationInWindow, from: nil)
        if let onDrag, takesPress(at: point) {
            dragging = true
            return onDrag(.began, point)
        }
        guard let onPress, takesPress(at: point) else { return super.mouseDown(with: event) }
        onPress(point)
    }

    override func mouseDragged(with event: NSEvent) {
        guard dragging, let onDrag else { return super.mouseDragged(with: event) }
        onDrag(.moved, convert(event.locationInWindow, from: nil))
    }

    override func mouseUp(with event: NSEvent) {
        guard dragging, let onDrag else { return super.mouseUp(with: event) }
        dragging = false
        onDrag(.ended, convert(event.locationInWindow, from: nil))
    }

    // One area that follows the view, so that moving a row doesn't make another.
    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        guard tracking == nil, onHover != nil else { return }
        let options: NSTrackingArea.Options = [.mouseMoved, .mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect]
        let area = NSTrackingArea(rect: .zero, options: options, owner: self)
        addTrackingArea(area)
        tracking = area
    }

    override func mouseEntered(with event: NSEvent) {
        hover(event)
    }

    override func mouseMoved(with event: NSEvent) {
        hover(event)
    }

    /// Under what lies over it the view is not lit, as under a menu.
    private func hover(_ event: NSEvent) {
        let covered = DropdownBackdrop.covers(self, at: event)
        coveredTip.follow(self, covered: covered)
        onHover?(covered ? nil : convert(event.locationInWindow, from: nil))
    }

    override func mouseExited(with event: NSEvent) {
        onHover?(nil)
    }

    func cursor(at point: CGPoint) -> NSCursor {
        onPress != nil && pointer == .hand && takesPress(at: point) ? .pointingHand : .arrow
    }

    override func menu(for event: NSEvent) -> NSMenu? {
        guard let actions = menuActions?(), !actions.isEmpty else { return super.menu(for: event) }
        return NSMenu(actions)
    }
}

extension ControlKey {
    init?(_ event: NSEvent) {
        switch event.specialKey {
        case .leftArrow?: self = .left
        case .rightArrow?: self = .right
        case .upArrow?: self = .up
        case .downArrow?: self = .down
        case .home?: self = .home
        case .end?: self = .end
        case .carriageReturn?, .enter?: self = .press
        default:
            guard event.charactersIgnoringModifiers == " " else { return nil }
            self = .press
        }
    }
}

extension NSMenu {
    convenience init(_ actions: [MenuAction]) {
        self.init()
        for action in actions { addItem(ClosureMenuItem(action)) }
    }
}

private final class ClosureMenuItem: NSMenuItem {
    private let run: () -> Void

    init(_ action: MenuAction) {
        run = action.run
        super.init(title: action.title, action: #selector(chosen), keyEquivalent: "")
        target = self
    }

    required init(coder: NSCoder) { fatalError("not used") }

    @objc private func chosen() { run() }
}

/// A view that shows its layer, which `paint` sets up in the colours of the appearance.
class LayerView: FlippedView {
    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        layerContentsRedrawPolicy = .onSetNeedsDisplay
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override var wantsUpdateLayer: Bool { true }

    override func updateLayer() {
        guard let layer else { return }
        paint(layer)
    }

    func paint(_ layer: CALayer) {}

    func repaint() { needsDisplay = true }

    func resolved(_ color: NSColor) -> CGColor { color.cgColor }
}

/// One line of text, or more where it `wraps`.
class TextLabel: NSTextField {
    convenience init(font: NSFont, color: NSColor) {
        self.init(labelWithString: "")
        self.font = font
        textColor = color
        lineBreakMode = .byTruncatingTail
        maximumNumberOfLines = 1
    }

    var string: String {
        get { stringValue }
        set { stringValue = newValue }
    }

    var attributed: NSAttributedString {
        get { attributedStringValue }
        set { attributedStringValue = newValue }
    }

    var color: NSColor? {
        get { textColor }
        set { textColor = newValue }
    }

    var breaks: NSLineBreakMode {
        get { lineBreakMode }
        set { lineBreakMode = newValue }
    }

    var wraps: Bool {
        get { maximumNumberOfLines == 0 }
        set {
            maximumNumberOfLines = newValue ? 0 : 1
            cell?.wraps = newValue
            cell?.truncatesLastVisibleLine = newValue
            lineBreakMode = newValue ? .byWordWrapping : .byTruncatingTail
        }
    }

    var lineHeight: CGFloat { ceil(NSAttributedString(string: "A", attributes: [.font: font as Any]).size().height) }

    /// The size its words take on the lines they need in `width`, each about as long as the others,
    /// with the room the field draws around them.
    func wrapped(within width: CGFloat) -> CGSize {
        let words = NSAttributedString(string: string, attributes: [.font: font as Any])
        let around: CGFloat = 4
        let balanced = ceil(words.balancedWidth(within: max(0, width - around))) + around
        let bounds = CGRect(x: 0, y: 0, width: balanced, height: .greatestFiniteMagnitude)
        return CGSize(width: balanced, height: ceil(cell?.cellSize(forBounds: bounds).height ?? 0))
    }

    var centered: Bool {
        get { alignment == .center }
        set { alignment = newValue ? .center : .natural }
    }

    var naturalWidth: CGFloat { intrinsicContentSize.width }

    /// Where its words' baseline is drawn, from its top.
    var baselineFromTop: CGFloat { firstBaselineOffsetFromTop }

    /// The size the words take with the room the field draws around them, whatever width it
    /// was last given.
    var natural: CGSize {
        CGSize(width: ceil(cell?.cellSize.width ?? 0), height: intrinsicContentSize.height)
    }
}

/// A bright copy of a label, laid over it and seen only through a soft band that sweeps across.
final class ShimmerLabel: TextLabel {
    private static let bandWidth: CGFloat = 72
    private static let period: CFTimeInterval = 2.2

    private let band = CAGradientLayer()

    var sweeps = false {
        didSet { restart() }
    }

    override var frame: NSRect {
        didSet {
            guard frame.size != oldValue.size else { return }
            restart()
        }
    }

    override var stringValue: String {
        didSet {
            guard stringValue != oldValue else { return }
            restart()
        }
    }

    static func make(_ font: NSFont) -> ShimmerLabel {
        let field = ShimmerLabel(font: font, color: Theme.emphasizedForeground)
        field.setAccessibilityElement(false)

        let (edge, middle) = (Opacity.shimmerBandEdge.fixed, Opacity.shimmerBandMiddle.fixed)
        let alphas: [CGFloat] = [0, edge, middle, 1, middle, edge, 0]
        field.band.colors = alphas.map { NSColor.black.withAlphaComponent($0).cgColor }
        field.band.locations = [0, 0.15, 0.35, 0.5, 0.65, 0.85, 1]
        field.band.startPoint = CGPoint(x: 0, y: 0.5)
        field.band.endPoint = CGPoint(x: 1, y: 0.5)
        field.wantsLayer = true
        field.layer?.mask = field.band
        return field
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        restart()
    }

    override func viewDidHide() {
        super.viewDidHide()
        restart()
    }

    override func viewDidUnhide() {
        super.viewDidUnhide()
        restart()
    }

    private func restart() {
        band.removeAllAnimations()
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        band.frame = NSRect(x: -Self.bandWidth, y: 0, width: Self.bandWidth, height: bounds.height)
        CATransaction.commit()
        guard sweeps, window != nil, !isHiddenOrHasHiddenAncestor else { return }
        guard !Platform.reducesMotion else { return }

        let sweep = CABasicAnimation(keyPath: "position.x")
        sweep.fromValue = -Self.bandWidth / 2
        // Across the words, however much room the label has.
        sweep.toValue = min(bounds.width, intrinsicContentSize.width) + Self.bandWidth / 2
        sweep.duration = Self.period
        sweep.repeatCount = .infinity
        // Every sweep starts on the same beat, so labels move together and a restart doesn't show.
        let now = band.convertTime(CACurrentMediaTime(), from: nil)
        sweep.beginTime = now - now.truncatingRemainder(dividingBy: Self.period)
        band.add(sweep, forKey: "sweep")
    }
}

/// A symbol in one colour, in the middle of its frame.
final class SymbolView: NSImageView {
    convenience init(_ symbol: Symbol? = nil, size: IconSize = .sm, tint: NSColor = Theme.mutedForeground) {
        self.init(frame: .zero)
        imageScaling = .scaleNone
        contentTintColor = tint
        if let symbol { show(symbol, size: size) }
    }

    func show(_ symbol: Symbol, size: IconSize = .sm) {
        image = .symbol(symbol, size: size)
    }

    var tint: NSColor? {
        get { contentTintColor }
        set { contentTintColor = newValue }
    }

    private var shadowSpec: (size: ShadowSize, strength: Opacity)?

    /// A shadow of the size, which follows the appearance.
    func dropShadow(_ size: ShadowSize, _ strength: Opacity) {
        shadowSpec = (size, strength)
        applyShadow(size, strength)
    }

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        guard let shadowSpec else { return }
        applyShadow(shadowSpec.size, shadowSpec.strength)
    }
}

/// The transcript's button: a symbol and, optionally, a title, sized and lit as `ActionButton`
/// is. Under the pointer and while it is pressed it has a background and its symbol is in the
/// colour of text.
final class IconButton: NSButton {
    static let metrics = MotileKit.ControlSize.regular
    static let side = metrics.height

    /// The layer it lies on.
    var surface = Surface.background
    /// Until it is lit, as muted as the time beside it.
    var quiet = false { didSet { light() } }
    private var symbolSize = IconButton.metrics.symbol
    private var action_: (() -> Void)?
    private var tracking: NSTrackingArea?
    private var hovering = false { didSet { light() } }
    private var pressing = false { didSet { light() } }
    private var coveredTip = CoveredTip()

    convenience init(symbol: Symbol, title: String = "", symbolSize: IconSize? = nil, tooltip: String, action: @escaping () -> Void) {
        self.init(frame: .zero)
        self.symbolSize = symbolSize ?? (title.isEmpty ? Self.metrics.wordlessSymbol : Self.metrics.symbol)
        isBordered = false
        bezelStyle = .inline
        wantsLayer = true
        layer?.cornerRadius = Self.metrics.radius
        layer?.cornerCurve = .continuous
        image = .symbol(symbol, size: self.symbolSize)
        imagePosition = title.isEmpty ? .imageOnly : .imageLeading
        self.title = title
        font = Theme.smallFont
        contentTintColor = Theme.mutedForeground
        toolTip = tooltip
        target = self
        self.action = #selector(pressed)
        action_ = action
        setButtonType(.momentaryChange)
        // AppKit would whiten the symbol while it is pressed, which looks as under the pointer.
        (cell as? NSButtonCell)?.highlightsBy = []
    }

    func set(symbol: Symbol, title: String = "") {
        image = .symbol(symbol, size: symbolSize)
        self.title = title
    }

    // One area that follows the view, so that moving a row doesn't make another.
    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        guard tracking == nil else { return }
        let options: NSTrackingArea.Options = [.mouseEnteredAndExited, .mouseMoved, .activeInKeyWindow, .inVisibleRect]
        let area = NSTrackingArea(rect: .zero, options: options, owner: self)
        addTrackingArea(area)
        tracking = area
    }

    override func mouseEntered(with event: NSEvent) {
        hover(event)
    }

    /// A dropdown may open or close over the button while the pointer stays on it.
    override func mouseMoved(with event: NSEvent) {
        hover(event)
    }

    private func hover(_ event: NSEvent) {
        let hovering = !DropdownBackdrop.covers(self, at: event)
        coveredTip.follow(self, covered: !hovering)
        guard hovering != self.hovering else { return }
        self.hovering = hovering
    }

    override func mouseExited(with event: NSEvent) {
        hovering = false
    }

    // The button tracks the mouse inside `mouseDown` until it is let go.
    override func mouseDown(with event: NSEvent) {
        pressing = true
        super.mouseDown(with: event)
        pressing = false
    }

    private func light() {
        let lit = hovering || pressing
        contentTintColor = lit ? Theme.foreground : quiet ? Theme.mutedStrongerForeground : Theme.mutedForeground
        effectiveAppearance.performAsCurrentDrawingAppearance {
            layer?.backgroundColor = lit ? surface.platform(.control).cgColor : nil
        }
    }

    @objc private func pressed() {
        action_?()
    }
}

extension NSView {
    /// Whether the view, and not something that lies over it, is under the pointer.
    func isUnderPointer(_ event: NSEvent) -> Bool {
        isOnTop(at: event.locationInWindow)
    }

    /// Whether the view is the one on top at the point of its window.
    func isOnTop(at location: CGPoint) -> Bool {
        window?.contentView?.hitTest(location)?.isDescendant(of: self) ?? false
    }

    /// Has every view inside that follows the pointer say again where it is, after what it shows
    /// changed under a pointer that didn't move.
    func hoverAgainInside() {
        guard let window, window.isKeyWindow else { return }
        let location = window.mouseLocationOutsideOfEventStream
        hoverAgain(at: location, over: window.contentView?.hitTest(location))
    }

    /// The same for views of one window, which looks for what is under the pointer once for all.
    static func hoverAgainInside(_ views: [NSView]) {
        guard let window = views.first?.window, window.isKeyWindow else { return }
        let location = window.mouseLocationOutsideOfEventStream
        let hit = window.contentView?.hitTest(location)
        for view in views { view.hoverAgain(at: location, over: hit) }
    }

    private func hoverAgain(at location: CGPoint, over hit: NSView?) {
        if let view = self as? FlippedView, let onHover = view.onHover {
            onHover(hit?.isDescendant(of: view) == true ? view.convert(location, from: nil) : nil)
        }
        for view in subviews { view.hoverAgain(at: location, over: hit) }
    }
}

/// A text view with the I-beam over its text and the arrow over its links and chips.
class PointerTextView: NSTextView, CursorOwner {
    func cursor(at point: CGPoint) -> NSCursor {
        guard isSelectable || isEditable else { return .arrow }
        guard let index = characterIndex(under: point), let storage = textStorage else { return .iBeam }
        if let cursor = storage.attribute(.cursor, at: index, effectiveRange: nil) as? NSCursor { return cursor }
        return storage.attribute(.link, at: index, effectiveRange: nil) == nil ? .iBeam : .arrow
    }

    /// AppKit's text view takes away every tooltip when the pointer comes, moves or goes over it,
    /// even one shown by what covers it, like the media viewer's buttons.
    override func mouseEntered(with event: NSEvent) {
        guard !DropdownBackdrop.covers(self, at: event) else { return }
        super.mouseEntered(with: event)
    }

    override func mouseMoved(with event: NSEvent) {
        guard !DropdownBackdrop.covers(self, at: event) else { return }
        super.mouseMoved(with: event)
    }

    override func mouseExited(with event: NSEvent) {
        guard !DropdownBackdrop.covers(self, at: event) else { return }
        super.mouseExited(with: event)
    }

    /// Redraws a little past what the text system asks for. A run of fixed-height lines starts and
    /// ends at a fraction of a point (`RowLayout` takes the room over and under it away), and the
    /// selection is filled out to whole points around its lines but put away only over the lines
    /// themselves: on a Retina screen a row of pixels at the edge kept the old selection.
    override func setNeedsDisplay(_ rect: NSRect, avoidAdditionalLayout flag: Bool) {
        // The whole view comes as a rect around the whole plane, which stays as it is.
        guard !rect.isNull, abs(rect.minX) < 1e9, abs(rect.minY) < 1e9, rect.maxX < 1e9, rect.maxY < 1e9 else {
            return super.setNeedsDisplay(rect, avoidAdditionalLayout: flag)
        }
        let minX = rect.minX.rounded(.down) - 1
        let minY = rect.minY.rounded(.down) - 1
        let outset = NSRect(x: minX, y: minY, width: rect.maxX.rounded(.up) + 1 - minX, height: rect.maxY.rounded(.up) + 1 - minY)
        super.setNeedsDisplay(outset, avoidAdditionalLayout: flag)
    }

    /// The character drawn under the point, if any.
    func characterIndex(under point: CGPoint) -> Int? {
        guard let layoutManager, let textContainer else { return nil }
        let origin = textContainerOrigin
        let inContainer = CGPoint(x: point.x - origin.x, y: point.y - origin.y)
        let glyph = layoutManager.glyphIndex(for: inContainer, in: textContainer)
        let drawn = layoutManager.boundingRect(forGlyphRange: NSRange(location: glyph, length: 1), in: textContainer)
        guard layoutManager.isValidGlyphIndex(glyph), drawn.contains(inContainer) else { return nil }
        return layoutManager.characterIndexForGlyph(at: glyph)
    }
}

/// A read-only text view that the transcript sizes itself. It never scrolls; wheel events go on
/// to the transcript.
final class RowTextView: PointerTextView {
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
    /// Opens the card of the model, the server or the member a chip names, under the chip's place in the view, and says when it closes.
    var onMentionLink: ((ChipMention, CGRect, _ closed: @escaping () -> Void) -> Void)?
    /// Quotes the words selected, or starts a side chat that quotes them, which the menu of a selection offers.
    var onQuote: ((String) -> Void)?
    var onSideChat: ((String) -> Void)?
    var onHighlight: ((HighlightChange) -> Void)?
    /// The pointer let go of a selection here, and the selection went.
    var onSelected: (() -> Void)?
    var onDeselected: (() -> Void)?
    /// Where the pointer let go of the last selection made here, in the view.
    private(set) var releasePoint: CGPoint?
    /// In a program, its text is selected with the rest of the program's: its clicks go on to the program's row.
    var inProgram = false
    private var shownSelection: NSRange?
    /// Whether the press under way has neither opened a link nor selected anything yet.
    private var pressDidNothing = false
    private var system: TextSystem!
    private var tables: [TableView] = []

    static func make(wraps: Bool = true, trimsLineRoom: Bool = true, lines: Int = 0) -> RowTextView {
        let system = TextSystem(trimsLineRoom: trimsLineRoom)
        system.cut(to: lines)
        // The view takes the storage as its own while it is made.
        let view = withExtendedLifetime(system.storage) { RowTextView(frame: .zero, textContainer: system.container) }
        view.system = system
        view.isEditable = false
        view.isSelectable = true
        view.drawsBackground = false
        view.textContainerInset = .zero
        view.isVerticallyResizable = false
        view.isHorizontallyResizable = false
        view.isAutomaticLinkDetectionEnabled = false
        view.usesFontPanel = false
        view.usesFindBar = false
        view.isRichText = true
        view.linkTextAttributes = [.cursor: NSCursor.arrow]
        if !wraps { system.unwrap() }
        return view
    }

    var content: NSAttributedString {
        get { system.storage }
        set {
            system.update(to: newValue)
            needsLayout = true
        }
    }

    override func setFrameSize(_ newSize: NSSize) {
        super.setFrameSize(newSize)
        needsLayout = true
    }

    override func layout() {
        super.layout()
        let boxes = tableBoxes()
        guard !(tables.isEmpty && boxes.isEmpty) else { return }
        tables = TableView.place(boxes, in: self, reusing: tables)
    }

    /// Where each table goes, over the line that keeps its place.
    func tableBoxes() -> [(frame: CGRect, table: TableContent)] {
        system.tableBoxes(origin: textContainerOrigin)
    }

    /// The room beside the text, inside the view.
    var sideInset: CGFloat {
        get { textContainerInset.width }
        set { textContainerInset = NSSize(width: newValue, height: 0) }
    }

    func height(forWidth width: CGFloat) -> CGFloat {
        system.height(forWidth: width)
    }

    func layOut(downTo height: CGFloat, forWidth width: CGFloat) {
        system.layOut(downTo: height, forWidth: width)
    }

    /// Fades in the text under `oldHeight`, which was just added, and leaves the rest as it is.
    func fadeIn(below oldHeight: CGFloat) {
        wantsLayer = true
        guard let layer else { return }
        GrowthFade.run(on: layer, size: bounds.size, below: oldHeight)
    }

    func codeBoxes() -> [(frame: CGRect, language: String, code: String)] {
        system.codeBoxes(origin: textContainerOrigin)
    }

    /// Where that part of the text is, in the view.
    func rect(of range: NSRange) -> CGRect? {
        system.rect(of: range)?.offsetBy(dx: textContainerOrigin.x, dy: textContainerOrigin.y)
    }

    /// Where each line of that part of the text is, in the view: the first and the last only as far
    /// as the text goes on them.
    func lineRects(of range: NSRange) -> [CGRect] {
        guard let layoutManager, let textContainer, range.length > 0 else { return [] }
        let glyphs = system.glyphs(of: range)
        let origin = textContainerOrigin
        var rects: [CGRect] = []
        layoutManager.enumerateEnclosingRects(forGlyphRange: glyphs, withinSelectedGlyphRange: NSRange(location: NSNotFound, length: 0), in: textContainer) { rect, _ in
            rects.append(rect.offsetBy(dx: origin.x, dy: origin.y))
        }
        return rects
    }

    /// Where the chip's box is drawn, in the view, on the line of the character at `index`.
    func chipBox(of range: NSRange, at index: Int) -> CGRect? {
        system.chipBox(of: range, at: index)?.offsetBy(dx: textContainerOrigin.x, dy: textContainerOrigin.y)
    }

    /// The first character of the first line that starts at or below `y` in the view.
    func firstCharacter(below y: CGFloat) -> Int {
        system.firstCharacter(below: y - textContainerOrigin.y)
    }

    override func writeSelection(to pboard: NSPasteboard, types: [NSPasteboard.PasteboardType]) -> Bool {
        guard super.writeSelection(to: pboard, types: types) else { return false }
        guard types.contains(where: \.isPlainText), let storage = textStorage else { return true }
        let selected = selectedRanges.map { Typesetter.words(of: storage.attributedSubstring(from: $0.rangeValue).skillsWritten) }
        pboard.setString(TextSystem.withLineBreaks(selected.joined(separator: "\n")), forType: .string)
        guard selectedRanges.count == 1, let rich = Typesetter.unturned(storage.attributedSubstring(from: selectedRange())) else { return true }
        pboard.setData(rich.rtf(from: NSRange(location: 0, length: rich.length)), forType: .rtf)
        return true
    }

    func clearSelection() {
        guard selectedRange().length > 0 else { return }
        setSelectedRange(NSRange(location: 0, length: 0))
    }

    override func mouseDown(with event: NSEvent) {
        guard !inProgram else {
            nextResponder?.mouseDown(with: event)
            return
        }
        onSelect?()
        pressDidNothing = true
        // The text view follows the pointer inside `mouseDown` until it is let go.
        super.mouseDown(with: event)
        guard selectedRange().length > 0 || selectHighlight(clickedWith: event) else { return openMissedChip(pressedWith: event) }
        let release = NSApp.currentEvent.flatMap { $0.type == .leftMouseUp && $0.window === window ? $0.locationInWindow : nil }
        releasePoint = (release ?? window?.mouseLocationOutsideOfEventStream).map { convert($0, from: nil) }
        onSelected?()
    }

    /// A click on a highlight selects it, which brings up the bar that removes it.
    private func selectHighlight(clickedWith event: NSEvent) -> Bool {
        guard pressDidNothing, onHighlight != nil, event.clickCount == 1, let storage = textStorage,
            let index = characterIndex(under: convert(event.locationInWindow, from: nil)),
            storage.chipRange(at: index) == nil, let range = storage.highlightRange(at: index)
        else { return false }
        setSelectedRange(range)
        return true
    }

    /// Among letters that read from right to left, AppKit takes a click on a chip's icon for one beside the chip.
    private func openMissedChip(pressedWith event: NSEvent) {
        guard pressDidNothing, let storage = textStorage,
            let release = NSApp.currentEvent, release.type == .leftMouseUp, release.window === window,
            let index = characterIndex(under: convert(release.locationInWindow, from: nil)),
            storage.attribute(.writingDirection, at: index, effectiveRange: nil) != nil,
            let chip = storage.chipRange(at: index), let link = storage.attribute(.link, at: index, effectiveRange: nil),
            characterIndex(under: convert(event.locationInWindow, from: nil)).flatMap(storage.chipRange(at:)) == chip
        else { return }
        clicked(onLink: link, at: index)
    }

    override func setSelectedRanges(_ ranges: [NSValue], affinity: NSSelectionAffinity, stillSelecting: Bool) {
        super.setSelectedRanges(ranges, affinity: affinity, stillSelecting: stillSelecting)
        guard selectedRange().length == 0 else {
            pressDidNothing = false
            return
        }
        onDeselected?()
    }

    /// Tells it where the pointer goes over it, for its threads' and files' chips to light up and
    /// its links to underline.
    private lazy var pointerArea = NSTrackingArea(rect: .zero, options: [.mouseMoved, .mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect], owner: self)

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if !trackingAreas.contains(pointerArea) { addTrackingArea(pointerArea) }
    }

    override func mouseMoved(with event: NSEvent) {
        super.mouseMoved(with: event)
        light(at: DropdownBackdrop.covers(self, at: event) ? nil : convert(event.locationInWindow, from: nil))
    }

    override func mouseExited(with event: NSEvent) {
        super.mouseExited(with: event)
        light(at: nil)
    }

    /// Lights the thread's or the file's chip under the point, or underlines the link there, and
    /// puts out the one lit before.
    private func light(at point: CGPoint?) {
        guard let manager = layoutManager as? DecoratingLayoutManager, let storage = textStorage else { return }
        let index = point.flatMap(characterIndex(under:))
        manager.litLink = index.flatMap(storage.linkRange(at:))
        let over = index.flatMap(storage.chipRange(at:))
        guard over != manager.litChip else { return }
        manager.litChip = over
        needsDisplay = true
    }

    /// Opens a model's, a server's or a member's chip's card, with the chip lit until it closes.
    private func openCard(of mention: ChipMention, at range: NSRange, place: CGRect) {
        guard let manager = layoutManager as? DecoratingLayoutManager, let onMentionLink else { return }
        manager.heldChip = range
        needsDisplay = true
        onMentionLink(mention, place) { [weak self, weak manager] in
            guard let manager, manager.heldChip == range else { return }
            manager.heldChip = nil
            self?.needsDisplay = true
        }
    }

    override func clicked(onLink link: Any, at charIndex: Int) {
        pressDidNothing = false
        if let mention = textStorage?.chipMention(at: charIndex), let range = textStorage?.chipRange(at: charIndex), let place = chipBox(of: range, at: charIndex) {
            return openCard(of: mention, at: range, place: place)
        }
        guard let url = link as? URL else { return super.clicked(onLink: link, at: charIndex) }
        open(url)
    }

    func open(_ url: URL) {
        if onLink?(url) == true { return }
        if let file = FileLink(url: url) { return onFileLink?(file) ?? () }
        if let quote = textStorage?.quoteLink(to: url) { return onQuoteLink?(quote) ?? () }
        if let attachment = AttachmentLink(url: url) { return onAttachmentLink?(attachment) ?? () }
        guard let thread = ThreadLink(url: url), let onThreadLink else { return Platform.open(url) }
        onThreadLink(thread)
    }

    /// Has each thread's chip say what `summary` says of the thread while the pointer rests on it.
    func describeThreads(_ summary: (ThreadLink) -> String?) {
        let storage = system.storage
        storage.enumerateAttribute(.motileThread, in: NSRange(location: 0, length: storage.length)) { value, range, _ in
            guard let url = (value as? String).flatMap(URL.init(string:)), let link = ThreadLink(url: url) else { return }
            storage.addAttribute(.toolTip, value: summary(link) ?? "This thread isn't on any of your servers.", range: range)
        }
    }

    /// A selection's menu starts with Copy, then Quote where the message can be quoted, Side Chat
    /// where a side chat can start and Highlight.
    override func menu(for event: NSEvent) -> NSMenu? {
        guard !inProgram else { return nil }
        let menu = super.menu(for: event)
        let selected = selectedRange()
        guard let menu, selected.length > 0 else { return menu }
        var items: [NSMenuItem] = []
        if let copy = menu.items.first(where: { $0.action == #selector(NSText.copy(_:)) }) {
            menu.removeItem(copy)
            copy.image = .symbol(.copy, size: .md)
            items.append(copy)
        }
        if let onQuote, let storage = textStorage {
            let words = TextSystem.withLineBreaks(Typesetter.words(of: storage.attributedSubstring(from: selected).skillsWritten))
            items.append(quoteItem("Quote", symbol: .quote) { onQuote(words) })
            if let onSideChat { items.append(quoteItem("Side Chat", symbol: .messagesSquare) { onSideChat(words) }) }
            if let onHighlight, let change = storage.highlightChange(of: selected) {
                items.append(quoteItem(change.title, symbol: change.symbol) { onHighlight(change) })
            }
        }
        guard !items.isEmpty else { return menu }
        for (index, item) in (items + [.separator()]).enumerated() { menu.insertItem(item, at: index) }
        return menu
    }

    private func quoteItem(_ title: String, symbol: Symbol, action: @escaping () -> Void) -> NSMenuItem {
        let item = ActionMenuItem(title: title) { [weak self] in
            action()
            self?.clearSelection()
        }
        item.image = .symbol(symbol, size: .md)
        return item
    }

    override func scrollWheel(with event: NSEvent) {
        nextResponder?.scrollWheel(with: event)
    }

    // The transcript decides the size; the text view must not grow itself to fit.
    override var intrinsicContentSize: NSSize { NSSize(width: NSView.noIntrinsicMetric, height: NSView.noIntrinsicMetric) }
}

extension RowTextView: ProgramSelectable {
    var selectableText: NSAttributedString { content }

    var textGeometry: TextGeometry? {
        guard let layoutManager, let textContainer else { return nil }
        return TextGeometry(layout: layoutManager, container: textContainer, origin: textContainerOrigin)
    }

    func showSelected(_ range: NSRange?) {
        guard range != shownSelection, let layoutManager else { return }
        shownSelection = range
        layoutManager.removeTemporaryAttribute(.backgroundColor, forCharacterRange: NSRange(location: 0, length: content.length))
        guard let range, range.length > 0 else { return }
        layoutManager.addTemporaryAttribute(.backgroundColor, value: NSColor.selectedTextBackgroundColor, forCharacterRange: range)
    }
}

/// Shows what is wider than the column and scrolls it sideways, with the system's scroller.
final class SidewaysScrollView: NSScrollView {
    /// Whether the gesture under way moves the content sideways. A gesture keeps the way it set
    /// out, so one that scrolls the transcript never drags the content along.
    private var gestureIsSideways: Bool?
    /// Whether it fades out at a side with more past it, which shows there is more.
    var fadesSides = false { didSet { fadeSides() } }
    /// The content moved sideways.
    var onScroll: (() -> Void)?
    private var scrolledTo: CGFloat = 0

    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        drawsBackground = false
        hasHorizontalScroller = true
        hasVerticalScroller = false
        autohidesScrollers = true
        scrollerStyle = .overlay
        verticalScrollElasticity = .none
        automaticallyAdjustsContentInsets = false
        contentView.drawsBackground = false
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    func setContent(_ view: NSView, size: NSSize) {
        if documentView !== view || view.superview !== contentView { documentView = view }
        view.frame = NSRect(origin: .zero, size: size)
        let x = min(contentView.bounds.minX, max(0, size.width - contentView.bounds.width))
        defer { fadeSides() }
        guard x != contentView.bounds.minX else { return }
        contentView.scroll(to: NSPoint(x: x, y: 0))
        reflectScrolledClipView(contentView)
    }

    override func reflectScrolledClipView(_ clipView: NSClipView) {
        super.reflectScrolledClipView(clipView)
        fadeSides()
        guard contentView.bounds.minX != scrolledTo else { return }
        scrolledTo = contentView.bounds.minX
        onScroll?()
    }

    override func layout() {
        super.layout()
        fadeSides()
    }

    func rewind() {
        guard contentView.bounds.minX != 0 else { return }
        contentView.scroll(to: .zero)
        reflectScrolledClipView(contentView)
    }

    /// Scrolls as little as brings the span of the content into sight.
    func reveal(_ span: ClosedRange<CGFloat>) {
        tile()
        let shown = contentView.bounds
        let x = span.upperBound > shown.maxX ? min(span.lowerBound, span.upperBound - shown.width) : min(shown.minX, span.lowerBound)
        let offset = max(0, min(x, (documentView?.frame.width ?? 0) - shown.width))
        guard offset != shown.minX else { return }
        contentView.scroll(to: NSPoint(x: offset, y: 0))
        reflectScrolledClipView(contentView)
    }

    func scrollToEnd() {
        tile()
        let x = max(0, (documentView?.frame.width ?? 0) - contentView.bounds.width)
        guard x != contentView.bounds.minX else { return }
        contentView.scroll(to: NSPoint(x: x, y: 0))
        reflectScrolledClipView(contentView)
    }

    private func fadeSides() {
        guard fadesSides else {
            if layer?.mask is CAGradientLayer { layer?.mask = nil }
            return
        }
        let overflow = (documentView?.frame.width ?? 0) - contentView.bounds.width
        layer?.mask = SideFade.mask(layer?.mask, size: bounds.size, offset: contentView.bounds.minX, overflow: overflow)
    }

    private func isSideways(_ event: NSEvent) -> Bool {
        let sideways = abs(event.scrollingDeltaX) > abs(event.scrollingDeltaY)
        // A wheel that isn't a gesture says so with every notch.
        guard !event.phase.isEmpty || !event.momentumPhase.isEmpty else { return sideways }
        if event.phase.contains(.began) || event.phase.contains(.mayBegin) { gestureIsSideways = nil }
        if gestureIsSideways == nil, event.scrollingDeltaX != 0 || event.scrollingDeltaY != 0 { gestureIsSideways = sideways }
        return gestureIsSideways ?? false
    }

    override func scrollWheel(with event: NSEvent) {
        let overflow = (documentView?.frame.width ?? 0) - contentView.bounds.width
        guard isSideways(event), overflow > 0 else {
            nextResponder?.scrollWheel(with: event)
            return
        }
        super.scrollWheel(with: event)
    }
}

/// Shows what is wider or taller than its box and scrolls it both ways.
final class BoxScrollView: NSScrollView {
    /// Whether the gesture under way scrolls the box rather than the transcript, as it set out.
    private var takesGesture: Bool?

    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        drawsBackground = false
        hasHorizontalScroller = true
        hasVerticalScroller = true
        autohidesScrollers = true
        scrollerStyle = .overlay
        horizontalScrollElasticity = .none
        verticalScrollElasticity = .none
        automaticallyAdjustsContentInsets = false
        contentView.drawsBackground = false
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    private var most: CGPoint {
        let size = documentView?.frame.size ?? .zero
        return CGPoint(x: max(0, size.width - contentView.bounds.width), y: max(0, size.height - contentView.bounds.height))
    }

    var isAtEnd: Bool { contentView.bounds.minY >= most.y - 2 }

    func setContent(_ view: NSView, size: NSSize) {
        if documentView !== view { documentView = view }
        tile()
        view.frame = NSRect(origin: .zero, size: size)
        let shown = contentView.bounds.origin
        scroll(to: CGPoint(x: min(shown.x, most.x), y: min(shown.y, most.y)))
    }

    func rewind() { scroll(to: .zero) }

    func scrollToEnd() { scroll(to: CGPoint(x: contentView.bounds.minX, y: most.y)) }

    private func scroll(to point: CGPoint) {
        guard point != contentView.bounds.origin else { return }
        contentView.scroll(to: point)
        reflectScrolledClipView(contentView)
    }

    /// Whether there is more the way the event scrolls.
    private func scrolls(_ event: NSEvent) -> Bool {
        let (x, y) = (event.scrollingDeltaX, event.scrollingDeltaY)
        let shown = contentView.bounds.origin
        if abs(x) > abs(y) { return most.x > 0 }
        return y > 0 ? shown.y > 0.5 : shown.y < most.y - 0.5
    }

    override func scrollWheel(with event: NSEvent) {
        // A wheel that isn't a gesture says where it goes with every notch.
        if event.phase.isEmpty && event.momentumPhase.isEmpty || event.phase.contains(.began) || event.phase.contains(.mayBegin) {
            takesGesture = nil
        }
        if takesGesture == nil, event.scrollingDeltaX != 0 || event.scrollingDeltaY != 0 { takesGesture = scrolls(event) }
        guard takesGesture == true else {
            nextResponder?.scrollWheel(with: event)
            return
        }
        super.scrollWheel(with: event)
    }
}

/// The scroll view the transcript's rows are in, as the transcript drives it.
final class TranscriptScroller: NSView {
    let document = FlippedView()
    /// The viewport moved, by the user's hand or not.
    var onScroll: (() -> Void)?
    /// The user's fingers, or the momentum they gave it, started or stopped moving the viewport.
    var onUserScroll: ((Bool) -> Void)?

    private let scrollView = NSScrollView()

    override var isFlipped: Bool { true }

    override init(frame: NSRect) {
        super.init(frame: frame)
        scrollView.drawsBackground = false
        scrollView.hasVerticalScroller = true
        scrollView.hasHorizontalScroller = false
        scrollView.autohidesScrollers = true
        scrollView.scrollerStyle = .overlay
        scrollView.automaticallyAdjustsContentInsets = false
        scrollView.documentView = document
        scrollView.contentView.postsBoundsChangedNotifications = true
        scrollView.wantsLayer = true
        addSubview(scrollView)
        NotificationCenter.default.addObserver(
            self, selector: #selector(scrolled), name: NSView.boundsDidChangeNotification, object: scrollView.contentView)
        NotificationCenter.default.addObserver(
            self, selector: #selector(userScrollBegan), name: NSScrollView.willStartLiveScrollNotification, object: scrollView)
        NotificationCenter.default.addObserver(
            self, selector: #selector(userScrollEnded), name: NSScrollView.didEndLiveScrollNotification, object: scrollView)
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    deinit {
        NotificationCenter.default.removeObserver(self)
    }

    override func layout() {
        super.layout()
        scrollView.frame = bounds
    }

    /// Fades the rows out at the viewport's edges.
    var fadeMask: CALayer? {
        get { scrollView.layer?.mask }
        set { scrollView.layer?.mask = newValue }
    }

    var offsetY: CGFloat { scrollView.contentView.bounds.minY }
    var viewportHeight: CGFloat { scrollView.contentView.bounds.height }
    var documentSize: CGSize { document.frame.size }

    static let indicatorWidth = NSScroller.scrollerWidth(for: .regular, scrollerStyle: .overlay)

    static let blursUnderTopBar = false

    /// How tall the bar over the transcript's top is. The scroller keeps clear of it.
    func setTopBar(height: CGFloat) {
        scrollView.scrollerInsets = NSEdgeInsets(top: height, left: 0, bottom: 0, right: 0)
    }

    func setDocument(width: CGFloat, height: CGFloat) {
        guard document.frame.height != height || document.frame.width != width else { return }
        document.frame = NSRect(x: 0, y: 0, width: width, height: height)
    }

    /// Scrolls to `y` on a whole pixel, which keeps every row's lines and borders crisp, and never
    /// to a pixel past the end.
    func scroll(to y: CGFloat) {
        let scale = scrollView.window?.backingScaleFactor ?? 2
        let end = max(0, ((documentSize.height - viewportHeight) * scale).rounded(.down) / scale)
        scrollView.contentView.scroll(to: NSPoint(x: 0, y: min((y * scale).rounded() / scale, end)))
        scrollView.reflectScrolledClipView(scrollView.contentView)
    }

    @objc private func scrolled() { onScroll?() }
    @objc private func userScrollBegan() { onUserScroll?(true) }
    @objc private func userScrollEnded() { onUserScroll?(false) }
}
#endif

#if os(macOS)
/// What is done with the file of an image or a video outside the client.
enum MediaFiles {
    static let saveTitle = "Save As"

    static func copyImage(at file: URL) {
        DispatchQueue.global(qos: .userInitiated).async {
            guard let tiff = NSImage(contentsOf: file)?.tiffRepresentation else { return }
            DispatchQueue.main.async {
                NSPasteboard.general.clearContents()
                NSPasteboard.general.setData(tiff, forType: .tiff)
            }
        }
    }

    static func copySVG(_ file: URL, named name: String) {
        svgParts(file, named: name) { named, svg, png in
            let item = NSPasteboardItem()
            item.setString(named.absoluteString, forType: .fileURL)
            item.setData(svg, forType: NSPasteboard.PasteboardType(UTType.svg.identifier))
            if let png { item.setData(png, forType: .png) }
            item.setString(String(decoding: svg, as: UTF8.self), forType: .string)
            NSPasteboard.general.clearContents()
            NSPasteboard.general.writeObjects([item])
        }
    }

    /// Puts the file itself on the pasteboard, as Finder copies one.
    static func copyFile(_ file: URL) {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.writeObjects([file as NSURL])
    }

    static func save(_ file: URL, named name: String, from view: NSView? = nil) {
        let panel = NSSavePanel()
        panel.nameFieldStringValue = name
        let write = { (response: NSApplication.ModalResponse) in
            guard response == .OK, let destination = panel.url else { return }
            DispatchQueue.global(qos: .userInitiated).async {
                try? FileManager.default.removeItem(at: destination)
                try? FileManager.default.copyItem(at: file, to: destination)
            }
        }
        // A panel of its own can open behind the window or on another Space, out of sight.
        guard let window = view?.window ?? NSApp.keyWindow ?? NSApp.mainWindow else { return write(panel.runModal()) }
        panel.beginSheetModal(for: window, completionHandler: write)
    }

    /// Puts a copy of the file in Downloads, under its name or a free one like it, as a browser
    /// does, and hands over where it went.
    static func download(_ file: URL, named name: String, done: @escaping (URL?) -> Void) {
        DispatchQueue.global(qos: .userInitiated).async {
            let downloads = FileManager.default.urls(for: .downloadsDirectory, in: .userDomainMask)[0]
            let destination = freeName(for: name.isEmpty ? file.lastPathComponent : name, in: downloads)
            let copied = (try? FileManager.default.copyItem(at: file, to: destination)) != nil
            DispatchQueue.main.async {
                guard copied else { return done(nil) }
                // Has the Downloads stack in the Dock bounce, as it does for a browser's download.
                DistributedNotificationCenter.default().post(name: .init("com.apple.DownloadFileFinished"), object: destination.path)
                done(destination)
            }
        }
    }

    static let revealTitle = "Show in Finder"

    static func reveal(_ file: URL, named name: String, from view: NSView) {
        reveal(file)
    }

    /// Waits for the press to end: the click's release would otherwise keep this app in front.
    static func reveal(_ file: URL) {
        guard NSEvent.pressedMouseButtons & 1 != 0 else { return showInFinder(file) }
        var release: Any?
        release = NSEvent.addLocalMonitorForEvents(matching: .leftMouseUp) { event in
            if let release { NSEvent.removeMonitor(release) }
            release = nil
            DispatchQueue.main.async { showInFinder(file) }
            return event
        }
    }

    /// Hands Finder the front first: a Finder slow to ask for it is refused after any newer event
    /// of this app's, and reveals the file behind the window.
    private static func showInFinder(_ file: URL) {
        NSApp.yieldActivation(toApplicationWithBundleIdentifier: "com.apple.finder")
        NSWorkspace.shared.activateFileViewerSelecting([file])
    }

    /// Opens the downloaded file in the app the Mac opens its kind with.
    static func open(_ file: URL, named name: String, from view: NSView) {
        NSWorkspace.shared.open(file)
    }

    /// `name` in `folder`, or "name 2", "name 3" and so on when it is taken.
    private static func freeName(for name: String, in folder: URL) -> URL {
        let stem = (name as NSString).deletingPathExtension
        let suffix = (name as NSString).pathExtension
        var candidate = folder.appending(path: name)
        var number = 2
        while FileManager.default.fileExists(atPath: candidate.path) {
            let numbered = suffix.isEmpty ? "\(stem) \(number)" : "\(stem) \(number).\(suffix)"
            candidate = folder.appending(path: numbered)
            number += 1
        }
        return candidate
    }
}

extension NSPasteboard.PasteboardType {
    /// Plain text, as a text view asks for it: by its old name too.
    var isPlainText: Bool { self == .string || rawValue == "NSStringPboardType" }
}
#endif
