#if os(iOS)
import SwiftUI

/// What the Mac has in the panel beside the thread: the changes in the folder the thread works
/// in, its files, the files opened from either, and the agents the thread started. On a phone it
/// is under the thread, which a swipe to the left slides aside; in a wide window it is beside it.
struct PanelScreen: View {
    @Environment(AppStore.self) private var store
    /// Its screen takes its margins from UIKit, inside the `NavigationStack`.
    @Environment(\.reachesTrailingEdge) private var reachesTrailingEdge
    /// The panel is a pane beside the thread, with its own buttons to cover the thread and to close.
    var beside = false
    /// The side chat's composer, in the window, where a tap keeps the keyboard up.
    @State private var composer: CGRect?

    var body: some View {
        let tabs = store.rightPanel.tabs
        VStack(spacing: 0) {
            HStack(spacing: 0) {
                PanelTabStrip(tabs: tabs)
                if beside {
                    paneButtons
                }
            }
            .frame(height: PanelTabStrip.height)
            PanelLine()
            PanelContent(active: tabs.active)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .ignoresSafeArea(.container, edges: reachesTrailingEdge ? .trailing : [])
        .contentShape(Rectangle())
        .backgroundPreferenceValue(ComposerPlace.self) { place in
            GeometryReader { proxy in
                let origin = proxy.frame(in: .global).origin
                let box = place.box.map { proxy[$0].offsetBy(dx: origin.x, dy: origin.y) }
                Color.clear.onChange(of: box, initial: true) { composer = box }
            }
        }
        .gesture(KeyboardTap(sparing: composer))
        .background { if !beside { NavigationBarKeyboardTap() } }
        .scrollDismissesKeyboard(.immediately)
        .background(Color.themeBackground.ignoresSafeArea())
        .navigationTitle(store.panelTarget?.name ?? "Files")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            if !beside {
                GlassToolbarItem(placement: .topBarLeading) {
                    Button {
                        Platform.endEditing()
                        store.rightPanel.isOpen = false
                    } label: {
                        Image(.chevronLeft, size: .lg)
                    }
                    .accessibilityLabel("Back")
                }
            }
        }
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
        Platform.endEditing()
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
/// Puts the keyboard away on a tap on the navigation bar above the panel, whose buttons still take
/// the tap as it happens.
private struct NavigationBarKeyboardTap: UIViewRepresentable {
    func makeUIView(context: Context) -> Finder { Finder() }

    func updateUIView(_ view: Finder, context: Context) {}

    final class Finder: UIView {
        private lazy var tap: UITapGestureRecognizer = {
            let tap = UITapGestureRecognizer(target: self, action: #selector(tapped))
            tap.cancelsTouchesInView = false
            tap.delaysTouchesEnded = false
            return tap
        }()

        override func didMoveToWindow() {
            super.didMoveToWindow()
            guard window != nil else {
                tap.view?.removeGestureRecognizer(tap)
                return
            }
            guard tap.view == nil else { return }
            var responder = next
            while let found = responder {
                if let bar = (found as? UIViewController)?.navigationController?.navigationBar {
                    return bar.addGestureRecognizer(tap)
                }
                responder = found.next
            }
        }

        @objc private func tapped() {
            Platform.endEditing()
        }
    }
}
#endif
