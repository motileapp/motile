#if os(iOS)
import SwiftUI

/// A fact a details sheet says: its name, then its value with the icon its card on the Mac gives it, if any.
/// A long value goes on to more lines rather than being cut.
struct Detail: Identifiable {
    enum Icon {
        case symbol(Symbol, tint: Color? = nil)
        case agent(Agent)
        case project(Project?)
        case bot(BotInfo)
        case group([GroupFace])
    }

    let title: String
    let value: String
    var icon: Icon?
    var tone: Color = .themeForeground
    /// Prose, which goes under its name, as wide as the row, once it doesn't fit beside it.
    var isProse = false

    var id: String { title }
}

struct DetailRow: View {
    private static let valueGap: CGFloat = 16
    private static let iconGap: CGFloat = 6
    private static let lineGap: CGFloat = 4

    let detail: Detail

    var body: some View {
        if detail.isProse {
            ViewThatFits(in: .horizontal) {
                beside
                under
            }
        } else {
            beside
        }
    }

    private var beside: some View {
        HStack(alignment: .firstTextBaseline, spacing: Self.valueGap) {
            Text(detail.title).fixedSize()
            Spacer(minLength: 0)
            value
        }
    }

    private var under: some View {
        VStack(alignment: .leading, spacing: Self.lineGap) {
            Text(detail.title)
            Text(detail.value).foregroundStyle(detail.tone)
        }
    }

    /// The icon stands right before the first line's words, which may start further in than the lines under them.
    private var value: some View {
        HStack(alignment: .firstTextBaseline, spacing: Self.iconGap) {
            if detail.icon != nil {
                icon.alignmentGuide(.firstTextBaseline) { $0[VerticalAlignment.center] + Self.firstLineMiddle }
                    .hidden()
            }
            BalancedText(detail.value)
                .multilineTextAlignment(.trailing)
        }
        .overlayPreferenceValue(Text.LayoutKey.self) { texts in
            GeometryReader { space in
                if let text = texts.first, let line = text.layout.first {
                    let start = space[text.origin].x + line.typographicBounds.rect.minX
                    let middle = space[text.origin].y + line.typographicBounds.origin.y - Self.firstLineMiddle
                    icon.frame(width: max(0, start - Self.iconGap), height: max(0, 2 * middle), alignment: .trailing)
                }
            }
        }
        .foregroundStyle(detail.tone)
    }

    /// From the first line's baseline up to the middle of its letters.
    private static var firstLineMiddle: CGFloat {
        let font = UIFont.preferredFont(forTextStyle: .body)
        return (font.ascender + font.descender) / 2
    }

    @ViewBuilder private var icon: some View {
        switch detail.icon {
        case .symbol(let symbol, let tint): Image(symbol, size: .md).foregroundStyle(tint ?? detail.tone)
        case .agent(let agent): AgentIcon(agent: agent, size: .md)
        case .project(let project): ProjectIcon(project: project, size: .md)
        case .bot(let bot): BotFace(bot: bot, size: .lg, moving: true)
        case .group(let faces): GroupFaces(faces: faces, size: .lg)
        case nil: EmptyView()
        }
    }
}
#endif
