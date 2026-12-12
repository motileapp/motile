import SwiftUI

/// Lights up what the pointer is over, what is selected and what is `lit`. What is selected is
/// lit no further. The light is drawn `inset` from the view's edges: that margin looks empty but
/// is the view's, so neighbours leave no gap to miss. What is `faded` is in the muted colour
/// until it lights up. A view that follows the pointer itself passes `hovered`, so that the
/// pointer is followed once. What is `small`, like a tab, lights as a control does, not as a row.
/// What is `opaque` lies on the surface's own colour when unlit, so what slides under it stays hidden.
private struct HoverHighlight: ViewModifier {
    let radius: CGFloat
    let selected: Bool
    let lit: Bool
    let inset: EdgeInsets
    let faded: Bool
    let hovered: Bool?
    let small: Bool
    let opaque: Bool
    @State private var tracked = false
    @Environment(\.surface) private var surface
    @Environment(\.isEnabled) private var enabled

    private var hovering: Bool { hovered ?? tracked }

    @ViewBuilder func body(content: Content) -> some View {
        let light = self.light
        let shape = RoundedRectangle(cornerRadius: radius, style: .continuous)
        let lighted = tinted(content)
            .background {
                ZStack {
                    if opaque { shape.fill(surface.color) }
                    shape.fill(light.map { surface.color($0) } ?? Color.clear)
                }
                .padding(inset)
            }
            .environment(\.row, light)
        if hovered == nil {
            lighted.onHover { tracked = $0 }
        } else {
            lighted
        }
    }

    @ViewBuilder private func tinted(_ content: Content) -> some View {
        if faded {
            content.foregroundStyle(text)
        } else {
            content
        }
    }

    private var light: Surface.Layer? {
        if selected { return small ? .controlLit : .rowSelected }
        guard enabled && (hovering || lit) else { return nil }
        return small ? .control : .row
    }

    private var text: Color {
        guard enabled else { return Color.themeMutedStrongerForeground }
        guard selected || hovering || lit else { return Color.themeMutedForeground }
        return Color.themeForeground
    }
}

extension View {
    func hoverHighlight(
        radius: CGFloat = Radius.md, selected: Bool = false, lit: Bool = false, inset: EdgeInsets = EdgeInsets(), faded: Bool = false,
        hovered: Bool? = nil, small: Bool = false, opaque: Bool = false
    ) -> some View {
        modifier(
            HoverHighlight(
                radius: radius, selected: selected, lit: lit, inset: inset, faded: faded, hovered: hovered, small: small, opaque: opaque
            )
        )
    }
}

/// Text in the foreground colour while the row it lies on is lit, under the pointer, under a
/// finger or selected, and `unlit` otherwise.
private struct RowText: ViewModifier {
    let unlit: Color
    @Environment(\.row) private var row

    func body(content: Content) -> some View {
        content.foregroundStyle(row != nil ? Color.themeForeground : unlit)
    }
}

extension View {
    func rowText(unlit: Color = .themeMutedForeground) -> some View {
        modifier(RowText(unlit: unlit))
    }
}

/// What a button looks like under the pointer and under a finger: the same light. A button that
/// is selected, or `lit` as the one the arrow keys are on, has it without either. All of the
/// label takes the click, so wherever it lights it can be pressed.
struct HighlightButtonStyle: ButtonStyle {
    var radius: CGFloat = Radius.md
    var selected = false
    var lit = false
    var inset = EdgeInsets()
    var faded = false
    var hovered: Bool?
    var small = false
    var opaque = false

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .contentShape(Rectangle())
            .hoverHighlight(
                radius: radius, selected: selected, lit: lit || configuration.isPressed, inset: inset, faded: faded, hovered: hovered,
                small: small, opaque: opaque
            )
            .lightsAtOnce(configuration, selected: selected || lit)
    }
}

/// A button whose own look says what it does, like a picture: under a finger it is lit, at
/// opacity lit-picture.
struct DimButtonStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .contentShape(Rectangle())
            .opacity(.litPicture, when: configuration.isPressed)
            .lightsAtOnce(configuration)
    }
}

extension ButtonStyle where Self == HighlightButtonStyle {
    static func highlight(
        radius: CGFloat = Radius.md, selected: Bool = false, lit: Bool = false, inset: EdgeInsets = EdgeInsets(), faded: Bool = false,
        hovered: Bool? = nil, small: Bool = false, opaque: Bool = false
    ) -> HighlightButtonStyle {
        HighlightButtonStyle(
            radius: radius, selected: selected, lit: lit, inset: inset, faded: faded, hovered: hovered, small: small, opaque: opaque
        )
    }
}

extension View {
    /// Lights and unlights at once as it is pressed or selected, where iOS would fade what a tap
    /// changes into the button's next look, and where a scroll view would light it only as the
    /// finger lifts.
    func lightsAtOnce(_ configuration: ButtonStyleConfiguration, selected: Bool = false) -> some View {
        #if os(iOS)
        animation(nil, value: configuration.isPressed)
            .animation(nil, value: selected)
            .background(ImmediateTouches())
        #else
        animation(nil, value: configuration.isPressed)
            .animation(nil, value: selected)
        #endif
    }

    /// Makes the view a button, with that light unless it has another style.
    func button(_ style: some ButtonStyle = .highlight(), action: @escaping () -> Void) -> some View {
        Button(action: action) { self }
            .buttonStyle(style)
    }
}

/// As tall as it is on the Mac, and where fingers press it at least as tall as a finger needs.
func pressable(_ height: CGFloat) -> CGFloat {
    max(scaled(height), Platform.minimumPress)
}

#if os(iOS)
/// Has the scroll view it lies in pass a touch on at once.
private struct ImmediateTouches: UIViewRepresentable {
    func makeUIView(context: Context) -> Finder { Finder() }

    func updateUIView(_ view: Finder, context: Context) {}

    final class Finder: UIView {
        override func didMoveToWindow() {
            super.didMoveToWindow()
            isUserInteractionEnabled = false
            let scroll = sequence(first: superview, next: { $0?.superview }).lazy.compactMap { $0 as? UIScrollView }.first
            scroll?.delaysContentTouches = false
        }
    }
}
#endif
