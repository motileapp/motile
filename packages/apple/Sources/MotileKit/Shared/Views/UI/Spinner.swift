import SwiftUI

/// What is under way: Lucide's loader, turning, in the colour of the text around it.
struct Spinner: View {
    /// The loader reaches every side of its square, so it is drawn smaller in it to look as
    /// large as the symbols it stands in for.
    static let fill: CGFloat = 0.85
    static let turn = 1.2
    /// A turn of a `slow` one, for something that works for minutes, as a run of GitHub Actions.
    static let slowTurn = 2.4

    var size: IconSize = ControlSize.regular.symbol
    var slow = false
    @State private var turned = false

    var body: some View {
        let side = PlatformImage.symbolSide(size)
        Image(.loader, side: side * Self.fill)
            .frame(width: side, height: side)
            .animation(.linear(duration: slow ? Self.slowTurn : Self.turn).repeatForever(autoreverses: false)) { loader in
                loader.rotationEffect(.degrees(turned ? 360 : 0))
            }
            .onAppear { turned = true }
            .accessibilityLabel("Working")
    }
}

/// A symbol that turns while `turning`, and finishes the turn it is on once that ends. Each of its
/// `presses` and each start turns it at least once, so that a press is seen even when nothing waits.
struct TurningSymbol: View {
    let symbol: Symbol
    var size: IconSize = ControlSize.regular.symbol
    let turning: Bool
    var presses = 0
    @State private var shown = Shown()
    @State private var changes = 0

    /// The angle last drawn, which a change of `turning` goes on from, and the angle it turns to at least.
    private final class Shown {
        var angle = 0.0
        var until = 0.0
    }

    var body: some View {
        Image(symbol, size: size)
            .keyframeAnimator(initialValue: 0.0, trigger: changes) { image, angle in
                shown.angle = angle
                return image.rotationEffect(.degrees(angle))
            } keyframes: { _ in
                let from = shown.angle
                let to = turning ? from + 360 * 10_000 : max((from / 360).rounded(.up) * 360, shown.until)
                if to > from {
                    LinearKeyframe(to, duration: (to - from) / 360 * Spinner.turn)
                } else {
                    MoveKeyframe(to)
                }
            }
            .onChange(of: turning, initial: true) { change(starts: turning) }
            .onChange(of: presses) { change(starts: true) }
    }

    private func change(starts: Bool) {
        if starts { shown.until = ((shown.angle / 360).rounded(.down) + 1) * 360 }
        changes += 1
    }
}
