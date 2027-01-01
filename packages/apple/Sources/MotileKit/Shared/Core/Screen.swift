import CoreGraphics
import Foundation
import Observation
#if os(iOS)
import UIKit
#endif

/// A screen a client watches: its server's, named by the server, or a bot's own, `<server>/<bot>`.
enum ScreenID {
    static func of(server: String, bot: String?) -> String {
        guard let bot else { return server }
        return "\(server)/\(bot)"
    }

    static func server(_ screenID: String) -> String {
        String(screenID.prefix { $0 != "/" })
    }

    static func bot(_ screenID: String) -> String? {
        guard let slash = screenID.firstIndex(of: "/") else { return nil }
        return String(screenID[screenID.index(after: slash)...])
    }

    /// A request to the core about the screen, with `fields`.
    static func request(_ screenID: String, _ fields: JSON) -> JSON {
        var request = fields
        request["server_id"] = server(screenID)
        if let bot = bot(screenID) { request["bot_id"] = bot }
        return request
    }
}

/// How a watched screen stands, as the core's `screen` event says.
struct ScreenShown: Equatable {
    enum Status: String {
        case connecting, showing, needsUnlock = "needs_unlock", failed
    }

    let screenID: String
    let status: Status
    /// The size of the frames, once they come.
    let width: Int
    let height: Int
    /// The frames are of the Mac's lock screen.
    let locked: Bool
    /// The user and password sent for the lock screen were wrong.
    let refused: Bool
    /// No app is open on it: it is the screen computer use gives the agents.
    let empty: Bool
    /// Where the server's pointer is, as parts of the screen, once it says.
    let pointer: CGPoint?
    let message: String?

    init(json: JSON) {
        screenID = json.optionalString("screen_id") ?? json.string("server_id")
        status = Status(rawValue: json.string("status")) ?? .failed
        width = json.int("width")
        height = json.int("height")
        locked = json.bool("locked")
        refused = json.bool("refused")
        empty = json.bool("empty")
        let pointer = (json["pointer"] as? [NSNumber])?.map(\.doubleValue)
        self.pointer = pointer.flatMap { $0.count == 2 ? CGPoint(x: $0[0], y: $0[1]) : nil }
        message = json.optionalString("message")
    }

    var size: CGSize? {
        guard width > 0, height > 0 else { return nil }
        return CGSize(width: width, height: height)
    }
}

/// Where a server's screen is shown in the client.
enum ScreenPlace: Equatable {
    case tab, float, window, fullScreen
}

/// A part of a screen to zoom in on, as parts of it. Asked again, the same part is a new focus.
struct ScreenFocus: Equatable {
    let area: CGRect
    let id = UUID()
}

/// The pointer a finger moves over a server's screen as on a trackpad, in parts of the screen.
enum ScreenPointer {
    /// How far past the part shown still counts as on its edge, where the pointer rests at the screen's.
    private static let slack: CGFloat = 0.001

    /// `pointer` moved by `travel`, from `reach` inside the part `seen` when it was out of sight.
    static func moved(_ pointer: CGPoint, by travel: CGSize, seen: CGRect, reach: CGSize) -> CGPoint {
        let start = inSight(pointer, seen: seen, reach: reach)
        return CGPoint(x: min(max(start.x + travel.width, 0), 1), y: min(max(start.y + travel.height, 0), 1))
    }

    private static func inSight(_ pointer: CGPoint, seen: CGRect, reach: CGSize) -> CGPoint {
        guard !seen.insetBy(dx: -slack, dy: -slack).contains(pointer) else { return pointer }
        let inside = seen.insetBy(dx: min(reach.width, seen.width / 2), dy: min(reach.height, seen.height / 2))
        return CGPoint(x: min(max(pointer.x, inside.minX), inside.maxX), y: min(max(pointer.y, inside.minY), inside.maxY))
    }
}

/// The servers' screens the views show: what the core says of each, which views watch them and
/// at what size, the threads with the screen floating over them, and what goes to the servers.
@Observable
final class ScreenModel {
    @ObservationIgnored weak var store: AppStore?
    private(set) var shown: [String: ScreenShown] = [:]
    /// The servers whose lock screen is being unlocked with the kept user and password.
    private(set) var unlocking: Set<String> = []
    /// The servers whose lock screen asks for the Mac's user and password, and whether the last
    /// ones were refused. It asks until the screen is unlocked, while its picture shows.
    private(set) var lockAsks: [String: Bool] = [:]
    /// The threads with the screen floating over them, by the panel's key.
    private var floats: Set<String> {
        didSet { defaults.set(Array(floats), forKey: "screen.floats") }
    }
    /// The server whose screen covers the window, or the whole screen on iOS.
    var fullScreen: String?
    /// Where on each server's screen its picture zooms in next, once: a dialog to answer.
    var focus: [String: ScreenFocus] = [:]
    /// Where the floating box was left, the same for every thread on this client.
    private(set) var floatSpot: ScreenFloatSpot? {
        didSet { defaults.set(try? JSONEncoder().encode(floatSpot), forKey: "screen.floatSpot") }
    }

    private struct Viewer {
        let screenID: String
        let pixels: CGSize
        /// It keeps watching while the app is in the background: the system's picture in picture.
        let background: Bool
    }

    @ObservationIgnored private var viewers: [UUID: Viewer] = [:]
    /// What each screen was last asked to show at.
    @ObservationIgnored private var watched: [String: CGSize] = [:]
    @ObservationIgnored private var syncing = false
    /// The clipboard's change, and its text, each screen last had, sent or copied from it, so neither copies it back.
    @ObservationIgnored private var sharedChange: [String: Int] = [:]
    @ObservationIgnored private var sharedText: [String: String] = [:]
    /// The most text copied either way, in bytes, as the server takes.
    private static let mostCopied = 1024 * 1024
    @ObservationIgnored private var inBackground = false
    @ObservationIgnored private let defaults = UserDefaults.standard

    init() {
        floats = Set(defaults.stringArray(forKey: "screen.floats") ?? [])
        floatSpot = defaults.data(forKey: "screen.floatSpot").flatMap { try? JSONDecoder().decode(ScreenFloatSpot.self, from: $0) }
        ScreenStreams.shared.askKeyframe = { [weak self] screenID in self?.input(screenID, ["type": "keyframe"]) }
        #if os(iOS)
        let center = NotificationCenter.default
        center.addObserver(forName: UIApplication.didEnterBackgroundNotification, object: nil, queue: .main) { [weak self] _ in
            self?.inBackground = true
            self?.sync()
        }
        center.addObserver(forName: UIApplication.willEnterForegroundNotification, object: nil, queue: .main) { [weak self] _ in
            self?.inBackground = false
            self?.sync()
        }
        #endif
    }

    // MARK: Watching

    /// A view shows the server's screen at most `pixels` large.
    func watch(_ viewer: UUID, screenID: String, pixels: CGSize, background: Bool = false) {
        viewers[viewer] = Viewer(screenID: screenID, pixels: pixels, background: background)
        sync()
    }

    func unwatch(_ viewer: UUID) {
        guard viewers.removeValue(forKey: viewer) != nil else { return }
        sync()
    }

    /// Tells the core what is watched once the views have settled, so that a view that moves
    /// from one place to another doesn't stop the screen meanwhile.
    private func sync() {
        guard !syncing else { return }
        syncing = true
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            self.syncing = false
            var wanted: [String: CGSize] = [:]
            for viewer in self.viewers.values where !self.inBackground || viewer.background {
                let size = wanted[viewer.screenID] ?? .zero
                wanted[viewer.screenID] = CGSize(width: max(size.width, viewer.pixels.width), height: max(size.height, viewer.pixels.height))
            }
            for screenID in self.watched.keys where wanted[screenID] == nil {
                self.watched[screenID] = nil
                self.shown[screenID] = nil
                self.lockAsks[screenID] = nil
                self.unlocking.remove(screenID)
                ScreenStreams.shared.stream(screenID).reset()
                self.store?.core.send("watch_screen", ScreenID.request(screenID, ["on": false]))
            }
            for (screenID, size) in wanted where self.watched[screenID] != size {
                self.watched[screenID] = size
                let fields = ScreenID.request(screenID, ["on": true, "width": Int(size.width), "height": Int(size.height)])
                self.store?.core.send("watch_screen", fields)
            }
        }
    }

    /// Starts the screen again after it failed.
    func retry(_ screenID: String) {
        guard let size = watched[screenID] else { return }
        store?.core.send("watch_screen", ScreenID.request(screenID, ["on": false]))
        ScreenStreams.shared.stream(screenID).reset()
        shown[screenID] = nil
        lockAsks[screenID] = nil
        store?.core.send("watch_screen", ScreenID.request(screenID, ["on": true, "width": Int(size.width), "height": Int(size.height)]))
    }

    // MARK: What the server says

    func received(_ screen: ScreenShown) {
        guard watched[screen.screenID] != nil else { return }
        let screenID = screen.screenID
        if screen.status == .needsUnlock {
            lockAsks[screenID] = screen.refused
            if screen.refused {
                if unlocking.remove(screenID) != nil { ScreenCredentials.forgetPassword(screenID) }
            } else if !unlocking.contains(screenID), let kept = ScreenCredentials.load(screenID), !kept.password.isEmpty {
                unlocking.insert(screenID)
                send(unlock: kept, to: screenID)
            }
        } else if !screen.locked || screen.status == .failed {
            lockAsks[screenID] = nil
            unlocking.remove(screenID)
        }
        if shown[screenID] != screen { shown[screenID] = screen }
    }

    /// Unlocks the Mac's lock screen, and keeps the user and password for the next time.
    func unlock(_ screenID: String, user: String, password: String) {
        let credentials = ScreenCredentials.Kept(user: user, password: password)
        ScreenCredentials.save(credentials, for: screenID)
        unlocking.insert(screenID)
        send(unlock: credentials, to: screenID)
    }

    private func send(unlock credentials: ScreenCredentials.Kept, to screenID: String) {
        input(screenID, ["type": "unlock", "user": credentials.user, "password": credentials.password])
    }

    /// The form to unlock the lock screen shows: the kept password was refused, or there is none.
    func asksToUnlock(_ screenID: String) -> Bool {
        guard let refused = lockAsks[screenID] else { return false }
        return refused || !unlocking.contains(screenID)
    }

    /// Copies on this device what was copied on a screen's server.
    func copied(_ text: String, on screenID: String) {
        guard watched[screenID] != nil else { return }
        Platform.copy(text)
        sharedChange[screenID] = Platform.clipboardChange
        sharedText[screenID] = text
    }

    /// Copies on the screen what was copied on this device since the screen last had it, so the
    /// server pastes it, as it does each time a key goes down or a button is pressed on a Mac.
    private func shareClipboard(_ screenID: String) {
        let change = Platform.clipboardChange
        guard sharedChange[screenID] != change else { return }
        sharedChange[screenID] = change
        guard let text = Platform.copiedText, text != sharedText[screenID], text.utf8.count <= Self.mostCopied else { return }
        sharedText[screenID] = text
        send(Self.copied(text), to: screenID)
    }

    /// What copies `text` on a screen.
    static func copied(_ text: String) -> JSON {
        ["type": "clipboard", "text": text]
    }

    /// What types `text` on a screen, each line break as Return.
    static func pasted(_ text: String) -> [JSON] {
        let lines = text.replacingOccurrences(of: "\r\n", with: "\n").split(separator: "\n", omittingEmptySubsequences: false)
        return lines.enumerated().flatMap { index, line -> [JSON] in
            let enter: [JSON] = index > 0 ? [["type": "key", "code": "Enter", "down": true], ["type": "key", "code": "Enter", "down": false]] : []
            return enter + (line.isEmpty ? [] : [["type": "text", "text": String(line)]])
        }
    }

    /// What the user does to the screen: a `ScreenInput` as JSON.
    func input(_ screenID: String, _ input: JSON) {
        guard watched[screenID] != nil else { return }
        #if os(macOS)
        let pressed = input["type"] as? String == "key" ? input["down"] as? Bool == true : (input["buttons"] as? Int ?? 0) != 0
        if pressed { shareClipboard(screenID) }
        #endif
        send(input, to: screenID)
    }

    private func send(_ input: JSON, to screenID: String) {
        store?.core.send("screen_input", ScreenID.request(screenID, ["input": input]))
    }

    // MARK: Floating

    /// Whether the screen floats over the thread.
    func isFloating(_ key: String?) -> Bool {
        guard let key else { return false }
        return floats.contains(key)
    }

    func openFloat(_ key: String) {
        floats.insert(key)
    }

    func closeFloat(_ key: String) {
        guard floats.contains(key) else { return }
        floats.remove(key)
    }

    /// Keeps where the box was moved to: its size, and how far it is from the room's nearest corner.
    func place(at frame: CGRect, in room: CGRect) {
        guard room.width > 0, room.height > 0 else { return }
        floatSpot = ScreenFloatSpot(frame, in: room)
    }
}

/// Where a box was left: its width, and how far it is from the corner of its room nearest to it, so
/// that it keeps its size and its corner as the window changes.
struct ScreenFloatSpot: Codable, Equatable {
    var width: CGFloat
    var right: Bool
    var bottom: Bool
    var inset: CGSize

    init(_ frame: CGRect, in room: CGRect) {
        width = frame.width
        right = frame.midX > room.midX
        bottom = frame.midY > room.midY
        inset = CGSize(
            width: right ? room.maxX - frame.maxX : frame.minX - room.minX,
            height: bottom ? room.maxY - frame.maxY : frame.minY - room.minY)
    }

    /// The box in the room as it is now, in the screen's shape.
    func frame(in room: CGRect, aspect: CGFloat) -> CGRect {
        let size = ScreenFloatGeometry.kept(CGRect(origin: room.origin, size: CGSize(width: width, height: width / aspect)), in: room).size
        let x = right ? room.maxX - inset.width - size.width : room.minX + inset.width
        let y = bottom ? room.maxY - inset.height - size.height : room.minY + inset.height
        return ScreenFloatGeometry.kept(CGRect(origin: CGPoint(x: x, y: y), size: size), in: room)
    }
}

/// The maths of the floating box: kept inside its room, resized with the screen's shape.
enum ScreenFloatGeometry {
    static let minimum = CGSize(width: 240, height: 150)
    /// How far it keeps from the window's edges and the composer.
    static let margin: CGFloat = 12
    /// How wide it starts.
    static let startWidth: CGFloat = 360

    /// The edges a drag resizes the box from.
    struct Edges: OptionSet, Hashable {
        let rawValue: Int
        static let left = Edges(rawValue: 1)
        static let right = Edges(rawValue: 2)
        static let top = Edges(rawValue: 4)
        static let bottom = Edges(rawValue: 8)
    }

    /// The smallest width a box of the shape may have, at least `minimum` both ways.
    static func minimumWidth(aspect: CGFloat) -> CGFloat {
        max(minimum.width, minimum.height * aspect)
    }

    /// Where a box starts: in the room's bottom right corner.
    static func start(in room: CGRect, aspect: CGFloat) -> CGRect {
        let size = fitted(CGSize(width: startWidth, height: startWidth / aspect), in: room, aspect: aspect)
        return CGRect(x: room.maxX - size.width, y: room.maxY - size.height, width: size.width, height: size.height)
    }

    /// The box `start` resized by dragging its `edges` by `by`, with its shape kept and the edges
    /// across from them in place, then moved inside the room.
    static func resized(_ start: CGRect, edges: Edges, by drag: CGSize, aspect: CGFloat, in room: CGRect) -> CGRect {
        var grows: [CGFloat] = []
        if edges.contains(.right) { grows.append(drag.width) }
        if edges.contains(.left) { grows.append(-drag.width) }
        if edges.contains(.bottom) { grows.append(drag.height * aspect) }
        if edges.contains(.top) { grows.append(-drag.height * aspect) }
        let grow = grows.max { abs($0) < abs($1) } ?? 0
        let size = fitted(CGSize(width: start.width + grow, height: (start.width + grow) / aspect), in: room, aspect: aspect)
        let x: CGFloat =
            edges.contains(.left) ? start.maxX - size.width : edges.contains(.right) ? start.minX : start.midX - size.width / 2
        let y: CGFloat =
            edges.contains(.top) ? start.maxY - size.height : edges.contains(.bottom) ? start.minY : start.midY - size.height / 2
        return kept(CGRect(x: x, y: y, width: size.width, height: size.height), in: room)
    }

    /// The box moved as little as it takes to be inside the room, and made smaller when it is
    /// larger than the room.
    static func kept(_ frame: CGRect, in room: CGRect) -> CGRect {
        let aspect = frame.height > 0 ? frame.width / frame.height : 16 / 10
        let size = fitted(frame.size, in: room, aspect: aspect)
        let x = min(max(frame.minX, room.minX), room.maxX - size.width)
        let y = min(max(frame.minY, room.minY), room.maxY - size.height)
        return CGRect(x: x, y: y, width: size.width, height: size.height)
    }

    /// The size of the shape, at least the minimum and at most the room, as far as the room allows.
    private static func fitted(_ size: CGSize, in room: CGRect, aspect: CGFloat) -> CGSize {
        let widest = max(1, min(room.width, room.height * aspect))
        let width = min(max(size.width, minimumWidth(aspect: aspect)), widest)
        return CGSize(width: width, height: width / aspect)
    }
}
