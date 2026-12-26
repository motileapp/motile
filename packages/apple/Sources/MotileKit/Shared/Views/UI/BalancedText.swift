import SwiftUI

/// Text whose lines come out about as long as each other where it wraps, as CSS's
/// `text-wrap: balance`. Text cut at `maxLines` fills them instead. What sizes itself to it gets
/// the width of its lines as they wrap in `room`, or of its one line without it.
struct BalancedText: View {
    private let text: String
    private let maxLines: Int?
    private let room: CGFloat?

    init(_ text: String, maxLines: Int? = nil, room: CGFloat? = nil) {
        self.text = text
        self.maxLines = maxLines
        self.room = room
    }

    var body: some View {
        BalancedLines(room: room) {
            Text(text).lineLimit(maxLines)
            Text(text).lineLimit(nil).hidden()
            Text(text.unbreakableRanges.map { String(text[$0]) }.joined(separator: "\n")).lineLimit(nil).hidden()
        }
    }
}

/// Lays out the text shown, measured by the same text uncut and by its words, each on its own line.
private struct BalancedLines: Layout {
    let room: CGFloat?

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let (shown, uncut, words) = (subviews[0], subviews[1], subviews[2])
        func size(_ text: LayoutSubview, _ width: CGFloat?) -> CGSize {
            text.sizeThatFits(ProposedViewSize(width: width, height: nil))
        }
        guard let width = proposal.width ?? room, width.isFinite, width > 0 else { return size(shown, proposal.width) }
        let widest = size(shown, width)
        let isCut = size(uncut, width).height > widest.height
        guard !isCut, size(uncut, nil).height < widest.height else { return widest }
        let balanced = TextBalance.narrowest(from: size(words, nil).width, to: width) { size(uncut, $0).height <= widest.height }
        // As wide as it was measured, so that it wraps alike in the width it asked for.
        return CGSize(width: balanced, height: size(shown, balanced).height)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        for text in subviews { text.place(at: bounds.origin, proposal: ProposedViewSize(bounds.size)) }
    }
}

enum TextBalance {
    /// The narrowest whole width that `fits`, no narrower than `least`, or `width`, which does.
    static func narrowest(from least: CGFloat, to width: CGFloat, fits: (CGFloat) -> Bool) -> CGFloat {
        var (narrow, wide) = (ceil(least) - 1, width)
        while wide - narrow > 1 {
            let middle = ((narrow + wide) / 2).rounded()
            if fits(middle) {
                wide = middle
            } else {
                narrow = middle
            }
        }
        return wide
    }
}

extension String {
    /// The parts no line breaks inside of: words, a path's folders, single Chinese characters.
    var unbreakableRanges: [Range<String.Index>] {
        let whole = CFRange(location: 0, length: utf16.count)
        let tokenizer = CFStringTokenizerCreate(nil, self as CFString, whole, kCFStringTokenizerUnitLineBreak, nil)
        var ranges: [Range<String.Index>] = []
        while !CFStringTokenizerAdvanceToNextToken(tokenizer).isEmpty {
            let token = CFStringTokenizerGetCurrentTokenRange(tokenizer)
            guard let range = Range(NSRange(location: token.location, length: token.length), in: self) else { continue }
            let word = self[range]
            guard let last = word.lastIndex(where: { !$0.isWhitespace }) else { continue }
            ranges.append(range.lowerBound..<index(after: last))
        }
        return ranges
    }
}
