import SwiftUI

/// Something lifted to be moved to another place: its picture floats over its window on a lit,
/// shadowed light, shrinks a little as it lifts and grows back as it lands. It is moved straight
/// from the pointer's or the finger's events, never through SwiftUI, so it keeps up with them.
/// Every list that reorders lifts its items with it.
final class Lifted {
    static let scale: CGFloat = 0.95
    static let liftDuration: CFTimeInterval = 0.15
    static let landDuration: CFTimeInterval = 0.25

    private let holder: PlatformView
    private let content: PlatformView
    private let light = CALayer()
    #if os(macOS)
    private let window: NSWindow
    private let float: NSWindow
    #endif

    /// Floats `content` over `frame`, a rect of `window`, on `light` in `color`.
    init?(_ content: PlatformView, at frame: CGRect, in window: PlatformWindow, light shape: ReorderLight, color: PlatformColor) {
        self.content = content
        #if os(macOS)
        self.window = window
        float = NSWindow(contentRect: window.frame, styleMask: .borderless, backing: .buffered, defer: false)
        guard let overlay = float.contentView else { return nil }
        float.isOpaque = false
        float.backgroundColor = .clear
        float.hasShadow = false
        float.ignoresMouseEvents = true
        float.isReleasedWhenClosed = false
        float.animationBehavior = .none
        float.appearance = window.effectiveAppearance
        overlay.wantsLayer = true
        window.addChildWindow(float, ordered: .above)
        holder = NSView()
        holder.wantsLayer = true
        overlay.addSubview(holder)
        holder.frame = inOverlay(frame)
        #else
        holder = UIView(frame: frame)
        holder.isUserInteractionEnabled = false
        holder.accessibilityElementsHidden = true
        window.addSubview(holder)
        #endif
        drawLight(shape, color)
        content.frame = holder.bounds
        holder.addSubview(content)
        animate(scale: Self.scale, duration: Self.liftDuration)
    }

    /// Floats it with its origin at `origin` in the window, at once.
    func move(to origin: CGPoint) {
        #if os(macOS)
        holder.setFrameOrigin(inOverlay(CGRect(origin: origin, size: holder.frame.size)).origin)
        #else
        UIView.performWithoutAnimation { holder.center = center(at: origin) }
        #endif
    }

    /// Slides it to `origin` in the window, grows it back and puts out its light, then calls `landed`.
    func land(at origin: CGPoint, _ landed: @escaping () -> Void) {
        animate(scale: 1, duration: Self.landDuration)
        fade(light, duration: Self.landDuration)
        #if os(macOS)
        NSAnimationContext.runAnimationGroup { [self] context in
            context.duration = Self.landDuration
            context.timingFunction = CAMediaTimingFunction(name: .easeOut)
            holder.animator().setFrameOrigin(inOverlay(CGRect(origin: origin, size: holder.frame.size)).origin)
        } completionHandler: { landed() }
        #else
        UIView.animate(withDuration: Self.landDuration, delay: 0, options: [.curveEaseOut, .beginFromCurrentState]) { [self] in
            holder.center = center(at: origin)
        } completion: { _ in landed() }
        #endif
    }

    deinit {
        remove()
    }

    func remove() {
        #if os(macOS)
        window.removeChildWindow(float)
        float.orderOut(nil)
        #else
        holder.removeFromSuperview()
        #endif
    }

    private func drawLight(_ shape: ReorderLight, _ color: PlatformColor) {
        let size = holder.bounds.size
        let inset = shape.inset
        #if os(macOS)
        let top = inset.bottom
        let down = -ShadowSize.md.down
        #else
        let top = inset.top
        let down = ShadowSize.md.down
        #endif
        light.frame = CGRect(x: inset.leading, y: top, width: size.width - inset.leading - inset.trailing, height: size.height - inset.top - inset.bottom)
        light.cornerRadius = shape.radius
        light.cornerCurve = .continuous
        light.shadowOpacity = 1
        light.shadowRadius = ShadowSize.md.radius
        light.shadowOffset = CGSize(width: 0, height: down)
        light.shadowPath = CGPath(roundedRect: light.bounds, cornerWidth: shape.radius, cornerHeight: shape.radius, transform: nil)
        #if os(macOS)
        let lightView = NSView(frame: holder.bounds)
        lightView.layer = CALayer()
        lightView.wantsLayer = true
        lightView.layer?.addSublayer(light)
        holder.addSubview(lightView)
        holder.effectiveAppearance.performAsCurrentDrawingAppearance { [light] in
            light.backgroundColor = color.cgColor
            light.shadowColor = Theme.thinned(Theme.shadow, .shadow).cgColor
        }
        #else
        light.backgroundColor = color.resolvedColor(with: holder.traitCollection).cgColor
        light.shadowColor = Theme.thinned(Theme.shadow, .shadow).resolvedColor(with: holder.traitCollection).cgColor
        holder.layer.addSublayer(light)
        #endif
    }

    /// Scales everything it shows to `scale` around its middle, from wherever it is on screen.
    private func animate(scale: CGFloat, duration: CFTimeInterval) {
        #if os(macOS)
        guard let layer = holder.layer else { return }
        let size = holder.bounds.size
        let middle = CGPoint(x: (0.5 - layer.anchorPoint.x) * size.width, y: (0.5 - layer.anchorPoint.y) * size.height)
        var transform = CATransform3DMakeTranslation(middle.x, middle.y, 0)
        transform = CATransform3DScale(transform, scale, scale, 1)
        transform = CATransform3DTranslate(transform, -middle.x, -middle.y, 0)
        Self.ease(layer, "sublayerTransform", to: NSValue(caTransform3D: transform), duration: duration)
        #else
        UIView.animate(withDuration: duration, delay: 0, options: [.curveEaseOut, .beginFromCurrentState]) { [holder] in
            holder.transform = CGAffineTransform(scaleX: scale, y: scale)
        }
        #endif
    }

    private func fade(_ layer: CALayer, duration: CFTimeInterval) {
        Self.ease(layer, "opacity", to: Float(0), duration: duration)
    }

    /// Eases the layer's `keyPath` to `value` from wherever it is on screen.
    private static func ease(_ layer: CALayer, _ keyPath: String, to value: Any, duration: CFTimeInterval) {
        let animation = CABasicAnimation(keyPath: keyPath)
        animation.fromValue = (layer.presentation() ?? layer).value(forKeyPath: keyPath)
        animation.toValue = value
        animation.duration = duration
        animation.timingFunction = CAMediaTimingFunction(name: .easeOut)
        layer.setValue(value, forKeyPath: keyPath)
        layer.add(animation, forKey: keyPath)
    }

    #if os(macOS)
    /// A rect of the window in the overlay.
    private func inOverlay(_ rect: CGRect) -> CGRect {
        guard let overlay = float.contentView else { return rect }
        return overlay.convert(float.convertFromScreen(window.convertToScreen(rect)), from: nil)
    }
    #else
    private func center(at origin: CGPoint) -> CGPoint {
        CGPoint(x: origin.x + holder.bounds.width / 2, y: origin.y + holder.bounds.height / 2)
    }
    #endif
}
