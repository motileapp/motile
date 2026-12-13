import CoreGraphics
import Foundation
import ImageIO
import UniformTypeIdentifiers

/// A face as the core draws it (crates/core's `bots::face`), on a square `size` units wide, y down:
/// an outline and two eyes, each stroked `stroke` wide with round caps and joins.
public struct FaceDrawing: Equatable, Sendable {
    public enum Segment: Equatable, Sendable {
        case move(CGPoint)
        case line(CGPoint)
        case quad(CGPoint, control: CGPoint)
        case cubic(CGPoint, control1: CGPoint, control2: CGPoint)
        case close
    }

    public struct Eye: Equatable, Sendable {
        public let x: Double
        public let top: Double
        public let bottom: Double
    }

    public var size = 24.0
    public var stroke = 2.0
    public var body: [Segment] = []
    public var eyes: [Eye] = []

    public init() {}

    /// The core's JSON of a drawing.
    public init(json: [String: Any]) {
        func number(_ object: [String: Any], _ key: String) -> Double { (object[key] as? NSNumber)?.doubleValue ?? 0 }
        size = (json["size"] as? NSNumber)?.doubleValue ?? 24
        stroke = (json["stroke"] as? NSNumber)?.doubleValue ?? 2
        body = ((json["body"] as? [[String: Any]]) ?? []).compactMap { segment in
            let point = CGPoint(x: number(segment, "x"), y: number(segment, "y"))
            switch segment["type"] as? String {
            case "move": return .move(point)
            case "line": return .line(point)
            case "quad": return .quad(point, control: CGPoint(x: number(segment, "x1"), y: number(segment, "y1")))
            case "cubic":
                return .cubic(
                    point, control1: CGPoint(x: number(segment, "x1"), y: number(segment, "y1")),
                    control2: CGPoint(x: number(segment, "x2"), y: number(segment, "y2")))
            case "close": return .close
            default: return nil
            }
        }
        eyes = ((json["eyes"] as? [[String: Any]]) ?? []).map { Eye(x: number($0, "x"), top: number($0, "top"), bottom: number($0, "bottom")) }
    }

    /// Where the eyes' middle is, down from the top, as a share of the face's height.
    public var eyesMiddle: Double {
        guard !eyes.isEmpty, size > 0 else { return 0.5 }
        return eyes.map { ($0.top + $0.bottom) / 2 }.reduce(0, +) / Double(eyes.count) / size
    }

    /// The outline in a square `side` points wide.
    public func outlinePath(side: CGFloat) -> CGPath {
        let scale = side / CGFloat(size)
        let at = { (point: CGPoint) in CGPoint(x: point.x * scale, y: point.y * scale) }
        let path = CGMutablePath()
        for segment in body {
            switch segment {
            case .move(let point): path.move(to: at(point))
            case .line(let point): path.addLine(to: at(point))
            case .quad(let point, let control): path.addQuadCurve(to: at(point), control: at(control))
            case .cubic(let point, let control1, let control2): path.addCurve(to: at(point), control1: at(control1), control2: at(control2))
            case .close: path.closeSubpath()
            }
        }
        return path
    }

    public func eyesCGPath(side: CGFloat) -> CGPath {
        let scale = side / CGFloat(size)
        let path = CGMutablePath()
        for eye in eyes {
            path.move(to: CGPoint(x: eye.x * scale, y: eye.top * scale))
            path.addLine(to: CGPoint(x: eye.x * scale, y: eye.bottom * scale))
        }
        return path
    }
}

/// A bot's picture as its notifications show it, the sender of a message: its face in its colour on
/// the app icon's dark gradient, which the system crops to a circle and marks with the app's icon.
public enum BotPicture {
    /// The app icon's gradient, top to bottom (apps/macos/Resources/AppIcon.icon).
    private static let top: UInt32 = 0x20222a
    private static let bottom = SharedTokens.background.dark
    /// How much of the picture's side the face's outline takes, its longer side, inside the circle
    /// the system crops.
    private static let faceShare: CGFloat = 0.58

    /// A PNG `side` pixels square, or nil if it couldn't be drawn.
    public static func png(_ drawing: FaceDrawing, color: String, side: Int = 256) -> Data? {
        guard !drawing.body.isEmpty, let image = image(drawing, color: color, side: side) else { return nil }
        let data = NSMutableData()
        guard let destination = CGImageDestinationCreateWithData(data, UTType.png.identifier as CFString, 1, nil) else { return nil }
        CGImageDestinationAddImage(destination, image, nil)
        return CGImageDestinationFinalize(destination) ? data as Data : nil
    }

    public static func image(_ drawing: FaceDrawing, color: String, side: Int) -> CGImage? {
        let space = CGColorSpace(name: CGColorSpace.sRGB) ?? CGColorSpaceCreateDeviceRGB()
        guard let context = CGContext(
            data: nil, width: side, height: side, bitsPerComponent: 8, bytesPerRow: 0, space: space,
            bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
        ) else { return nil }
        let full = CGFloat(side)
        // y down, as the drawing is.
        context.translateBy(x: 0, y: full)
        context.scaleBy(x: 1, y: -1)
        let colors = [cgColor(top), cgColor(bottom)] as CFArray
        if let gradient = CGGradient(colorsSpace: space, colors: colors, locations: [0, 1]) {
            context.drawLinearGradient(gradient, start: .zero, end: CGPoint(x: 0, y: full), options: [.drawsBeforeStartLocation, .drawsAfterEndLocation])
        }
        let tint = cgColor(tone(of: color))
        // Every shape as large, wherever on its grid it lies.
        let unit = drawing.outlinePath(side: 1).boundingBoxOfPath
        let faceSide = full * faceShare / max(unit.width, unit.height, .ulpOfOne)
        let outline = drawing.outlinePath(side: faceSide)
        let eyes = drawing.eyesCGPath(side: faceSide)
        // The outline in the circle's middle.
        let bounds = outline.boundingBoxOfPath
        context.translateBy(x: full / 2 - bounds.midX, y: full / 2 - bounds.midY)
        context.addPath(outline)
        context.addPath(eyes)
        context.setLineWidth(CGFloat(drawing.stroke) * faceSide / CGFloat(drawing.size))
        context.setLineCap(.round)
        context.setLineJoin(.round)
        context.setStrokeColor(tint)
        context.strokePath()
        return context.makeImage()
    }

    /// The colour a bot's face is drawn in on a dark background, by its name: "blue".
    static func tone(of color: String) -> UInt32 {
        switch color {
        case "brown": SharedTokens.botBrown.dark
        case "red": SharedTokens.botRed.dark
        case "orange": SharedTokens.botOrange.dark
        case "amber": SharedTokens.botAmber.dark
        case "green": SharedTokens.botGreen.dark
        case "teal": SharedTokens.botTeal.dark
        case "purple": SharedTokens.botPurple.dark
        case "pink": SharedTokens.botPink.dark
        case "gray": SharedTokens.botGray.dark
        default: SharedTokens.botBlue.dark
        }
    }

    private static func cgColor(_ hex: UInt32) -> CGColor {
        CGColor(
            srgbRed: CGFloat((hex >> 16) & 0xff) / 255, green: CGFloat((hex >> 8) & 0xff) / 255, blue: CGFloat(hex & 0xff) / 255, alpha: 1)
    }
}
