import SwiftUI
#if os(iOS)
import AVKit
#endif

/// What the views that show a server's screen hand to the picture they hold.
final class ScreenControl {
    #if os(iOS)
    weak var picture: ScreenPictureView?

    /// Shows the screen's keyboard to type on the server, or puts it away.
    func toggleKeyboard() {
        picture?.toggleKeyboard()
    }
    #endif
}

/// The Screen tab: the thread's server's screen, live, to watch and to control.
struct ScreenSurface: View {
    @Environment(AppStore.self) private var store
    let target: PanelTarget
    @State private var control = ScreenControl()

    var body: some View {
        let server = store.server(target.serverID)
        VStack(spacing: 0) {
            PanelBar {
                Image(.monitor, size: .sm)
                    .foregroundStyle(Color.themeMutedForeground)
                Text(server?.shortName ?? "Server")
                    .font(.ui(.xs, weight: .medium))
                    .foregroundStyle(Color.themeForeground)
                    .lineLimit(1)
                    .padding(.leading, 3)
                if store.screen.shown[target.serverID]?.locked == true {
                    Chip("Locked", icon: .lock, tone: .themeWarning, compact: true)
                        .padding(.leading, 6)
                }
                Spacer(minLength: 4)
                if ScreenBody.unavailable(server) == nil {
                    ScreenButtons(place: .tab, control: control)
                }
            }
            ScreenBody(serverID: target.serverID, place: .tab, control: control)
        }
    }
}

/// The buttons that take the screen elsewhere, and on iOS the one that shows the keyboard. On iOS
/// it floats only in the system's picture in picture, as a video does.
struct ScreenButtons: View {
    @Environment(AppStore.self) private var store
    let place: ScreenPlace
    let control: ScreenControl
    /// They lie in a `ButtonPill` over the picture.
    var pill = false

    var body: some View {
        HStack(spacing: 0) {
            #if os(iOS)
            button(.keyboard, help: "Keyboard") { control.toggleKeyboard() }
            #endif
            switch place {
            case .tab:
                #if os(macOS)
                button(.pictureInPicture2, help: "Float") { store.rightPanel.floatScreen() }
                #endif
            case .float:
                button(.panelRight, help: "Back to panel") { store.rightPanel.open(.screen) }
            case .window:
                EmptyView()
            }
            if place != .window {
                #if os(macOS)
                button(.squareArrowOutUpRight, help: "Pop out") { store.popOutScreen(from: place) }
                #else
                if AVPictureInPictureController.isPictureInPictureSupported() {
                    button(.pictureInPicture, help: "Picture in picture") { store.popOutScreen(from: place) }
                }
                #endif
            }
        }
    }

    private func button(_ symbol: Symbol, help: String, action: @escaping () -> Void) -> some View {
        guard pill else { return ActionButton(icon: symbol, help: help, margin: .beside(leading: panelBarGap), action: action) }
        return Self.pillButton(symbol, help: help, action: action)
    }

    static func pillButton(_ symbol: Symbol, help: String, action: @escaping () -> Void) -> ActionButton {
        ActionButton(
            icon: symbol, help: help, variant: .overlayGhost, size: PillButton.size, symbolSize: ControlSize.large.smallSymbol, round: true,
            margin: PillButton.margin, action: action)
    }
}

/// What a server without a desktop needs before computer use gives it a screen: turning it on, or
/// installing what its screen needs, with the command to copy.
private struct ScreenSetupMessage: View {
    @Environment(AppStore.self) private var store
    let server: Server
    let setup: ScreenSetup

    var body: some View {
        VStack(spacing: 12) {
            Text(setup.message)
                .font(.ui(.xs))
                .foregroundStyle(Color.themeMutedForeground)
                .multilineTextAlignment(.center)
                .textSelection(.enabled)
            if let command = setup.command {
                CommandBox(command: command)
                    .frame(maxWidth: 520)
            }
            if setup.turnsOn {
                ActionButton("Turn on computer use", icon: .monitor, variant: .primary) { store.setComputerUse(true, on: server) }
            } else if setup.starting {
                Spinner(size: ControlSize.large.symbol)
                    .foregroundStyle(Color.themeMutedStrongerForeground)
            }
        }
        .padding(panelEmptyPadding)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

/// The screen where it is shown, or why it can't be.
struct ScreenBody: View {
    @Environment(AppStore.self) private var store
    let serverID: String
    let place: ScreenPlace
    let control: ScreenControl

    var body: some View {
        if let server = store.server(serverID), server.state == .connected, let setup = server.screenSetup {
            ScreenSetupMessage(server: server, setup: setup)
        } else if let reason = Self.unavailable(store.server(serverID)) {
            PanelMessage(text: reason)
        } else {
            ScreenStage(serverID: serverID, place: place, control: control)
        }
    }

    /// Why the server's screen can't be shown, when it can't.
    static func unavailable(_ server: Server?) -> String? {
        guard let server, server.state == .connected else { return "Your server isn't connected." }
        switch server.screen {
        case nil:
            return "\(server.shortName) can't show its screen."
        case .ready:
            return nil
        case .needsPermissions(let accessibility, let screenRecording):
            let needed = [screenRecording ? "Screen Recording" : nil, accessibility ? "Accessibility" : nil].compactMap { $0 }
            return "Motile needs \(needed.joined(separator: " and ")) in System Settings > Privacy & Security on \(server.shortName) to show its screen."
        case .unavailable(let message):
            return message
        }
    }
}

/// The picture of the screen, watched while it is in view, with what the server says over it.
struct ScreenStage: View {
    @Environment(AppStore.self) private var store
    @Environment(\.panelInView) private var inView
    @Environment(\.displayScale) private var scale
    let serverID: String
    let place: ScreenPlace
    let control: ScreenControl
    @State private var viewer = UUID()
    @State private var size = CGSize.zero

    private struct Watch: Equatable {
        let serverID: String
        let pixels: CGSize
        let inView: Bool
    }

    /// The picture's size in pixels, in steps, so that a window being resized doesn't ask for
    /// every size it passes.
    private var pixels: CGSize {
        let step: CGFloat = 64
        return CGSize(width: (size.width * scale / step).rounded(.up) * step, height: (size.height * scale / step).rounded(.up) * step)
    }

    /// It can be seen: a phone keeps its panel built while it is out of sight.
    private var visible: Bool {
        inView && (place != .tab || store.rightPanel.isOpen)
    }

    var body: some View {
        let shown = store.screen.shown[serverID]
        let screen = store.screen
        let watchedOnly = place == .float
        ScreenPicture(serverID: serverID, screenSize: shown?.size, control: control) { input in
            guard !watchedOnly else { return }
            screen.input(serverID, input)
        }
        .allowsHitTesting(!watchedOnly && shown?.status == .showing && !store.screen.asksToUnlock(serverID))
        .overlay { over(shown) }
        .overlay {
            if place != .float, shown?.status == .showing, shown?.empty == true, !store.screen.asksToUnlock(serverID) {
                ScreenEmptyNote()
            }
        }
        .overlay(alignment: .bottomLeading) {
            if place != .tab, shown?.locked == true, shown?.status == .showing {
                Chip("Locked", icon: .lock, tone: .themeWarning, compact: true)
                    .padding(8)
                    .allowsHitTesting(false)
            }
        }
        .onGeometryChange(for: CGSize.self) { $0.size } action: { size = $0 }
        .task(id: Watch(serverID: serverID, pixels: pixels, inView: visible)) {
            guard visible, size.width > 0, size.height > 0 else { return unwatch() }
            store.screen.watch(viewer, serverID: serverID, pixels: pixels)
            #if os(iOS)
            ScreenPictureInPicture.shared.prepare(serverID, by: viewer, store: store)
            #endif
        }
        .onDisappear { unwatch() }
    }

    private func unwatch() {
        store.screen.unwatch(viewer)
        #if os(iOS)
        ScreenPictureInPicture.shared.release(by: viewer)
        #endif
    }

    @ViewBuilder
    private func over(_ shown: ScreenShown?) -> some View {
        let asks = store.screen.asksToUnlock(serverID) && shown?.status != .failed
        switch shown?.status {
        case _ where asks:
            ScreenUnlockForm(serverID: serverID, refused: store.screen.lockAsks[serverID] == true)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .background(Color(platform: Theme.thinned(Theme.background, .overlay)))
        case nil, .connecting, .needsUnlock:
            PanelLoading()
        case .showing:
            EmptyView()
        case .failed:
            VStack(spacing: 12) {
                Text(shown?.message ?? "The screen can't be shown.")
                    .font(.ui(.xs))
                    .foregroundStyle(Color.themeMutedForeground)
                    .multilineTextAlignment(.center)
                ActionButton("Try again", icon: .rotateCw) { store.screen.retry(serverID) }
            }
            .padding(24)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(Color.themeBackground)
        }
    }
}

/// Says over the wallpaper that no app is open on the screen computer use gives the agents.
private struct ScreenEmptyNote: View {
    var body: some View {
        HStack(alignment: .top, spacing: 10) {
            Image(.appWindow, size: .md)
                .foregroundStyle(Color.themeMutedForeground)
                .padding(.top, 1)
            VStack(alignment: .leading, spacing: 3) {
                Text("Nothing is open yet")
                    .font(.ui(.sm, weight: .semibold))
                    .foregroundStyle(Color.themeForeground)
                Text("This is the screen computer use gives agents. The apps they open show up here.")
                    .font(.ui(.xs))
                    .foregroundStyle(Color.themeMutedForeground)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .padding(12)
        .frame(maxWidth: 320, alignment: .leading)
        .background {
            RoundedRectangle(cornerRadius: Radius.lg, style: .continuous)
                .fill(Color.themePopover)
                .overlay { RoundedRectangle(cornerRadius: Radius.lg, style: .continuous).strokeBorder(Color.themeBorderPopover, lineWidth: 1) }
                .shadow(.md)
        }
        .environment(\.surface, .popover)
        .padding(16)
        .allowsHitTesting(false)
    }
}

/// Asks for the Mac's user and password to unlock its lock screen.
private struct ScreenUnlockForm: View {
    @Environment(AppStore.self) private var store
    let serverID: String
    let refused: Bool
    @State private var user = ""
    @State private var password = ""
    @FocusState private var passwordFocused: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 6) {
                Image(.lock, size: .sm)
                Text("\(store.server(serverID)?.shortName ?? "The server") is locked")
                    .font(.ui(.sm, weight: .semibold))
            }
            .foregroundStyle(Color.themeForeground)
            InputField("User", text: $user)
                .onReturn { passwordFocused = true }
            InputField("Password", text: $password, secure: true, focus: $passwordFocused)
                .onReturn(unlock)
            if refused {
                Text("Wrong user or password")
                    .font(.ui(.xs))
                    .foregroundStyle(Color.themeDestructive)
            }
            ActionButton("Unlock", icon: .lockOpen, variant: .primary, fills: true, action: unlock)
                .disabled(user.isEmpty || password.isEmpty)
        }
        .padding(16)
        .frame(width: 260)
        .background {
            RoundedRectangle(cornerRadius: Radius.lg, style: .continuous)
                .fill(Color.themePopover)
                .overlay { RoundedRectangle(cornerRadius: Radius.lg, style: .continuous).strokeBorder(Color.themeBorderPopover, lineWidth: 1) }
        }
        .environment(\.surface, .popover)
        .onAppear {
            user = ScreenCredentials.load(serverID)?.user ?? ""
            passwordFocused = !user.isEmpty
        }
    }

    private func unlock() {
        guard !user.isEmpty, !password.isEmpty else { return }
        store.screen.unlock(serverID, user: user, password: password)
        password = ""
    }
}

/// The thread's server's screen in a box over the thread, only to watch: dragged anywhere to move it
/// and from its edges to resize it, with the screen's shape kept. Its buttons show while the pointer
/// is over it. It stays inside `room`.
struct ScreenFloat: View {
    @Environment(AppStore.self) private var store
    let key: String
    let serverID: String
    let room: CGRect
    @State private var control = ScreenControl()
    @State private var moving: CGRect?
    @State private var start: CGRect?
    @State private var hovering = false

    /// How far into and out of the box an edge takes a drag that resizes it.
    private static let edgeReach: CGFloat = 5
    private static let cornerReach: CGFloat = 14
    /// How far its buttons are from its corners.
    private static let buttonsInset: CGFloat = 6

    var body: some View {
        let aspect = store.screen.shown[serverID]?.size.map { $0.width / $0.height } ?? 16 / 10
        let frame = moving ?? placed(aspect: aspect)
        ScreenBody(serverID: serverID, place: .float, control: control)
            .frame(width: frame.width, height: frame.height)
            .clipShape(RoundedRectangle(cornerRadius: Radius.lg, style: .continuous))
            .background {
                RoundedRectangle(cornerRadius: Radius.lg, style: .continuous)
                    .fill(Color.themeBackground)
                    .shadow(.lg, .shadowStronger)
            }
            .overlay {
                RoundedRectangle(cornerRadius: Radius.lg, style: .continuous)
                    .strokeBorder(Color.themeBorderPopover, lineWidth: 1)
                    .allowsHitTesting(false)
            }
            .contentShape(RoundedRectangle(cornerRadius: Radius.lg, style: .continuous))
            .gesture(moved(frame: frame))
            .overlay { edges(frame: frame, aspect: aspect) }
            .overlay(alignment: .topLeading) {
                if hovering || moving != nil {
                    ButtonPill { ScreenButtons(place: .float, control: control, pill: true) }
                        .padding(Self.buttonsInset)
                        .appearing()
                }
            }
            .overlay(alignment: .topTrailing) {
                if hovering || moving != nil {
                    ButtonPill { ScreenButtons.pillButton(.x, help: "Close") { store.screen.closeFloat(key) } }
                        .padding(Self.buttonsInset)
                        .appearing()
                }
            }
            .onHover { inside in withAnimation(.easeOut(duration: 0.15)) { hovering = inside } }
            .position(x: frame.midX, y: frame.midY)
    }

    /// Where the box was left, in the shape of the screen, inside the room as it is now.
    private func placed(aspect: CGFloat) -> CGRect {
        guard let saved = store.screen.floats[key]?.frame else { return ScreenFloatGeometry.start(in: room, aspect: aspect) }
        let frame = ScreenFloatGeometry.absolute(saved, in: room)
        return ScreenFloatGeometry.kept(CGRect(x: frame.minX, y: frame.minY, width: frame.width, height: frame.width / aspect), in: room)
    }

    private func moved(frame: CGRect) -> some Gesture {
        DragGesture(minimumDistance: 1, coordinateSpace: .named(Self.space))
            .onChanged { drag in
                let from = start ?? frame
                start = from
                moving = ScreenFloatGeometry.kept(from.offsetBy(dx: drag.translation.width, dy: drag.translation.height), in: room)
            }
            .onEnded { _ in settle() }
    }

    private func edges(frame: CGRect, aspect: CGFloat) -> some View {
        let sides: [(ScreenFloatGeometry.Edges, Alignment)] = [
            (.top, .top), (.bottom, .bottom), (.left, .leading), (.right, .trailing),
            ([.top, .left], .topLeading), ([.top, .right], .topTrailing), ([.bottom, .left], .bottomLeading), ([.bottom, .right], .bottomTrailing),
        ]
        return ZStack {
            ForEach(sides, id: \.0.rawValue) { edges, alignment in
                edge(edges, frame: frame, aspect: aspect)
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: alignment)
            }
        }
        .padding(-Self.edgeReach)
    }

    private func edge(_ edges: ScreenFloatGeometry.Edges, frame: CGRect, aspect: CGFloat) -> some View {
        let corner = edges.rawValue.nonzeroBitCount == 2
        let across = edges.contains(.left) || edges.contains(.right)
        let along = edges.contains(.top) || edges.contains(.bottom)
        return Color.clear
            .frame(
                width: corner || across ? (corner ? Self.cornerReach : 2 * Self.edgeReach) : nil,
                height: corner || along ? (corner ? Self.cornerReach : 2 * Self.edgeReach) : nil
            )
            .contentShape(Rectangle())
            .resizeCursor(edges)
            .gesture(
                DragGesture(minimumDistance: 1, coordinateSpace: .named(Self.space))
                    .onChanged { drag in
                        let from = start ?? frame
                        start = from
                        moving = ScreenFloatGeometry.resized(from, edges: edges, by: drag.translation, aspect: aspect, in: room)
                    }
                    .onEnded { _ in settle() }
            )
    }

    private func settle() {
        if let moving { store.screen.place(key, at: moving, in: room) }
        moving = nil
        start = nil
    }

    /// The space the box is placed in: the view it lies over.
    static let space = "screenFloat"
}

extension View {
    /// Shows the thread's floating screen over the view, clear of the composer, when the thread
    /// has one open.
    func floatingScreen(_ store: AppStore) -> some View {
        overlayPreferenceValue(ComposerPlace.self) { place in
            GeometryReader { proxy in
                if let target = store.panelTarget, store.screen.float(of: target.key) != nil, store.showsScreen {
                    let bounds = CGRect(origin: .zero, size: proxy.size).insetBy(dx: ScreenFloatGeometry.margin, dy: ScreenFloatGeometry.margin)
                    let composerTop = place.box.map { proxy[$0].minY - ScreenFloatGeometry.margin } ?? bounds.maxY
                    let room = CGRect(x: bounds.minX, y: bounds.minY, width: bounds.width, height: max(0, min(bounds.maxY, composerTop) - bounds.minY))
                    ScreenFloat(key: target.key, serverID: target.serverID, room: room)
                        .id(target.key)
                }
            }
            .coordinateSpace(.named(ScreenFloat.space))
        }
    }

    @ViewBuilder
    fileprivate func resizeCursor(_ edges: ScreenFloatGeometry.Edges) -> some View {
        #if os(macOS)
        onHover { inside in
            guard inside else { return NSCursor.pop() }
            let cursor: NSCursor
            if edges == .left || edges == .right {
                cursor = .resizeLeftRight
            } else if edges == .top || edges == .bottom {
                cursor = .resizeUpDown
            } else if #available(macOS 15, *) {
                let position: NSCursor.FrameResizePosition =
                    edges == [.top, .left] ? .topLeft : edges == [.top, .right] ? .topRight : edges == [.bottom, .left] ? .bottomLeft : .bottomRight
                cursor = .frameResize(position: position, directions: .all)
            } else {
                cursor = .crosshair
            }
            cursor.push()
        }
        #else
        self
        #endif
    }
}
