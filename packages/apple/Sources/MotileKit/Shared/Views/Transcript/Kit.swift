import Foundation
import os
import QuartzCore

#if os(macOS)
import AppKit
#else
import UIKit
#endif

/// A key a focused control takes.
enum ControlKey {
    case press, left, right, up, down, home, end
}

/// How a drag over a view goes.
enum DragPhase {
    case began, moved, ended
}

/// What a control is, as assistive technologies say it.
enum AccessRole {
    case button, popUp, checkbox, radio, slider
}

/// A filled, rounded rectangle whose colours follow the appearance.
final class SurfaceView: LayerView {
    var fill: PlatformColor = .clear { didSet { repaint() } }
    var stroke: PlatformColor? { didSet { repaint() } }
    var dotted = false { didSet { repaint() } }
    /// How far down a dotted surface has a line across it, dotted as its border is.
    var divider: CGFloat? {
        didSet {
            guard divider != oldValue else { return }
            repaint()
        }
    }
    var radius: CGFloat = 0 { didSet { repaint() } }
    var lineWidth: CGFloat = 1 { didSet { repaint() } }
    /// A shadow of the size, in the colour shadow at one of its opacities.
    var drop: (size: ShadowSize, strength: Opacity)? { didSet { repaint() } }
    private var dots: CAShapeLayer?

    override var frame: CGRect {
        didSet {
            guard frame.size != oldValue.size, dotted || radius > 0 else { return }
            repaint()
        }
    }

    /// A clickable surface takes the clicks on the labels and icons inside it.
    var onClick: (() -> Void)? {
        didSet { onPress = onClick.map { action in { _ in action() } } }
    }

    override func paint(_ layer: CALayer) {
        layer.backgroundColor = resolved(fill)
        layer.cornerRadius = radius
        // A corner as round as half the side is a circle's, which a continuous curve points.
        layer.cornerCurve = radius * 2 >= min(layer.bounds.width, layer.bounds.height) - 0.5 ? .circular : .continuous
        layer.borderColor = dotted ? nil : stroke.map(resolved)
        layer.borderWidth = stroke == nil || dotted ? 0 : lineWidth
        paintDrop(layer)
        paintDots(layer)
    }

    /// AppKit keeps a layer-backed view's layer shadow to itself and draws the view's own.
    private func paintDrop(_ layer: CALayer) {
        if let drop { return applyShadow(drop.size, drop.strength) }
        #if os(macOS)
        shadow = nil
        #else
        layer.shadowOpacity = 0
        #endif
    }

    private func paintDots(_ layer: CALayer) {
        guard dotted, let stroke else {
            dots?.removeFromSuperlayer()
            dots = nil
            return
        }
        let dots = self.dots ?? CAShapeLayer()
        self.dots = dots
        if dots.superlayer !== layer { layer.addSublayer(dots) }
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        let rect = layer.bounds.insetBy(dx: 0.5, dy: 0.5)
        let corner = max(0, min(radius - 0.5, rect.width / 2, rect.height / 2))
        dots.frame = layer.bounds
        dots.contentsScale = layer.contentsScale
        let path = CGMutablePath()
        if !rect.isEmpty { path.addRoundedRect(in: rect, cornerWidth: corner, cornerHeight: corner) }
        if let divider { path.addLines(between: [rect.minX, rect.maxX].map { CGPoint(x: $0, y: divider - 0.5) }) }
        dots.path = path
        dots.fillColor = nil
        dots.strokeColor = resolved(stroke)
        dots.lineWidth = 1
        dots.lineDashPattern = [2, 3]
        CATransaction.commit()
    }
}

/// A button of words inside a row. All of its frame takes the click, and what lights up under
/// the pointer is inset from it, so buttons that touch each other and the row's edge look apart.
/// A bordered one is drawn as a regular button is, with a line around it.
final class RowButton: FlippedView {
    static let metrics = ControlSize.regular

    private let highlight = SurfaceView()
    private let title: TextLabel
    private let font: PlatformFont
    private let bordered: Bool
    private let solid: Bool
    private let onFill: PlatformColor
    private let sidePadding: CGFloat
    private let insets: PlatformEdgeInsets
    private let hover: PlatformColor
    private let rest: PlatformColor
    private var lit = false
    private static let titleHeight = scaled(16)

    /// What it does can't be taken back: lit, its words are red on a wash of red.
    var danger = false {
        didSet {
            guard danger != oldValue else { return }
            light(lit)
        }
    }

    /// The room between the words and the highlight's sides, without a border.
    static let padding: CGFloat = 8

    /// `hover` lights the button, a step above the surface it sits on, or in its border's colour
    /// unless said, `rest` fills it unlit, and `edge` is a bordered one's line. A
    /// `solid` one is filled with `fill`, the text's colour unless said, with its words in `onFill`.
    init(
        title: String,
        tooltip: String,
        radius: CGFloat,
        bordered: Bool = false,
        solid: Bool = false,
        fill: PlatformColor = Theme.foreground,
        onFill: PlatformColor = Theme.background,
        hover: PlatformColor? = nil,
        rest: PlatformColor = .clear,
        edge: PlatformColor = Theme.border,
        insets: PlatformEdgeInsets,
        action: @escaping () -> Void
    ) {
        self.insets = insets
        self.hover = solid ? Theme.thinned(fill, .lit) : hover ?? (bordered ? edge : Theme.backgroundSecondary)
        self.rest = solid ? fill : rest
        self.bordered = bordered
        self.solid = solid
        self.onFill = onFill
        font = bordered || solid ? .ui(Self.metrics.textSize, weight: .medium) : Theme.smallFont
        sidePadding = bordered || solid ? Self.metrics.padding : Self.padding
        self.title = TextLabel(font: font, color: solid ? onFill : bordered ? Theme.foreground : Theme.mutedForeground)
        super.init(frame: .zero)
        highlight.radius = radius
        if bordered { highlight.stroke = edge }
        addSubview(highlight)
        self.title.string = title
        self.title.centered = true
        highlight.addSubview(self.title)
        tip = tooltip
        describe(title, button: true)
        onPress = { _ in action() }
        onHover = { [weak self] point in self?.light(point != nil) }
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    var words: String { title.string }

    func rename(_ words: String, tip: String) {
        guard words != title.string else { return }
        title.string = words
        self.tip = tip
        describe(words, button: true)
    }

    var width: CGFloat {
        let words = ceil(title.string.size(withAttributes: [.font: font]).width)
        return words + 2 * sidePadding + insets.left + insets.right
    }

    override var frame: CGRect {
        didSet {
            let lit = CGSize(width: bounds.width - insets.left - insets.right, height: bounds.height - insets.top - insets.bottom)
            highlight.frame = CGRect(x: insets.left, y: insets.top, width: max(0, lit.width), height: max(0, lit.height))
            title.frame = CGRect(x: 0, y: ((lit.height - Self.titleHeight) / 2).rounded(), width: max(0, lit.width), height: Self.titleHeight)
        }
    }

    /// A button that is shown again starts unlit, wherever the pointer left it.
    func dim() {
        light(false)
    }

    private func light(_ lit: Bool) {
        self.lit = lit
        highlight.fill = lit ? danger ? Theme.destructiveTint : hover : rest
        title.color = solid ? onFill : lit && danger ? Theme.destructive : lit || bordered ? Theme.foreground : Theme.mutedForeground
    }
}

/// The button under a cut message that shows the rest of it or hides it again, in the message's
/// text with a chevron. Its frame is the strip it stands in, which all takes the press; what
/// lights is a regular control in its bottom left corner, `inset` from the side and `below` from the bottom.
final class ExpandButton: FlippedView {
    static let size = ControlSize.regular
    static let inset: CGFloat = 6
    static let below: CGFloat = 10
    private static let font = Theme.proseFont
    private static let leading = BubbleFit.padding - inset
    private static let trailing = leading
    private static let chevronSize = PlatformImage.symbol(.chevronDown, size: size.chevron, trimmed: true).size
    /// The words are mostly small letters, so they sit where the middle of their capitals and of
    /// their small letters is the middle of the light, and the chevron on the small letters' middle.
    static let baseline = (size.height / 2 + (font.capHeight + font.xHeight) / 4).rounded()
    private static let titles = (more: "Show More", less: "Show Less")
    private static let titleHeight = ceil(titles.more.size(withAttributes: [.font: font]).height)

    /// The widest the lit part gets, whichever it says.
    static let litWidth = [titles.more, titles.less].map { ExpandButton.width($0) }.max() ?? 0

    /// How far its chevron ends from where its words start.
    static func reach(open: Bool) -> CGFloat {
        width(open ? titles.less : titles.more) - leading - trailing
    }

    private let highlight = SurfaceView()
    private let title = TextLabel(font: font, color: Theme.mutedForeground)
    private let chevron = SymbolView()

    var open = false {
        didSet {
            guard open != oldValue else { return }
            show()
        }
    }

    var words: String { title.string }

    init(action: @escaping () -> Void) {
        super.init(frame: .zero)
        highlight.radius = Self.size.radius
        addSubview(highlight)
        highlight.addSubview(title)
        highlight.addSubview(chevron)
        chevron.tint = Theme.mutedStrongerForeground
        show()
        onPress = { _ in action() }
        onHover = { [weak self] point in self?.light(point != nil) }
        light(false)
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    private func show() {
        let words = open ? Self.titles.less : Self.titles.more
        title.string = words
        chevron.image = .symbol(open ? .chevronUp : .chevronDown, size: Self.size.chevron, trimmed: true)
        tip = words
        describe(words, button: true)
        relayout()
    }

    private static func width(_ words: String) -> CGFloat {
        leading + ceil(words.size(withAttributes: [.font: font]).width) + size.gap + chevronSize.width + trailing
    }

    override var frame: CGRect {
        didSet { relayout() }
    }

    override func layoutNow() {
        let height = Self.size.height
        let width = Self.width(title.string)
        highlight.frame = CGRect(x: Self.inset, y: bounds.height - Self.below - height, width: width, height: height)
        let words = width - Self.leading - Self.size.gap - Self.chevronSize.width - Self.trailing
        // The Mac's field draws its words a little in from its sides.
        let room = (title.natural.width - words) / 2
        title.frame = CGRect(x: Self.leading - room, y: 0, width: words + room * 2, height: Self.titleHeight)
        title.frame.origin.y = Self.baseline - title.baselineFromTop
        let chevronMiddle = Self.baseline - Self.font.xHeight / 2
        chevron.frame = CGRect(x: Self.leading + words + Self.size.gap, y: chevronMiddle - height / 2, width: Self.chevronSize.width, height: height)
    }

    /// A button that is shown again starts unlit, wherever the pointer left it.
    func dim() {
        light(false)
    }

    private func light(_ lit: Bool) {
        highlight.fill = lit ? Surface.bubble.platform(.control) : .clear
        title.color = lit ? Theme.foreground : Theme.mutedForeground
    }
}

/// A round button of one symbol over a picture, as `ActionButton`'s overlay variant is: for the
/// views the transcript draws itself. Pressed looks as under the pointer does.
final class OverlayButton: FlippedView {
    let size: ControlSize
    private let fill = SurfaceView()
    private let symbol: SymbolView

    init(_ symbol: Symbol, size: ControlSize, tooltip: String, action: @escaping () -> Void) {
        self.size = size
        self.symbol = SymbolView(symbol, size: size.symbol, tint: Theme.foreground)
        super.init(frame: .zero)
        fill.radius = size.height / 2
        fill.stroke = Theme.borderOverlayButton
        addSubview(fill)
        addSubview(self.symbol)
        light(false)
        tip = tooltip
        describe(tooltip, button: true)
        onPress = { _ in action() }
        onHover = { [weak self] point in self?.light(point != nil) }
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override func layoutNow() {
        fill.frame = bounds
        symbol.frame = bounds
    }

    private func light(_ lit: Bool) {
        fill.fill = lit ? Theme.overlayButtonAccent : Theme.overlayButton
    }
}

/// The box an image or a video is shown in: empty until the picture is there. A picture smaller
/// than the box is drawn at its size in the middle of it, on a checkerboard when it is seen through.
final class PictureView: LayerView {
    static let radius = Radius.lg

    var picture: CGImage? {
        didSet {
            repaint()
            if picture != nil { ringWaiting() }
        }
    }
    var radius = PictureView.radius { didSet { repaint() } }
    /// How large the picture is drawn; all of the box when not set.
    var drawn: CGSize? { didSet { relayout() } }
    /// What fills the box until the picture is there, and its edge.
    var backdrop = Theme.backgroundSecondary { didSet { repaint() } }
    var edge = Theme.border { didSet { repaint() } }
    /// What lies behind a shown picture: `Pictures.tile(behind:)`.
    var tile = Theme.backgroundSecondary { didSet { repaint() } }
    /// Only the picture is hidden, its checkerboard and frame left in place: while the viewer's
    /// picture flies out of it or back into it.
    var hidesPicture = false { didSet { image.isHidden = hidesPicture } }
    /// The picture is at opacity lit-picture, under the pointer or a finger.
    var lit = false { didSet { repaint() } }

    private let image = CALayer()
    /// Holds the picture inside the rounded box, so that the ring can lie outside it.
    private let clip = CALayer()
    /// The ring around the box that Show in Chat lights.
    private let ring = CAShapeLayer()
    private static let ringWidth: CGFloat = 2
    private static let ringGrows: TimeInterval = 0.2
    /// When the ring started, in the ring's time, so that it follows the box when the box changes.
    private var ringBegan: CFTimeInterval?
    /// What waits for the ring to light, once the picture is there, and the lighting it is of.
    private var waitingToRing: (() -> Void)?
    private var lightings = 0

    override init(frame: CGRect) {
        super.init(frame: frame)
        image.contentsGravity = .resizeAspect
        image.actions = ["contents": NSNull(), "bounds": NSNull(), "position": NSNull(), "hidden": NSNull(), "opacity": NSNull()]
        clip.actions = ["bounds": NSNull(), "position": NSNull(), "cornerRadius": NSNull()]
        clip.masksToBounds = true
        clip.addSublayer(image)
        ring.actions = ["bounds": NSNull(), "position": NSNull(), "path": NSNull(), "strokeColor": NSNull()]
        ring.fillColor = nil
        ring.lineWidth = 0
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    /// Where the picture is drawn in the box.
    var shownFrame: CGRect {
        guard let picture else { return image.frame }
        let size = CGSize(width: picture.width, height: picture.height)
        guard size.width > 0, size.height > 0, image.frame.width > 0, image.frame.height > 0 else { return image.frame }
        let scale = min(image.frame.width / size.width, image.frame.height / size.height)
        let shown = CGSize(width: size.width * scale, height: size.height * scale)
        return CGRect(x: image.frame.midX - shown.width / 2, y: image.frame.midY - shown.height / 2, width: shown.width, height: shown.height)
    }

    override func layoutNow() {
        let size = drawn.map { CGSize(width: min($0.width, bounds.width), height: min($0.height, bounds.height)) } ?? bounds.size
        clip.frame = bounds
        let resized = ring.frame != bounds
        ring.frame = bounds
        ring.path = ringPath(width: 0)
        image.frame = CGRect(
            x: ((bounds.width - size.width) / 2).rounded(), y: ((bounds.height - size.height) / 2).rounded(),
            width: size.width, height: size.height)
        if resized, let ringBegan, ring.animation(forKey: "ring") != nil { ring(from: ringBegan) }
    }

    /// The ring `width` wide, from the box's edge outward.
    private func ringPath(width: CGFloat) -> CGPath {
        let reach = width / 2
        return CGPath(roundedRect: bounds.insetBy(dx: -reach, dy: -reach), cornerWidth: radius + reach, cornerHeight: radius + reach, transform: nil)
    }

    /// Rings the box find-current, as Show in Chat lights the picture it brought into sight: the
    /// ring grows from nothing, holds, then shrinks away. While the picture is still `coming`, it
    /// waits for it, or for `pictureWontCome`, and then says it lit.
    func lightEdge(coming: Bool = false, then lit: @escaping () -> Void = {}) {
        waitingToRing = lit
        lightings += 1
        guard coming, picture == nil else { return ringWaiting() }
        // A picture that doesn't come by the time Show in Chat gives up never rings.
        let lighting = lightings
        DispatchQueue.main.asyncAfter(deadline: .now() + Finding.giveUpAfter) { [weak self] in
            guard let self, self.lightings == lighting else { return }
            self.waitingToRing = nil
        }
    }

    /// Another picture is lit instead: what waited for this one to ring doesn't anymore.
    func forgetLighting() {
        waitingToRing = nil
        lightings += 1
    }

    /// The picture that a ring waits for isn't coming: the box rings as it is.
    func pictureWontCome() { ringWaiting() }

    private func ringWaiting() {
        guard let lit = waitingToRing else { return }
        waitingToRing = nil
        ring(from: ring.convertTime(CACurrentMediaTime(), from: nil))
        lit()
    }

    private func ring(from began: CFTimeInterval) {
        ringBegan = began
        let whole = Self.ringGrows + RevealLight.hold + RevealLight.fade
        let times = [0, Self.ringGrows / whole, (Self.ringGrows + RevealLight.hold) / whole, 1].map { NSNumber(value: $0) }
        let widths = [0, Self.ringWidth, Self.ringWidth, 0]
        let width = CAKeyframeAnimation(keyPath: "lineWidth")
        width.values = widths
        let path = CAKeyframeAnimation(keyPath: "path")
        path.values = widths.map { ringPath(width: $0) }
        let ringing = CAAnimationGroup()
        ringing.animations = [width, path].map { keyframes in
            keyframes.keyTimes = times
            keyframes.timingFunctions = Array(repeating: CAMediaTimingFunction(name: .easeInEaseOut), count: 3)
            return keyframes
        }
        ringing.duration = whole
        ringing.beginTime = began
        ring.add(ringing, forKey: "ring")
    }

    /// Takes the ring away, and lets go of what waited for it.
    func unlightEdge() {
        ring.removeAnimation(forKey: "ring")
        ringBegan = nil
        let lit = waitingToRing
        waitingToRing = nil
        lit?()
    }

    override func paint(_ layer: CALayer) {
        if clip.superlayer !== layer { layer.addSublayer(clip) }
        if ring.superlayer !== layer { layer.addSublayer(ring) }
        image.contents = picture
        image.opacity = Float(lit ? (Platform.isDark ? Opacity.litPicture.dark : Opacity.litPicture.light) : 1)
        layer.backgroundColor = resolved(picture == nil ? backdrop : tile)
        layer.cornerRadius = radius
        layer.cornerCurve = .continuous
        layer.masksToBounds = false
        clip.cornerRadius = radius
        clip.cornerCurve = .continuous
        layer.borderColor = resolved(edge)
        layer.borderWidth = 1
        ring.strokeColor = resolved(Theme.findCurrent)
    }
}

/// Lucide's loader, turning, as `Spinner` is: for the views the transcript draws itself.
final class SpinnerView: LayerView {
    /// Drawn smaller in its square, as `Spinner` is, to look as large as the symbols it stands in for.
    private static let fill: CGFloat = 0.85

    private let loader = CAShapeLayer()
    private let side: CGFloat
    var tint: PlatformColor = Theme.mutedForeground { didSet { repaint() } }

    init(size: IconSize) {
        side = (PlatformImage.symbolSide(size) * Self.fill).rounded()
        super.init(frame: .zero)
        loader.path = PlatformImage.symbolPath(.loader, side: side)
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override var isHidden: Bool {
        didSet { turn() }
    }

    #if os(macOS)
    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        turn()
    }
    #else
    override func didMoveToWindow() {
        super.didMoveToWindow()
        turn()
    }
    #endif

    override func layoutNow() {
        loader.bounds = CGRect(x: 0, y: 0, width: side, height: side)
        loader.position = CGPoint(x: bounds.midX, y: bounds.midY)
    }

    override func paint(_ layer: CALayer) {
        if loader.superlayer !== layer { layer.addSublayer(loader) }
        loader.fillColor = resolved(tint)
        turn()
    }

    private func turn() {
        guard !isHidden, window != nil else { return loader.removeAnimation(forKey: "turn") }
        guard loader.animation(forKey: "turn") == nil else { return }
        let turn = CABasicAnimation(keyPath: "transform.rotation.z")
        turn.fromValue = 0
        turn.toValue = CGFloat.pi * 2
        turn.duration = 1.2
        turn.repeatCount = .infinity
        loader.add(turn, forKey: "turn")
    }
}

/// How much of something has arrived, as a ring that fills clockwise from the top.
final class ProgressRingView: LayerView {
    private static let line: CGFloat = 2
    private let track = CAShapeLayer()
    private let arc: CAShapeLayer = {
        let arc = CAShapeLayer()
        arc.strokeEnd = 0
        return arc
    }()

    /// Grows smoothly but goes back at once, so a ring shown again does not unwind.
    var fraction: Double = 0 {
        didSet {
            CATransaction.begin()
            CATransaction.setDisableActions(fraction < oldValue)
            arc.strokeEnd = min(max(fraction, 0), 1)
            CATransaction.commit()
        }
    }

    override func layoutNow() {
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        let side = min(bounds.width, bounds.height) - Self.line
        let circle = CGRect(x: (bounds.width - side) / 2, y: (bounds.height - side) / 2, width: side, height: side)
        var fromTop = CGAffineTransform(translationX: circle.midX, y: circle.midY).rotated(by: -.pi / 2)
        fromTop = fromTop.translatedBy(x: -circle.midX, y: -circle.midY)
        let path = CGPath(ellipseIn: circle, transform: &fromTop)
        for layer in [track, arc] {
            layer.frame = bounds
            layer.path = path
        }
        CATransaction.commit()
    }

    override func paint(_ layer: CALayer) {
        for ring in [track, arc] where ring.superlayer !== layer {
            ring.fillColor = nil
            ring.lineWidth = Self.line
            ring.lineCap = .round
            layer.addSublayer(ring)
        }
        track.strokeColor = resolved(Theme.mutedStrongestForeground)
        arc.strokeColor = resolved(Theme.foreground)
    }
}

/// Symbols drawn in a colour that follows the appearance.
/// The gateway's symbol in a line of text, centred on the line's capitals, and a pin after it for
/// what is pinned to one of the gateway's accounts.
enum GatewayMark {
    /// What the symbol stands from the words before it beyond a space.
    static let gap: CGFloat = 1
    /// What the pin stands from the gateway's symbol.
    static let pinGap: CGFloat = 2

    /// The symbol's size beside words of `fontSize`, or a step smaller than `icon`, an icon beside it.
    static func size(for fontSize: CGFloat, beside icon: IconSize? = nil) -> IconSize {
        guard let icon else { return fontSize <= 12.5 ? .xxs : fontSize <= 15 ? .xs : .sm }
        return IconSize.allCases.last { $0.rawValue < icon.rawValue } ?? icon
    }

    /// The symbol after `line`'s words, a space and `gap` from them, a step smaller than `size`
    /// where it goes with an icon beside it.
    static func append(to line: NSMutableAttributedString, font: PlatformFont, color: PlatformColor, size: IconSize? = nil, pinned: Bool = false) {
        if line.length > 0 {
            line.append(NSAttributedString(string: " ", attributes: [.font: font, .kern: gap]))
        }
        line.append(attachment(font: font, color: color, size: size, pinned: pinned))
    }

    static func attachment(font: PlatformFont, color: PlatformColor, size: IconSize? = nil, pinned: Bool = false) -> NSAttributedString {
        let side = self.size(for: font.pointSize, beside: size)
        let mark = NSMutableAttributedString(attributedString: symbol(.waypoints, font: font, color: color, size: side))
        guard pinned else { return mark }
        mark.addAttribute(.kern, value: pinGap, range: NSRange(location: 0, length: mark.length))
        mark.append(symbol(.pin, font: font, color: color, size: side))
        return mark
    }

    private static func symbol(_ name: Symbol, font: PlatformFont, color: PlatformColor, size: IconSize) -> NSAttributedString {
        let image = TintedSymbol.image(name, size: size, color: color)
        let attachment = NSTextAttachment()
        attachment.image = image
        attachment.bounds = CGRect(x: 0, y: ((font.capHeight - image.size.height) / 2).rounded(), width: image.size.width, height: image.size.height)
        return NSAttributedString(attachment: attachment)
    }
}

enum TintedSymbol {
    private static let cache = OSAllocatedUnfairLock<[String: PlatformImage]>(uncheckedState: [:])

    static func image(_ name: Symbol, size: IconSize, color: PlatformColor) -> PlatformImage {
        image(name, side: PlatformImage.symbolSide(size), color: color)
    }

    static func image(_ name: Symbol, side: CGFloat, color: PlatformColor) -> PlatformImage {
        let key = "\(name.rawValue)/\(side)/\(ObjectIdentifier(color).hashValue)"
        if let cached = cache.withLockUnchecked({ $0[key] }) { return cached }
        let symbol = PlatformImage.symbol(name, side: side)
        guard !name.colored else { return symbol }
        #if os(macOS)
        let tinted = NSImage(size: symbol.size, flipped: false) { rect in
            symbol.draw(in: rect)
            color.set()
            rect.fill(using: .sourceAtop)
            return true
        }
        #else
        let tinted = symbol.withTintColor(color, renderingMode: .alwaysOriginal)
        #endif
        cache.withLockUnchecked { $0[key] = tinted }
        return tinted
    }

    /// Draws the symbol in the middle of `rect`.
    static func draw(_ name: Symbol, size: IconSize, color: PlatformColor, in rect: CGRect) {
        draw(name, side: PlatformImage.symbolSide(size), color: color, in: rect)
    }

    static func draw(_ name: Symbol, side: CGFloat, color: PlatformColor, in rect: CGRect) {
        let image = image(name, side: side, color: color)
        let origin = CGPoint(x: (rect.midX - image.size.width / 2).rounded(), y: (rect.midY - image.size.height / 2).rounded())
        let frame = CGRect(origin: origin, size: image.size)
        image.drawUpright(in: frame)
        guard name == .openCode else { return }
        let opacity = Platform.isDark ? Opacity.opencodeFill.dark : Opacity.opencodeFill.light
        Self.image(.openCodeFill, side: side, color: color).drawUpright(in: frame, opacity: opacity)
    }
}

extension PlatformImage {
    /// Draws the image the right way up in a flipped view.
    func drawUpright(in frame: CGRect, opacity: CGFloat = 1) {
        #if os(macOS)
        draw(in: frame, from: .zero, operation: .sourceOver, fraction: opacity, respectFlipped: true, hints: nil)
        #else
        draw(in: frame, blendMode: .normal, alpha: opacity)
        #endif
    }
}

/// A label drawn on one line with what finding in the thread found in it lit, as in a row's text.
enum FoundLabel {
    static func draw(_ text: NSAttributedString, found: [FoundRange], in rect: CGRect) {
        guard !found.isEmpty else { return text.drawTruncated(in: rect) }
        let shown = NSMutableAttributedString(attributedString: text)
        let width = { (end: Int) in text.attributedSubstring(from: NSRange(location: 0, length: end)).size().width }
        for (range, current) in found where NSMaxRange(range) <= text.length {
            let left = max(rect.minX, rect.minX + width(range.location) - 1)
            let right = min(rect.maxX, rect.minX + width(NSMaxRange(range)) + 1)
            guard right > left, let font = text.attribute(.font, at: range.location, effectiveRange: nil) as? PlatformFont else { continue }
            (current ? Theme.findCurrent : Theme.findMatch).setFill()
            let box = CGRect(x: left, y: rect.minY - 1, width: right - left, height: ceil(font.ascender - font.descender) + 2)
            RoundedBox.fill(box, radius: Radius.xs)
            if current { shown.addAttribute(.foregroundColor, value: Theme.findCurrentForeground, range: range) }
        }
        shown.drawTruncated(in: rect)
    }
}

/// The lines added and removed, as they are written everywhere: `+12 −3`.
enum LineCountText {
    static let font = PlatformFont.uiDigits(.xs, weight: .medium)

    static func text(added: Int, removed: Int) -> NSAttributedString {
        let text = NSMutableAttributedString(string: "+\(added)", attributes: [.font: font, .foregroundColor: Theme.success])
        text.append(NSAttributedString(string: " −\(removed)", attributes: [.font: font, .foregroundColor: Theme.destructive]))
        return text
    }

    /// What a file whose lines git doesn't count, as an image's, says instead: how it changed, in
    /// the colour of its counts.
    static func change(_ change: String) -> NSAttributedString {
        let color: PlatformColor =
            switch change {
            case "added": Theme.success
            case "deleted": Theme.destructive
            case "modified": Theme.warning
            default: Theme.mutedStrongerForeground
            }
        return NSAttributedString(string: change == "added" ? "New" : change.capitalized, attributes: [.font: font, .foregroundColor: color])
    }
}

extension NSAttributedString {
    /// Draws one line in the rectangle, cut short where it doesn't fit.
    func drawTruncated(in rect: CGRect) {
        #if os(macOS)
        draw(with: rect, options: [.usesLineFragmentOrigin, .truncatesLastVisibleLine])
        #else
        draw(with: rect, options: [.usesLineFragmentOrigin, .truncatesLastVisibleLine], context: nil)
        #endif
    }

    /// How large the text is when it wraps at `width`.
    func bounds(width: CGFloat) -> CGRect {
        let size = CGSize(width: width, height: CGFloat.greatestFiniteMagnitude)
        #if os(macOS)
        return boundingRect(with: size, options: [.usesLineFragmentOrigin, .usesFontLeading])
        #else
        return boundingRect(with: size, options: [.usesLineFragmentOrigin, .usesFontLeading], context: nil)
        #endif
    }

    /// The narrowest whole width up to `width` that wraps it in no more lines than `width` does,
    /// so that its lines come out about as long as each other, as CSS's `text-wrap: balance`.
    func balancedWidth(within width: CGFloat) -> CGFloat {
        let height = bounds(width: width).height
        guard bounds(width: .greatestFiniteMagnitude).height < height else { return width }
        let longest = string.unbreakableRanges.map { attributedSubstring(from: NSRange($0, in: string)).size().width }.max() ?? 0
        return TextBalance.narrowest(from: longest, to: width) { bounds(width: $0).height <= height }
    }
}
