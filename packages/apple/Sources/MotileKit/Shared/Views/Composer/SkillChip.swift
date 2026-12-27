import Foundation
import MotileShared

#if os(macOS)
import AppKit
#else
import UIKit
#endif

/// A skill a message starts, drawn as a chip in the composer and in the transcript: the skill's
/// symbol and its name in the skill colour, on its wash. The command of Motile's own a message starts
/// with is one in the working colour, with the side chat's or the fork's symbol, and so is a thread it links to,
/// with its project's icon, a reply it quotes or answers, with the quote's or the reply's symbol, and
/// a file of the thread's folder a reply points at, with the file symbol, and a file attached to the
/// message that it marks, with its kind's. A model a message names
/// is one in the text's colour, with its agent's logo in the agent's colour, and so is a server it
/// names, with the server's icon. A bot it names is one in its colour, with its face.
enum SkillChip {
    enum Kind {
        case skill, command, fork, thread, quote, reply, file, model, server, member
        /// The files attached to the message, by their marks.
        case attachedImage, attachedVideo, attachedFile

        var symbol: Symbol {
            switch self {
            case .skill: .box
            case .command: .messagesSquare
            case .fork: .gitFork
            case .thread: .messageSquare
            case .quote: .quote
            case .reply: .reply
            case .file: .fileText
            case .model: .box
            case .server: .server
            case .member: .bot
            case .attachedImage: .image
            case .attachedVideo: .video
            case .attachedFile: .fileText
            }
        }

        /// The kind of the chip of one of Motile's own commands.
        static func command(_ name: String) -> Self { name == "fork" ? .fork : .command }

        /// A link's or a mark's chip, which is one as soon as it is whole.
        var isLink: Bool { self == .thread || self == .quote || self == .reply || self == .server || marksAttachment }

        var marksAttachment: Bool { self == .attachedImage || self == .attachedVideo || self == .attachedFile }

        /// The kind of the chip of an attached file's mark, as written.
        init(marking written: String) {
            self = written.hasPrefix("[Image") ? .attachedImage : written.hasPrefix("[Video") ? .attachedVideo : .attachedFile
        }

        /// The kind of a quote's or an answer's chip, by its link as written.
        init(quoting written: String) {
            self = written.contains("](motile://reply/") ? .reply : .quote
        }

        var color: PlatformColor {
            switch self {
            case .skill: Theme.skill
            case .model, .server, .member: Theme.foreground
            default: Theme.process
            }
        }

        /// The chip's colour: its bot's, for a member's.
        func color(mention: ChipMention?) -> PlatformColor {
            guard let tone = SkillChip.memberTone(mention) else { return color }
            return tone
        }

        fileprivate func wash(lit: Bool, mention: ChipMention?) -> PlatformColor {
            guard let tone = SkillChip.memberTone(mention) else { return wash(lit: lit) }
            return Theme.thinned(tone, lit ? .colorTintChart : .colorTint)
        }

        fileprivate func edge(mention: ChipMention?) -> PlatformColor {
            guard let tone = SkillChip.memberTone(mention) else { return edge }
            return Theme.thinned(tone, .colorTintChart)
        }

        fileprivate func wash(lit: Bool) -> PlatformColor {
            let washes = switch self {
            case .skill: SkillChip.skillWashes
            case .model, .server, .member: SkillChip.modelWashes
            default: SkillChip.commandWashes
            }
            return washes[lit ? 1 : 0]
        }

        fileprivate var edge: PlatformColor {
            switch self {
            case .skill: SkillChip.skillEdge
            case .model, .server, .member: SkillChip.modelEdge
            default: SkillChip.commandEdge
            }
        }
    }

    /// What a chip shows before its name: a project's icon or symbol, a server's symbol, or an agent's logo.
    enum Icon {
        case logo(Agent)
        case picture(PlatformImage)
        case symbol(Symbol)
    }

    /// The icon of the thread a chip's address names, which the store knows. Nil for a thread it
    /// doesn't, whose chip keeps a thread's symbol.
    static var threadIcon: (String) -> Icon? = { _ in nil }

    /// The face of the bot a member's chip names, which the store knows.
    static var memberFace: (String) -> (drawing: FaceDrawing, color: BotColor)? = { _ in nil }

    /// The colour of the bot a member's chip names: the store's, or the one the chip came with.
    static func memberTone(_ mention: ChipMention?) -> PlatformColor? {
        guard case .member(let member) = mention else { return nil }
        return (memberFace(member.botID)?.color ?? member.color).flatMap { Theme.named($0.token) }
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
    /// A model's, a server's and an unknown bot's member's, in the text's colour, which the coloured kinds' opacities leave too strong.
    private static let modelWashes = [Theme.thinned(Theme.foreground, .chipTint), Theme.thinned(Theme.foreground, .chipTintLit)]
    private static let modelEdge = Theme.thinned(Theme.foreground, .chipEdge)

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
    /// view whose y grows downwards, kept within the `line` it is on, which a message's first and
    /// last lines are trimmed to.
    static func box(from left: CGFloat, to right: CGFloat, baseline: CGFloat, beside font: PlatformFont, within line: CGRect) -> CGRect {
        let top = max((baseline - font.ascender).rounded(), line.minY.rounded(.up))
        let bottom = min(top + height(beside: font), line.maxY.rounded(.down))
        return CGRect(x: left + margin, y: top, width: right - left - margin * 2, height: bottom - top)
    }

    /// The chip's box, its edge and its symbol in `rect`, in a view whose y grows downwards. A
    /// thread's, a file's, a model's or a server's chip under the pointer is `lit`. A piece of a
    /// chip a line breaks is open on the side it is cut, `cutBefore` without its symbol. A model's
    /// chip shows its agent's logo, a server's the server's icon.
    static func drawBox(
        in rect: CGRect, kind: Kind = .skill, thread: String? = nil, mention: ChipMention? = nil, lit: Bool = false,
        cutBefore: Bool = false, cutAfter: Bool = false
    ) {
        guard let context = Platform.drawing else { return }
        let reach = radius + 1
        let left = cutBefore ? rect.minX - reach : rect.minX
        let whole = CGRect(x: left, y: rect.minY, width: (cutAfter ? rect.maxX + reach : rect.maxX) - left, height: rect.height)
        context.saveGState()
        context.clip(to: rect)
        kind.wash(lit: lit, mention: mention).drawn.setFill()
        RoundedBox.fill(whole, radius: radius)
        kind.edge(mention: mention).drawn.setStroke()
        RoundedBox.stroke(whole.insetBy(dx: 0.5, dy: 0.5), radius: radius - 0.5)
        context.restoreGState()
        guard !cutBefore else { return }
        let side = iconSide(in: rect.height)
        let place = CGRect(x: rect.minX + iconInset, y: rect.minY + iconInset, width: side, height: side)
        if case .member(let member) = mention, let face = memberFace(member.botID) {
            return face.drawing.draw(in: place, color: face.color)
        }
        let icon = switch kind {
        case .thread: thread.flatMap(threadIcon)
        case .model, .server: mention?.icon
        default: Icon?.none
        }
        switch icon {
        case .logo(let agent): TintedSymbol.draw(agent.symbol, side: side, color: agent.platformColor, in: place)
        case .picture(let image): drawPicture(image, in: place)
        case .symbol(let symbol): drawSymbol(symbol, in: place, color: kind.color(mention: mention))
        case nil: drawSymbol(kind.symbol, in: place, color: kind.color(mention: mention))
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

    private static func drawPicture(_ image: PlatformImage, in place: CGRect) {
        #if os(macOS)
        image.draw(in: place, from: .zero, operation: .sourceOver, fraction: 1, respectFlipped: true, hints: [.interpolation: NSImageInterpolation.high.rawValue])
        #else
        image.draw(in: place)
        #endif
    }

    /// The whole chip, its name too, as the composer draws it beside text of `text`: the name on
    /// the text's baseline, the box's bottom at the text's descender.
    static func draw(_ label: String, kind: Kind, thread: String? = nil, mention: ChipMention? = nil, in rect: CGRect, beside text: PlatformFont) {
        let box = rect.insetBy(dx: margin, dy: 0)
        drawBox(in: box, kind: kind, thread: thread, mention: mention)
        let attributes: [NSAttributedString.Key: Any] = [.font: font, .foregroundColor: kind.color(mention: mention).drawn]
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

    /// A message's text with its skills' `$name`s, its threads' links and its models' and servers'
    /// mentions as chips, which the transcript draws: the name in the chip's colour after room for
    /// the symbol, and the box behind it drawn by its layout manager. A thread's chip opens the
    /// thread, a file's the file, a model's or a server's its card.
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
        if !spans.isEmpty { keepWhole(in: text) }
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
        if !spans.isEmpty { keepWhole(in: text) }
    }

    private static func chipAttributes(_ span: SkillSpan) -> [NSAttributedString.Key: Any] {
        let color = span.kind.color(mention: span.mention)
        var attributes: [NSAttributedString.Key: Any] = [.font: font, .foregroundColor: color, .motileSkill: span.written]
        attributes[.motileThread] = span.thread
        attributes[.motileFile] = span.file?.path
        attributes[.motileQuoteLink] = span.quote?.written
        attributes[.motileMention] = span.mention?.address
        attributes[.motileAttachment] = span.attachment.map { _ in span.written }
        let url = span.thread.flatMap(URL.init(string:)) ?? span.quote?.url ?? span.file?.url ?? span.mention?.url ?? span.attachment?.url
        #if os(macOS)
        attributes[.link] = url
        attributes[.toolTip] = span.file?.summary
        #else
        attributes[.motileChipLink] = url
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

    /// Among letters that read from right to left, each chip reads from left to right as one piece, so
    /// that its icon's room lies before its title and its padding after it, as in any other line.
    private static func keepWhole(in text: NSMutableAttributedString) {
        let string = text.string as NSString
        guard string.rangeOfCharacter(from: TextSystem.rightToLeft).location != NSNotFound else { return }
        var chips: [NSRange] = []
        text.enumerateAttribute(.motileSkill, in: NSRange(location: 0, length: text.length)) { value, range, _ in
            if value != nil, range.length > 1 { chips.append(range) }
        }
        var turned: [(title: NSRange, paragraph: NSRange)] = []
        var mixed: Set<NSRange> = []
        for chip in chips {
            let title = NSRange(location: chip.location + 1, length: chip.length - 1)
            let paragraph = string.paragraphRange(for: chip)
            text.addAttribute(.writingDirection, value: leftToRight, range: chip)
            if string.readsRightToLeft(in: paragraph), string.readsRightToLeft(in: title) {
                text.addAttribute(.writingDirection, value: rightToLeftInside, range: title)
                turned.append((title, paragraph))
                if string.rangeOfCharacter(from: TextSystem.leftToRight, range: title).length > 0 { mixed.insert(paragraph) }
            }
            movePadding(of: chip, in: text)
        }
        // After a word kept in its place, CoreText turns a title that mixes directions around.
        for (title, paragraph) in turned where !mixed.contains(paragraph) {
            keepPlace(of: title, in: paragraph, of: text)
        }
    }

    /// A line that reads from right to left goes on from an English word to the chip at its left,
    /// which would else join the word and stand at its right.
    private static func keepPlace(of title: NSRange, in paragraph: NSRange, of text: NSMutableAttributedString) {
        let string = text.string as NSString
        let before = NSRange(location: paragraph.location, length: title.location - paragraph.location)
        let last = string.rangeOfCharacter(from: .alphanumerics, options: .backwards, range: before)
        guard last.length > 0, string.rangeOfCharacter(from: .letters, range: last).length > 0, !string.readsRightToLeft(in: last)
        else { return }
        text.addAttribute(.writingDirection, value: rightToLeft, range: last)
    }

    /// A kern is room at the right of its letter, and a title's last letter isn't always its rightmost.
    private static func movePadding(of chip: NSRange, in text: NSMutableAttributedString) {
        let string = text.string as NSString
        let last = NSRange(location: NSMaxRange(chip) - 1, length: 1)
        guard string.rangeOfCharacter(from: TextSystem.rightToLeft, range: chip).length > 0,
            let padding = text.attribute(.kern, at: last.location, effectiveRange: nil),
            let run = (CTLineGetGlyphRuns(CTLineCreateWithAttributedString(text.attributedSubstring(from: chip))) as? [CTRun])?.last
        else { return }
        var rightmost: CFIndex = 0
        CTRunGetStringIndices(run, CFRange(location: CTRunGetGlyphCount(run) - 1, length: 1), &rightmost)
        text.removeAttribute(.kern, range: last)
        text.addAttribute(.kern, value: padding, range: string.rangeOfComposedCharacterSequence(at: chip.location + rightmost))
    }

    private static let leftToRight = [NSWritingDirection.leftToRight.rawValue]
    private static let rightToLeft = [NSWritingDirection.rightToLeft.rawValue]
    private static let rightToLeftInside = leftToRight + rightToLeft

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
    /// The chip of an attached file's mark in a message, by the mark as written.
    static let motileAttachment = NSAttributedString.Key("motile.attachment")
    /// A model's or a server's chip in a message, by the address that opens its card.
    static let motileMention = NSAttributedString.Key("motile.mention")
    /// What a chip opens, on iOS, where a `.link` would have UIKit light the chip a third of a
    /// second after the tap that opened it, and offer a menu for links that leave the app.
    static let motileChipLink = NSAttributedString.Key("motile.chipLink")
}

extension NSRange {
    /// The selection once `length` characters stand in place of `range`, an end of it that was within
    /// them after them.
    func moved(replacing range: NSRange, with length: Int) -> NSRange {
        let end = { (place: Int) in
            guard place > range.location else { return place }
            return Swift.max(place, NSMaxRange(range)) + length - range.length
        }
        let start = end(location)
        return NSRange(location: start, length: end(NSMaxRange(self)) - start)
    }
}

extension NSString {
    /// Whether the first letter there is one that reads from right to left.
    func readsRightToLeft(in range: NSRange) -> Bool {
        let first = rangeOfCharacter(from: TextSystem.directed, range: range)
        return first.length > 0 && rangeOfCharacter(from: TextSystem.rightToLeft, range: first).length > 0
    }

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

extension NSTextStorage {
    /// Has the chips of attached files show the names their files have now, as one marked up or named
    /// late has another. Says whether any changed.
    func nameAttachedFiles(_ marks: () -> [FileMark]) -> Bool {
        var chips: [(NSRange, SkillChipAttachment)] = []
        enumerateAttribute(.attachment, in: NSRange(location: 0, length: length)) { value, range, _ in
            guard let chip = value as? SkillChipAttachment, chip.kind.marksAttachment else { return }
            chips.append((range, chip))
        }
        guard !chips.isEmpty else { return false }
        let marks = marks()
        var renamed = false
        for (range, chip) in chips {
            guard let mark = marks.first(where: { $0.written == chip.written }), mark.label != chip.label else { continue }
            addAttribute(.attachment, value: SkillChipAttachment(marking: mark, beside: chip.text), range: range)
            renamed = true
        }
        return renamed
    }
}

/// A skill's chip in the composer, the side chat command's, a thread's, a model's or a server's: one
/// character, which the cursor steps over and a delete takes whole.
final class SkillChipAttachment: NSTextAttachment {
    let label: String
    let kind: SkillChip.Kind
    /// What the chip stands for in the text: the skill's `$name`, the command's `/name`, or the
    /// thread's link.
    let written: String
    /// The address of the thread a thread's chip links to.
    let thread: String?
    /// The model or the server the chip names.
    let mention: ChipMention?
    /// The font of the text the chip stands in.
    let text: PlatformFont

    init(label: String, kind: SkillChip.Kind, written: String, mention: ChipMention? = nil, beside text: PlatformFont) {
        self.label = label
        self.kind = kind
        self.written = written
        self.mention = mention
        self.text = text
        thread = kind == .thread ? ThreadLink.address(in: written) : nil
        super.init(data: nil, ofType: nil)
        #if os(macOS)
        attachmentCell = SkillChipCell(label: label, kind: kind, thread: thread, mention: mention, beside: text)
        #else
        let size = SkillChip.size(label, beside: text)
        bounds = CGRect(x: 0, y: text.descender, width: size.width, height: size.height)
        #endif
    }

    required init?(coder: NSCoder) { nil }

    convenience init(marking mark: FileMark, beside text: PlatformFont) {
        self.init(label: mark.label, kind: SkillChip.Kind(marking: mark.written), written: mark.written, beside: text)
    }

    /// The chip with the spaces that keep it apart from the words around `place` in `text`.
    func apart(at place: Int, in text: NSString) -> NSMutableAttributedString {
        let isSpace = { (at: Int) in UnicodeScalar(text.character(at: at)).map(CharacterSet.whitespacesAndNewlines.contains) ?? false }
        let chipped = NSMutableAttributedString(attachment: self)
        if place > 0, !isSpace(place - 1) { chipped.insert(NSAttributedString(string: " "), at: 0) }
        if place == text.length || !isSpace(place) { chipped.append(NSAttributedString(string: " ")) }
        return chipped
    }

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
                SkillChip.draw(label, kind: kind, thread: thread, mention: mention, in: CGRect(origin: .zero, size: size), beside: text)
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
    let mention: ChipMention?
    let text: NSFont

    init(label: String, kind: SkillChip.Kind, thread: String?, mention: ChipMention?, beside text: NSFont) {
        self.label = label
        self.kind = kind
        self.thread = thread
        self.mention = mention
        self.text = text
        super.init(textCell: "")
    }

    required init(coder: NSCoder) { fatalError() }

    override func cellSize() -> NSSize { SkillChip.size(label, beside: text) }

    override func cellBaselineOffset() -> NSPoint { NSPoint(x: 0, y: text.descender) }

    override func draw(withFrame cellFrame: NSRect, in controlView: NSView?) {
        SkillChip.draw(label, kind: kind, thread: thread, mention: mention, in: cellFrame, beside: text)
    }

    override func wantsToTrackMouse() -> Bool { false }
}
#endif
