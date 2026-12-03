import SwiftUI

/// Buttons over a picture held in one overlay pill, as tall as a large overlay button. Each is an
/// `overlayGhost` button of `PillButton.size` with `PillButton.margin` as its own room, so that it
/// lights inside the pill and leaves no gap to miss.
struct ButtonPill<Content: View>: View {
    @ViewBuilder let content: () -> Content

    var body: some View {
        HStack(spacing: 0, content: content)
            .frame(height: ControlSize.large.height)
            .background {
                Capsule(style: .continuous)
                    .fill(Color.themeOverlayButton)
                    .overlay { Capsule(style: .continuous).strokeBorder(Color.themeBorderOverlayButton, lineWidth: 1) }
            }
    }
}

/// A button inside a `ButtonPill`.
enum PillButton {
    static let size = ControlSize.regular
    /// How far inside the button its light stands, which with `margin` leaves 3 points around it.
    static let lightInset: CGFloat = 1

    /// Its room around its light, out to the pill's edges. Toward a neighbour it has none, so that
    /// the two touch.
    static func margin(first: Bool, last: Bool) -> EdgeInsets {
        let room = (ControlSize.large.height - size.height) / 2
        return EdgeInsets(top: room, leading: first ? room : 0, bottom: room, trailing: last ? room : 0)
    }
}
