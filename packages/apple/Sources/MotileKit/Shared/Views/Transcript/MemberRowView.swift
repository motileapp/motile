import MotileShared
import SwiftUI

#if os(macOS)
import AppKit
#else
import UIKit
#endif

/// A member of a group chat, as the core's `member` row says, above what it says in its turn.
struct MemberLine {
    let botID: String
    let name: String
    let drawing: FaceDrawing
    let color: BotColor

    init(json: JSON) {
        botID = json.string("bot_id")
        name = json.string("name")
        drawing = FaceDrawing(json: json.object("drawing") ?? [:])
        color = BotColor(rawValue: json.string("color").replacingOccurrences(of: "bot-", with: "")) ?? .blue
    }
}

/// A chat's reply drawn as a bubble, as the core's `bubble` says. In a group chat the `member`'s
/// name tops the first bubble of its run and its face stands beside the last.
struct ChatBubble {
    let member: MemberLine?
    let first: Bool
    let last: Bool
    /// Right under a line across the chat, which keeps its own room.
    let underLine: Bool
    /// Right under work of its own speaker's, as an agent it started.
    let afterWork: Bool

    init(json: JSON) {
        member = json.object("member").map(MemberLine.init(json:))
        first = json.bool("first")
        last = json.bool("last")
        underLine = json.bool("under_line")
        afterWork = json.bool("after_work")
    }

    /// The room above it: a little within a run of one speaker's or under its work, more where
    /// another speaks, and none under a line.
    var above: CGFloat { underLine ? 0 : first && !afterWork ? ProseRowView.speakerGap : ProseRowView.runGap }

    /// The room left of a group chat's bubbles, where the faces stand.
    static let facesColumn = faceSide + faceGap
    static let faceSide = scaled(26)
    static let faceGap = scaled(6)
    /// What a bubble leaves of the column beside it, so that a long reply still reads as one side's.
    #if os(iOS)
    static let besides: CGFloat = 0
    #else
    static let besides: CGFloat = 48
    #endif

    static let nameFont = PlatformFont.ui(.sm, weight: .semibold)
    static let nameHeight = ceil(nameFont.ascender - nameFont.descender + nameFont.leading)
    /// Where `NameLineView` draws the name's baseline, from its top.
    static let nameBaseline = nameFont.ascender.rounded()
    /// The name's letters are as far from the bubble's top as the text's would be.
    static let nameTop = ChatText.onPixels(ChatText.inkPadding - (nameBaseline - ChatText.inkHeight(nameFont)), .up)
    /// The name's baseline is a line above the text's first.
    private static let nameToText = nameBaseline + ChatText.belowBaseline

    var showsName: Bool { first && member != nil }
    var showsFace: Bool { last && member != nil }

    /// Where the bubble's text and its member's name go in a column `width` wide: the bubble takes
    /// the whole column on a phone and nearly all of it on a computer, and hugs shorter text.
    struct Fit {
        let innerWidth: CGFloat
        /// What the text is laid out in: as wide as the bubble, or the little wider its last
        /// letters' advance needs.
        let textWidth: CGFloat
        let textTop: CGFloat
        let height: CGFloat

        init(_ bubble: ChatBubble, text: NSAttributedString, width: CGFloat, textHeight: (CGFloat) -> CGFloat) {
            let widest = max(0, width - ChatBubble.besides - BubbleFit.padding * 2)
            let name = bubble.showsName ? NSAttributedString(string: bubble.member?.name ?? "", attributes: [.font: ChatBubble.nameFont]).size().width : 0
            let measured = TextMeasure.widths(of: text, wrappingAt: widest)
            innerWidth = min(widest, max(measured.ink, ceil(name), 12))
            textWidth = max(innerWidth, measured.advance)
            textTop = bubble.showsName ? ChatText.onPixels(ChatBubble.nameTop + ChatBubble.nameToText) : ChatText.top
            height = textTop + textHeight(textWidth) + ChatText.bottom
        }
    }
}

/// Who of a group chat answers from here: its face, a little smaller, in the column of the faces,
/// centred on its name, and its name in its colour as high as its first bubble's will be. That bubble takes its
/// place, and the face and the name move to theirs on it, the name only across.
final class MemberRowView: RowView {
    /// Where the face and the name's baseline start are, in the transcript's document or in a row.
    struct Marks {
        var face: CGRect?
        var name: CGPoint?

        func offsetBy(dx: CGFloat, dy: CGFloat) -> Marks {
            Marks(face: face?.offsetBy(dx: dx, dy: dy), name: name.map { CGPoint(x: $0.x + dx, y: $0.y + dy) })
        }
    }

    private static let nameY = ProseRowView.speakerGap + ChatBubble.nameTop
    /// The middle of the name's letters, which the face is centred on, as `levelWithFirstLine`
    /// centres an icon.
    private static let middle = nameY + (ChatBubble.nameFont.ascender - ChatBubble.nameFont.descender) / 2

    static let height = (middle + scaled(11) + 2).rounded()
    /// Smaller than a bubble's, to suit the name alone; it grows to that as the bubble comes.
    private static let faceSide = scaled(20)

    private let face = BotFaceView()
    private let name = NameLineView()

    override init(frame: CGRect) {
        super.init(frame: frame)
        addSubview(face)
        addSubview(name)
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override func configure(_ row: RowModel) {
        super.configure(row)
        guard case .member(let member) = row.kind else { return }
        face.show(member.drawing, color: member.color)
        name.name = member.name
        name.color = Theme.named(member.color.token) ?? Theme.foreground
    }

    /// Where its face and its name are, in its superview.
    var marks: Marks {
        Marks(face: face.frame, name: CGPoint(x: name.frame.minX, y: name.frame.minY + ChatBubble.nameBaseline))
            .offsetBy(dx: frame.minX, dy: frame.minY)
    }

    override func layout(width: CGFloat) -> CGFloat {
        let side = Self.faceSide
        let x = -ChatBubble.facesColumn + ((ChatBubble.faceSide - side) / 2).rounded()
        face.frame = CGRect(x: x, y: (Self.middle - side / 2).rounded(), width: side, height: side)
        name.frame = CGRect(x: 0, y: Self.nameY, width: width, height: ChatBubble.nameHeight)
        return Self.height
    }
}

/// A member's name atop its bubble: one line in its colour, cut short to fit, with its baseline
/// where `ChatBubble` measures from.
final class NameLineView: FlippedView {
    var name = "" { didSet { redraw() } }
    var color = Theme.foreground { didSet { redraw() } }

    override init(frame: CGRect) {
        super.init(frame: frame)
        #if os(iOS)
        isUserInteractionEnabled = false
        isOpaque = false
        registerForTraitChanges([UITraitUserInterfaceStyle.self]) { (view: Self, _: UITraitCollection) in view.redraw() }
        #endif
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    #if os(macOS)
    override func hitTest(_ point: NSPoint) -> NSView? { nil }
    #endif

    override func draw(_ rect: CGRect) {
        guard let context = Platform.drawing, !name.isEmpty else { return }
        let attributes: [NSAttributedString.Key: Any] = [.font: ChatBubble.nameFont, .foregroundColor: color.drawn]
        let line = CTLineCreateWithAttributedString(NSAttributedString(string: name, attributes: attributes))
        let ellipsis = CTLineCreateWithAttributedString(NSAttributedString(string: "…", attributes: attributes))
        context.saveGState()
        context.textMatrix = CGAffineTransform(scaleX: 1, y: -1)
        context.textPosition = CGPoint(x: 0, y: ChatBubble.nameBaseline)
        CTLineDraw(CTLineCreateTruncatedLine(line, Double(bounds.width), .end, ellipsis) ?? line, context)
        context.restoreGState()
    }
}

/// A bot's face drawn in a layer, as `BotFace` draws it in SwiftUI.
final class BotFaceView: LayerView {
    private let shape = CAShapeLayer()
    private var drawing = FaceDrawing()
    private var color = BotColor.blue

    override init(frame: CGRect) {
        super.init(frame: frame)
        shape.fillColor = nil
        shape.lineCap = .round
        shape.lineJoin = .round
        #if os(macOS)
        layer?.addSublayer(shape)
        #else
        layer.addSublayer(shape)
        #endif
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    func show(_ drawing: FaceDrawing, color: BotColor) {
        self.drawing = drawing
        self.color = color
        repaint()
    }

    /// How far its drawing's lowest line stays above its bottom, at `side`.
    func inkBelow(side: CGFloat) -> CGFloat {
        let lineWidth = CGFloat(drawing.stroke) * side / CGFloat(drawing.size)
        return max(0, side - drawing.path(side: side).cgPath.boundingBoxOfPath.maxY - lineWidth / 2)
    }

    override func paint(_ layer: CALayer) {
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        let side = min(bounds.width, bounds.height)
        shape.frame = bounds
        shape.path = drawing.path(side: side).cgPath
        shape.lineWidth = CGFloat(drawing.stroke) * side / CGFloat(drawing.size)
        shape.strokeColor = resolved(Theme.named(color.token) ?? Theme.foreground)
        CATransaction.commit()
    }

    override func layoutNow() {
        repaint()
    }
}
