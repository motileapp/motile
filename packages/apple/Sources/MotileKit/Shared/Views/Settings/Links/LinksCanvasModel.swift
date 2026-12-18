import Foundation
import QuartzCore

/// What the links canvas is fed: the account's servers as cards, and the links, places and use
/// the core's `server_links` event has.
struct LinksInput: Equatable {
    struct Card: Equatable {
        let id: String
        let name: String
        let platform: String
        let icon: ServerIcon
        let online: Bool
        let off: Bool
        let capable: Bool
        let agents: Int
        let offlineSince: Double?
        let machine: ServerLinks.Machine?
    }

    var cards: [Card] = []
    var links = ServerLinks()

    var json: JSON {
        let servers: [JSON] = cards.map { card in
            var server: JSON = [
                "id": card.id, "name": card.name, "platform": card.platform, "icon": card.icon.rawValue, "online": card.online, "off": card.off, "capable": card.capable, "agents": card.agents,
            ]
            if let since = card.offlineSince { server["offline_since"] = since }
            guard let machine = card.machine else { return server }
            server["os"] = machine.os
            server["cores"] = machine.cores
            server["memory"] = machine.memoryTotal
            return server
        }
        return ["servers": servers, "links": links.linksJSON, "groups": links.groupsJSON, "map": links.mapJSON, "activity": links.activityJSON]
    }
}

extension AppStore {
    var linksInput: LinksInput {
        let working = Dictionary(work.map { ($0.serverId, $0.working) }, uniquingKeysWith: { first, _ in first })
        let cards = linkableServers.map { server in
            LinksInput.Card(
                id: server.id, name: server.name, platform: server.platform, icon: server.icon, online: server.state == .connected, off: server.state == .off,
                capable: serverLinks.capable.contains(server.id), agents: working[server.id] ?? 0, offlineSince: server.offlineSince,
                machine: serverLinks.machines[server.id])
        }
        return LinksInput(cards: cards, links: serverLinks)
    }
}

/// Drives one links canvas: passes what the view's pointer, keys and size do to the core, ticks
/// on the screen's frame clock while it animates, paints every frame's scene in `view`, and keeps
/// what SwiftUI shows over it. A pointer's moves wait for the next frame, so the core is asked
/// once a frame however fast they come.
@MainActor @Observable
final class LinksCanvasModel {
    private(set) var toolbar: [LinksFrame.Item] = []
    private(set) var linkBar: LinksFrame.LinkBar?
    private(set) var tip: LinksFrame.Tip?
    private(set) var toast: LinksFrame.Toast?
    private(set) var hint: LinksFrame.Hint?
    private(set) var pairs: [LinksFrame.Pair] = []
    private(set) var tool = "pointer"
    private(set) var selection = LinksFrame.Selection(cards: [], link: nil)
    private(set) var zoom = 1.0
    /// The canvas has its first frame.
    private(set) var opened = false

    /// What the user committed: the whole set of links, and the cards' places.
    @ObservationIgnored var commit: ((_ links: [JSON]?, _ map: JSON?, _ groups: [JSON]?) -> Void)?
    @ObservationIgnored var openServer: ((String) -> Void)?
    /// The group whose name and icon are being chosen.
    var editingGroup: LinksFrame.EditGroup?
    @ObservationIgnored let touch: Bool
    /// The canvas view on screen, which frames are painted in and the frame clock follows. A model
    /// can be shown by one view after another, as the Mac's settings and its full screen do.
    @ObservationIgnored private(set) weak var view: LinksCanvasView?
    /// The last frame's scene, which a view that comes on screen is painted with at once.
    @ObservationIgnored private var scene: CanvasScene?
    @ObservationIgnored private(set) var elements: [LinksFrame.Element] = []
    /// Where the controls over the canvas are, in its points: the pointer there is theirs.
    @ObservationIgnored var controls: [String: CGRect] = [:]
    /// The link bar's size. It floats at the frame's point, which no layout reports, so its place
    /// is that point and this size.
    @ObservationIgnored var barSize = CGSize.zero

    /// Whether a control over the canvas is at `point`, which then isn't the canvas's.
    func control(at point: CGPoint) -> Bool {
        if let bar = linkBar, barSize != .zero {
            let rect = CGRect(x: bar.x - barSize.width / 2, y: bar.y - barSize.height / 2, width: barSize.width, height: barSize.height)
            if rect.contains(point) { return true }
        }
        return controls.values.contains { $0.contains(point) }
    }
    @ObservationIgnored private(set) var cursor = "default"
    @ObservationIgnored private let engine = LinksEngine()
    @ObservationIgnored private var input: LinksInput?
    @ObservationIgnored private var size = CGSize.zero
    @ObservationIgnored private var dark = true
    @ObservationIgnored private var scale: CGFloat = 2
    @ObservationIgnored private var reduceMotion = Platform.reducesMotion
    @ObservationIgnored private var motionWatch: NSObjectProtocol?
    @ObservationIgnored private var bottomInset: CGFloat = 0
    @ObservationIgnored private var pendingMove: (fields: JSON, time: CFTimeInterval)?
    @ObservationIgnored private var animating = false
    @ObservationIgnored private var ticker: CADisplayLink?
    @ObservationIgnored private lazy var clock = LinksClock { [weak self] link in MainActor.assumeIsolated { self?.tick(link) } }
    @ObservationIgnored private var dismissedToast: UInt64?
    @ObservationIgnored private let toastCountdown = Countdown()

    /// The canvas shown last, which the demo drivers drive.
    static weak var shown: LinksCanvasModel?

    init(touch: Bool = Platform.name == "ios") {
        self.touch = touch
        motionWatch = NotificationCenter.reduceMotion.addObserver(forName: Platform.reduceMotionChanged, object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { self?.motionChanged() }
        }
    }

    /// The system's "reduce motion" changed: the dots along links stand still, or travel again.
    private func motionChanged() {
        guard Platform.reducesMotion != reduceMotion else { return }
        reduceMotion = Platform.reducesMotion
        guard opened else { return }
        apply(engine.send("update", ["reduce_motion": reduceMotion]))
    }

    /// Lets go of the core's canvas; the model can open it again.
    func close() {
        if let motionWatch { NotificationCenter.reduceMotion.removeObserver(motionWatch) }
        motionWatch = nil
        stopTicking()
        toastCountdown.cancel()
        engine.close()
        opened = false
    }

    // MARK: What it shows

    func set(input: LinksInput) {
        guard input != self.input else { return }
        let first = self.input == nil
        self.input = input
        guard !first, opened else { return openIfReady() }
        apply(engine.send("update", input.json))
    }

    func set(size: CGSize, scale: CGFloat, dark: Bool) {
        let resized = size != self.size
        let turned = dark != self.dark
        self.size = size
        self.dark = dark
        self.scale = scale
        guard opened else { return openIfReady() }
        var fields: JSON = [:]
        if resized { fields["width"] = size.width; fields["height"] = size.height }
        if turned { fields["appearance"] = dark ? "dark" : "light" }
        guard !fields.isEmpty else { return }
        apply(engine.send("update", fields))
    }

    /// Keeps the floating toolbar's room clear when the canvas fits its cards.
    func set(bottomInset: CGFloat) {
        guard bottomInset != self.bottomInset else { return }
        self.bottomInset = bottomInset
        guard opened else { return }
        apply(engine.send("update", ["insets": insets]))
    }

    private var insets: JSON { ["top": 0, "right": 0, "bottom": bottomInset, "left": 0] }

    private func openIfReady() {
        guard let input, size.width > 0, size.height > 0, engine.id == nil else { return }
        var fields = input.json
        fields["width"] = size.width
        fields["height"] = size.height
        fields["scale"] = scale
        fields["appearance"] = dark ? "dark" : "light"
        fields["touch"] = touch
        fields["insets"] = insets
        fields["reduce_motion"] = reduceMotion
        apply(engine.open(fields))
        opened = engine.id != nil
    }

    // MARK: Input

    /// A pointer's event at `point` in the view. Moves and hovers wait for the next frame.
    func pointer(_ phase: String, at point: CGPoint, button: LinksButton = .primary, modifiers: LinksModifiers = LinksModifiers(), touch: Bool = false) {
        let fields: JSON = [
            "phase": phase, "x": point.x, "y": point.y, "button": button.rawValue,
            "modifiers": modifiers.json, "touch": touch,
        ]
        if phase == "move" || phase == "hover", ticker != nil {
            pendingMove = (fields, CACurrentMediaTime())
            return
        }
        flushMove()
        apply(engine.send("pointer", fields))
    }

    /// A scroll about `point`, which pans the canvas, or zooms it with ⌘ or Ctrl or when `zoom` says.
    func scroll(at point: CGPoint, dx: CGFloat, dy: CGFloat, modifiers: LinksModifiers, zoom: Bool = false) {
        flushMove()
        apply(engine.send("scroll", ["x": point.x, "y": point.y, "dx": dx, "dy": dy, "modifiers": modifiers.json, "zoom": zoom]))
    }

    /// Fingers or a trackpad pinching about `point`: `scale` since the last, and how far the middle moved.
    func pinch(at point: CGPoint, scale: CGFloat, dx: CGFloat = 0, dy: CGFloat = 0) {
        flushMove()
        apply(engine.send("pinch", ["x": point.x, "y": point.y, "scale": scale, "dx": dx, "dy": dy]))
    }

    /// A key, by the core's name for it. Says whether the canvas used it.
    @discardableResult
    func key(_ key: String, modifiers: LinksModifiers, down: Bool = true) -> Bool {
        flushMove()
        guard let frame = engine.send("key", ["key": key, "modifiers": modifiers.json, "down": down]) else { return false }
        apply(frame)
        return frame.handled
    }

    func command(_ command: CanvasJSON) {
        flushMove()
        apply(engine.send("command", ["command": command.value]))
    }

    func command(_ name: String, _ fields: [String: String] = [:]) {
        command(.command(name, fields))
    }

    /// Stops the toast going away by itself while the pointer is over it or a finger drags it.
    func holdToast(_ held: Bool) {
        toastCountdown.hold(held)
    }

    func dismissToast() {
        guard let toast else { return }
        dismissedToast = toast.id
        toastCountdown.cancel()
        self.toast = nil
        command("dismiss_toast")
    }

    private func flushMove() {
        guard let move = pendingMove else { return }
        pendingMove = nil
        apply(engine.send("pointer", move.fields, time: move.time))
    }

    // MARK: Frames

    private func apply(_ frame: LinksFrame?) {
        guard let frame else { return }
        scene = frame.scene.scene
        if let scene { view?.show(scene) }
        if frame.cursor != cursor {
            cursor = frame.cursor
            view?.cursorChanged()
        }
        if let haptic = frame.haptic { view?.play(haptic) }
        if let menu = frame.menu { view?.present(menu) }
        if let changes = frame.changes { commit(changes) }
        if let server = frame.openServer { openServer?(server) }
        if let group = frame.editGroup { editingGroup = group }
        if frame.accessibility != elements {
            let named = frame.accessibility.map(\.id) != elements.map(\.id)
            elements = frame.accessibility
            view?.elementsChanged(named: named)
        }
        assign(frame)
        animating = frame.animating
        if animating { startTicking() }
    }

    private func assign(_ frame: LinksFrame) {
        if toolbar != frame.toolbar.items { toolbar = frame.toolbar.items }
        if linkBar != frame.toolbar.link { linkBar = frame.toolbar.link }
        if tip != frame.tip { tip = frame.tip }
        if hint != frame.hint { hint = frame.hint }
        if pairs != frame.pairs { pairs = frame.pairs }
        if tool != frame.tool { tool = frame.tool }
        if selection != frame.selection { selection = frame.selection }
        if abs(zoom - frame.zoom) > 0.001 { zoom = frame.zoom }
        show(frame.toast)
    }

    /// Shows a toast from the first frame with its id, for its seconds.
    private func show(_ toast: LinksFrame.Toast?) {
        guard let toast else {
            toastCountdown.cancel()
            if self.toast != nil { self.toast = nil }
            return
        }
        guard toast.id != dismissedToast, toast != self.toast else { return }
        let fresh = toast.id != self.toast?.id
        self.toast = toast
        guard fresh else { return }
        toastCountdown.start(toast.seconds) { [weak self] in
            MainActor.assumeIsolated {
                guard let self, self.toast?.id == toast.id else { return }
                self.dismissToast()
            }
        }
    }

    private func commit(_ changes: LinksFrame.Changes) {
        let links = changes.links.map { $0.map { ["from": $0.from, "to": $0.to] as JSON } }
        let map = changes.map.map { ["positions": $0.positions, "changed_at": $0.changedAt] as JSON }
        let groups = changes.groups.map { $0.map(\.json) }
        commit?(links, map, groups)
    }

    // MARK: The frame clock

    private func startTicking() {
        guard ticker == nil, let view, view.window != nil else { return }
        let ticker = view.ticker(target: clock, selector: #selector(LinksClock.tick(_:)))
        #if os(iOS)
        ticker.preferredFrameRateRange = CAFrameRateRange(minimum: 60, maximum: 120, preferred: 120)
        #endif
        ticker.add(to: .main, forMode: .common)
        self.ticker = ticker
    }

    func stopTicking() {
        ticker?.invalidate()
        ticker = nil
    }

    /// The view came on screen: it is the one frames go to now, painted with the last at once, and
    /// the frame clock is its screen's.
    func attach(_ view: LinksCanvasView) {
        guard view !== self.view else { return }
        stopTicking()
        self.view = view
        if let scene { view.show(scene) }
        view.elementsChanged(named: true)
        if opened { apply(engine.send("shown")) }
        if animating || pendingMove != nil { startTicking() }
    }

    /// The view left the screen: if it was the one frames went to, nothing is painted or ticked
    /// until another comes.
    func detach(_ view: LinksCanvasView) {
        guard view === self.view else { return }
        stopTicking()
        self.view = nil
    }


    private func tick(_ link: CADisplayLink) {
        if let move = pendingMove {
            pendingMove = nil
            apply(engine.send("pointer", move.fields, time: max(move.time, link.timestamp)))
        } else if animating {
            apply(engine.send("tick", time: link.targetTimestamp))
        }
        guard !animating, pendingMove == nil else { return }
        stopTicking()
    }
}

/// Hands the frame clock's ticks to the model, which isn't an Objective-C object a display link
/// can call.
final class LinksClock: NSObject {
    private let step: (CADisplayLink) -> Void

    init(_ step: @escaping (CADisplayLink) -> Void) {
        self.step = step
    }

    @objc func tick(_ link: CADisplayLink) { step(link) }
}

/// The mouse button a press is of: the wheel pressed pans the canvas from anywhere.
enum LinksButton: String {
    case primary, secondary, middle
}

/// The keys held with a pointer's event or a key.
struct LinksModifiers {
    var shift = false
    var alt = false
    var ctrl = false
    /// The system's command key: ⌘ on the Mac.
    var cmd = false

    var json: JSON { ["shift": shift, "alt": alt, "ctrl": ctrl, "cmd": cmd] }
}
