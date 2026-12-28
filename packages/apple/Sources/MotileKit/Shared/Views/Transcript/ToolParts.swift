import Foundation

#if os(macOS)
import AppKit
#else
import UIKit
#endif

/// A part of what an opened tool call shows, as the core makes it.
struct ToolPart {
    enum Kind: String {
        case command, code, output, diff, text
    }

    let kind: Kind
    let text: NSAttributedString
    /// The number of each line of a file, a line each.
    let gutter: NSAttributedString?
    let exitCode: Int?
    /// It has code that came without highlighting.
    let uncoloured: Bool
    /// The lines of code and the widest of them in columns: they don't wrap.
    let lines: Int
    let columns: Int

    init(json: JSON) {
        kind = Kind(rawValue: json.string("kind")) ?? .text
        let words = json.string("text")
        let spans = json["spans"] as? [NSNumber]
        uncoloured = spans == nil && !json.string("language").isEmpty
        exitCode = (json["exit_code"] as? NSNumber)?.intValue
        gutter = json.optionalString("gutter").map { Typesetter.code($0, color: Theme.mutedStrongerForeground) }
        switch kind {
        case .command: text = Typesetter.command(words, spans: spans ?? [])
        case .code: text = Typesetter.code(words, spans: spans ?? [])
        case .diff: text = Typesetter.diff(words)
        case .text: text = Typesetter.mono(words, color: Theme.foreground, spans: spans ?? [])
        case .output:
            let color = json.bool("failed") ? Theme.destructive : Theme.mutedForeground
            text = Typesetter.printed(words, color: color, styles: json["styles"] as? [NSNumber] ?? [])
        }
        (lines, columns) = kind == .code ? CodeSize.of(words) : (0, 0)
    }
}

enum CodeSize {
    /// How many lines the code has and the length of the longest in columns, counting what is wider
    /// than a letter as two.
    static func of(_ code: String) -> (lines: Int, columns: Int) {
        var lines = 1
        var widest = 0
        var current = 0
        for unit in code.utf16 {
            switch unit {
            case 10:
                lines += 1
                widest = max(widest, current)
                current = 0
            case 9: current += 4
            case 0..<0x2e80: current += 1
            default: current += 2
            }
        }
        return (lines, max(widest, current))
    }
}

/// Draws a part of an opened tool call: a command on its strip, or a text under it, which scrolls in
/// its own box when it is code or an output longer than the box.
final class ToolPartView: FlippedView {
    static let tallestBox: CGFloat = scaled(320)
    /// How many lines of a command show until the user opens it.
    static let commandLines = 8
    private static let side: CGFloat = 12
    private static let padding: CGFloat = 8
    private static let buttonInset: CGFloat = 4

    var onSelect: (() -> Void)?
    var onToggle: (() -> Void)?

    private let strip = SurfaceView()
    private let prompt = TextLabel(font: Theme.smallMono, color: Theme.mutedStrongerForeground)
    private let exit = TextLabel(font: Theme.smallMono, color: Theme.destructive)
    private let clip = FlippedView()
    private let fade = EdgeFade()
    private var more: RowButton!
    private let scroll = BoxScrollView()
    private let content = FlippedView()
    private let gutter = RowTextView.make(wraps: false)
    private let wrapping = RowTextView.make()
    private let unwrapped = RowTextView.make(wraps: false)
    private var part: ToolPart?
    private var follows = false
    /// It followed until now: what came with the call's end is still scrolled to.
    private var followed = false
    private var fresh = true

    private var text: RowTextView { part?.kind == .code ? unwrapped : wrapping }

    override init(frame: CGRect) {
        super.init(frame: frame)
        strip.fill = Theme.backgroundSecondaryAccent
        prompt.string = "$"
        gutter.isSelectable = false
        addSubview(strip)
        addSubview(prompt)
        addSubview(exit)
        clip.clipsContent()
        addSubview(clip)
        addSubview(scroll)
        more = RowButton(
            title: "Show More", tooltip: "Show More", radius: RowButton.metrics.radius, hover: Theme.backgroundSecondaryAccentStronger,
            insets: PlatformEdgeInsets(top: Self.buttonInset, left: Self.buttonInset, bottom: Self.buttonInset, right: Self.buttonInset)
        ) { [weak self] in self?.onToggle?() }
        addSubview(more)
        for view in [wrapping, unwrapped] {
            view.onSelect = { [weak self] in self?.onSelect?() }
        }
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    /// `follows` keeps an output that still grows at its end, unless the user scrolled away from it.
    /// `fresh` shows a part of another call than before.
    func show(_ part: ToolPart, follows: Bool, fresh: Bool) {
        self.fresh = self.fresh || fresh || part.kind != self.part?.kind
        self.part = part
        followed = self.follows
        self.follows = follows && part.kind == .output
        text.content = part.text
        gutter.content = part.gutter ?? NSAttributedString()
        exit.string = part.exitCode.map { "exit \($0)" } ?? ""
    }

    /// Places it all in `width` and says how tall it is.
    func layout(width: CGFloat, open: Bool) -> CGFloat {
        guard let part else { return 0 }
        let isCommand = part.kind == .command
        let scrolls = part.kind == .code || part.kind == .output
        strip.isHidden = !isCommand
        prompt.isHidden = !isCommand
        exit.isHidden = part.exitCode == nil
        more.isHidden = true
        clip.isHidden = scrolls
        scroll.isHidden = !scrolls
        gutter.isHidden = part.gutter == nil
        defer { fresh = false }
        if scrolls { return layoutBox(part, width: width) }
        if text.superview !== clip { clip.addSubview(text) }
        guard isCommand else {
            clip.mask(fade: nil)
            let height = text.height(forWidth: width - 2 * Self.side)
            clip.frame = CGRect(x: Self.side, y: Self.padding, width: width - 2 * Self.side, height: height)
            text.place(clip.bounds)
            return height + 2 * Self.padding
        }
        return layoutCommand(width: width, open: open)
    }

    private func layoutCommand(width: CGFloat, open: Bool) -> CGFloat {
        let start = Self.side + 2 * Theme.smallMono.letterWidth
        let exitWidth = exit.isHidden ? 0 : exit.natural.width
        let inner = width - start - Self.side - (exitWidth > 0 ? exitWidth + Self.side : 0)
        let whole = text.height(forWidth: inner)
        let clamped = LineRoom.height(lines: Self.commandLines, font: Theme.smallMono, lineHeight: Theme.codeLineHeight)
        let isLong = whole > clamped + 1
        let cut = isLong && !open
        let height = cut ? clamped : whole
        clip.frame = CGRect(x: start, y: Self.padding, width: inner, height: height)
        text.place(CGRect(x: 0, y: 0, width: inner, height: whole))
        clip.mask(fade: cut ? fade : nil)
        fade.update(frame: clip.bounds, above: 0, below: cut ? EdgeFade.length : 0)
        let line = LineRoom.height(lines: 1, font: Theme.smallMono, lineHeight: Theme.codeLineHeight)
        let labelY = Self.padding + ((line - prompt.natural.height) / 2).rounded()
        // The Mac's field draws its words a little in from its side.
        let wordsIn = (prompt.natural.width - prompt.attributed.size().width) / 2
        prompt.frame = CGRect(origin: CGPoint(x: Self.side - wordsIn, y: labelY), size: prompt.natural)
        exit.frame = CGRect(x: width - Self.side - exitWidth + wordsIn, y: labelY, width: exitWidth, height: prompt.natural.height)
        var bottom = clip.frame.maxY + Self.padding
        if isLong {
            let words = open ? "Show Less" : "Show More"
            more.rename(words, tip: words)
            more.isHidden = false
            more.frame = CGRect(x: 0, y: clip.frame.maxY, width: more.width, height: RowButton.metrics.height + 2 * Self.buttonInset)
            bottom = more.frame.maxY
        }
        strip.frame = CGRect(x: 0, y: 0, width: width, height: bottom)
        return bottom
    }

    private func layoutBox(_ part: ToolPart, width: CGFloat) -> CGFloat {
        if text.superview !== content { content.addSubview(text) }
        if gutter.superview !== content { content.addSubview(gutter) }
        let atEnd = fresh || scroll.isAtEnd
        let numbers = part.gutter.map { _ in gutterWidth(part) } ?? 0
        let start = Self.side + (numbers > 0 ? numbers + Self.side : 0)
        var inner = width - start - Self.side
        let height: CGFloat
        if part.kind == .code {
            inner = max(inner, CGFloat(part.columns + 1) * Theme.codeFont.letterWidth)
            height = LineRoom.height(lines: part.lines, font: Theme.codeFont, lineHeight: Theme.codeLineHeight)
        } else {
            height = text.height(forWidth: inner)
        }
        // Text that doesn't wrap starts at its view's edge, where `place` leaves room for an overhang.
        let area = CGRect(x: start, y: Self.padding, width: inner, height: height)
        if part.kind == .code { text.frame = area } else { text.place(area) }
        gutter.frame = CGRect(x: Self.side, y: Self.padding, width: numbers, height: height)
        let size = CGSize(width: start + inner + Self.side, height: height + 2 * Self.padding)
        let box = min(size.height, Self.tallestBox)
        scroll.frame = CGRect(x: 0, y: 0, width: width, height: box)
        scroll.setContent(content, size: size)
        if fresh { scroll.rewind() }
        if follows || followed, atEnd { scroll.scrollToEnd() }
        return box
    }

    private func gutterWidth(_ part: ToolPart) -> CGFloat {
        let columns = part.gutter?.string.prefix { $0 != "\n" }.count ?? 0
        return ceil(CGFloat(columns) * Theme.codeFont.letterWidth)
    }

    func clearSelection() {
        wrapping.clearSelection()
        unwrapped.clearSelection()
    }
}

extension FlippedView {
    func clipsContent() {
        #if os(macOS)
        wantsLayer = true
        layer?.masksToBounds = true
        #else
        clipsToBounds = true
        #endif
    }

    func mask(fade: EdgeFade?) {
        #if os(macOS)
        layer?.mask = fade
        #else
        layer.mask = fade
        #endif
    }
}
