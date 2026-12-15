import SwiftUI

/// A line under a panel row's title.
struct PanelItemLine: Hashable {
    let text: String
    var color: Color = .themeMutedForeground
}

/// A row of a bot's memory, pages and routines: its icon beside its title, and its lines under the
/// title, all placed alike in each.
struct PanelItemRow<Trailing: View>: View {
    let icon: Symbol
    var iconColor: Color = .themeForeground
    let title: String
    var titleColor: Color = .themeForeground
    let lines: [PanelItemLine]
    var lineLimit = 1
    @ViewBuilder var trailing: Trailing

    private static var iconSide: CGFloat { scaled(IconSize.md.rawValue) }
    private static var iconGap: CGFloat { 10 }
    private static var lineGap: CGFloat { scaled(6) }

    var body: some View {
        VStack(alignment: .leading, spacing: Self.lineGap) {
            HStack(spacing: Self.iconGap) {
                Image(icon, size: .md)
                    .foregroundStyle(iconColor)
                    .frame(width: Self.iconSide)
                Text(title)
                    .font(.ui(.sm, weight: .medium))
                    .foregroundStyle(titleColor)
                    .lineLimit(1)
                Spacer(minLength: 0)
                // On the title's line without making it taller than the other rows'.
                trailing.frame(height: 0)
            }
            VStack(alignment: .leading, spacing: Self.lineGap) {
                ForEach(Array(lines.enumerated()), id: \.offset) { _, line in
                    Text(line.text)
                        .font(.ui(.xs))
                        .foregroundStyle(line.color)
                        .lineLimit(lineLimit)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            .padding(.leading, Self.iconSide + Self.iconGap)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, 10)
        .padding(.vertical, 8)
        .padding(panelRowMargin)
    }
}

extension PanelItemRow where Trailing == EmptyView {
    init(icon: Symbol, iconColor: Color = .themeForeground, title: String, titleColor: Color = .themeForeground, lines: [PanelItemLine]) {
        self.init(icon: icon, iconColor: iconColor, title: title, titleColor: titleColor, lines: lines) { EmptyView() }
    }
}
