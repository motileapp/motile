#if os(iOS)
import SwiftUI

/// A fact a details sheet says: its name, then its value with the icon its card on the Mac gives it, if any,
/// in the list's value colour unless its tone asks to be seen. A long value goes on to more lines
/// rather than being cut.
struct Detail: Identifiable {
    enum Icon {
        case symbol(Symbol, tint: Color? = nil)
        case agent(Agent)
        case project(Project?)
    }

    let title: String
    let value: String
    var icon: Icon?
    var tone: Color = .themeMutedForeground

    var id: String { title }
}

struct DetailRow: View {
    private static let valueGap: CGFloat = 16
    private static let iconGap: CGFloat = 6

    let detail: Detail

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: Self.valueGap) {
            Text(detail.title).fixedSize()
            Spacer(minLength: 0)
            HStack(alignment: .firstTextBaseline, spacing: Self.iconGap) {
                if detail.icon != nil {
                    icon.alignmentGuide(.firstTextBaseline) { $0[VerticalAlignment.center] + Self.firstLineMiddle }
                }
                Text(detail.value)
                    .multilineTextAlignment(.trailing)
            }
            .foregroundStyle(detail.tone)
        }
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
        case nil: EmptyView()
        }
    }
}
#endif
