import CoreGraphics
import CoreText
import Foundation

#if os(macOS)
import AppKit
#else
import UIKit
#endif

/// The colours a scene is painted in: its tokens in one appearance, on the surface it lies on,
/// with `current` the colour of the text around it.
final class CanvasPalette {
    let surface: Surface
    let dark: Bool
    let current: PlatformColor
    private var resolved: [CanvasColor: CGColor] = [:]

    init(surface: Surface = .background, dark: Bool, current: PlatformColor = Theme.foreground) {
        self.surface = surface
        self.dark = dark
        self.current = current
    }

    /// The colour, its alpha multiplied by `opacity`.
    func color(_ color: CanvasColor, opacity: CGFloat = 1) -> CGColor {
        let base = resolved[color] ?? resolve(color)
        resolved[color] = base
        return base.copy(alpha: base.alpha * min(max(opacity, 0), 1)) ?? base
    }

    private func resolve(_ color: CanvasColor) -> CGColor {
        Theme.resolved(color.platform(on: surface, current: current), dark: dark).cgColor
    }
}

/// Paints scenes with Core Graphics, as the core's reference painter does, into a context whose
/// origin is the scene's top left corner and whose y grows down, in points.
enum CanvasPainter {
    private static let sRGB = CGColorSpace(name: CGColorSpace.sRGB) ?? CGColorSpaceCreateDeviceRGB()

    /// The scene's items in order, with the hit `lit` lit: its items just before `items[at]`.
    static func paint(_ scene: CanvasScene, in context: CGContext, palette: CanvasPalette, lit: Int? = nil) {
        context.saveGState()
        defer { context.restoreGState() }
        context.setShouldAntialias(true)
        context.setAllowsAntialiasing(true)
        context.setShouldSmoothFonts(false)
        if let grid = scene.grid { dots(grid, size: scene.size, in: context, palette: palette) }
        let hit = lit.flatMap { scene.hits.indices.contains($0) ? scene.hits[$0] : nil }
        for (index, item) in scene.items.enumerated() {
            if let hit, hit.at == index { hit.lit.forEach { draw($0, in: context, palette: palette) } }
            draw(item, in: context, palette: palette)
        }
        guard let hit, hit.at >= scene.items.count else { return }
        hit.lit.forEach { draw($0, in: context, palette: palette) }
    }

    private static func draw(_ item: CanvasItem, in context: CGContext, palette: CanvasPalette) {
        switch item {
        case .shape(let path, let paint): shape(path, paint: paint, in: context, palette: palette)
        case .text(let text): self.text(text, in: context, palette: palette)
        case .icon(let path, let color, let opacity):
            context.setFillColor(palette.color(color, opacity: opacity))
            context.addPath(path)
            context.fillPath(using: .winding)
        }
    }

    /// Every dot of the grid inside the scene, filled as one path.
    private static func dots(_ grid: CanvasGrid, size: CGSize, in context: CGContext, palette: CanvasPalette) {
        guard grid.spacing >= 1, grid.r > 0 else { return }
        let path = CGMutablePath()
        let side = grid.r * 2
        var y = grid.y
        while y <= size.height + grid.r {
            var x = grid.x
            while x <= size.width + grid.r {
                path.addEllipse(in: CGRect(x: x - grid.r, y: y - grid.r, width: side, height: side))
                x += grid.spacing
            }
            y += grid.spacing
        }
        context.setFillColor(palette.color(grid.color, opacity: grid.opacity))
        context.addPath(path)
        context.fillPath()
    }

    private static func shape(_ path: CGPath, paint: CanvasPaint, in context: CGContext, palette: CanvasPalette) {
        if let gradient = paint.gradient {
            if let shadow = paint.shadow { cast(shadow, of: path, color: .current, opacity: paint.opacity, in: context, palette: palette) }
            fill(path, with: gradient, opacity: paint.opacity, in: context, palette: palette)
        } else if let fill = paint.fill {
            context.saveGState()
            if let shadow = paint.shadow { setShadow(shadow, opacity: paint.opacity, in: context, palette: palette) }
            context.setFillColor(palette.color(fill, opacity: paint.fillOpacity * paint.opacity))
            context.addPath(path)
            context.fillPath(using: .winding)
            context.restoreGState()
        }
        guard let stroke = paint.stroke else { return }
        context.setStrokeColor(palette.color(stroke.color, opacity: paint.opacity))
        context.setLineWidth(stroke.width)
        context.setLineCap(stroke.cap)
        context.setLineJoin(stroke.join)
        context.setMiterLimit(4)
        context.setLineDash(phase: stroke.dash.isEmpty ? 0 : stroke.dashOffset, lengths: stroke.dash)
        context.addPath(path)
        context.strokePath()
        context.setLineDash(phase: 0, lengths: [])
    }

    /// A shadow's offset and blur are in the device's pixels, whatever the context's matrix, so
    /// they are scaled to it, and turned where the device's y runs the other way.
    private static func setShadow(_ shadow: CanvasShadow, opacity: CGFloat, in context: CGContext, palette: CanvasPalette) {
        let device = context.userSpaceToDeviceSpaceTransform
        let scale = abs(device.d)
        context.setShadow(
            offset: CGSize(width: 0, height: shadow.y * device.d), blur: shadow.blur * scale,
            color: palette.color(shadow.color, opacity: shadow.opacity * opacity))
    }

    /// The shadow alone, under what a gradient then paints over it.
    private static func cast(_ shadow: CanvasShadow, of path: CGPath, color: CanvasColor, opacity: CGFloat, in context: CGContext, palette: CanvasPalette) {
        context.saveGState()
        defer { context.restoreGState() }
        setShadow(shadow, opacity: opacity, in: context, palette: palette)
        context.setFillColor(palette.color(color, opacity: opacity))
        context.addPath(path)
        context.fillPath(using: .winding)
    }

    private static func fill(_ path: CGPath, with gradient: CanvasGradient, opacity: CGFloat, in context: CGContext, palette: CanvasPalette) {
        let colors = gradient.stops.map { palette.color($0.color, opacity: $0.opacity * opacity) }
        let locations = gradient.stops.map(\.at)
        guard let shading = CGGradient(colorsSpace: sRGB, colors: colors as CFArray, locations: locations) else { return }
        context.saveGState()
        defer { context.restoreGState() }
        context.addPath(path)
        context.clip(using: .winding)
        context.drawLinearGradient(shading, start: gradient.start, end: gradient.end, options: [.drawsBeforeStartLocation, .drawsAfterEndLocation])
    }

    private static func text(_ text: CanvasText, in context: CGContext, palette: CanvasPalette) {
        context.saveGState()
        defer { context.restoreGState() }
        context.setFillColor(palette.color(text.color, opacity: text.opacity))
        context.textMatrix = CGAffineTransform(scaleX: 1, y: -1)
        context.textPosition = text.origin
        guard let dots = text.dots else { return CTLineDraw(text.line, context) }
        for run in CTLineGetGlyphRuns(text.line) as? [CTRun] ?? [] {
            let dot = (CTRunGetAttributes(run) as NSDictionary)[CanvasText.dot] != nil
            context.setFillColor(palette.color(dot ? dots : text.color, opacity: text.opacity))
            CTRunDraw(run, context, CFRange())
        }
    }
}
