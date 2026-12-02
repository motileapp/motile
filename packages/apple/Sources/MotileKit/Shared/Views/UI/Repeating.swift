import SwiftUI

extension View {
    /// Does `action` again and again while the control is held, after a moment, as a keyboard's
    /// keys do. The control's own action does it the first time.
    func repeating(_ action: @escaping () -> Void) -> some View {
        modifier(Repeating(action: action))
    }
}

private struct Repeating: ViewModifier {
    static let delay: TimeInterval = 0.45
    static let every: TimeInterval = 0.06

    let action: () -> Void
    @State private var timer: Timer?

    func body(content: Content) -> some View {
        content.simultaneousGesture(
            DragGesture(minimumDistance: 0)
                .onChanged { _ in
                    guard timer == nil else { return }
                    timer = Timer.scheduledTimer(withTimeInterval: Self.delay, repeats: false) { _ in
                        timer = Timer.scheduledTimer(withTimeInterval: Self.every, repeats: true) { _ in action() }
                    }
                }
                .onEnded { _ in
                    timer?.invalidate()
                    timer = nil
                })
    }
}
