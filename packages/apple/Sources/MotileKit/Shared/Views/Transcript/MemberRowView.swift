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

/// The part of a chat message's bubble a row is, as the core's `bubble` says. Every row of a
/// message (its text, code, programs, pictures and files) is a part of one bubble: the first draws
/// its top, the last its bottom. In a group chat the `member`'s name tops the first bubble of its
/// run and its face stands beside the last.
struct ChatBubble {
    let member: MemberLine?
    let first: Bool
    let last: Bool
    /// Right under the time or a line across the chat, which keeps its own room.
    let underLine: Bool
    /// Right under work of its own speaker's, as an agent it started.
    let afterWork: Bool
    let joinsAbove: Bool
    let joinsBelow: Bool
    /// As wide as a bubble may be, rather than as wide as its text.
    let wide: Bool
    /// The part shows text, whose room is measured from its letters, not its line's box.
    let text: Bool

    init(json: JSON, text: Bool, underLine: Bool) {
        member = json.object("member").map(MemberLine.init(json:))
        first = json.bool("first")
        last = json.bool("last")
        self.underLine = underLine
        afterWork = json.bool("after_work")
        joinsAbove = json.bool("joins_above")
        joinsBelow = json.bool("joins_below")
        wide = json.bool("wide")
        self.text = text
    }

    /// The room above it, outside the bubble: a little within a run of one speaker's or under its
    /// work, more where another speaks, and none under a line or inside the bubble.
    var above: CGFloat {
        guard !joinsAbove, !underLine else { return 0 }
        return first && !afterWork ? ProseRowView.speakerGap : ProseRowView.runGap
    }

    /// The bubble's padding, and the room between the boxes and the text inside it.
    static let padding = BubbleFit.padding
    static let radius: CGFloat = 18
    /// The room above a box inside a bubble; text stands a paragraph from what is above it.
    static let between = padding
    /// From the top of the part to what it shows, inside the bubble.
    var top: CGFloat {
        if joinsAbove {
            return text ? Typesetter.paragraphGap : Self.between
        }
        guard showsName else { return text ? ChatText.top : Self.padding }
        return text ? ChatText.onPixels(Self.nameTop + Self.nameToText) : ChatText.onPixels(Self.nameTop + Self.nameBaseline + Self.nameBelow)
    }

    /// From what it shows to the bottom of the part, inside the bubble.
    var bottom: CGFloat {
        guard !joinsBelow else { return 0 }
        return text ? ChatText.bottom : Self.padding
    }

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
    /// From the name's baseline to a box under it.
    private static let nameBelow = scaled(10)

    var showsName: Bool { first && member != nil }
    var showsFace: Bool { last && member != nil }

    /// The widest a bubble's inside may be in a column `width` wide: the whole column on a phone
    /// and nearly all of it on a computer.
    static func widest(_ width: CGFloat) -> CGFloat {
        max(0, width - besides - padding * 2)
    }

    /// How wide a text part's inside is, and the text in it: as wide as its letters, up to the
    /// widest, or the widest when the bubble is `wide`.
    struct Fit {
        let innerWidth: CGFloat
        /// What the text is laid out in: as wide as the bubble, or the little wider its last
        /// letters' advance needs.
        let textWidth: CGFloat

        init(_ bubble: ChatBubble, text: NSAttributedString, widest: CGFloat) {
            guard !bubble.wide else {
                innerWidth = widest
                textWidth = widest
                return
            }
            let name = bubble.showsName ? NSAttributedString(string: bubble.member?.name ?? "", attributes: [.font: ChatBubble.nameFont]).size().width : 0
            let measured = TextMeasure.widths(of: text, wrappingAt: widest)
            innerWidth = min(widest, max(measured.ink, ceil(name), 12))
            textWidth = max(innerWidth, measured.advance)
        }
    }
}

/// A row's part of a chat message's bubble: its outline, open where the bubble goes on above or
/// below it, the member's name atop the first bubble of a run and its face beside the last.
final class BubbleChrome: FlippedView {
    private let clip = FlippedView()
    let outline = SurfaceView()
    let name = NameLineView()
    let face = BotFaceView()

    override init(frame: CGRect) {
        super.init(frame: frame)
        outline.stroke = Theme.border
        outline.radius = ChatBubble.radius
        #if os(macOS)
        clip.wantsLayer = true
        clip.layer?.masksToBounds = true
        #else
        clip.clipsToBounds = true
        isUserInteractionEnabled = false
        #endif
        clip.addSubview(outline)
        [clip, name, face].forEach { addSubview($0) }
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    #if os(macOS)
    override func hitTest(_ point: NSPoint) -> NSView? { nil }
    #endif

    func show(_ bubble: ChatBubble) {
        name.isHidden = !bubble.showsName
        face.isHidden = !bubble.showsFace
        guard let member = bubble.member else { return }
        name.name = member.name
        name.color = Theme.named(member.color.token) ?? Theme.foreground
        face.show(member.drawing, color: member.color)
    }

    /// Lays the part out: `box` is the bubble's part in the row, which reaches past the row's top
    /// and bottom where the bubble goes on, so that only its sides show there.
    func layout(_ bubble: ChatBubble, box: CGRect, row: CGRect) {
        frame = row
        let box = box.offsetBy(dx: -row.minX, dy: -row.minY)
        let reach = ChatBubble.radius + 1
        let top = bubble.joinsAbove ? 0 : box.minY
        let bottom = bubble.joinsBelow ? row.height : box.maxY
        clip.frame = CGRect(x: box.minX, y: top, width: box.width, height: max(0, bottom - top))
        let above = bubble.joinsAbove ? reach : 0
        outline.frame = CGRect(x: 0, y: -above, width: box.width, height: clip.frame.height + above + (bubble.joinsBelow ? reach : 0))
        Self.put(name, CGRect(x: box.minX + ChatBubble.padding, y: box.minY + ChatBubble.nameTop, width: max(0, box.width - ChatBubble.padding * 2), height: ChatBubble.nameHeight))
        let side = ChatBubble.faceSide
        let faceY = ChatText.onPixels(bottom - side + face.inkBelow(side: side) + 0.001, .down)
        Self.put(face, CGRect(x: box.minX - ChatBubble.facesColumn, y: faceY, width: side, height: side))
    }

    /// Places a view that may be on its way somewhere: on iOS its frame would take its move in.
    static func put(_ view: PlatformView, _ rect: CGRect) {
        #if os(iOS)
        view.bounds = CGRect(origin: .zero, size: rect.size)
        view.center = CGPoint(x: rect.midX, y: rect.midY)
        #else
        view.frame = rect
        #endif
    }

    /// Where a view was put, whatever move it is on.
    static func placed(_ view: PlatformView) -> CGRect {
        #if os(iOS)
        CGRect(x: view.center.x - view.bounds.width / 2, y: view.center.y - view.bounds.height / 2, width: view.bounds.width, height: view.bounds.height)
        #else
        view.frame
        #endif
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
