import SwiftUI

/// How every list a dropdown draws is set: rows as tall as a regular control, the same room around
/// them, and a search over them whose symbol and words line up with the rows'.
enum DropdownList {
    /// The room between the card's edge and its rows' lights.
    static let padding: CGFloat = 4
    static let rowHeight = max(ControlSize.regular.height, Platform.minimumPress)
    /// The room between a row's side, which is the card's, and what it shows.
    static let rowPadding = padding + 8
    /// The room between a row's symbol and its words.
    static let gap: CGFloat = 8
    static let font = Font.ui(.sm)
    #if os(macOS)
    /// `font` for the search's `LineField`.
    static let lineFont = NSFont.ui(.sm)
    #endif
    static let symbol = IconSize.md
    static let check = IconSize.sm
    /// The room around a row's light: only drawn, so that the rows' presses meet, and reach the card's sides.
    static let light = EdgeInsets(top: 1, leading: padding, bottom: 1, trailing: padding)
    /// Around a list of rows, so that the first and last rows' lights stand `padding` from the card's edges.
    static let edges = EdgeInsets(top: padding - light.top, leading: 0, bottom: padding - light.bottom, trailing: 0)
    static let lightRadius = ControlSize.regular.radius
    /// The card's corners, concentric with its rows' lights.
    static let radius = lightRadius + padding
    /// The search over the list stands where a row would, its symbol over the rows' symbols.
    static let searchHeight = rowHeight + 2 * padding
    static let searchPadding = rowPadding
}

extension View {
    /// A row of a dropdown's list, lit by `.dropdownLight()`.
    func dropdownRow() -> some View {
        font(DropdownList.font)
            .foregroundStyle(Color.themeForeground)
            .padding(.horizontal, DropdownList.rowPadding)
            .frame(minHeight: DropdownList.rowHeight)
            .contentShape(Rectangle())
    }

    /// Makes it the row at `index` of a dropdown's list, lit while `navigator` has it, which the
    /// pointer moves as the keys do.
    func dropdownItem(_ index: Int, navigator: Binding<Navigator>, items: [NavItem], action: @escaping () -> Void) -> some View {
        button(.dropdownLight(lit: navigator.wrappedValue.isHighlighted(index)), action: action)
            .onHover { inside in
                if inside {
                    navigator.wrappedValue.hover(index, items: items)
                } else {
                    navigator.wrappedValue.leave(index)
                }
            }
    }
}

extension ButtonStyle where Self == HighlightButtonStyle {
    /// The light of a dropdown's row, where its navigator is: under the pointer or the arrow keys.
    static func dropdownLight(lit: Bool) -> HighlightButtonStyle {
        .highlight(radius: DropdownList.lightRadius, lit: lit, inset: DropdownList.light, hovered: false)
    }
}

/// What a group of a dropdown's rows is, and what it is about on the right.
struct DropdownTitle: View {
    let title: String
    var about: String?

    init(_ title: String, about: String? = nil) {
        self.title = title
        self.about = about
    }

    var body: some View {
        HStack(spacing: DropdownList.gap) {
            Text(title)
                .foregroundStyle(Color.themeMutedForeground)
            Spacer(minLength: 0)
            if let about {
                Text(about)
                    .foregroundStyle(Color.themeMutedStrongerForeground)
                    .lineLimit(1)
            }
        }
        .font(ControlSize.regular.font)
        .padding(.horizontal, DropdownList.rowPadding)
        .padding(.top, 8)
        .padding(.bottom, 4)
    }
}
