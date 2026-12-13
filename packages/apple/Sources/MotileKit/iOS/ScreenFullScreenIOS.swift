#if os(iOS)
import SwiftUI

/// The server's screen over the whole screen, to work in, with the keyboard's button, the one that
/// pastes and the one that leaves it under the picture, or beside it where the room is wider than
/// the screen.
struct ScreenFullScreenCover: View {
    @Environment(AppStore.self) private var store
    let screenID: String
    @State private var control = ScreenControl()

    private static let gap: CGFloat = 12
    private static let size = ControlSize.large

    var body: some View {
        GeometryReader { room in
            let aspect = store.screen.shown[screenID]?.size.map { $0.width / $0.height } ?? 16 / 10
            let beside = room.size.width > room.size.height * aspect
            let layout = beside ? AnyLayout(HStackLayout(spacing: Self.gap)) : AnyLayout(VStackLayout(spacing: Self.gap))
            layout {
                ScreenBody(screenID: screenID, place: .fullScreen, control: control)
                buttons(beside: beside)
            }
        }
        .background(Color.themeBackground.ignoresSafeArea())
        .statusBarHidden()
        .persistentSystemOverlays(.hidden)
        .defersSystemGestures(on: .all)
    }

    @ViewBuilder
    private func buttons(beside: Bool) -> some View {
        let layout = beside ? AnyLayout(VStackLayout(spacing: 0)) : AnyLayout(HStackLayout(spacing: 0))
        let half = Self.gap / 2
        let before = beside ? EdgeInsets(top: 0, leading: 0, bottom: half, trailing: 0) : .beside(trailing: half)
        let after = beside ? EdgeInsets(top: half, leading: 0, bottom: 0, trailing: 0) : .beside(leading: half)
        let shows = ScreenBody.unavailable(store.server(ScreenID.server(screenID))) == nil
        layout {
            if shows {
                ActionButton(
                    icon: .keyboard, help: "Keyboard", variant: .outline, size: Self.size, symbolSize: Self.size.smallSymbol, round: true,
                    margin: before
                ) { control.toggleKeyboard() }
                ActionButton(
                    icon: .clipboardPaste, help: "Paste what you copied", variant: .outline, size: Self.size, symbolSize: Self.size.smallSymbol,
                    round: true, margin: beside ? EdgeInsets(top: half, leading: 0, bottom: half, trailing: 0) : .beside(leading: half, trailing: half)
                ) { store.screen.paste(screenID) }
            }
            if beside {
                ActionButton(
                    icon: .shrink, help: "Exit full screen", variant: .outline, size: Self.size, symbolSize: Self.size.smallSymbol,
                    round: true, margin: shows ? after : EdgeInsets(), action: exit)
            } else {
                ActionButton(
                    "Exit Full Screen", icon: .shrink, variant: .outline, size: Self.size, symbolSize: Self.size.smallSymbol, round: true,
                    margin: shows ? after : EdgeInsets(), action: exit)
            }
        }
    }

    private func exit() {
        store.screen.fullScreen = nil
    }
}
#endif
