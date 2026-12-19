import SwiftUI

/// A round button over a list's rows with an arrow, which goes to their top or their bottom, as
/// the transcript's do: on glass on iOS, on the popover's colour on the Mac.
struct JumpButton: View {
    let symbol: Symbol
    let tip: String
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            #if os(iOS)
            Image(symbol, size: .lg)
            #else
            Image(symbol, size: ControlSize.regular.symbol)
            #endif
        }
        .buttonStyle(JumpButtonStyle())
        .tooltip(tip)
        .accessibilityLabel(tip)
    }
}

private struct JumpButtonStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        JumpFace(label: configuration.label, pressed: configuration.isPressed)
            .lightsAtOnce(configuration)
    }
}

private struct JumpFace<Label: View>: View {
    private static var side: CGFloat { TranscriptView.jumpButtonSide }
    let label: Label
    let pressed: Bool
    @State private var hovered = false

    var body: some View {
        #if os(iOS)
        label
            .foregroundStyle(Color.themeForeground)
            .frame(width: Self.side, height: Self.side)
            .contentShape(Circle())
            .glassButton(in: Circle())
        #else
        label
            .foregroundStyle(Color.themeForeground)
            .frame(width: Self.side, height: Self.side)
            .background(Circle().fill(hovered || pressed ? Color.themeBorderPopover : Color.themePopover))
            .overlay(Circle().strokeBorder(Color.themeBorderPopover, lineWidth: 1))
            .shadow(.md)
            .background(FloatingButtonMark())
            .contentShape(Circle())
            .onHover { hovered = $0 }
        #endif
    }
}

/// Where a list is scrolled, for its ways to the top and the bottom. The newest rows are at the
/// top, so this is the transcript's turned over: the way to the top shows once the list is a
/// screen down, and the way to the bottom once it is three screens down, until the last screen.
@Observable
final class ListJumps {
    private(set) var showsTop = false
    private(set) var showsBottom = false
    /// Scrolls the list to its top, or to its bottom.
    @ObservationIgnored var go: (_ toBottom: Bool) -> Void = { _ in }

    func update(above: CGFloat, below: CGFloat, screen: CGFloat) {
        let top = screen > 0 && above >= screen
        let bottom = screen > 0 && above >= screen * 3 && below >= screen
        if top != showsTop { showsTop = top }
        if bottom != showsBottom { showsBottom = bottom }
    }
}

/// The ways to a list's top and bottom, over it.
struct ListJumpButtons: View {
    let jumps: ListJumps

    var body: some View {
        VStack(spacing: 0) {
            if jumps.showsTop {
                JumpButton(symbol: .arrowUp, tip: "Scroll to top") { jumps.go(false) }
            }
            Spacer(minLength: 0)
            if jumps.showsBottom {
                JumpButton(symbol: .arrowDown, tip: "Scroll to bottom") { jumps.go(true) }
            }
        }
        .frame(maxWidth: .infinity)
        .padding(.vertical, TranscriptView.jumpButtonGap)
    }
}
