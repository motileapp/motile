import QuartzCore

#if os(macOS)
import AppKit
#else
import UIKit
#endif

/// What the links canvas's view shares on both systems: it paints each frame's scene on a layer
/// of its own, whose drawing Core Animation does off the main thread, and keeps the model told of
/// its size and appearance. `LinksCanvasView` adds the pointer, the fingers and the keys.
class LinksSurface: PlatformView {
    weak var model: LinksCanvasModel?
    private let sceneLayer = LinksSceneLayer()
    /// The elements assistive technologies were last given, made again when the frame's change.
    var builtElements: [AnyObject]?

    override init(frame: CGRect) {
        super.init(frame: frame)
        #if os(macOS)
        wantsLayer = true
        layer?.addSublayer(sceneLayer)
        #else
        layer.addSublayer(sceneLayer)
        isMultipleTouchEnabled = true
        registerForTraitChanges([UITraitUserInterfaceStyle.self, UITraitDisplayScale.self]) { (view: Self, _: UITraitCollection) in
            view.tellSize()
        }
        #endif
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    #if os(macOS)
    override var isFlipped: Bool { true }

    override func layout() {
        super.layout()
        placeScene()
    }

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        tellSize()
    }

    override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        placeScene()
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        placeScene()
        attachment()
    }

    private var screenScale: CGFloat { window?.backingScaleFactor ?? 2 }
    #else
    override func layoutSubviews() {
        super.layoutSubviews()
        placeScene()
    }

    override func didMoveToWindow() {
        super.didMoveToWindow()
        placeScene()
        attachment()
    }

    private var screenScale: CGFloat { traitCollection.displayScale > 0 ? traitCollection.displayScale : 3 }
    #endif

    /// Cuts the view to a card's rounded corners and draws the card's line around it, which a
    /// SwiftUI clip and line over the view of the system's don't keep in step with it.
    func round(_ radius: CGFloat) {
        #if os(macOS)
        guard let layer else { return }
        #endif
        layer.cornerRadius = radius
        layer.cornerCurve = .continuous
        layer.masksToBounds = radius > 0
        layer.borderWidth = radius > 0 ? 1 : 0
        paintBorder()
    }

    private func paintBorder() {
        #if os(macOS)
        effectiveAppearance.performAsCurrentDrawingAppearance { layer?.borderColor = Theme.borderCard.cgColor }
        #else
        layer.borderColor = Theme.borderCard.resolvedColor(with: traitCollection).cgColor
        #endif
    }

    /// Frames go to the view while it is on screen.
    func attachment() {
        guard let canvas = self as? LinksCanvasView, let model else { return }
        guard window != nil else { return model.detach(canvas) }
        model.attach(canvas)
        tellSize()
    }

    private func placeScene() {
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        sceneLayer.frame = bounds
        sceneLayer.contentsScale = screenScale
        CATransaction.commit()
        tellSize()
    }

    private func tellSize() {
        paintBorder()
        sceneLayer.dark = drawsDark
        sceneLayer.setNeedsDisplay()
        guard bounds.width > 0, bounds.height > 0 else { return }
        model?.set(size: bounds.size, scale: screenScale, dark: drawsDark)
    }

    /// Paints the scene on the next frame the screen shows.
    func show(_ scene: CanvasScene) {
        sceneLayer.scene = scene
    }

    /// The scene the view paints now.
    var shownScene: CanvasScene? { sceneLayer.scene }

    /// The frame's elements changed: assistive technologies are given new ones, told when the
    /// cards or links they are of did.
    func elementsChanged(named: Bool) {
        builtElements = nil
        guard named else { return }
        #if os(macOS)
        NSAccessibility.post(element: self, notification: .layoutChanged)
        #else
        UIAccessibility.post(notification: .layoutChanged, argument: nil)
        #endif
    }
}

/// The scene, painted with Core Graphics in the canvas's points with y running down, its
/// drawing done off the main thread.
final class LinksSceneLayer: CALayer {
    var scene: CanvasScene? {
        didSet { setNeedsDisplay() }
    }
    var dark = true

    override init() {
        super.init()
        drawsAsynchronously = true
        isOpaque = false
        needsDisplayOnBoundsChange = true
    }

    override init(layer: Any) {
        super.init(layer: layer)
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override func action(forKey event: String) -> CAAction? { nil }

    override func draw(in context: CGContext) {
        guard let scene else { return }
        if context.ctm.d > 0 {
            context.translateBy(x: 0, y: bounds.height)
            context.scaleBy(x: 1, y: -1)
        }
        CanvasPainter.paint(scene, in: context, palette: CanvasPalette(surface: .background, dark: dark))
    }
}
