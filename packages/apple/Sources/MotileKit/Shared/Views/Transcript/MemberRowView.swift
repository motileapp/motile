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
    /// It works now and nothing of its turn shows yet.
    let working: Bool
    /// It had nothing to add, which its line says beside its name.
    let quiet: Bool
    /// Its turn's fold stands beside its name.
    let folds: Bool
    /// Its line stands alone, with no bubble under it: its face in its circle, the name centred on it.
    var alone: Bool { working || quiet || folds }

    static let quietNote = "Nothing to add"

    init(json: JSON) {
        botID = json.string("bot_id")
        working = json.bool("working")
        quiet = json.bool("quiet")
        folds = json.optionalString("at_name") != nil
        name = json.string("name")
        drawing = FaceDrawing(json: json.object("drawing") ?? [:])
        color = BotColor(rawValue: json.string("color").replacingOccurrences(of: "bot-", with: "")) ?? .blue
    }
}

/// The part of a chat message's bubble a row is, as the core's `bubble` says. Every row of a
/// message (its text, code, programs, pictures and files) is a part of one bubble: the first draws
/// its top, the last its bottom. In a group chat the `member`'s name tops the first bubble of its
/// run and the transcript stands its face beside the last.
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
    /// When the message was sent, which the last part of its bubble shows at its bottom end.
    let stamp: BubbleStamp?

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
        stamp = BubbleStamp(json.optionalDouble("at"))
    }

    /// The room above it, outside the bubble: a little within a run of one speaker's or under its
    /// work, more where another speaks, and none under a line or inside the bubble.
    var above: CGFloat {
        guard !joinsAbove, !underLine else { return 0 }
        return first && !afterWork ? ProseRowView.speakerGap : ProseRowView.runGap
    }

    /// The bubble's padding at its sides, and at its top and bottom.
    static let padding = BubbleFit.padding
    static let verticalPadding = BubbleFit.verticalPadding
    /// Half as tall as a bubble of one line, which is then a pill.
    static let radius = UserRowView.avatarSide / 2
    /// The room above a box inside a bubble; text stands a paragraph from what is above it.
    static let between = verticalPadding
    /// From the top of the part to what it shows, inside the bubble, which is `oneLine` of text.
    func top(oneLine: Bool) -> CGFloat {
        if joinsAbove {
            return text ? Typesetter.paragraphGap : Self.between
        }
        guard showsName else { return text ? ChatText.top(oneLine: oneLine) : Self.verticalPadding }
        return text ? ChatText.onPixels(Self.nameTop + Self.nameToText) : ChatText.onPixels(Self.nameTop + Self.nameBaseline + Self.nameBelow)
    }

    /// From what it shows to the bottom of the part, inside the bubble, without the room its time
    /// may add under it.
    func bottom(oneLine: Bool) -> CGFloat {
        guard !joinsBelow else { return 0 }
        return text ? ChatText.bottom(oneLine: oneLine) : Self.verticalPadding
    }

    /// The room the time adds under a part that isn't text, to stand clear of what it shows.
    var stampBelowBox: CGFloat { stamp == nil ? 0 : BubbleStamp.belowBox }

    /// The room left of a group chat's bubbles, where the faces stand in circles as tall as a
    /// bubble of one line.
    static let facesColumn = faceSide + faceGap
    static let faceSide = UserRowView.avatarSide
    static let faceGap = UserRowView.avatarGap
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
    static let nameTop = ChatText.onPixels(ChatText.inkPadding(oneLine: false) - (nameBaseline - ChatText.inkHeight(nameFont)), .up)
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
    /// widest, or the widest when the bubble is `wide`, and the room its time adds under it.
    struct Fit {
        let innerWidth: CGFloat
        /// What the text is laid out in: as wide as the bubble, or the little wider its last
        /// letters' advance needs.
        let textWidth: CGFloat
        let stampBelow: CGFloat
        /// Whether the bubble is this one line of text, its time beside it.
        let oneLine: Bool

        init(_ bubble: ChatBubble, text: NSAttributedString, widest: CGFloat) {
            var inner = widest
            var advance = widest
            if !bubble.wide {
                let name = bubble.showsName ? NSAttributedString(string: bubble.member?.name ?? "", attributes: [.font: ChatBubble.nameFont]).size().width : 0
                let measured = TextMeasure.widths(of: text, wrappingAt: widest)
                inner = min(widest, max(measured.ink, ceil(name), 12))
                advance = measured.advance
            }
            if let stamp = bubble.joinsBelow ? nil : bubble.stamp {
                let lastLineEnd = TextMeasure.lastLineEnd(of: text, wrappingAt: max(inner, advance))
                let fit = stamp.fit(lastLineEnd: lastLineEnd, inner: inner, widest: widest, grows: !bubble.wide)
                innerWidth = fit.inner
                textWidth = max(fit.inner, advance)
                stampBelow = fit.below
            } else {
                innerWidth = inner
                textWidth = max(inner, advance)
                stampBelow = 0
            }
            let alone = !bubble.joinsAbove && !bubble.joinsBelow && !bubble.showsName
            oneLine = alone && stampBelow == 0 && ChatText.isOneLine(text, width: textWidth)
        }
    }
}

/// When a chat's message was sent, at the bottom end of its bubble as a messenger shows it: on the
/// text's last line where that has room, or else on a line of its own under it.
struct BubbleStamp {
    static let font = Theme.smallFont
    /// Between the text's last word and the time.
    static let gap = scaled(10)
    /// The time's baseline stands as far over the bubble's bottom as the text's last line's.
    static func baselineAbove(oneLine: Bool) -> CGFloat { ChatText.inkPadding(oneLine: oneLine) }
    /// The room a line of its own adds under the text: a line of the text, so that it stands where the next one would.
    static let belowText = ChatText.lineHeight + ChatText.lineSpacing
    /// The room it adds under a box, so that it stands clear of it.
    static let belowBox = max(0, ChatText.onPixels(baselineAbove(oneLine: false) + font.ascender + scaled(6) - ChatBubble.verticalPadding, .up))

    let words: String
    /// From where its words start to where their last letter's ink ends, which lines up with the
    /// text's ink above it.
    let width: CGFloat
    /// The room the last letter leaves after its ink.
    private let after: CGFloat

    init?(_ at: Double?) {
        guard let at else { return nil }
        words = Time.clock(at)
        let line = CTLineCreateWithAttributedString(NSAttributedString(string: words, attributes: [.font: Self.font]))
        let advance = CTLineGetTypographicBounds(line, nil, nil, nil)
        let ink = CTLineGetBoundsWithOptions(line, .useGlyphPathBounds).maxX
        width = ceil(ink)
        after = max(0, advance - ink)
    }

    /// Places `label` so that its words' ink ends at `end`, on `baseline`.
    func place(_ label: TextLabel, end: CGFloat, baseline: CGFloat) {
        let advance = width + after
        // The Mac's field draws its words a little in from its sides.
        let room = (label.natural.width - advance) / 2
        label.frame = CGRect(x: end + after - advance - room, y: 0, width: advance + room * 2, height: label.natural.height)
        label.frame.origin.y = (baseline - label.baselineFromTop).rounded()
    }

    /// How it fits beside text whose last line ends at `lastLineEnd` in a bubble's inside `inner`
    /// wide: on that line, or on a bubble that `grows` up to `widest` for it, or on a line of its own.
    /// Says how wide the inside is then, and the room it adds under the text.
    func fit(lastLineEnd: CGFloat, inner: CGFloat, widest: CGFloat, grows: Bool) -> (inner: CGFloat, below: CGFloat) {
        let needs = ceil(lastLineEnd) + Self.gap + width
        if needs <= inner { return (inner, 0) }
        if grows && needs <= widest { return (needs, 0) }
        return (max(inner, min(widest, width)), Self.belowText)
    }

    /// How it fits beside the button of a cut message in a bubble's inside `inner` wide: a bubble that
    /// has it clear of the button stays as it is, and another widens up to `widest` for both, or has it
    /// on a line of its own under the button.
    func fit(besideButton open: Bool, inner: CGFloat, widest: CGFloat) -> (inner: CGFloat, below: CGFloat) {
        let least = ExpandButton.reach(open: open) + width
        if least <= inner { return (inner, 0) }
        if least > widest { return (inner, Self.belowText) }
        return (min(widest, ceil(UserRowView.moreWidth) + Self.gap + width), 0)
    }
}

/// A row's part of a chat message's bubble: its outline, open where the bubble goes on above or
/// below it, and the member's name atop the first bubble of a run.
final class BubbleChrome: FlippedView {
    private let clip = FlippedView()
    let outline = SurfaceView()
    let name = NameLineView()
    let stamp = TextLabel(font: BubbleStamp.font, color: Theme.mutedStrongerForeground)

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
        [clip, name, stamp].forEach { addSubview($0) }
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    #if os(macOS)
    override func hitTest(_ point: NSPoint) -> NSView? { nil }
    #endif

    func show(_ bubble: ChatBubble) {
        name.isHidden = !bubble.showsName
        stamp.isHidden = bubble.joinsBelow || bubble.stamp == nil
        stamp.string = bubble.stamp?.words ?? ""
        guard let member = bubble.member else { return }
        name.name = member.name
        name.color = Theme.named(member.color.token) ?? Theme.foreground
    }

    /// Lays the part out: `box` is the bubble's part in the row, which reaches past the row's top
    /// and bottom where the bubble goes on, so that only its sides show there.
    func layout(_ bubble: ChatBubble, box: CGRect, row: CGRect, oneLine: Bool) {
        frame = row
        let box = box.offsetBy(dx: -row.minX, dy: -row.minY)
        let reach = ChatBubble.radius + 1
        let top = bubble.joinsAbove ? 0 : box.minY
        let bottom = bubble.joinsBelow ? row.height : box.maxY
        clip.frame = CGRect(x: box.minX, y: top, width: box.width, height: max(0, bottom - top))
        let above = bubble.joinsAbove ? reach : 0
        outline.frame = CGRect(x: 0, y: -above, width: box.width, height: clip.frame.height + above + (bubble.joinsBelow ? reach : 0))
        name.frame = CGRect(x: box.minX + ChatBubble.padding, y: box.minY + ChatBubble.nameTop, width: max(0, box.width - ChatBubble.padding * 2), height: ChatBubble.nameHeight)
        guard let words = bubble.stamp, !bubble.joinsBelow else { return }
        words.place(stamp, end: box.maxX - ChatBubble.padding, baseline: box.maxY - BubbleStamp.baselineAbove(oneLine: oneLine))
    }
}

/// Who of a group chat answers from here: its face, a little smaller, in the column of the faces,
/// centred on its name, and its name in its colour as high as its first bubble's will be. That bubble takes its
/// place at once. While the member works before anything of its turn shows, or once it had nothing
/// to add, its face stands in its circle, as tall as a bubble of one line, with its name and the
/// working line, or that it had nothing to add, centred on it. So it does beside its turn's fold,
/// whose row starts where its words come level with the name, over the lower part of this one.
final class MemberRowView: RowView {
    /// Under a row that keeps the speaker's gap, the name keeps none of its own, as its bubble won't.
    private static func gap(underLine: Bool) -> CGFloat { underLine ? 0 : ProseRowView.speakerGap }
    private static func nameY(_ member: MemberLine, underLine: Bool) -> CGFloat {
        guard member.alone else { return gap(underLine: underLine) + ChatBubble.nameTop }
        return (gap(underLine: underLine) + ChatBubble.faceSide / 2 - lineMiddle).rounded()
    }
    /// The middle of the name's line, which the face is centred on, as `levelWithFirstLine` centres an icon.
    private static let lineMiddle = (ChatBubble.nameFont.ascender - ChatBubble.nameFont.descender) / 2

    static func height(_ member: MemberLine, underLine: Bool) -> CGFloat {
        guard member.alone else { return (nameY(member, underLine: underLine) + lineMiddle + scaled(11) + 2).rounded() }
        guard member.folds else { return gap(underLine: underLine) + ChatBubble.faceSide }
        return nameBaseline(member, underLine: underLine) - ToolRowView.besideNameBaseline
    }
    /// How tall the closed fold beside a name is: down to where the face's circle ends. What an open
    /// one shows is beside the circle, as close to the fold's words as under any other fold.
    static let closedFoldHeight = (ChatBubble.faceSide / 2 + lineMiddle).rounded() - ChatBubble.nameBaseline + ToolRowView.besideNameBaseline
    /// Where the name's baseline is, from the row's top, which the working line beside it shares.
    static func nameBaseline(_ member: MemberLine, underLine: Bool) -> CGFloat {
        nameY(member, underLine: underLine) + ChatBubble.nameBaseline
    }
    /// At work, its name stands a little further from its face's circle, which is bigger than the bare face.
    private static func nameX(_ member: MemberLine) -> CGFloat { member.alone ? aloneNameX : 0 }
    static let aloneNameX = scaled(2)
    /// Where the working line beside the name starts: after the name and the dot.
    static func besideName(_ name: String) -> CGFloat {
        aloneNameX + NameLineView.line(name, color: Theme.foreground, dotted: true).size().width.rounded()
    }
    /// Smaller than a bubble's, to suit the name alone.
    private static let faceSide = scaled(20)

    private let face = BotFaceView()
    private let circled = RunFaceView()
    private let name = NameLineView()
    private var member: MemberLine?

    override init(frame: CGRect) {
        super.init(frame: frame)
        addSubview(face)
        addSubview(circled)
        addSubview(name)
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override func configure(_ row: RowModel) {
        super.configure(row)
        guard case .member(let member) = row.kind else { return }
        self.member = member
        face.show(member.drawing, color: member.color)
        circled.show(member.drawing, color: member.color)
        face.isHidden = member.alone
        circled.isHidden = !member.alone
        name.name = member.name
        name.dotted = member.alone
        name.note = member.quiet ? MemberLine.quietNote : nil
        name.color = Theme.named(member.color.token) ?? Theme.foreground
    }

    override func layout(width: CGFloat) -> CGFloat {
        guard let member else { return 0 }
        let nameY = Self.nameY(member, underLine: underLine)
        let middle = nameY + Self.lineMiddle
        let small = Self.faceSide
        let x = -ChatBubble.facesColumn + ((ChatBubble.faceSide - small) / 2).rounded()
        face.frame = CGRect(x: x, y: (middle - small / 2).rounded(), width: small, height: small)
        let side = ChatBubble.faceSide
        circled.frame = CGRect(x: -ChatBubble.facesColumn, y: Self.gap(underLine: underLine), width: side, height: side)
        let nameX = Self.nameX(member)
        name.frame = CGRect(x: nameX, y: nameY, width: max(0, width - nameX), height: ChatBubble.nameHeight)
        return Self.height(member, underLine: underLine)
    }
}

/// A member's name atop its bubble: one line in its colour, cut short to fit, with its baseline
/// where `ChatBubble` measures from. While the member works the working line follows it, after a
/// dot, and once it had nothing to add, its `note` does, as the working line's words were.
final class NameLineView: FlippedView {
    var name = "" { didSet { redraw() } }
    var color = Theme.foreground { didSet { redraw() } }
    var dotted = false { didSet { redraw() } }
    var note: String? { didSet { redraw() } }

    static func line(_ name: String, color: PlatformColor, dotted: Bool, note: String? = nil) -> NSAttributedString {
        let line = NSMutableAttributedString(string: name, attributes: [.font: ChatBubble.nameFont, .foregroundColor: color])
        guard dotted else { return line }
        let dot: [NSAttributedString.Key: Any] = [.font: PlatformFont.ui(.md), .foregroundColor: Theme.mutedStrongestForeground.drawn]
        line.append(NSAttributedString(string: " · ", attributes: dot))
        guard let note else { return line }
        let words: [NSAttributedString.Key: Any] = [.font: PlatformFont.ui(.md), .foregroundColor: Theme.mutedStrongerForeground.drawn]
        line.append(NSAttributedString(string: note, attributes: words))
        return line
    }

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
        let line = CTLineCreateWithAttributedString(Self.line(name, color: color.drawn, dotted: dotted, note: note))
        let attributes: [NSAttributedString.Key: Any] = [.font: ChatBubble.nameFont, .foregroundColor: color.drawn]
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

/// A member's face beside its run of bubbles, in a circle outlined as its bubbles are. With
/// `onOpen` it is a button that drops its bot's card, filled in its outline's colour while the
/// pointer is on it or the card is open.
final class RunFaceView: LayerView {
    private let face = BotFaceView()
    /// The bot's card, asked for each time it opens.
    var onOpen: (() -> AnyView?)? {
        didSet {
            #if os(iOS)
            isUserInteractionEnabled = onOpen != nil
            #endif
        }
    }
    private var hovered = false { didSet { if hovered != oldValue { repaint() } } }
    private var open = false { didSet { if open != oldValue { repaint() } } }

    override init(frame: CGRect) {
        super.init(frame: frame)
        addSubview(face)
        #if os(iOS)
        isUserInteractionEnabled = false
        face.isUserInteractionEnabled = false
        #endif
        onHover = { [weak self] point in self?.hovered = point != nil }
        onPress = { [weak self] _ in self?.toggle() }
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    #if os(macOS)
    override func hitTest(_ point: NSPoint) -> NSView? {
        guard onOpen != nil, frame.contains(point) else { return nil }
        return self
    }
    #endif

    func show(_ drawing: FaceDrawing, color: BotColor, name: String? = nil) {
        face.show(drawing, color: color)
        tip = name
        if let name { describe(name, button: true) }
    }

    private func toggle() {
        guard let card = onOpen?() else { return }
        HungDropdown.shared.toggle(from: self, content: card) { [weak self] in self?.open = false }
        open = HungDropdown.shared.isOpen(from: self)
    }

    /// Puts its card away, as the face leaves the screen.
    func closeCard() {
        guard HungDropdown.shared.isOpen(from: self) else { return }
        HungDropdown.shared.close()
    }

    override func paint(_ layer: CALayer) {
        layer.cornerRadius = bounds.width / 2
        layer.cornerCurve = .circular
        layer.borderColor = resolved(Theme.border)
        layer.borderWidth = 1
        layer.backgroundColor = hovered || open ? resolved(Theme.border) : nil
    }

    override func layoutNow() {
        let side = PlatformImage.symbolSide(.lg)
        face.frame = CGRect(x: ((bounds.width - side) / 2).rounded(), y: ((bounds.height - side) / 2).rounded(), width: side, height: side)
        repaint()
    }
}
