import CoreGraphics
import Foundation
import Observation
#if os(iOS)
import UIKit
#endif

/// How a watched server's screen stands, as the core's `screen` event says.
struct ScreenShown: Equatable {
    enum Status: String {
        case connecting, showing, needsUnlock = "needs_unlock", failed
    }

    let serverID: String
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
    let message: String?

    init(json: JSON) {
        serverID = json.string("server_id")
        status = Status(rawValue: json.string("status")) ?? .failed
        width = json.int("width")
        height = json.int("height")
        locked = json.bool("locked")
        refused = json.bool("refused")
        empty = json.bool("empty")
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
    /// Where on each server's screen its picture zooms in next: a dialog to answer.
    var focus: [String: ScreenFocus] = [:]
    /// Where the floating box was left, the same for every thread on this client.
    private(set) var floatSpot: ScreenFloatSpot? {
        didSet { defaults.set(try? JSONEncoder().encode(floatSpot), forKey: "screen.floatSpot") }
    }

    private struct Viewer {
        let serverID: String
        let pixels: CGSize
        /// It keeps watching while the app is in the background: the system's picture in picture.
        let background: Bool
    }

    @ObservationIgnored private var viewers: [UUID: Viewer] = [:]
    /// What each server was last told to show, by server.
    @ObservationIgnored private var watched: [String: CGSize] = [:]
    @ObservationIgnored private var syncing = false
    @ObservationIgnored private var inBackground = false
    @ObservationIgnored private let defaults = UserDefaults.standard

    init() {
        floats = Set(defaults.stringArray(forKey: "screen.floats") ?? [])
        floatSpot = defaults.data(forKey: "screen.floatSpot").flatMap { try? JSONDecoder().decode(ScreenFloatSpot.self, from: $0) }
        ScreenStreams.shared.askKeyframe = { [weak self] serverID in self?.input(serverID, ["type": "keyframe"]) }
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
    func watch(_ viewer: UUID, serverID: String, pixels: CGSize, background: Bool = false) {
        viewers[viewer] = Viewer(serverID: serverID, pixels: pixels, background: background)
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
                let size = wanted[viewer.serverID] ?? .zero
                wanted[viewer.serverID] = CGSize(width: max(size.width, viewer.pixels.width), height: max(size.height, viewer.pixels.height))
            }
            for serverID in self.watched.keys where wanted[serverID] == nil {
                self.watched[serverID] = nil
                self.shown[serverID] = nil
                self.lockAsks[serverID] = nil
                self.unlocking.remove(serverID)
                ScreenStreams.shared.stream(serverID).reset()
                self.store?.core.send("watch_screen", ["server_id": serverID, "on": false])
            }
            for (serverID, size) in wanted where self.watched[serverID] != size {
                self.watched[serverID] = size
                let fields: JSON = ["server_id": serverID, "on": true, "width": Int(size.width), "height": Int(size.height)]
                self.store?.core.send("watch_screen", fields)
            }
        }
    }

    /// Starts the screen again after it failed.
    func retry(_ serverID: String) {
        guard let size = watched[serverID] else { return }
        store?.core.send("watch_screen", ["server_id": serverID, "on": false])
        ScreenStreams.shared.stream(serverID).reset()
        shown[serverID] = nil
        lockAsks[serverID] = nil
        store?.core.send("watch_screen", ["server_id": serverID, "on": true, "width": Int(size.width), "height": Int(size.height)])
    }

    // MARK: What the server says

    func received(_ screen: ScreenShown) {
        guard watched[screen.serverID] != nil else { return }
        let serverID = screen.serverID
        if screen.status == .needsUnlock {
            lockAsks[serverID] = screen.refused
            if screen.refused {
                if unlocking.remove(serverID) != nil { ScreenCredentials.forgetPassword(serverID) }
            } else if !unlocking.contains(serverID), let kept = ScreenCredentials.load(serverID), !kept.password.isEmpty {
                unlocking.insert(serverID)
                send(unlock: kept, to: serverID)
            }
        } else if !screen.locked || screen.status == .failed {
            lockAsks[serverID] = nil
            unlocking.remove(serverID)
        }
        if shown[serverID] != screen { shown[serverID] = screen }
    }

    /// Unlocks the Mac's lock screen, and keeps the user and password for the next time.
    func unlock(_ serverID: String, user: String, password: String) {
        let credentials = ScreenCredentials.Kept(user: user, password: password)
        ScreenCredentials.save(credentials, for: serverID)
        unlocking.insert(serverID)
        send(unlock: credentials, to: serverID)
    }

    private func send(unlock credentials: ScreenCredentials.Kept, to serverID: String) {
        input(serverID, ["type": "unlock", "user": credentials.user, "password": credentials.password])
    }

    /// The form to unlock the lock screen shows: the kept password was refused, or there is none.
    func asksToUnlock(_ serverID: String) -> Bool {
        guard let refused = lockAsks[serverID] else { return false }
        return refused || !unlocking.contains(serverID)
    }

    /// What the user does to the screen: a `ScreenInput` as JSON.
    func input(_ serverID: String, _ input: JSON) {
        guard watched[serverID] != nil else { return }
        store?.core.send("screen_input", ["server_id": serverID, "input": input])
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
