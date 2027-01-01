#if os(iOS)
import SwiftUI

/// What the Mac has in the panel beside the thread: the changes in the folder the thread works
/// in, its files, the files opened from either, and the agents the thread started. On a phone it
/// is under the thread, which a swipe to the left slides aside, with a button back to the thread
/// before its tabs; in a wide window it is beside it.
struct PanelScreen: View {
    /// The back button and the room above and under it.
    private static let barHeight = GlassButtonStyle.side + 10
    /// How far the bar reaches into the status bar's room, so that its button is level with the thread's.
    private static let barLift: CGFloat = 7
    @Environment(AppStore.self) private var store
    /// The panel is a pane beside the thread, with its own buttons to cover the thread and to close.
    var beside = false
    /// The side chat's composer, in the window, where a tap keeps the keyboard up.
    @State private var composer: CGRect?
    @State private var topInset: CGFloat = 0

    var body: some View {
        let tabs = store.rightPanel.tabs
        let barHeight = beside ? PanelTabStrip.height : Self.barHeight
        let edge = PanelTabStrip.edge(in: barHeight)
        VStack(spacing: 0) {
            HStack(spacing: 0) {
                if !beside {
                    backButton
                }
                PanelTabStrip(tabs: tabs, edge: edge, leading: edge)
                    .onGeometryChange(for: CGRect.self) { $0.frame(in: .global) } action: { store.rightPanel.tabStripFrame = $0 }
                if beside {
                    paneButtons
                }
            }
            .frame(height: barHeight)
            .padding(.top, beside ? 0 : -min(Self.barLift, topInset))
            // A chat's open tab is underlined on the line under the strip.
            .zIndex(1)
            PanelLine()
            PanelContent(active: tabs.active)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .contentShape(Rectangle())
        .backgroundPreferenceValue(ComposerPlace.self) { place in
            GeometryReader { proxy in
                let origin = proxy.frame(in: .global).origin
                let box = place.box.map { proxy[$0].offsetBy(dx: origin.x, dy: origin.y) }
                Color.clear.onChange(of: box, initial: true) { composer = box }
            }
        }
        .gesture(KeyboardTap(sparing: composer))
        .scrollDismissesKeyboard(.immediately)
        .background(Color.themeBackground.ignoresSafeArea())
        .onGeometryChange(for: CGFloat.self) { $0.safeAreaInsets.top } action: { topInset = $0 }
    }

    private var backButton: some View {
        Button {
            Platform.endEditing()
            store.rightPanel.isOpen = false
        } label: {
            Image(.chevronLeft, size: .lg)
        }
        .buttonStyle(.glassSymbol)
        .glassButton(in: Circle())
        .accessibilityLabel("Back")
        .scenePadding(.leading)
    }

    private var paneButtons: some View {
        HStack(spacing: 0) {
            let maximized = store.rightPanel.isMaximized
            ActionButton(
                icon: maximized ? .minimize2 : .maximize2, help: maximized ? "Restore the right panel" : "Maximize the right panel", size: .large
            ) {
                store.rightPanel.toggleMaximized()
            }
            .disabled(!store.rightPanel.canMaximize)
            ActionButton(icon: .x, help: "Close the right panel", size: .large) { store.rightPanel.isOpen = false }
        }
        .padding(.trailing, 6)
    }
}

/// A tap that puts the keyboard away and still reaches the views under it, which a SwiftUI tap
/// would take from the panel's lists. A tap on the composer is left to it, as on the thread's, so
/// that the keyboard doesn't drop the composer from under the finger before its send button fires.
private struct KeyboardTap: UIGestureRecognizerRepresentable {
    let sparing: CGRect?

    func makeCoordinator(converter: CoordinateSpaceConverter) -> Coordinator { Coordinator() }

    func makeUIGestureRecognizer(context: Context) -> UITapGestureRecognizer {
        let tap = UITapGestureRecognizer()
        tap.cancelsTouchesInView = false
        tap.delegate = context.coordinator
        return tap
    }

    func updateUIGestureRecognizer(_ tap: UITapGestureRecognizer, context: Context) {
        context.coordinator.sparing = sparing
    }

    func handleUIGestureRecognizerAction(_ tap: UITapGestureRecognizer, context: Context) {
        guard tap.state == .ended else { return }
        Platform.endEditingAfterTap()
    }

    final class Coordinator: NSObject, UIGestureRecognizerDelegate {
        var sparing: CGRect?

        func gestureRecognizer(_ recognizer: UIGestureRecognizer, shouldReceive touch: UITouch) -> Bool {
            var view = touch.view
            while let shown = view {
                if shown is KeepsKeyboard { return false }
                view = shown.superview
            }
            guard let sparing else { return true }
            return !sparing.contains(touch.location(in: nil))
        }
    }
}
#endif
