#if os(macOS)
import AVFoundation
import AppKit
import SwiftUI

/// The server's screen, drawn by the stream's layer, which takes the pointer and, once clicked,
/// every key, as Screen Sharing does.
struct ScreenPicture: NSViewRepresentable {
    let screenID: String
    let screenSize: CGSize?
    let control: ScreenControl
    let input: (JSON) -> Void

    func makeNSView(context: Context) -> ScreenPictureView {
        ScreenPictureView()
    }

    func updateNSView(_ view: ScreenPictureView, context: Context) {
        view.input = input
        view.screenSize = screenSize
        view.screenID = screenID
    }

    static func dismantleNSView(_ view: ScreenPictureView, coordinator: ()) {
        view.screenID = nil
    }
}

final class ScreenPictureView: NSView {
    private let display = AVSampleBufferDisplayLayer()
    var input: (JSON) -> Void = { _ in }
    /// The size of the server's screen, which the picture is fitted to.
    var screenSize: CGSize?
    var screenID: String? {
        didSet {
            guard screenID != oldValue else { return }
            if let oldValue { ScreenStreams.shared.stream(oldValue).detach(display) }
            attach()
        }
    }

    private var buttons = 0
    private var held: Set<String> = []
    private var monitors: [Any] = []
    /// How far a wheel's line scrolls, in points of this screen.
    private static let lineHeight: CGFloat = 12

    init() {
        super.init(frame: .zero)
        wantsLayer = true
        layer = CALayer()
        display.videoGravity = .resizeAspect
        layer?.addSublayer(display)
        addTrackingArea(NSTrackingArea(rect: .zero, options: [.mouseMoved, .activeAlways, .inVisibleRect], owner: self))
    }

    required init?(coder: NSCoder) { fatalError() }

    override func layout() {
        super.layout()
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        display.frame = bounds
        CATransaction.commit()
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        attach()
    }

    private func attach() {
        guard let screenID else { return }
        let stream = ScreenStreams.shared.stream(screenID)
        if window != nil { stream.attach(display) } else { stream.detach(display) }
    }

    // MARK: The pointer

    override var acceptsFirstResponder: Bool { true }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override var needsPanelToBecomeKey: Bool { true }

    /// Where the picture is in the view: the screen fitted to it.
    private var picture: CGRect {
        guard let screenSize else { return bounds }
        return AVMakeRect(aspectRatio: screenSize, insideRect: bounds)
    }

    /// The point as parts of the screen, from its top left corner.
    private func place(of event: NSEvent) -> (x: Double, y: Double)? {
        let point = convert(event.locationInWindow, from: nil)
        let picture = picture
        guard picture.width > 0, picture.height > 0 else { return nil }
        let x = (point.x - picture.minX) / picture.width
        let y = (picture.maxY - point.y) / picture.height
        guard buttons != 0 || (0...1).contains(x) && (0...1).contains(y) else { return nil }
        return (min(max(x, 0), 1), min(max(y, 0), 1))
    }

    private func point(_ event: NSEvent) {
        guard let place = place(of: event) else { return }
        input(["type": "pointer", "x": place.x, "y": place.y, "buttons": buttons])
    }

    private func press(_ event: NSEvent, button: Int, down: Bool) {
        if down {
            window?.makeFirstResponder(self)
            buttons |= button
        } else {
            buttons &= ~button
        }
        point(event)
    }

    /// The tracking area reports moves even while the picture is covered, by the full screen, a
    /// viewer or another window, which would send the server's pointer to the covered picture's place.
    override func mouseMoved(with event: NSEvent) {
        guard let window, NSWindow.windowNumber(at: NSEvent.mouseLocation, belowWindowWithWindowNumber: 0) == window.windowNumber,
            isUnderPointer(event)
        else { return }
        point(event)
    }
    override func mouseDragged(with event: NSEvent) { point(event) }
    override func rightMouseDragged(with event: NSEvent) { point(event) }
    override func otherMouseDragged(with event: NSEvent) { point(event) }
    override func mouseDown(with event: NSEvent) { press(event, button: 1, down: true) }
    override func mouseUp(with event: NSEvent) { press(event, button: 1, down: false) }
    override func rightMouseDown(with event: NSEvent) { press(event, button: 4, down: true) }
    override func rightMouseUp(with event: NSEvent) { press(event, button: 4, down: false) }
    override func otherMouseDown(with event: NSEvent) { press(event, button: 2, down: true) }
    override func otherMouseUp(with event: NSEvent) { press(event, button: 2, down: false) }

    override func scrollWheel(with event: NSEvent) {
        guard let place = place(of: event), let screenSize, picture.width > 0 else { return }
        let lines: CGFloat = event.hasPreciseScrollingDeltas ? 1 : Self.lineHeight
        let scale = screenSize.width / picture.width
        let dx = -event.scrollingDeltaX * lines * scale
        let dy = -event.scrollingDeltaY * lines * scale
        guard dx != 0 || dy != 0 else { return }
        input(["type": "scroll", "x": place.x, "y": place.y, "dx": dx, "dy": dy])
    }

    // MARK: The keys

    override func becomeFirstResponder() -> Bool {
        listen()
        return true
    }

    override func resignFirstResponder() -> Bool {
        stopListening()
        for code in held { input(["type": "key", "code": code, "down": false]) }
        held = []
        if buttons != 0 {
            buttons = 0
            input(["type": "pointer", "x": 0.5, "y": 0.5, "buttons": 0])
        }
        return true
    }

    /// While it has the keyboard, every key goes to the server before the menus and the app's
    /// shortcuts see it, and a click anywhere else gives the keyboard back.
    private func listen() {
        guard monitors.isEmpty else { return }
        let keys = NSEvent.addLocalMonitorForEvents(matching: [.keyDown, .keyUp, .flagsChanged]) { [weak self] event in
            guard let self, event.window === self.window, self.window?.firstResponder === self else { return event }
            self.key(event)
            return nil
        }
        let clicks = NSEvent.addLocalMonitorForEvents(matching: [.leftMouseDown, .rightMouseDown, .otherMouseDown]) { [weak self] event in
            guard let self, self.window?.firstResponder === self else { return event }
            let inside = event.window === self.window && self.bounds.contains(self.convert(event.locationInWindow, from: nil))
            if !inside { self.window?.makeFirstResponder(nil) }
            return event
        }
        monitors = [keys, clicks].compactMap { $0 }
    }

    private func stopListening() {
        monitors.forEach(NSEvent.removeMonitor)
        monitors = []
    }

    private func key(_ event: NSEvent) {
        guard let code = ScreenKeys.code(macKey: event.keyCode) else { return }
        switch event.type {
        case .keyDown:
            guard !event.isARepeat else { return }
            holdModifiers(of: event)
            send(code, down: true)
        case .keyUp:
            send(code, down: false)
        case .flagsChanged where code == "CapsLock":
            send(code, down: true)
            send(code, down: false)
        case .flagsChanged:
            guard let bit = ScreenKeys.macModifiers[event.keyCode] else { return }
            send(code, down: event.modifierFlags.rawValue & bit != 0)
        default:
            break
        }
    }

    /// The modifiers held with a key go down before it, when no key of their own said so, as
    /// with keys another program typed.
    private func holdModifiers(of event: NSEvent) {
        let families: [(NSEvent.ModifierFlags, left: UInt16, right: UInt16)] = [
            (.shift, 0x38, 0x3C), (.control, 0x3B, 0x3E), (.option, 0x3A, 0x3D), (.command, 0x37, 0x36),
        ]
        let flags = event.modifierFlags
        for (flag, left, right) in families {
            let sides = [left, right].filter { key in ScreenKeys.macModifiers[key].map { flags.rawValue & $0 != 0 } ?? false }
            let down = sides.isEmpty && flags.contains(flag) ? [left] : sides
            for key in [left, right] {
                guard let code = ScreenKeys.code(macKey: key), down.contains(key) != held.contains(code) else { continue }
                send(code, down: down.contains(key))
            }
        }
    }

    private func send(_ code: String, down: Bool) {
        if down { held.insert(code) } else { held.remove(code) }
        input(["type": "key", "code": code, "down": down])
    }
}

/// The servers' screens popped out of the window, each in a panel of its own that floats above
/// every app and space.
enum ScreenWindows {
    private static var windows: [String: NSPanel] = [:]
    private static let start = CGSize(width: 640, height: 400)

    static func open(_ screenID: String, store: AppStore) {
        if let window = windows[screenID] { return window.orderFront(nil) }
        let window = ScreenWindow(
            contentRect: CGRect(origin: .zero, size: start), styleMask: [.titled, .closable, .resizable, .nonactivatingPanel],
            backing: .buffered, defer: false)
        window.title = store.server(ScreenID.server(screenID))?.shortName ?? "Screen"
        window.level = .floating
        window.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary]
        window.hidesOnDeactivate = false
        window.becomesKeyOnlyIfNeeded = true
        window.isReleasedWhenClosed = false
        window.backgroundColor = Theme.background
        window.contentMinSize = ScreenFloatGeometry.minimum
        window.contentView = NSHostingView(rootView: ScreenWindowContent(screenID: screenID, window: window).environment(store))
        window.center()
        window.screenID = screenID
        windows[screenID] = window
        window.orderFront(nil)
    }

    fileprivate static func closed(_ screenID: String) {
        windows[screenID] = nil
    }
}

private final class ScreenWindow: NSPanel {
    var screenID = ""

    override func close() {
        super.close()
        ScreenWindows.closed(screenID)
    }
}

/// A popped out screen, whose window keeps the screen's shape.
private struct ScreenWindowContent: View {
    @Environment(AppStore.self) private var store
    let screenID: String
    let window: NSWindow
    @State private var control = ScreenControl()

    var body: some View {
        let size = store.screen.shown[screenID]?.size
        ScreenBody(screenID: screenID, place: .window, control: control)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(Color.themeBackground)
            .onChange(of: size, initial: true) {
                guard let size else { return }
                window.contentAspectRatio = size
                var frame = window.frame
                let content = window.contentRect(forFrameRect: frame)
                let height = content.width * size.height / size.width
                frame.origin.y += content.height - height
                frame.size.height += height - content.height
                window.setFrame(frame, display: true, animate: false)
            }
    }
}
#endif
