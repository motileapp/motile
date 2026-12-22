import SwiftUI

/// A card: a box of its own with its edge around it, like a group of settings, a table or a
/// note. What is inside lies on the card. `coversCorners` paints over what is inside past its
/// rounded corners in the colour the card lies on, as a list that scrolls in it, with no clip.
private struct Card: ViewModifier {
    let radius: CGFloat
    let coversCorners: Bool
    @Environment(\.surface) private var outside

    func body(content: Content) -> some View {
        content
            .environment(\.surface, .card)
            .background(Color.themeCard, in: RoundedRectangle(cornerRadius: radius, style: .continuous))
            .overlay {
                if coversCorners {
                    PastCorners(radius: radius).fill(outside.color, style: FillStyle(eoFill: true)).allowsHitTesting(false)
                }
            }
            .overlay { RoundedRectangle(cornerRadius: radius, style: .continuous).strokeBorder(Color.themeBorderCard, lineWidth: 1) }
    }
}

/// What of a rectangle lies past its rounded corners.
private struct PastCorners: Shape {
    let radius: CGFloat

    func path(in rect: CGRect) -> Path {
        var path = Path(rect)
        path.addPath(RoundedRectangle(cornerRadius: radius, style: .continuous).path(in: rect))
        return path
    }
}

/// One row of a card that a lazy list draws a row at a time: the card's top edge on its first
/// row, its bottom edge on its last, and its sides on every one.
private struct CardSlice: ViewModifier {
    let top: Bool
    let bottom: Bool
    let radius: CGFloat

    func body(content: Content) -> some View {
        content
            .environment(\.surface, .card)
            .background {
                Color.clear
                    .overlay {
                        RoundedRectangle(cornerRadius: radius, style: .continuous)
                            .fill(Color.themeCard)
                            .strokeBorder(Color.themeBorderCard, lineWidth: 1)
                            .padding(.top, top ? 0 : -radius)
                            .padding(.bottom, bottom ? 0 : -radius)
                    }
                    .clipped()
            }
    }
}

/// One of a stack of cards: only the stack's outer corners are rounded.
private struct StackedCard: ViewModifier {
    let first: Bool
    let last: Bool

    private var shape: UnevenRoundedRectangle {
        let top = first ? Radius.lg : 0
        let bottom = last ? Radius.lg : 0
        return UnevenRoundedRectangle(
            topLeadingRadius: top, bottomLeadingRadius: bottom, bottomTrailingRadius: bottom, topTrailingRadius: top, style: .continuous
        )
    }

    func body(content: Content) -> some View {
        content
            .environment(\.surface, .card)
            .background(Color.themeCard, in: shape)
            .overlay { shape.strokeBorder(Color.themeBorderCard, lineWidth: 1) }
    }
}

/// The room between the cards of a stack.
let cardStackGap: CGFloat = 3

extension View {
    func card(radius: CGFloat = Radius.lg, coversCorners: Bool = false) -> some View {
        modifier(Card(radius: radius, coversCorners: coversCorners))
    }

    func stackedCard(first: Bool, last: Bool) -> some View {
        modifier(StackedCard(first: first, last: last))
    }

    func cardSlice(top: Bool, bottom: Bool, radius: CGFloat = Radius.lg) -> some View {
        modifier(CardSlice(top: top, bottom: bottom, radius: radius))
    }
}
