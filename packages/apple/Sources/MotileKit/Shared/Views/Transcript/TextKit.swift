import Foundation
import QuartzCore

#if os(macOS)
import AppKit
#else
import UIKit
#endif

/// The bars beside a paragraph of a quote.
final class QuoteBars: NSObject {
    /// How far in each is, the outermost first.
    let lefts: [CGFloat]
    /// How many of them go on from the paragraph above.
    let joined: Int
    /// Which paragraph of the text it is, so that two in a row stay two.
    let index: Int

    init(lefts: [CGFloat], joined: Int, index: Int) {
        self.lefts = lefts
        self.joined = joined
        self.index = index
    }

    // As a `CodeBox`, equal when typeset again.
    override func isEqual(_ object: Any?) -> Bool {
        guard let other = object as? QuoteBars else { return false }
        return other.index == index && other.lefts == lefts && other.joined == joined
    }

    override var hash: Int { index }
}

/// The box around code inside a list, a quote or a thought. Its paragraph leaves the room the box and its
/// header take; the layout manager draws the box.
final class CodeBox: NSObject {
    static let marginBottom: CGFloat = 12
    static let padding: CGFloat = 14
    static let paddingBottom: CGFloat = 12

    let language: String
    /// Which code block of the row it is, so that two in a row stay two boxes.
    let index: Int
    let indent: CGFloat
    let fill: PlatformColor

    init(language: String, index: Int, indent: CGFloat, fill: PlatformColor) {
        self.language = language
        self.index = index
        self.indent = indent
        self.fill = fill
    }

    // The same block typeset again is equal, so streamed text keeps the layout before it.
    override func isEqual(_ object: Any?) -> Bool {
        guard let other = object as? CodeBox else { return false }
        return other.index == index && other.language == language && other.indent == indent
    }

    override var hash: Int { index }

    /// From the top of its header to under its last line. The bottom is measured from the last
    /// line's text, not its paragraph's spacing, which TextKit leaves off the last paragraph of a text.
    func frame(of glyphs: NSRange, in layout: NSLayoutManager) -> CGRect {
        guard let container = layout.textContainers.first, glyphs.length > 0 else { return .zero }
        var top: CGFloat?
        var bottom: CGFloat = 0
        layout.enumerateLineFragments(forGlyphRange: glyphs) { rect, used, _, _, _ in
            if top == nil { top = rect.minY }
            bottom = used.maxY
        }
        guard let top else { return .zero }
        let padding = container.lineFragmentPadding
        return CGRect(x: padding + indent, y: top, width: container.size.width - 2 * padding - indent, height: bottom + Self.paddingBottom - top)
    }
}

enum CodeBoxes {
    static func make(language: String, index: Int, indent: CGFloat, fill: PlatformColor = Theme.backgroundSecondary, style: NSMutableParagraphStyle) -> CodeBox {
        style.firstLineHeadIndent = indent + CodeBox.padding
        style.headIndent = indent + CodeBox.padding
        style.tailIndent = -CodeBox.padding
        style.paragraphSpacingBefore = CodeHeader.height
        style.paragraphSpacing = CodeBox.paddingBottom + CodeBox.marginBottom
        return CodeBox(language: language, index: index, indent: indent, fill: fill)
    }
}

/// Lays out a row's text. A shell command's words stay whole: its lines break only after a space,
/// or inside a word longer than the line. A chip moves to the next line whole, unless it is wider
/// than a line, when it breaks at its words. A line of a fixed height has its text in its middle,
/// where the text system would leave all the room over it, and a run of such lines loses the room
/// over its first line and under its last, so that what pads the text pads it from the letters.
final class RowLayout: NSObject, NSLayoutManagerDelegate {
    static let shared = RowLayout()

    func layoutManager(_ layoutManager: NSLayoutManager, shouldBreakLineByWordBeforeCharacterAt charIndex: Int) -> Bool {
        guard let storage = layoutManager.textStorage, charIndex > 0, charIndex < storage.length else { return true }
        var chip = NSRange()
        if storage.attribute(.motileSkill, at: charIndex, effectiveRange: &chip) != nil, charIndex > chip.location {
            return Self.isWiderThanLine(storage.attributedSubstring(from: chip), in: layoutManager)
        }
        guard storage.attribute(.motileShellWords, at: charIndex, effectiveRange: nil) != nil else { return true }
        let before = (storage.string as NSString).character(at: charIndex - 1)
        return before == 0x20 || before == 0x09
    }

    func layoutManager(
        _ layoutManager: NSLayoutManager,
        shouldGenerateGlyphs glyphs: UnsafePointer<CGGlyph>,
        properties: UnsafePointer<NSLayoutManager.GlyphProperty>,
        characterIndexes: UnsafePointer<Int>,
        font: PlatformFont,
        forGlyphRange glyphRange: NSRange
    ) -> Int {
        guard let storage = layoutManager.textStorage, glyphRange.length > 0 else { return 0 }
        let characters = NSRange(location: characterIndexes[0], length: characterIndexes[glyphRange.length - 1] - characterIndexes[0] + 1)
        var markers: [NSRange] = []
        storage.enumerateAttribute(.motileMarker, in: characters, options: .longestEffectiveRangeNotRequired) { value, range, _ in
            if value != nil { markers.append(range) }
        }
        guard !markers.isEmpty else { return 0 }
        var hidden = Array(UnsafeBufferPointer(start: properties, count: glyphRange.length))
        for index in hidden.indices where markers.contains(where: { NSLocationInRange(characterIndexes[index], $0) }) { hidden[index] = .controlCharacter }
        layoutManager.setGlyphs(glyphs, properties: hidden, characterIndexes: characterIndexes, font: font, forGlyphRange: glyphRange)
        return glyphRange.length
    }

    func layoutManager(
        _ layoutManager: NSLayoutManager, shouldUse action: NSLayoutManager.ControlCharacterAction, forControlCharacterAt charIndex: Int
    ) -> NSLayoutManager.ControlCharacterAction {
        layoutManager.textStorage?.attribute(.motileMarker, at: charIndex, effectiveRange: nil) == nil ? action : .zeroAdvancement
    }

    func layoutManager(
        _ layoutManager: NSLayoutManager,
        shouldSetLineFragmentRect rect: UnsafeMutablePointer<CGRect>,
        lineFragmentUsedRect used: UnsafeMutablePointer<CGRect>,
        baselineOffset: UnsafeMutablePointer<CGFloat>,
        in textContainer: NSTextContainer,
        forGlyphRange glyphRange: NSRange
    ) -> Bool {
        guard let storage = layoutManager.textStorage, glyphRange.length > 0 else { return false }
        let characters = layoutManager.characterRange(forGlyphRange: glyphRange, actualGlyphRange: nil)
        if storage.attribute(.motileBlank, at: characters.location, effectiveRange: nil) != nil {
            rect.pointee.size.height = 0
            used.pointee.size.height = 0
            return true
        }
        if let table = storage.attribute(.motileTable, at: characters.location, effectiveRange: nil) as? TableContent {
            let height = table.layout(width: textContainer.size.width - 2 * textContainer.lineFragmentPadding).size.height
            let lineTop = used.pointee.minY - rect.pointee.minY
            let after = rect.pointee.height - lineTop - used.pointee.height
            used.pointee.size.height = height
            rect.pointee.size.height = lineTop + height + after
            baselineOffset.pointee = lineTop + height
            return true
        }
        if storage.attribute(.motileChatLine, at: characters.location, effectiveRange: nil) != nil {
            // iOS counts the line spacing in the used rect, the Mac only in the rect.
            let lineTop = used.pointee.minY - rect.pointee.minY
            let spacing = max(0, used.pointee.height - ChatText.textKitLineHeight)
            let after = rect.pointee.height - lineTop - used.pointee.height
            used.pointee.size.height = ChatText.lineHeight + spacing
            rect.pointee.size.height = lineTop + used.pointee.height + after
            baselineOffset.pointee = lineTop + ChatText.ascent
            return true
        }
        guard let height = LineRoom.fixedHeight(in: storage, at: characters.location),
            let font = storage.attribute(.font, at: characters.location, effectiveRange: nil) as? PlatformFont
        else { return false }
        // The used rect is the line itself; the rect has the paragraph's spacing around it too.
        let lineTop = used.pointee.minY - rect.pointee.minY
        let baseline = ((height + font.ascender + font.descender) / 2).rounded()
        let trims = (layoutManager as? DecoratingLayoutManager)?.trimsLineRoom ?? true
        let startsRun = LineRoom.fixedHeight(in: storage, at: characters.location - 1) != height
        let endsRun = LineRoom.fixedHeight(in: storage, at: NSMaxRange(characters)) != height
        let top = trims && startsRun ? max(0, baseline - font.ascender) : 0
        let bottom = trims && endsRun ? max(0, height - baseline + font.descender) : 0
        baselineOffset.pointee = lineTop + baseline - top
        rect.pointee.size.height -= top + bottom
        used.pointee.size.height -= top + bottom
        return true
    }

    private static func isWiderThanLine(_ chip: NSAttributedString, in layoutManager: NSLayoutManager) -> Bool {
        guard let container = layoutManager.textContainers.first, container.size.width > 0 else { return false }
        return chip.size().width > container.size.width - container.lineFragmentPadding * 2
    }
}

/// The room a line of a fixed height has around its text, which `RowLayout` shares out.
enum LineRoom {
    /// The height of the line `index` is on when its paragraph fixes it.
    static func fixedHeight(in text: NSAttributedString, at index: Int) -> CGFloat? {
        guard index >= 0, index < text.length,
            let style = text.attribute(.paragraphStyle, at: index, effectiveRange: nil) as? NSParagraphStyle,
            style.maximumLineHeight > 0, style.minimumLineHeight == style.maximumLineHeight
        else { return nil }
        return style.maximumLineHeight
    }

    /// How tall `lines` lines of `font`, `lineHeight` apart, are in a row's text.
    static func height(lines: Int, font: PlatformFont, lineHeight: CGFloat) -> CGFloat {
        guard lines > 0 else { return 0 }
        return CGFloat(lines - 1) * lineHeight + min(lineHeight, font.ascender - font.descender)
    }
}

/// Draws what attributes alone can't: rounded backgrounds behind inline code, the bar beside a
/// quote and horizontal rules.
final class DecoratingLayoutManager: NSLayoutManager {
    /// Whether a run of fixed-height lines loses the room over its first line and under its last.
    /// A program's code keeps it, as every client lays programs out.
    var trimsLineRoom = true
    /// The thread's or the file's chip under the pointer or the finger, which lights up.
    var litChip: NSRange? {
        didSet { redraw(oldValue, litChip) }
    }
    /// The chip whose card is open, which stays lit while it is.
    var heldChip: NSRange? {
        didSet { redraw(oldValue, heldChip) }
    }

    private func redraw(_ old: NSRange?, _ new: NSRange?) {
        guard old != new, let length = textStorage?.length else { return }
        for range in [old, new].compactMap({ $0 }) where NSMaxRange(range) <= length {
            invalidateDisplay(forCharacterRange: range)
        }
    }
    /// The link under the pointer or the finger, which is underlined.
    var litLink: NSRange? {
        didSet {
            guard litLink != oldValue, let length = textStorage?.length else { return }
            for range in [oldValue, litLink].compactMap({ $0 }) where NSMaxRange(range) <= length {
                invalidateDisplay(forCharacterRange: range)
            }
        }
    }

    override func drawGlyphs(forGlyphRange glyphsToShow: NSRange, at origin: CGPoint) {
        super.drawGlyphs(forGlyphRange: glyphsToShow, at: origin)
        drawMarkers(in: glyphsToShow, at: origin)
        guard let litLink, let storage = textStorage, NSMaxRange(litLink) <= storage.length else { return }
        let glyphs = glyphRange(forCharacterRange: litLink, actualCharacterRange: nil)
        guard let shown = glyphs.intersection(glyphsToShow), shown.length > 0 else { return }
        enumerateLineFragments(forGlyphRange: shown) { line, _, _, lineGlyphs, _ in
            guard let onLine = lineGlyphs.intersection(shown), onLine.length > 0 else { return }
            self.underlineGlyphRange(onLine, underlineType: .single, lineFragmentRect: line, lineFragmentGlyphRange: lineGlyphs, containerOrigin: origin)
        }
    }

    private func drawMarkers(in glyphs: NSRange, at origin: CGPoint) {
        guard let storage = textStorage, glyphs.length > 0 else { return }
        storage.enumerateAttribute(.motileMarker, in: characterRange(forGlyphRange: glyphs, actualGlyphRange: nil)) { value, range, _ in
            guard value != nil, let marker = marker(at: range.location) else { return }
            // Without the line fragment origin, the rect's origin is the baseline.
            marker.text.draw(with: CGRect(origin: marker.start, size: .zero).offsetBy(dx: origin.x, dy: origin.y), options: [], context: nil)
        }
    }

    /// The marker drawn beside an item that reads from right to left, and where it starts on its
    /// line's baseline, from the container's corner.
    func marker(at index: Int) -> (text: NSAttributedString, start: CGPoint, line: CGRect, range: NSRange)? {
        var range = NSRange()
        guard let storage = textStorage, index < storage.length,
            let indent = storage.attribute(.motileMarker, at: index, longestEffectiveRange: &range, in: NSRange(location: 0, length: storage.length)) as? CGFloat,
            range.length > 1
        else { return nil }
        let text = NSMutableAttributedString(attributedString: storage.attributedSubstring(from: NSRange(location: range.location, length: range.length - 1)))
        text.removeAttribute(.paragraphStyle, range: NSRange(location: 0, length: text.length))
        let glyph = glyphIndexForCharacter(at: NSMaxRange(range))
        let line = lineFragmentRect(forGlyphAt: glyph, effectiveRange: nil)
        let padding = textContainers.first?.lineFragmentPadding ?? 0
        return (text, CGPoint(x: line.minX + padding + indent, y: line.minY + location(forGlyphAt: glyph).y), line, range)
    }

    override func fillBackgroundRectArray(
        _ rectArray: UnsafePointer<CGRect>,
        count rectCount: Int,
        forCharacterRange charRange: NSRange,
        color: PlatformColor
    ) {
        // Inline code's background is drawn in `drawBackground`.
        guard color !== Typesetter.inlineCodeBackground else { return }
        super.fillBackgroundRectArray(rectArray, count: rectCount, forCharacterRange: charRange, color: color)
    }

    // The selection is drawn by `super`, so it goes over the boxes.
    override func drawBackground(forGlyphRange glyphsToShow: NSRange, at origin: CGPoint) {
        defer { super.drawBackground(forGlyphRange: glyphsToShow, at: origin) }
        guard let storage = textStorage, glyphsToShow.length > 0 else { return }
        let characters = characterRange(forGlyphRange: glyphsToShow, actualGlyphRange: nil)
        drawCodeBoxes(in: characters, storage: storage, at: origin)

        storage.enumerateAttribute(.backgroundColor, in: characters) { value, range, _ in
            guard (value as? PlatformColor) === Typesetter.inlineCodeBackground else { return }
            drawInlineCode(range, at: origin)
        }

        drawMarks(of: .motileHighlight, in: characters, storage: storage, at: origin) { _ in Theme.highlight }
        drawMarks(of: .motileFound, in: characters, storage: storage, at: origin) { $0 as? Bool == true ? Theme.findCurrent : Theme.findMatch }

        storage.enumerateAttribute(.motileSkill, in: characters) { value, range, _ in
            guard value != nil else { return }
            let thread = storage.attribute(.motileThread, at: range.location, effectiveRange: nil) as? String
            let file = storage.attribute(.motileFile, at: range.location, effectiveRange: nil) as? String
            let quote = storage.attribute(.motileQuoteLink, at: range.location, effectiveRange: nil) as? String
            let mention = storage.chipMention(at: range.location)
            let marked = storage.attribute(.motileAttachment, at: range.location, effectiveRange: nil) as? String
            let kind = quote.map(SkillChip.Kind.init(quoting:)) ?? marked.map(SkillChip.Kind.init(marking:)) ?? (thread != nil ? .thread : file != nil ? .file : mention?.kind ?? .skill)
            let lit = self.litChip == range || self.heldChip == range
            for piece in chipPieces(of: range) {
                SkillChip.drawBox(
                    in: piece.box.offsetBy(dx: origin.x, dy: origin.y), kind: kind, thread: thread, mention: mention, lit: lit,
                    cutBefore: piece.cutBefore, cutAfter: piece.cutAfter
                )
            }
        }

        Theme.border.setFill()
        for bar in quoteBars(in: characters, storage: storage) { bar.offsetBy(dx: origin.x, dy: origin.y).fillCurrent() }

        storage.enumerateAttribute(.motileRule, in: characters) { value, range, _ in
            guard value != nil else { return }
            let glyphs = glyphRange(forCharacterRange: range, actualCharacterRange: nil)
            Theme.border.setFill()
            enumerateLineFragments(forGlyphRange: glyphs) { rect, _, container, _, _ in
                let padding = container.lineFragmentPadding
                let line = CGRect(x: rect.minX + padding, y: rect.midY, width: rect.width - 2 * padding, height: 1)
                line.offsetBy(dx: origin.x, dy: origin.y).fillCurrent()
            }
        }
    }

    /// The bars beside the quoted lines, from the container's corner. They go on between a quote's paragraphs,
    /// and end as far under its last line's letters as they start over its first's.
    func quoteBars(in characters: NSRange, storage: NSTextStorage) -> [CGRect] {
        var bars: [CGRect] = []
        storage.enumerateAttribute(.motileQuote, in: characters) { value, range, _ in
            guard let quote = value as? QuoteBars else { return }
            let glyphs = glyphRange(forCharacterRange: range, actualCharacterRange: nil)
            enumerateLineFragments(forGlyphRange: glyphs) { line, _, container, lineGlyphs, _ in
                let next = NSMaxRange(self.characterRange(forGlyphRange: lineGlyphs, actualGlyphRange: nil))
                let below = next < storage.length ? storage.attribute(.motileQuote, at: next, effectiveRange: nil) as? QuoteBars : nil
                let goingOn = below == quote ? quote.lefts.count : below?.joined ?? 0
                let end = goingOn < quote.lefts.count ? self.lettersEnd(of: lineGlyphs, in: line, storage: storage) : line.maxY
                for (level, left) in quote.lefts.enumerated() {
                    let x = line.minX + container.lineFragmentPadding + left
                    bars.append(CGRect(x: x, y: line.minY, width: 2, height: (level < goingOn ? line.maxY : end) - line.minY))
                }
            }
        }
        return bars
    }

    /// Where a line's letters end, with the room under them that is over them.
    private func lettersEnd(of glyphs: NSRange, in line: CGRect, storage: NSTextStorage) -> CGFloat {
        guard let font = storage.attribute(.font, at: characterIndexForGlyph(at: glyphs.location), effectiveRange: nil) as? PlatformFont else { return line.maxY }
        let baseline = line.minY + location(forGlyphAt: glyphs.location).y
        let over = max(0, baseline - font.ascender - line.minY)
        return min(line.maxY, baseline - font.descender + over)
    }

    /// A chip's box on one line, from the container's corner, open where a line break cuts it, as
    /// CSS slices an inline box.
    struct ChipPiece {
        let box: CGRect
        let characters: NSRange
        let cutBefore: Bool
        let cutAfter: Bool
    }

    func chipPieces(of range: NSRange) -> [ChipPiece] {
        guard let storage = textStorage, range.length > 0, NSMaxRange(range) <= storage.length else { return [] }
        let glyphs = glyphRange(forCharacterRange: range, actualCharacterRange: nil)
        let unselected = NSRange(location: NSNotFound, length: 0)
        let font = Typesetter.messageFont
        let padded = paddedCharacter(of: range, in: storage)
        var pieces: [ChipPiece] = []
        enumerateLineFragments(forGlyphRange: glyphs) { line, used, container, lineGlyphs, _ in
            guard let onLine = lineGlyphs.intersection(glyphs), onLine.length > 0 else { return }
            let cutBefore = onLine.location > glyphs.location
            let cutAfter = NSMaxRange(onLine) < NSMaxRange(glyphs)
            let piece = cutAfter ? self.withoutTrailingSpaces(onLine, in: storage) : onLine
            guard piece.length > 0 else { return }
            let baseline = line.minY + self.location(forGlyphAt: piece.location).y
            let characters = self.characterRange(forGlyphRange: onLine, actualGlyphRange: nil)
            // A title that mixes directions has a rect for each part, which touch.
            var rect = CGRect.null
            self.enumerateEnclosingRects(forGlyphRange: piece, withinSelectedGlyphRange: unselected, in: container) { part, _ in rect = rect.union(part) }
            guard !rect.isNull else { return }
            let left = cutBefore ? rect.minX - SkillChip.padding : rect.minX
            let right = NSLocationInRange(padded, characters) ? rect.maxX : rect.maxX + SkillChip.padding
            let box = SkillChip.box(from: left, to: right, baseline: baseline, beside: font, within: used)
            pieces.append(ChipPiece(box: box, characters: characters, cutBefore: cutBefore, cutAfter: cutAfter))
        }
        return pieces
    }

    /// The character of a chip that has the padding after its title.
    private func paddedCharacter(of chip: NSRange, in storage: NSTextStorage) -> Int {
        var padded = NSMaxRange(chip) - 1
        storage.enumerateAttribute(.kern, in: NSRange(location: chip.location + 1, length: chip.length - 1)) { value, range, _ in
            if value != nil { padded = range.location }
        }
        return padded
    }

    /// The glyphs without the spaces and the break a line ends in, which are past the text.
    private func withoutTrailingSpaces(_ glyphs: NSRange, in storage: NSTextStorage) -> NSRange {
        let characters = characterRange(forGlyphRange: glyphs, actualGlyphRange: nil)
        let string = storage.string as NSString
        var end = NSMaxRange(characters)
        while end > characters.location, let scalar = UnicodeScalar(string.character(at: end - 1)), CharacterSet.whitespacesAndNewlines.contains(scalar) {
            end -= 1
        }
        return glyphRange(forCharacterRange: NSRange(location: characters.location, length: end - characters.location), actualCharacterRange: nil)
    }

    /// The glyphs without the marker a list's item starts with.
    private func withoutListMarker(_ glyphs: NSRange, in storage: NSTextStorage) -> NSRange {
        var marker = NSRange()
        let whole = NSRange(location: 0, length: storage.length)
        guard storage.attribute(.motileListMarker, at: characterIndexForGlyph(at: glyphs.location), longestEffectiveRange: &marker, in: whole) != nil else { return glyphs }
        let start = NSMaxRange(glyphRange(forCharacterRange: marker, actualCharacterRange: nil))
        return NSRange(location: start, length: max(0, NSMaxRange(glyphs) - start))
    }

    private static let highlightLine: CGFloat = 1.5

    /// A line under each highlight, clear of its letters and rounded on every line of the text, which
    /// leaves out a list's markers and takes in the box of inline code it starts or ends with. A box
    /// behind each match of finding in the thread, as tall as its font around the baseline, rounded only
    /// where it starts and ends.
    private func drawMarks(
        of key: NSAttributedString.Key, in characters: NSRange, storage: NSTextStorage, at origin: CGPoint, color: (Any) -> PlatformColor
    ) {
        storage.enumerateAttribute(key, in: characters) { value, range, _ in
            guard let value,
                let font = storage.attribute(.font, at: range.location, effectiveRange: nil) as? PlatformFont
            else { return }
            var words = range
            var whole = range
            _ = storage.attribute(key, at: range.location, longestEffectiveRange: &whole, in: NSRange(location: 0, length: storage.length))
            let unselected = NSRange(location: NSNotFound, length: 0)
            color(value).setFill()
            func fill(from left: CGFloat, to right: CGFloat, baseline: CGFloat, in line: CGRect, cutLeft: Bool = false, cutRight: Bool = false) {
                if key == .motileHighlight {
                    let under = CGRect(x: left, y: (baseline - font.descender + 2).rounded(), width: right - left, height: Self.highlightLine)
                    RoundedBox.fill(under.offsetBy(dx: origin.x, dy: origin.y), radius: Self.highlightLine / 2)
                    return
                }
                let top = max(line.minY, (baseline - font.ascender - 1).rounded())
                let bottom = min(line.maxY, (baseline - font.descender + 1).rounded())
                let box = CGRect(x: left - 1, y: top, width: right - left + 2, height: bottom - top)
                RoundedBox.fill(box.offsetBy(dx: origin.x, dy: origin.y), radius: Radius.xs, cutLeft: cutLeft, cutRight: cutRight)
            }
            if key != .motileHighlight, let marker = marker(at: range.location) {
                let part = NSIntersectionRange(range, marker.range)
                let before = marker.text.width(to: part.location - marker.range.location)
                let end = marker.text.width(to: NSMaxRange(part) - marker.range.location)
                fill(from: marker.start.x + before, to: marker.start.x + end, baseline: marker.start.y, in: marker.line)
                words = NSRange(location: NSMaxRange(part), length: range.length - part.length)
            }
            guard words.length > 0 else { return }
            let glyphs = glyphRange(forCharacterRange: words, actualCharacterRange: nil)
            enumerateLineFragments(forGlyphRange: glyphs) { line, _, container, lineGlyphs, _ in
                guard var lit = lineGlyphs.intersection(glyphs) else { return }
                if key == .motileHighlight { lit = self.withoutListMarker(lit, in: storage) }
                guard lit.length > 0 else { return }
                let onLine = self.withoutTrailingSpaces(lit, in: storage)
                guard onLine.length > 0 else { return }
                let baseline = line.minY + self.location(forGlyphAt: onLine.location).y
                let onWholeLine = self.characterRange(forGlyphRange: lineGlyphs, actualGlyphRange: nil)
                let string = storage.mutableString
                let wraps = (before: string.wraps(at: onWholeLine.location, in: whole), after: string.wraps(at: NSMaxRange(onWholeLine), in: whole))
                let boxes = key == .motileHighlight ? self.codeBoxes(atEndsOf: self.characterRange(forGlyphRange: lit, actualGlyphRange: nil), wraps: wraps, in: storage) : []
                var pieces: [CGRect] = []
                self.enumerateEnclosingRects(forGlyphRange: onLine, withinSelectedGlyphRange: unselected, in: container) { rect, _ in
                    pieces.append(boxes.filter { $0.minX < rect.maxX && rect.minX < $0.maxX }.reduce(rect) { $0.union($1) })
                }
                pieces.sort { $0.minX < $1.minX }
                let turned = (wraps.before || wraps.after) && string.readsRightToLeft(in: string.paragraphRange(for: onWholeLine))
                let cut = turned ? (left: wraps.after, right: wraps.before) : (left: wraps.before, right: wraps.after)
                for (index, piece) in pieces.enumerated() {
                    fill(
                        from: piece.minX, to: piece.maxX, baseline: baseline, in: line,
                        cutLeft: cut.left && index == 0, cutRight: cut.right && index == pieces.count - 1
                    )
                }
            }
        }
    }

    private func drawCodeBoxes(in characters: NSRange, storage: NSTextStorage, at origin: CGPoint) {
        storage.enumerateAttribute(.motileCode, in: NSRange(location: 0, length: storage.length)) { value, range, _ in
            guard let box = value as? CodeBox, NSIntersectionRange(range, characters).length > 0 else { return }
            let frame = box.frame(of: glyphRange(forCharacterRange: range, actualCharacterRange: nil), in: self)
                .offsetBy(dx: origin.x, dy: origin.y)
                .insetBy(dx: 0.5, dy: 0.5)
            box.fill.setFill()
            RoundedBox.fill(frame, radius: Radius.lg)
            Theme.border.setStroke()
            RoundedBox.stroke(frame, radius: Radius.lg)
        }
    }
}

extension NSString {
    /// Whether a line wraps at a place inside the stretch.
    fileprivate func wraps(at place: Int, in stretch: NSRange) -> Bool {
        guard stretch.location < place, place < NSMaxRange(stretch), let last = UnicodeScalar(character(at: place - 1)) else { return false }
        return !CharacterSet.newlines.contains(last)
    }
}

extension NSAttributedString {
    /// How wide its first `length` characters are, or all of them when it has fewer.
    fileprivate func width(to length: Int) -> CGFloat {
        attributedSubstring(from: NSRange(location: 0, length: min(length, self.length))).size().width
    }

    /// How far its first letter's ink starts from its left.
    fileprivate var inkStart: CGFloat {
        CTLineGetBoundsWithOptions(CTLineCreateWithAttributedString(self), .useGlyphPathBounds).minX
    }

    fileprivate var hasHighlight: Bool {
        var found = false
        enumerateAttribute(.motileHighlight, in: NSRange(location: 0, length: length), options: .longestEffectiveRangeNotRequired) { value, _, stop in
            guard value != nil else { return }
            found = true
            stop.pointee = true
        }
        return found
    }

    /// The whole of the link at the index, unless it is a chip's.
    func linkRange(at index: Int) -> NSRange? {
        guard index < length, attribute(.motileSkill, at: index, effectiveRange: nil) == nil else { return nil }
        var range = NSRange()
        guard attribute(.link, at: index, longestEffectiveRange: &range, in: NSRange(location: 0, length: length)) != nil else { return nil }
        return range
    }

    /// The whole of the thread's, the quote's, the file's, the attached file's, the model's or the server's chip at the index, which opens it.
    func chipRange(at index: Int) -> NSRange? {
        guard index < length else { return nil }
        var range = NSRange()
        let all = NSRange(location: 0, length: length)
        let opens = [NSAttributedString.Key.motileThread, .motileQuoteLink, .motileFile, .motileAttachment, .motileMention].first { attribute($0, at: index, effectiveRange: nil) != nil }
        guard let opens, attribute(opens, at: index, longestEffectiveRange: &range, in: all) != nil else { return nil }
        return range
    }
}

extension NSLayoutManager {
    /// The boxes of the inline code that starts where the range starts, or ends where it ends, or
    /// goes on past it where the line `wraps`.
    fileprivate func codeBoxes(atEndsOf range: NSRange, wraps: (before: Bool, after: Bool), in storage: NSTextStorage) -> [CGRect] {
        var boxes: [CGRect] = []
        storage.enumerateAttribute(.backgroundColor, in: range) { value, code, _ in
            guard (value as? PlatformColor) === Typesetter.inlineCodeBackground else { return }
            var whole = NSRange()
            _ = storage.attribute(.backgroundColor, at: code.location, longestEffectiveRange: &whole, in: NSRange(location: 0, length: storage.length))
            let starts = code.location == range.location && (wraps.before || whole.location == range.location)
            let ends = NSMaxRange(code) == NSMaxRange(range) && (wraps.after || NSMaxRange(whole) == NSMaxRange(range))
            guard starts || ends else { return }
            boxes += inlineCodeBoxes(code)
        }
        return boxes
    }

    func drawInlineCode(_ range: NSRange, at origin: CGPoint) {
        Typesetter.inlineCodeBackground.setFill()
        for box in inlineCodeBoxes(range) { RoundedBox.fill(box.offsetBy(dx: origin.x, dy: origin.y), radius: Radius.xs) }
    }

    /// Inline code's rounded boxes, as tall as its font around the baseline on every line and
    /// `RowTextView.overhang` past its glyphs, which the text beside it keeps room for.
    func inlineCodeBoxes(_ range: NSRange) -> [CGRect] {
        guard let storage = textStorage, range.length > 0, NSMaxRange(range) <= storage.length,
            let font = storage.attribute(.font, at: range.location, effectiveRange: nil) as? PlatformFont
        else { return [] }
        var boxes: [CGRect] = []
        let glyphs = glyphRange(forCharacterRange: range, actualCharacterRange: nil)
        let unselected = NSRange(location: NSNotFound, length: 0)
        enumerateLineFragments(forGlyphRange: glyphs) { line, _, container, lineGlyphs, _ in
            guard let onLine = lineGlyphs.intersection(glyphs), onLine.length > 0 else { return }
            let baseline = line.minY + self.location(forGlyphAt: onLine.location).y
            let top = (baseline - font.ascender).rounded()
            let bottom = (baseline - font.descender).rounded()
            // The room at the right of the code is the kern of the character there, inside its rect.
            var rooms: [(x: CGFloat, room: CGFloat)] = []
            storage.enumerateAttribute(.kern, in: self.characterRange(forGlyphRange: onLine, actualGlyphRange: nil)) { value, kerned, _ in
                guard let room = value as? CGFloat else { return }
                rooms.append((line.minX + self.location(forGlyphAt: self.glyphIndexForCharacter(at: kerned.location)).x, room))
            }
            self.enumerateEnclosingRects(forGlyphRange: onLine, withinSelectedGlyphRange: unselected, in: container) { rect, _ in
                let room = rooms.first { rect.minX <= $0.x && $0.x < rect.maxX }?.room ?? 0
                boxes.append(CGRect(x: rect.minX - RowTextView.overhang, y: top, width: rect.width - room + 2 * RowTextView.overhang, height: bottom - top))
            }
        }
        return boxes
    }
}

/// A text container that is never shorter than its text. A text view on iOS makes its container
/// as tall as itself, and a last line that is a rounding error taller would not be laid out.
final class UnboundedHeightContainer: NSTextContainer {
    override var size: CGSize {
        get { super.size }
        set { super.size = CGSize(width: newValue.width, height: .greatestFiniteMagnitude) }
    }
}

/// The text system of a row's text: TextKit 1, whose layout can be asked for directly. A row's
/// view and `TextMeasure` use the same one, so both lay text out alike.
final class TextSystem {
    let storage = NSTextStorage()
    let layout: NSLayoutManager = DecoratingLayoutManager()
    let container = UnboundedHeightContainer(size: CGSize(width: 100, height: CGFloat.greatestFiniteMagnitude))

    init(trimsLineRoom: Bool = true) {
        (layout as? DecoratingLayoutManager)?.trimsLineRoom = trimsLineRoom
        layout.delegate = RowLayout.shared
        layout.allowsNonContiguousLayout = true
        storage.addLayoutManager(layout)
        container.lineFragmentPadding = RowTextView.overhang
        container.widthTracksTextView = false
        container.heightTracksTextView = false
        layout.addTextContainer(container)
    }

    /// Lets every line be as long as it is. Its height is counted in lines and never laid out, so
    /// a part that is drawn lays out the lines before it too, rather than guessing where it is.
    func unwrap() {
        container.size = CGSize(width: CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude)
        container.lineFragmentPadding = 0
        layout.allowsNonContiguousLayout = false
    }

    /// The text before it was cut to the lines that show, and the width it was cut at.
    private var uncut: (text: NSAttributedString, width: CGFloat?)?

    /// Shows only the first `lines`, the last of which ends in "…" where there is more. 0 shows them all.
    func cut(to lines: Int) {
        guard lines > 0 else { return }
        container.maximumNumberOfLines = lines
        container.lineBreakMode = .byTruncatingTail
    }

    /// Ends the last line in "…" where the text goes on after its paragraph, which the text system leaves out.
    private func cut(atWidth width: CGFloat) {
        guard let text = uncut?.text, uncut?.width != width else { return }
        uncut?.width = width
        if !storage.isEqual(to: text) { storage.setAttributedString(text) }
        layout.ensureLayout(for: container)
        var lines = 0
        var last = NSRange()
        // What isn't shown is on one more line, which has no size.
        layout.enumerateLineFragments(forGlyphRange: NSRange(location: 0, length: layout.numberOfGlyphs)) { [container] _, _, _, glyphs, stop in
            lines += 1
            last = glyphs
            stop.pointee = ObjCBool(lines == container.maximumNumberOfLines)
        }
        guard last.length > 0, layout.truncatedGlyphRange(inLineFragmentForGlyphAt: last.location).location == NSNotFound else { return }
        var end = NSMaxRange(layout.characterRange(forGlyphRange: last, actualGlyphRange: nil))
        guard (text.string as NSString).substring(from: end).contains(where: { !$0.isWhitespace }) else { return }
        while end > 0, (text.string as NSString).character(at: end - 1) == 0x0A { end -= 1 }
        guard end > 0 else { return }
        var attributes = text.attributes(at: end - 1, effectiveRange: nil)
        let endsInCode = attributes.removeValue(forKey: .backgroundColor) != nil
        let cut = NSMutableAttributedString(attributedString: text.attributedSubstring(from: NSRange(location: 0, length: end)))
        cut.append(NSAttributedString(string: endsInCode ? " …" : "…", attributes: attributes))
        storage.setAttributedString(cut)
    }

    /// Whether a line is laid out only once it is asked for, after all those before it.
    private var inOrder = false {
        didSet {
            guard inOrder != oldValue else { return }
            layout.allowsNonContiguousLayout = !inOrder
            #if os(macOS)
            layout.backgroundLayoutEnabled = !inOrder
            #endif
        }
    }

    /// Lays out only the lines down to `height` at `width`, for a text that shows cut there. Whatever
    /// asks for a line further down has all the lines before it laid out first, so none is misplaced.
    func layOut(downTo height: CGFloat, forWidth width: CGFloat) {
        guard storage.length > 0 else { return }
        inOrder = true
        setWidth(width)
        layout.ensureLayout(forBoundingRect: CGRect(x: 0, y: 0, width: container.size.width, height: height), in: container)
    }

    private func setWidth(_ width: CGFloat) {
        let size = CGSize(width: width + 2 * container.lineFragmentPadding, height: CGFloat.greatestFiniteMagnitude)
        if container.size != size { container.size = size }
    }

    /// Replaces the text, touching only what follows the part that stayed the same. Streamed
    /// text only ever grows at its end, so most of the layout is kept.
    func update(to new: NSAttributedString) {
        if container.maximumNumberOfLines > 0 {
            guard uncut?.text.isEqual(to: new) != true else { return }
            uncut = (new, nil)
        }
        if storage.isEqual(to: new) { return }
        let old = storage.string as NSString
        let common = old.commonPrefix(with: new.string, options: .literal).utf16.count
        // Back to the start of the paragraph, whose style may have changed with its end.
        let kept = common == 0 ? 0 : old.paragraphRange(for: NSRange(location: min(common, max(0, old.length - 1)), length: 0)).location
        let sameStart = kept > 0
            && kept <= new.length
            && storage.attributedSubstring(from: NSRange(location: 0, length: kept))
                .isEqual(to: new.attributedSubstring(from: NSRange(location: 0, length: kept)))
        guard sameStart else {
            storage.setAttributedString(new)
            return
        }
        let tail = new.attributedSubstring(from: NSRange(location: kept, length: new.length - kept))
        storage.replaceCharacters(in: NSRange(location: kept, length: storage.length - kept), with: tail)
        // Whether the line before ends a run of fixed-height lines depends on what follows it.
        layout.invalidateLayout(forCharacterRange: NSRange(location: kept - 1, length: 1), actualCharacterRange: nil)
    }

    /// Lays the text out at `width` and returns how tall it is.
    /// Where each of its first `count` lines starts, from its top, laid out `width` wide.
    func lineTops(_ count: Int, forWidth width: CGFloat) -> [CGFloat] {
        guard storage.length > 0 else { return [] }
        setWidth(width)
        var tops: [CGFloat] = []
        layout.enumerateLineFragments(forGlyphRange: NSRange(location: 0, length: layout.numberOfGlyphs)) { rect, _, _, _, stop in
            tops.append(rect.minY)
            if tops.count == count { stop.pointee = true }
        }
        return tops
    }

    /// The first character of the first line that starts at or below `y`, from the container's
    /// top, or the text's length when no line does.
    func firstCharacter(below y: CGFloat) -> Int {
        guard storage.length > 0, y > 0 else { return 0 }
        let glyph = layout.glyphIndex(for: CGPoint(x: 0, y: y), in: container)
        var line = NSRange()
        let rect = layout.lineFragmentRect(forGlyphAt: glyph, effectiveRange: &line)
        let first = rect.minY >= y ? line.location : NSMaxRange(line)
        guard layout.isValidGlyphIndex(first) else { return storage.length }
        return layout.characterIndexForGlyph(at: first)
    }

    /// Where that part of the text is laid out, from the container's corner.
    func rect(of range: NSRange) -> CGRect? {
        guard range.length > 0, NSMaxRange(range) <= storage.length else { return nil }
        return layout.boundingRect(forGlyphRange: glyphs(of: range), in: container)
    }

    /// Which glyphs a part of the text is. Laying out right to left text reorders them, so a part
    /// that a cut text hides has all of it laid out first.
    func glyphs(of range: NSRange) -> NSRange {
        if inOrder, NSMaxRange(range) > layout.firstUnlaidCharacterIndex() {
            layout.ensureLayout(for: container)
        }
        return layout.glyphRange(forCharacterRange: range, actualCharacterRange: nil)
    }

    /// The box the chip is drawn on, from the container's corner: on the line of the character at
    /// `index` where a line breaks it. A line's own rect also has the room under it, which the
    /// last line lacks.
    func chipBox(of range: NSRange, at index: Int) -> CGRect? {
        let pieces = (layout as? DecoratingLayoutManager)?.chipPieces(of: range) ?? []
        return (pieces.first { NSLocationInRange(index, $0.characters) } ?? pieces.first)?.box
    }

    func height(forWidth width: CGFloat) -> CGFloat {
        guard storage.length > 0 else { return 0 }
        inOrder = false
        setWidth(width)
        cut(atWidth: width)
        layout.ensureLayout(for: container)
        var height = layout.usedRect(for: container).height
        // A code box that ends the text reaches below its last line, with nothing after it to
        // make the room.
        var range = NSRange()
        if let box = storage.attribute(.motileCode, at: storage.length - 1, effectiveRange: &range) as? CodeBox {
            height = max(height, box.frame(of: layout.glyphRange(forCharacterRange: range, actualCharacterRange: nil), in: layout).maxY)
        }
        // A chat bubble's lines sit on the screen's pixels, and so does its text's end.
        guard storage.attribute(.motileChatLine, at: 0, effectiveRange: nil) != nil else { return ceil(height) }
        return ChatText.onPixels(height - 0.001, .up)
    }

    /// How wide its widest line is when it wraps at `width`, without the spaces a wrapped line ends
    /// in: to its last letter's advance, which the line needs to fit, and to its last letter's ink,
    /// with as much room after it as its first letters' ink leaves before them.
    func usedWidths(forWidth width: CGFloat) -> (ink: CGFloat, advance: CGFloat) {
        guard height(forWidth: width) > 0 else { return (0, 0) }
        let string = storage.string as NSString
        var ink: CGFloat = 0
        var advance: CGFloat = 0
        var before = CGFloat.greatestFiniteMagnitude
        var wraps: CGFloat = 0
        let levels = readingLevels()
        layout.enumerateLineFragments(forGlyphRange: layout.glyphRange(for: container)) { rect, _, _, glyphs, _ in
            var line = self.layout.characterRange(forGlyphRange: glyphs, actualGlyphRange: nil)
            if let table = self.storage.attribute(.motileTable, at: line.location, effectiveRange: nil) as? TableContent {
                let laid = min(width, table.layout(width: width).size.width)
                (advance, ink) = (max(advance, laid), max(ink, laid))
                before = 0
                return
            }
            while line.length > 0, Self.blank(string.character(at: NSMaxRange(line) - 1)) { line.length -= 1 }
            let marker = (self.layout as? DecoratingLayoutManager)?.marker(at: line.location)
            if let marker { line = NSRange(location: NSMaxRange(marker.range), length: NSMaxRange(line) - NSMaxRange(marker.range)) }
            guard line.length > 0 else { return }
            let words = self.layout.glyphRange(forCharacterRange: line, actualCharacterRange: nil)
            let sides = levels.map { self.sides(of: words, $0) }
            let right = sides?.end ?? self.layout.boundingRect(forGlyphRange: words, in: self.container).maxX - self.container.lineFragmentPadding
            advance = max(advance, right)
            wraps = max(wraps, right + (sides?.indent ?? 0))
            ink = max(ink, self.ink(ofGlyph: sides?.last ?? NSMaxRange(words) - 1, in: rect)?.upperBound ?? right)
            let first = marker.map { $0.start.x - self.container.lineFragmentPadding + $0.text.inkStart }
            before = min(before, max(0, first ?? self.ink(ofGlyph: sides?.first ?? words.location, in: rect)?.lowerBound ?? 0))
        }
        let fitted = ChatText.onPixels(advance - 0.001, .up)
        return (min(ChatText.onPixels(ink + before), fitted), max(fitted, ChatText.onPixels(min(width, wraps) - 0.001, .up)))
    }

    /// Where the last line's words end when it wraps at `width`, or `width` when a code box or a
    /// table ends it.
    func lastLineEnd(forWidth width: CGFloat) -> CGFloat {
        guard height(forWidth: width) > 0 else { return 0 }
        let string = storage.string as NSString
        let ending = storage.attributes(at: string.length - 1, effectiveRange: nil)
        guard ending[.motileCode] == nil, ending[.motileTable] == nil else { return width }
        var last = string.length - 1
        while last > 0, Self.blank(string.character(at: last)) { last -= 1 }
        let glyphs = layout.glyphRange(forCharacterRange: NSRange(location: last, length: 1), actualCharacterRange: nil)
        if let levels = readingLevels() {
            var line = NSRange()
            layout.lineFragmentRect(forGlyphAt: glyphs.location, effectiveRange: &line)
            return sides(of: NSRange(location: line.location, length: NSMaxRange(glyphs) - line.location), levels).end
        }
        return layout.boundingRect(forGlyphRange: glyphs, in: container).maxX - container.lineFragmentPadding
    }

    static let rightToLeft = CharacterSet(charactersIn: "\u{590}"..."\u{8FF}")
        .union(CharacterSet(charactersIn: "\u{FB1D}"..."\u{FDFF}")).union(CharacterSet(charactersIn: "\u{FE70}"..."\u{FEFC}"))
        .union(CharacterSet(charactersIn: "\u{10800}"..."\u{10FFF}")).union(CharacterSet(charactersIn: "\u{1E800}"..."\u{1EFFF}"))
        .union(CharacterSet(charactersIn: "\u{200F}\u{202B}\u{202E}\u{2067}"))

    /// The letters and the numbers that read from left to right.
    static let leftToRight = CharacterSet.alphanumerics.subtracting(rightToLeft).union(.decimalDigits)

    /// The characters that say which way a paragraph reads, by the first of them.
    static let directed = CharacterSet.letters.union(CharacterSet(charactersIn: "\u{200E}\u{200F}"))

    /// Which way each letter reads, when any of the text reads from right to left. Such letters stand
    /// in another order than they are written in, and with any of them TextKit's bounding rects are
    /// as wide as the widest letter of a line's font.
    private func readingLevels() -> [UInt8]? {
        guard (storage.string as NSString).rangeOfCharacter(from: Self.rightToLeft).location != NSNotFound else { return nil }
        var levels = [UInt8](repeating: 0, count: layout.numberOfGlyphs)
        layout.getGlyphs(in: NSRange(location: 0, length: levels.count), glyphs: nil, properties: nil, characterIndexes: nil, bidiLevels: &levels)
        return levels
    }

    /// The letters at the left and the right end of a line's words, where the words end, and the
    /// paragraph's indent when it lies after them, as in a paragraph that reads from right to left.
    private func sides(of words: NSRange, _ levels: [UInt8]) -> (first: Int, last: Int, end: CGFloat, indent: CGFloat) {
        let last = NSMaxRange(words) - 1
        var (left, right) = (words.location, words.location)
        var (leftX, rightX) = (CGFloat.greatestFiniteMagnitude, -CGFloat.greatestFiniteMagnitude)
        // An end of the line is an end of a run of letters that read the same way.
        for glyph in words.location...last where glyph == words.location || glyph == last || levels[glyph] != levels[glyph - 1] || levels[glyph] != levels[glyph + 1] {
            let x = layout.location(forGlyphAt: glyph).x
            if x < leftX { (left, leftX) = (glyph, x) }
            if x >= rightX { (right, rightX) = (glyph, x) }
        }
        var end: CGFloat = 0
        layout.enumerateEnclosingRects(forGlyphRange: words, withinSelectedGlyphRange: NSRange(location: NSNotFound, length: 0), in: container) { rect, _ in
            end = max(end, rect.maxX)
        }
        let style = storage.attribute(.paragraphStyle, at: layout.characterIndexForGlyph(at: words.location), effectiveRange: nil) as? NSParagraphStyle
        let indent = levels[words.location...last].contains(0) ? 0 : style?.headIndent ?? 0
        return (left, right, end - container.lineFragmentPadding, indent)
    }

    /// Where a letter's ink lies on its line, unless it is a chip's or inline code's, whose box
    /// reaches further.
    private func ink(ofGlyph glyph: Int, in line: CGRect) -> ClosedRange<CGFloat>? {
        let index = layout.characterIndexForGlyph(at: glyph)
        let attributes = storage.attributes(at: index, effectiveRange: nil)
        guard attributes[.motileSkill] == nil, attributes[.backgroundColor] == nil,
            let font = attributes[.font] as? PlatformFont
        else { return nil }
        var shape = layout.cgGlyph(at: glyph)
        let bounds = CTFontGetBoundingRectsForGlyphs(font as CTFont, .horizontal, &shape, nil, 1)
        let origin = line.minX + layout.location(forGlyphAt: glyph).x - container.lineFragmentPadding
        return (origin + bounds.minX)...(origin + bounds.maxX)
    }

    private static func blank(_ unit: unichar) -> Bool {
        unit == 0x20 || unit == 0x09 || unit == 0x0A || unit == 0x2028 || unit == 0x00A0
    }

    /// Where each code block's box is, `origin` from the view's corner, with its language and
    /// its code.
    func codeBoxes(origin: CGPoint) -> [(frame: CGRect, language: String, code: String)] {
        var boxes: [(frame: CGRect, language: String, code: String)] = []
        storage.enumerateAttribute(.motileCode, in: NSRange(location: 0, length: storage.length)) { value, range, _ in
            guard let block = value as? CodeBox else { return }
            let glyphs = layout.glyphRange(forCharacterRange: range, actualCharacterRange: nil)
            let frame = block.frame(of: glyphs, in: layout).offsetBy(dx: origin.x, dy: origin.y)
            var code = Self.withLineBreaks((storage.string as NSString).substring(with: range))
            if code.hasSuffix("\n") { code.removeLast() }
            boxes.append((frame: frame, language: block.language, code: code))
        }
        return boxes
    }

    /// Where each table goes, `origin` from the view's corner, over the line that keeps its place.
    func tableBoxes(origin: CGPoint) -> [(frame: CGRect, table: TableContent)] {
        var boxes: [(frame: CGRect, table: TableContent)] = []
        storage.enumerateAttribute(.motileTable, in: NSRange(location: 0, length: storage.length)) { value, range, _ in
            guard let table = value as? TableContent else { return }
            let line = layout.lineFragmentUsedRect(forGlyphAt: layout.glyphIndexForCharacter(at: range.location), effectiveRange: nil)
            let padding = container.lineFragmentPadding
            let frame = CGRect(x: padding, y: line.minY, width: container.size.width - 2 * padding, height: line.height)
            boxes.append((frame.offsetBy(dx: origin.x, dy: origin.y), table))
        }
        return boxes
    }

    /// Lines broken inside a paragraph are joined by line separators, which other apps don't
    /// take for line breaks.
    static func withLineBreaks(_ text: String) -> String {
        text.replacingOccurrences(of: "\u{2028}", with: "\n")
    }
}

/// Fades in the part of a layer under a height, which was just added, and leaves the rest.
enum GrowthFade {
    static func run(on layer: CALayer, size: CGSize, below oldHeight: CGFloat) {
        guard size.height > oldHeight,
            let before = mask(height: size.height, opaqueTop: oldHeight),
            let after = mask(height: 1, opaqueTop: 1)
        else { return }
        // An image in a layer is upright whichever way the layer's geometry runs.
        let mask = CALayer()
        mask.frame = CGRect(origin: .zero, size: size)
        mask.contentsGravity = .resize
        mask.contents = after
        layer.mask = mask
        CATransaction.begin()
        CATransaction.setCompletionBlock { [weak layer] in
            guard let layer, layer.mask === mask else { return }
            layer.mask = nil
        }
        let fade = CABasicAnimation(keyPath: "contents")
        fade.fromValue = before
        fade.toValue = after
        fade.duration = 0.35
        fade.timingFunction = CAMediaTimingFunction(name: .easeOut)
        mask.add(fade, forKey: "fade")
        CATransaction.commit()
    }

    /// A column of pixels, opaque from the top down to `opaqueTop`.
    private static func mask(height: CGFloat, opaqueTop: CGFloat) -> CGImage? {
        let rows = max(1, Int(height.rounded(.up)))
        let context = CGContext(
            data: nil,
            width: 1,
            height: rows,
            bitsPerComponent: 8,
            bytesPerRow: 0,
            space: CGColorSpaceCreateDeviceRGB(),
            bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
        )
        guard let context else { return nil }
        context.clear(CGRect(x: 0, y: 0, width: 1, height: rows))
        context.setFillColor(CGColor(gray: 0, alpha: 1))
        context.fill(CGRect(x: 0, y: CGFloat(rows) - opaqueTop, width: 1, height: opaqueTop))
        return context.makeImage()
    }
}

/// Says how tall text is in a `RowTextView` of some width, without a view, so that rows can be
/// measured off the main thread. Its one text system is used by a thread at a time.
enum TextMeasure {
    private static let lock = NSLock()
    private static let system: TextSystem = {
        let system = TextSystem()
        #if os(macOS)
        // Background layout runs on the main thread, where this text system must not be touched.
        system.layout.backgroundLayoutEnabled = false
        #endif
        return system
    }()

    /// Works out several things of one text, which is set once for them all. `work` runs under the
    /// lock, so it must measure no other text.
    static func read<Result>(_ text: NSAttributedString, _ work: (TextSystem) -> Result) -> Result {
        lock.lock()
        defer { lock.unlock() }
        system.storage.setAttributedString(text)
        return work(system)
    }

    static func height(of text: NSAttributedString, width: CGFloat) -> CGFloat {
        guard text.length > 0 else { return 0 }
        return read(text) { $0.height(forWidth: width) }
    }

    static func widths(of text: NSAttributedString, wrappingAt width: CGFloat) -> (ink: CGFloat, advance: CGFloat) {
        guard text.length > 0 else { return (0, 0) }
        return read(text) { $0.usedWidths(forWidth: width) }
    }

    static func lastLineEnd(of text: NSAttributedString, wrappingAt width: CGFloat) -> CGFloat {
        guard text.length > 0 else { return 0 }
        return read(text) { $0.lastLineEnd(forWidth: width) }
    }

    static func lineTops(of text: NSAttributedString, count: Int, width: CGFloat) -> [CGFloat] {
        guard text.length > 0 else { return [] }
        return read(text) { $0.lineTops(count, forWidth: width) }
    }
}

extension RowTextView {
    /// How far inline code's box reaches past its text, and the room the text beside it keeps. The
    /// text's container is this much wider than its text on each side, so that a box at the start
    /// or the end of a line isn't cut off.
    static let overhang: CGFloat = 4

    /// Places the view so that its text takes `frame`.
    func place(_ frame: CGRect) {
        var frame = frame.insetBy(dx: -Self.overhang, dy: 0)
        frame.size.height += highlightRoom
        self.frame = frame
    }

    /// The room the line under highlighted words takes below the last line's letters.
    var highlightRoom: CGFloat {
        content.hasHighlight ? Self.overhang : 0
    }

    /// Lays out a little of every kind of text once, at launch, so that the first reply doesn't
    /// pay for loading the fonts and the text system while it streams.
    static func warmUp() {
        let view = make()
        let sample = NSMutableAttributedString(attributedString: Typesetter.plain("Warm up", color: Theme.foreground))
        sample.append(Typesetter.code("let warm = true", spans: [0, 3, 2]))
        sample.append(Typesetter.mono("up", color: Theme.mutedForeground))
        sample.append(NSAttributedString(string: "bold", attributes: [.font: Theme.proseBold]))
        sample.append(NSAttributedString(string: "heading", attributes: [.font: Theme.heading(2)]))
        view.content = sample
        _ = view.height(forWidth: 400)
    }
}

/// A row's text with what finding in the thread found drawn over it.
struct FoundText {
    private var base = NSAttributedString()
    private(set) var marks: FoundMarks?

    /// Shows the row's text, without the marks of the row the view showed before.
    mutating func show(_ text: NSAttributedString, in view: RowTextView) {
        base = text
        marks = nil
        view.content = text
    }

    mutating func mark(_ marks: FoundMarks?, in view: RowTextView) {
        guard marks != self.marks else { return }
        self.marks = marks
        view.content = marks.map { Typesetter.found(base, $0) } ?? base
        view.redraw()
    }

    /// Where that part of the text the core sent is in the view.
    func rect(of range: NSRange, in view: RowTextView) -> CGRect? {
        Typesetter.shownRange(range, in: base).flatMap { view.rect(of: $0) }
    }

    /// Where the first whole line at or below `y` in the view starts in the text the core sent.
    func offset(below y: CGFloat, in view: RowTextView) -> Int {
        Typesetter.sentLocation(view.firstCharacter(below: y), in: base)
    }
}
