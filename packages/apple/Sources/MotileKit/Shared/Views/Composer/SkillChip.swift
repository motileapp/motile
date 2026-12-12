import Foundation
import MotileShared

#if os(macOS)
import AppKit
#else
import UIKit
#endif

/// A skill a message starts, drawn as a chip in the composer and in the transcript: the skill's
/// symbol and its name in the skill colour, on its wash. The side chat command a message starts
/// with is one in the working colour, with the side chat's symbol, and so is a thread it links to,
/// with its project's icon, a reply it quotes or answers, with the quote's or the reply's symbol, and
/// a file of the thread's folder a reply points at, with the file symbol. A group chat's member an
/// @mention names is one in its bot's colour, with the bot's face.
enum SkillChip {
    enum Kind {
        case skill, command, thread, quote, reply, file, member

        var symbol: Symbol {
            switch self {
            case .skill: .box
            case .command: .messagesSquare
            case .thread: .messageSquare
            case .quote: .quote
            case .reply: .reply
            case .file: .fileText
            case .member: .bot
            }
        }

        /// A link's chip, which is one as soon as the link is whole.
        var isLink: Bool { self == .thread || self == .quote || self == .reply }

        /// The kind of a quote's or an answer's chip, by its link as written.
        init(quoting written: String) {
            self = written.contains("](motile://reply/") ? .reply : .quote
        }

        var color: PlatformColor {
            switch self {
            case .skill: Theme.skill
            case .member: Theme.foreground
            default: Theme.process
            }
        }

        /// The colour of the chip `member` names: its bot's, for a member's.
        func color(member: String?) -> PlatformColor {
            guard self == .member, let tone = member.flatMap(SkillChip.memberTone) else { return color }
            return tone
        }

        fileprivate func wash(lit: Bool, member: String?) -> PlatformColor {
            guard self == .member, let tone = member.flatMap(SkillChip.memberTone) else { return wash(lit: lit) }
            return Theme.thinned(tone, lit ? .colorTintChart : .colorTint)
        }

        fileprivate func edge(member: String?) -> PlatformColor {
            guard self == .member, let tone = member.flatMap(SkillChip.memberTone) else { return edge }
            return Theme.thinned(tone, .colorTintChart)
        }

        fileprivate func wash(lit: Bool) -> PlatformColor {
            let washes = switch self {
            case .skill: SkillChip.skillWashes
            case .member: SkillChip.memberWashes
            default: SkillChip.commandWashes
            }
            return washes[lit ? 1 : 0]
        }

        fileprivate var edge: PlatformColor {
            switch self {
            case .skill: SkillChip.skillEdge
            case .member: SkillChip.memberEdge
            default: SkillChip.commandEdge
            }
        }
    }

    /// What a thread's chip shows before its name: its project's icon, or the project's symbol.
    enum Icon {
        case picture(PlatformImage)
        case symbol(Symbol)
    }

    /// The icon of the thread a chip's address names, which the store knows. Nil for a thread it
    /// doesn't, whose chip keeps a thread's symbol.
    static var threadIcon: (String) -> Icon? = { _ in nil }

    /// The face of the bot a member's chip names, which the store knows.
    static var memberFace: (String) -> (drawing: FaceDrawing, color: BotColor)? = { _ in nil }

    /// The address a member's chip opens its bot's card with.
    static func memberURL(_ botID: String) -> URL? {
        URL(string: "motile://bot/\(botID)")
    }

    /// The bot a member chip's address names.
    static func member(of url: URL) -> String? {
        guard url.scheme == "motile", url.host() == "bot" else { return nil }
        return url.pathComponents.dropFirst().first
    }

    fileprivate static func memberTone(_ member: String) -> PlatformColor? {
        memberFace(member).flatMap { Theme.named($0.color.token) }
    }

    static let font = PlatformFont.ui(.sm, weight: .regular)
    static let symbol = Kind.skill.symbol
    static let padding: CGFloat = 5
    /// How far the icon's square stands from the box's left, top and bottom alike.
    static let iconInset: CGFloat = 3
    static let gap: CGFloat = 4
    /// The room between the chip and the text on either side.
    static let margin: CGFloat = 1
    static let radius = Radius.xs
    /// Each kind's wash, and the brighter one of a chip under the pointer, and its edge, drawn over the wash.
    private static let skillWashes = [Theme.thinned(Theme.skill, .colorTint), Theme.thinned(Theme.skill, .colorTintChart)]
    private static let skillEdge = Theme.thinned(Theme.skill, .colorTintChart)
    private static let commandWashes = [Theme.thinned(Theme.process, .colorTint), Theme.thinned(Theme.process, .colorTintChart)]
    private static let commandEdge = Theme.thinned(Theme.process, .colorTintChart)
    /// A member's whose bot isn't known, in the text's colour, which the coloured kinds' opacities leave too strong.
    private static let memberWashes = [Theme.thinned(Theme.foreground, .chipTint), Theme.thinned(Theme.foreground, .chipTintLit)]
    private static let memberEdge = Theme.thinned(Theme.foreground, .chipEdge)

    /// The side of the icon's square in a box `height` tall, which leaves it `iconInset` from the box's left, top and bottom.
    static func iconSide(in height: CGFloat) -> CGFloat {
        height - iconInset * 2
    }

    /// The room before the name in a box `height` tall: the icon, the room before it and the gap after it.
    static func lead(in height: CGFloat) -> CGFloat {
        iconInset + iconSide(in: height) + gap
    }

    /// How tall the chip is beside text of `font`: from its ascender to its descender, as inline
    /// code's box is, so that it never rises above its line, where the first line's is cut off.
    static func height(beside font: PlatformFont) -> CGFloat {
        ceil(font.ascender - font.descender)
    }

    /// Where the chip's box is on a line of text of `font` whose baseline is at `baseline`, in a
    /// view whose y grows downwards.
    static func box(from left: CGFloat, to right: CGFloat, baseline: CGFloat, beside font: PlatformFont) -> CGRect {
        let top = (baseline - font.ascender).rounded()
        return CGRect(x: left + margin, y: top, width: right - left - margin * 2, height: height(beside: font))
    }

    /// The chip's box, its edge and its symbol in `rect`, in a view whose y grows downwards. A
    /// thread's or a file's chip under the pointer is `lit`. A piece of a chip a line breaks is open
    /// on the side it is cut, `cutBefore` without its symbol.
    static func drawBox(
        in rect: CGRect, kind: Kind = .skill, thread: String? = nil, member: String? = nil, lit: Bool = false, cutBefore: Bool = false,
        cutAfter: Bool = false
    ) {
        guard let context = Platform.drawing else { return }
        let reach = radius + 1
        let left = cutBefore ? rect.minX - reach : rect.minX
        let whole = CGRect(x: left, y: rect.minY, width: (cutAfter ? rect.maxX + reach : rect.maxX) - left, height: rect.height)
        context.saveGState()
        context.clip(to: rect)
        kind.wash(lit: lit, member: member).drawn.setFill()
        RoundedBox.fill(whole, radius: radius)
        kind.edge(member: member).drawn.setStroke()
        RoundedBox.stroke(whole.insetBy(dx: 0.5, dy: 0.5), radius: radius - 0.5)
        context.restoreGState()
        let face = kind == .member ? member.flatMap(memberFace) : nil
        guard !cutBefore else { return }
        let side = iconSide(in: rect.height)
        let place = CGRect(x: rect.minX + iconInset, y: rect.minY + iconInset, width: side, height: side)
        if let face { return drawFace(face.drawing, color: face.color, in: place) }
        let icon = kind == .thread ? thread.flatMap(threadIcon) : nil
        switch icon {
        case .picture(let image): drawPicture(image, in: place)
        case .symbol(let symbol): drawSymbol(symbol, in: place, color: kind.color)
        case nil: drawSymbol(kind.symbol, in: place, color: kind.color)
        }
    }

    private static func drawSymbol(_ symbol: Symbol, in place: CGRect, color: PlatformColor) {
        guard let context = Platform.drawing, let path = PlatformImage.symbolPath(symbol, side: place.width) else { return }
        context.saveGState()
        context.translateBy(x: place.minX, y: place.maxY)
        context.scaleBy(x: 1, y: -1)
        context.addPath(path)
        context.setFillColor(color.drawn.cgColor)
        context.fillPath()
        context.restoreGState()
    }

    private static func drawFace(_ drawing: FaceDrawing, color: BotColor, in place: CGRect) {
        guard let context = Platform.drawing else { return }
        context.saveGState()
        context.translateBy(x: place.minX, y: place.minY)
        context.addPath(drawing.path(side: place.width).cgPath)
        context.setLineWidth(CGFloat(drawing.stroke) * place.width / CGFloat(drawing.size))
        context.setLineCap(.round)
        context.setLineJoin(.round)
        context.setStrokeColor((Theme.named(color.token) ?? Theme.foreground).drawn.cgColor)
        context.strokePath()
        context.restoreGState()
    }

    private static func drawPicture(_ image: PlatformImage, in place: CGRect) {
        #if os(macOS)
        image.draw(in: place, from: .zero, operation: .sourceOver, fraction: 1, respectFlipped: true, hints: [.interpolation: NSImageInterpolation.high.rawValue])
        #else
        image.draw(in: place)
        #endif
    }

    /// The whole chip, its name too, as the composer draws it beside text of `text`: the name on
    /// the text's baseline, the box's bottom at the text's descender.
    static func draw(_ label: String, kind: Kind, thread: String? = nil, member: String? = nil, in rect: CGRect, beside text: PlatformFont) {
        let box = rect.insetBy(dx: margin, dy: 0)
        drawBox(in: box, kind: kind, thread: thread, member: member)
        let attributes: [NSAttributedString.Key: Any] = [.font: font, .foregroundColor: kind.color(member: member).drawn]
        // Without the line fragment origin, the rect's origin is the baseline.
        let baseline = CGRect(x: box.minX + lead(in: box.height), y: onPixel(box.maxY + text.descender), width: box.width, height: 0)
        (label as NSString).draw(with: baseline, options: [], attributes: attributes, context: nil)
    }

    /// The Mac's text view draws its baselines on whole pixels, and the chip draws in its place.
    /// iOS draws the chip into a picture of its own first.
    private static func onPixel(_ y: CGFloat) -> CGFloat {
        #if os(macOS)
        guard let context = Platform.drawing else { return y }
        let device = context.convertToDeviceSpace(CGPoint(x: 0, y: y))
        return context.convertToUserSpace(CGPoint(x: device.x, y: device.y.rounded())).y
        #else
        y
        #endif
    }

    static func size(_ label: String, beside text: PlatformFont) -> CGSize {
        let width = (label as NSString).size(withAttributes: [.font: font]).width
        let height = height(beside: text)
        return CGSize(width: ceil(lead(in: height) + width + padding + margin * 2), height: height)
    }

    /// A message's text with its skills' `$name`s and its threads' links as chips, which the
    /// transcript draws: the name in the chip's colour after room for the symbol, and the box behind
    /// it drawn by its layout manager. A thread's chip opens the thread, a file's the file.
    static func set(_ spans: [SkillSpan], in text: NSMutableAttributedString) {
        for span in spans.sorted(by: { $0.range.location > $1.range.location }) {
            guard span.range.location >= 0, NSMaxRange(span.range) <= text.length else { continue }
            var attributes = text.attributes(at: span.range.location, effectiveRange: nil)
            let textFont = attributes[.font] as? PlatformFont ?? font
            attributes.merge(chipAttributes(span)) { $1 }
            // A no-break space keeps the room for the symbol on the line of the name.
            let chip = NSMutableAttributedString(string: "\u{00A0}" + span.label, attributes: attributes)
            makeRoom(in: chip, range: NSRange(location: 0, length: chip.length), beside: textFont)
            text.replaceCharacters(in: span.range, with: chip)
        }
    }

    /// A reply's chips, which the core starts with the no-break space of their symbol's room: set
    /// on the text as it is, so that every place in it stays where the core put it.
    static func mark(_ spans: [SkillSpan], in text: NSMutableAttributedString) {
        for span in spans {
            guard span.range.location >= 0, span.range.length > 1, NSMaxRange(span.range) <= text.length else { continue }
            let textFont = text.attribute(.font, at: span.range.location, effectiveRange: nil) as? PlatformFont ?? font
            text.addAttributes(chipAttributes(span), range: span.range)
            makeRoom(in: text, range: span.range, beside: textFont)
        }
    }

    private static func chipAttributes(_ span: SkillSpan) -> [NSAttributedString.Key: Any] {
        let color = span.memberColor.flatMap { Theme.named($0.token) } ?? span.kind.color
        var attributes: [NSAttributedString.Key: Any] = [.font: font, .foregroundColor: color, .motileSkill: span.written]
        attributes[.motileThread] = span.thread
        attributes[.motileFile] = span.file?.path
        attributes[.motileQuoteLink] = span.quote?.written
        attributes[.motileMember] = span.member
        attributes[.link] = span.thread.flatMap(URL.init(string:)) ?? span.quote?.url ?? span.file?.url ?? span.member.flatMap(memberURL)
        #if os(macOS)
        attributes[.toolTip] = span.file?.summary
        #endif
        return attributes
    }

    /// Room for the icon on the chip's first character, which keeps the text's font so that a line
    /// of chips alone is as tall as their boxes, and for the padding after its last. The box is as
    /// tall as beside the message's font, which the transcript draws it beside.
    private static func makeRoom(in text: NSMutableAttributedString, range: NSRange, beside textFont: PlatformFont) {
        let space = ("\u{00A0}" as NSString).size(withAttributes: [.font: textFont]).width
        let lead = lead(in: height(beside: Typesetter.messageFont))
        text.addAttributes([.font: textFont, .kern: max(0, margin + lead - space)], range: NSRange(location: range.location, length: 1))
        let after = punctuated(text, after: range) ? iconInset : padding + margin
        text.addAttribute(.kern, value: after, range: NSRange(location: NSMaxRange(range) - 1, length: 1))
    }

    /// Punctuation right after a chip, which stands against its box as it would against a word: the
    /// box ends as close after the name as its icon stands from its start.
    private static func punctuated(_ text: NSAttributedString, after range: NSRange) -> Bool {
        guard NSMaxRange(range) < text.length else { return false }
        let next = (text.string as NSString).character(at: NSMaxRange(range))
        return Unicode.Scalar(next).map(CharacterSet.punctuationCharacters.contains) ?? false
    }
}

extension NSAttributedString.Key {
    /// A chip in a message, by what it stands for in the text: a skill's `$name`, a thread's link.
    static let motileSkill = NSAttributedString.Key("motile.skill")
    /// A thread's chip in a message, by the address that opens the thread.
    static let motileThread = NSAttributedString.Key("motile.thread")
    /// A file's chip in a reply, by the file's path in the thread's folder.
    static let motileFile = NSAttributedString.Key("motile.file")
    /// A quote's or an answer's chip in a message, by its link as written.
    static let motileQuoteLink = NSAttributedString.Key("motile.quoteLink")
    /// A group chat member's chip in a message, by the member's bot id.
    static let motileMember = NSAttributedString.Key("motile.member")
}

extension NSString {
    /// The word that ends at `cursor` when it starts with `$`, `/` or `@`, which a skill or a
    /// thread picked from the menu replaces: what is typed now, which the menu may not have caught
    /// up with.
    func skillWord(endingAt cursor: Int) -> NSRange? {
        let before = NSRange(location: 0, length: cursor)
        let space = rangeOfCharacter(from: .whitespacesAndNewlines, options: .backwards, range: before)
        let start = space.location == NSNotFound ? 0 : NSMaxRange(space)
        guard start < cursor, ["$", "/", "@"].contains(substring(with: NSRange(location: start, length: 1))) else { return nil }
        return NSRange(location: start, length: cursor - start)
    }
}

extension NSAttributedString {
    /// The text with each chip written as it stands in the text again, a skill's `$name` or a
    /// thread's link: the composer's, and a message's.
    var withSkillNames: String { skillsWritten.string }

    /// The text with each chip written as it stands in the text again, keeping the attributes
    /// around it, such as a table's.
    var skillsWritten: NSAttributedString {
        let text = NSMutableAttributedString(attributedString: self)
        var chips: [(NSRange, String)] = []
        let all = NSRange(location: 0, length: length)
        enumerateAttribute(.attachment, in: all) { value, range, _ in
            guard let chip = value as? SkillChipAttachment else { return }
            chips.append((range, chip.written))
        }
        enumerateAttribute(.motileSkill, in: all) { value, range, _ in
            guard let written = value as? String else { return }
            chips.append((range, written))
        }
        for (range, written) in chips.sorted(by: { $0.0.location > $1.0.location }) {
            text.replaceCharacters(in: range, with: written)
        }
        return text
    }

    /// The composer's chips, where they stand in `withSkillNames`.
    var skillSpans: [SkillSpan] {
        var chips: [(NSRange, SkillChipAttachment)] = []
        enumerateAttribute(.attachment, in: NSRange(location: 0, length: length)) { value, range, _ in
            guard let chip = value as? SkillChipAttachment else { return }
            chips.append((range, chip))
        }
        var moved = 0
        return chips.map { range, chip in
            let length = (chip.written as NSString).length
            defer { moved += length - range.length }
            return SkillSpan(range: NSRange(location: range.location + moved, length: length), chip: chip)
        }
    }
}

/// A skill's chip in the composer, the side chat command's or a thread's: one character, which the
/// cursor steps over and a delete takes whole.
final class SkillChipAttachment: NSTextAttachment {
    let label: String
    let kind: SkillChip.Kind
    /// What the chip stands for in the text: the skill's `$name`, the command's `/name`, or the
    /// thread's link.
    let written: String
    /// The address of the thread a thread's chip links to.
    let thread: String?
    /// The bot a member's chip names.
    let member: String?
    /// The font of the text the chip stands in.
    let text: PlatformFont

    init(label: String, kind: SkillChip.Kind, written: String, member: String? = nil, beside text: PlatformFont) {
        self.label = label
        self.kind = kind
        self.written = written
        self.member = member
        self.text = text
        thread = kind == .thread ? ThreadLink.address(in: written) : nil
        super.init(data: nil, ofType: nil)
        #if os(macOS)
        attachmentCell = SkillChipCell(label: label, kind: kind, thread: thread, member: member, beside: text)
        #else
        let size = SkillChip.size(label, beside: text)
        bounds = CGRect(x: 0, y: text.descender, width: size.width, height: size.height)
        #endif
    }

    required init?(coder: NSCoder) { nil }

    #if os(iOS)
    // Drawn each time it shows, in the light or the dark it shows in.
    override func image(for bounds: CGRect, attributes: [NSAttributedString.Key: Any], location: any NSTextLocation, textContainer: NSTextContainer?) -> UIImage? {
        drawn()
    }

    override func image(forBounds imageBounds: CGRect, textContainer: NSTextContainer?, characterIndex charIndex: Int) -> UIImage? {
        drawn()
    }

    private func drawn() -> UIImage {
        let traits = UITraitCollection.current
        let size = bounds.size
        return UIGraphicsImageRenderer(size: size, format: UIGraphicsImageRendererFormat(for: traits)).image { _ in
            traits.performAsCurrent {
                SkillChip.draw(label, kind: kind, thread: thread, member: member, in: CGRect(origin: .zero, size: size), beside: text)
            }
        }
    }
    #endif
}

#if os(macOS)
private final class SkillChipCell: NSTextAttachmentCell {
    let label: String
    let kind: SkillChip.Kind
    let thread: String?
    let member: String?
    let text: NSFont

    init(label: String, kind: SkillChip.Kind, thread: String?, member: String?, beside text: NSFont) {
        self.label = label
        self.kind = kind
        self.thread = thread
        self.member = member
        self.text = text
        super.init(textCell: "")
    }

    required init(coder: NSCoder) { fatalError() }

    override func cellSize() -> NSSize { SkillChip.size(label, beside: text) }

    override func cellBaselineOffset() -> NSPoint { NSPoint(x: 0, y: text.descender) }

    override func draw(withFrame cellFrame: NSRect, in controlView: NSView?) {
        SkillChip.draw(label, kind: kind, thread: thread, member: member, in: cellFrame, beside: text)
    }

    override func wantsToTrackMouse() -> Bool { false }
}
#endif
