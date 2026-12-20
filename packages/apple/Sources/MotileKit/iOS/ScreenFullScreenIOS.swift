#if os(iOS)
import SwiftUI

/// The server's screen over the whole screen, to work in, with the keyboard's button and the one
/// that leaves it under the picture, or beside it where the room is wider than the screen. It keeps
/// clear of the keyboard itself, as SwiftUI's own avoidance holds the key bar's height for a moment
/// after the keyboard goes.
struct ScreenFullScreenCover: View {
    @Environment(AppStore.self) private var store
    let screenID: String
    @State private var control = ScreenControl()
    @State private var safeBottom: CGFloat = 0
    @State private var keyboardLift: CGFloat = 0

    private static let gap: CGFloat = 12
    private static let buttonGap: CGFloat = 6
    private static let size = ControlSize.large
    /// The keyboard's own curve, measured.
    private static let keyboardAnimation = Animation.spring(response: 0.24, dampingFraction: 1)

    var body: some View {
        GeometryReader { room in
            let aspect = store.screen.shown[screenID]?.size.map { $0.width / $0.height } ?? 16 / 10
            let beside = room.size.width > room.size.height * aspect
            let layout = beside ? AnyLayout(HStackLayout(spacing: Self.gap)) : AnyLayout(VStackLayout(spacing: Self.gap))
            layout {
                ScreenBody(screenID: screenID, place: .fullScreen, control: control)
                buttons(beside: beside)
            }
            .padding(.bottom, keyboardLift > 0 ? keyboardLift + Self.buttonGap : 0)
        }
        .onGeometryChange(for: CGFloat.self) { $0.frame(in: .global).maxY } action: { safeBottom = $0 }
        .onReceive(NotificationCenter.default.publisher(for: UIResponder.keyboardWillChangeFrameNotification), perform: keyboardMoves)
        .background(Color.themeBackground.ignoresSafeArea())
        .statusBarHidden()
        .persistentSystemOverlays(.hidden)
        .defersSystemGestures(on: .all)
    }

    private func keyboardMoves(_ note: Notification) {
        guard let end = note.userInfo?[UIResponder.keyboardFrameEndUserInfoKey] as? CGRect else { return }
        let lift = max(safeBottom - end.minY, 0)
        guard lift != keyboardLift else { return }
        withAnimation(Self.keyboardAnimation) { keyboardLift = lift }
    }

    @ViewBuilder
    private func buttons(beside: Bool) -> some View {
        let layout = beside ? AnyLayout(VStackLayout(spacing: 0)) : AnyLayout(HStackLayout(spacing: 0))
        let half = Self.buttonGap / 2
        let before = beside ? EdgeInsets(top: 0, leading: 0, bottom: half, trailing: 0) : .beside(trailing: half)
        let after = beside ? EdgeInsets(top: half, leading: 0, bottom: 0, trailing: 0) : .beside(leading: half)
        let shows = ScreenBody.unavailable(store.server(ScreenID.server(screenID))) == nil
        layout {
            if shows {
                ActionButton(
                    icon: .keyboard, help: "Keyboard", variant: .outline, size: Self.size, symbolSize: Self.size.smallSymbol, round: true,
                    margin: before
                ) { control.toggleKeyboard() }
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
