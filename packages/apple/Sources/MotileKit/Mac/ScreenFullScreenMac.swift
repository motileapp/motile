#if os(macOS)
import AppKit
import SwiftUI

/// The server's screen over the whole window, to work in, under the window's top bar, which has
/// the chip that leaves it at its end. Esc leaves it too, unless the screen has the keyboard and
/// sends it to the server.
struct ScreenFullScreenOverlay: View {
    private static let escape: UInt16 = 53

    @Environment(AppStore.self) private var store
    let serverID: String
    @State private var control = ScreenControl()
    @State private var keys: Any?

    var body: some View {
        GeometryReader { window in
            let bar = window.safeAreaInsets.top
            ZStack {
                Color.themeBackground
                    .ignoresSafeArea()
                ScreenBody(serverID: serverID, place: .fullScreen, control: control)
            }
            .overlay(alignment: .topTrailing) {
                ActionButton(
                    "Exit full screen", icon: .shrink, help: "Exit full screen (Esc)", variant: .outline, size: ProgramWeb.exitSize,
                    symbolSize: ProgramWeb.exitSymbol, round: true
                ) { store.screen.fullScreen = nil }
                .padding(.trailing, (bar - ProgramWeb.exitSize.height) / 2)
                .frame(height: bar)
                .offset(y: -bar)
            }
        }
        .onAppear {
            NSApp.keyWindow?.makeFirstResponder(nil)
            keys = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { event in
                guard event.keyCode == Self.escape, !(event.window is NSPanel), !(event.window?.firstResponder is ScreenPictureView) else {
                    return event
                }
                store.screen.fullScreen = nil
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
