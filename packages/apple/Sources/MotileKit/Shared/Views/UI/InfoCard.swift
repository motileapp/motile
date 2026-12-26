import SwiftUI

/// How wide an `InfoCard` without a width of its own is, and how tall its rows of one line are.
enum InfoCardSize {
    static let minWidth: CGFloat = 160
    static let maxWidth: CGFloat = 320
    static let side: CGFloat = 12
    /// What the title of the widest card wraps in.
    static let titleRoom = maxWidth - 2 * side
    /// The title's line, which a section of one line is as tall as.
    static let lineHeight = ceil(PlatformFont.ui(.sm, weight: .medium).textLineHeight)
}

/// A card that says what something is, hung from its chip, its avatar or its row in the sidebar:
/// its whole name, on as many lines as it takes, with an icon before it and words under it where it
/// has them, then its sections, each under a line across the card.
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
        if width == nil {
            FittedWidth { card }
        } else {
            card
        }
    }

    private var card: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 10) {
                icon
                VStack(alignment: .leading, spacing: 2) {
                    BalancedText(title, room: InfoCardSize.titleRoom)
                        .font(.ui(.sm, weight: .medium))
                        .foregroundStyle(Color.themeForeground)
                    if let subtitle {
                        BalancedText(subtitle, maxLines: 2, room: InfoCardSize.titleRoom)
                            .font(.ui(.xs))
                            .foregroundStyle(Color.themeMutedForeground)
                    }
                }
            }
            .frame(minHeight: InfoCardSize.lineHeight, alignment: .leading)
            .padding(.horizontal, InfoCardSize.side)
            .padding(.vertical, 10)
            sections
        }
        .frame(minWidth: width, maxWidth: width ?? .infinity, alignment: .leading)
        .dropdownCard()
    }
}

/// Lays out an `InfoCard` without a width of its own as wide as what it holds, from its narrowest
/// to its widest, and never wider than the room it is given, nor taller, where a section scrolls.
private struct FittedWidth: Layout {
    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        guard let card = subviews.first else { return .zero }
        let natural = card.sizeThatFits(.unspecified).width
        let fitted = min(max(natural, InfoCardSize.minWidth), InfoCardSize.maxWidth)
        let width = min(fitted, proposal.width ?? .infinity)
        return card.sizeThatFits(ProposedViewSize(width: width, height: proposal.height))
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        subviews.first?.place(at: bounds.origin, proposal: ProposedViewSize(bounds.size))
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
    private static var end: CGFloat { 10 }

    var scrolls = false
    @ViewBuilder let content: () -> Content

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            ThemeDivider()
            if scrolls {
                FadingScroll(maxHeight: .infinity, padding: Self.end) { lines.padding(.horizontal, InfoCardSize.side - Self.end) }
            } else {
                lines.padding(.horizontal, InfoCardSize.side).padding(.vertical, Self.end)
            }
        }
    }

    private var lines: some View {
        VStack(alignment: .leading, spacing: 10) { content() }
            .frame(minHeight: InfoCardSize.lineHeight, alignment: .leading)
    }
}
