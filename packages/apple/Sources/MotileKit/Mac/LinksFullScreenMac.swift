#if os(macOS)
import AppKit
import SwiftUI

/// The links canvas over the whole window, under the window's top bar, which has the chip that
/// leaves it at its end, as the server's screen does. Esc leaves it once the canvas has nothing to
/// cancel or clear.
struct LinksFullScreenOverlay: View {
    private static let escape: UInt16 = 53

    @Environment(AppStore.self) private var store
    @State private var keys: Any?

    var body: some View {
        GeometryReader { window in
            let bar = window.safeAreaInsets.top
            LinksCanvas(model: store.linksCanvas, fills: true)
                .background(Color.themeBackground.ignoresSafeArea())
                .onAppear { LinksCanvasModel.shown = store.linksCanvas }
                .overlay(alignment: .topTrailing) {
                    ActionButton(
                        "Exit full screen", icon: .shrink, help: "Exit full screen (Esc)", variant: .outline, size: ProgramWeb.exitSize,
                        symbolSize: ProgramWeb.exitSymbol, round: true
                    ) { store.linksFullScreen = false }
                    .padding(.trailing, (bar - ProgramWeb.exitSize.height) / 2)
                    .frame(height: bar)
                    .offset(y: -bar)
                }
        }
        .onAppear {
            keys = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { event in
                guard event.keyCode == Self.escape, !(event.window is NSPanel), Modals.shared.isEmpty else { return event }
                guard !store.linksCanvas.key("escape", modifiers: LinksModifiers()) else { return nil }
                store.linksFullScreen = false
                return nil
            }
        }
        .onDisappear {
            if let keys { NSEvent.removeMonitor(keys) }
            keys = nil
        }
    }
}
#endif
