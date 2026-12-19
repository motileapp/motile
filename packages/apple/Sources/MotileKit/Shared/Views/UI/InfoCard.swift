import SwiftUI

/// A card that says what something is, hung from its chip, its avatar or its row in the sidebar:
/// its name, with an icon before it and words under it where it has them, then its sections, each
/// under a line across the card. It is `width` wide, or as wide as it is offered.
struct InfoCard<Icon: View, Sections: View>: View {
    let title: String
    let subtitle: String?
    let width: CGFloat?
    let icon: Icon
    let sections: Sections

    init(
        title: String, subtitle: String? = nil, width: CGFloat? = nil,
        @ViewBuilder icon: () -> Icon, @ViewBuilder sections: () -> Sections
    ) {
        self.title = title
        self.subtitle = subtitle
        self.width = width
        self.icon = icon()
        self.sections = sections()
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 10) {
                icon
                VStack(alignment: .leading, spacing: 2) {
                    Text(title)
                        .font(.ui(.sm, weight: .medium))
                        .foregroundStyle(Color.themeForeground)
                        .lineLimit(1)
                    if let subtitle {
                        Text(subtitle)
                            .font(.ui(.xs))
                            .foregroundStyle(Color.themeMutedForeground)
                            .lineLimit(2)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 10)
            sections
        }
        .frame(minWidth: width, maxWidth: width ?? .infinity, alignment: .leading)
        .dropdownCard()
    }
}

extension InfoCard where Icon == EmptyView {
    init(title: String, subtitle: String? = nil, width: CGFloat? = nil, @ViewBuilder sections: () -> Sections) {
        self.init(title: title, subtitle: subtitle, width: width, icon: { EmptyView() }, sections: sections)
    }
}

/// One of an `InfoCard`'s sections: a line across the card, then its lines or its button. One that
/// `scrolls` scrolls its lines where the window is too short, fading at the hidden ends.
struct InfoSection<Content: View>: View {
    private static var padding: CGFloat { 12 }

    var scrolls = false
    @ViewBuilder let content: () -> Content

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            ThemeDivider()
            if scrolls {
                FadingScroll(maxHeight: .infinity, padding: Self.padding) { lines }
            } else {
                lines.padding(Self.padding)
            }
        }
    }

    private var lines: some View {
        VStack(alignment: .leading, spacing: 10) { content() }
    }
}
