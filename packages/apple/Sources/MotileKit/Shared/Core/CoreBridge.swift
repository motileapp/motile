import CMotileCore
import Foundation

/// A store's end of the Rust core, which every window's store shares: commands go in as JSON,
/// events come out as JSON. A thread's events go to the store that has it open, the others to
/// every store.
final class CoreBridge {
    typealias Reply = (Result<[String: Any], CoreError>) -> Void

    struct CoreError: Error, LocalizedError {
        let message: String
        /// The server couldn't be reached, which its state in the sidebar already shows.
        var offline = false
        /// What to run on the server's machine for what it couldn't do itself.
        var install: InstallCommand?
        var errorDescription: String? { message }
    }

    /// Decodes an event off the main thread into the work to do on it.
    var decode: (([String: Any]) -> (() -> Void)?)? {
        get { hub.decoder(of: port) }
        set { hub.setDecoder(newValue, of: port) }
    }

    private let hub: CoreHub
    private let port: Int

    init() {
        hub = CoreHub()
        port = hub.addPort()
    }

    /// The end of another window's store, on the core that `other` started.
    init(beside other: CoreBridge) {
        hub = other.hub
        port = hub.addPort()
    }

    func start(config: [String: Any]) -> Bool {
        hub.start(config: config)
    }

    /// Sends a command. `reply` is called on the main thread with the answer. Answers with the
    /// command's id, which the events that belong to it carry.
    @discardableResult
    func send(_ type: String, _ fields: [String: Any] = [:], reply: Reply? = nil) -> UInt64 {
        hub.send(type, fields, from: port, reply: reply)
    }

    /// Opens the thread and waits, `wait` at most, for the rows it opens with, which are shown
    /// before this returns: the window switches to the thread with its own rows in one frame. The
    /// core reads them from its cache, so this takes milliseconds.
    @discardableResult
    func openThread(serverID: String, threadID: String, wait: TimeInterval, reply: Reply? = nil) -> UInt64 {
        hub.openThread(["server_id": serverID, "thread_id": threadID], from: port, wait: wait, reply: reply)
    }

    /// Sends a command whose answer is large: `read` turns it into what the client keeps, off the
    /// main thread, and `reply` gets that on the main thread.
    @discardableResult
    func send<Read>(
        _ type: String, _ fields: [String: Any], read: @escaping ([String: Any]) -> Read, reply: @escaping (Result<Read, CoreError>) -> Void
    ) -> UInt64 {
        hub.send(type, fields, from: port, read: read, reply: reply)
    }

    /// Has the core tell this store the account as it is now, before anything else.
    func replay() {
        hub.replay(port)
    }

    /// The store whose thread it is, when another store has it open.
    func elsewhere(_ threadID: String) -> Bool {
        hub.owner(of: threadID).map { $0 != port } ?? false
    }

    /// The store is gone: the core no longer tells it anything.
    func detach() {
        hub.removePort(port)
    }
}

/// The one core of the client, and where its events go.
final class CoreHub {
    private struct Port {
        let id: Int
        var decode: (([String: Any]) -> (() -> Void)?)?
        /// The `replay` it waits for, which carries what came before it.
        var replaying: UInt64?
    }

    /// The events of one thread, which only the store that has it open is told of.
    private static let ofThreads: Set<String> = [
        "rows", "found", "reveal", "live", "thread_media", "agents", "agent_rows", "spans", "ui_patch", "ui_confirm",
        "activity", "thread_error", "open_url", "copy", "page",
    ]

    private let decoding = DispatchQueue(label: "app.motile.events", qos: .userInitiated)
    private var nextID: UInt64 = 0
    private var nextPort = 0
    private var replies: [UInt64: Reply] = [:]
    /// What turns a large answer into what the client keeps, off the main thread, and where that goes.
    private var readers: [UInt64: ([String: Any]) -> Any] = [:]
    private var readReplies: [UInt64: (Result<Any, CoreError>) -> Void] = [:]
    private let readersLock = NSLock()
    private var ports: [Port] = []
    /// The store that has each open thread open.
    private var owners: [String: Int] = [:]
    private let portsLock = NSLock()
    /// The decoded events' work the main thread hasn't done yet, in order. It takes it at most once
    /// a frame, so that a burst of events is shown once rather than once for each.
    private var decoded: [() -> Void] = []
    private var takesDecoded = false
    private var tookDecoded: TimeInterval = 0
    private let decodedLock = NSLock()
    /// The main thread is applying decoded work.
    private var takingDecoded = false
    /// The thread whose opening rows the main thread waits for, and the command that opens it.
    private var opening: (threadID: String, command: UInt64, ready: DispatchSemaphore)?
    private static let frame: TimeInterval = 1.0 / 60
    private static let budget: TimeInterval = 0.008

    typealias Reply = CoreBridge.Reply
    typealias CoreError = CoreBridge.CoreError

    func start(config: [String: Any]) -> Bool {
        guard let json = Self.json(config) else { return false }
        let context = Unmanaged.passRetained(self).toOpaque()
        ScreenStreams.shared.start()
        return json.withCString { motile_start($0, coreEvent, context) }
    }

    func addPort() -> Int {
        portsLock.withLock {
            nextPort += 1
            ports.append(Port(id: nextPort))
            return nextPort
        }
    }

    func removePort(_ id: Int) {
        portsLock.withLock {
            ports.removeAll { $0.id == id }
            owners = owners.filter { $0.value != id }
        }
    }

    func decoder(of id: Int) -> (([String: Any]) -> (() -> Void)?)? {
        portsLock.withLock { ports.first { $0.id == id }?.decode }
    }

    func setDecoder(_ decode: (([String: Any]) -> (() -> Void)?)?, of id: Int) {
        portsLock.withLock {
            guard let index = ports.firstIndex(where: { $0.id == id }) else { return }
            ports[index].decode = decode
        }
    }

    func owner(of threadID: String) -> Int? {
        portsLock.withLock { owners[threadID] }
    }

    func replay(_ id: Int) {
        dispatchPrecondition(condition: .onQueue(.main))
        nextID += 1
        let replay = nextID
        portsLock.withLock {
            guard let index = ports.firstIndex(where: { $0.id == id }) else { return }
            ports[index].replaying = replay
        }
        post("replay", [:], id: replay)
    }

    func send(_ type: String, _ fields: [String: Any], from port: Int, reply: Reply?) -> UInt64 {
        send(type, fields, from: port, reply: reply, opening: nil)
    }

    private func send(_ type: String, _ fields: [String: Any], from port: Int, reply: Reply?, opening ready: DispatchSemaphore?) -> UInt64 {
        dispatchPrecondition(condition: .onQueue(.main))
        nextID += 1
        if let reply { replies[nextID] = reply }
        if let ready, let threadID = fields["thread_id"] as? String {
            decodedLock.withLock { opening = (threadID, nextID, ready) }
        }
        own(type, fields, by: port)
        post(type, fields, id: nextID)
        return nextID
    }

    func openThread(_ fields: [String: Any], from port: Int, wait: TimeInterval, reply: Reply?) -> UInt64 {
        // Opened from an event's work, the rows would be applied before the work queued ahead of them.
        guard !takingDecoded else { return send("open_thread", fields, from: port, reply: reply) }
        let ready = DispatchSemaphore(value: 0)
        let id = send("open_thread", fields, from: port, reply: reply, opening: ready)
        let opened = ready.wait(timeout: .now() + wait) == .success
        decodedLock.withLock { opening = nil }
        if opened { takeDecoded(all: true) }
        return id
    }

    func send<Read>(
        _ type: String, _ fields: [String: Any], from port: Int, read: @escaping ([String: Any]) -> Read,
        reply: @escaping (Result<Read, CoreError>) -> Void
    ) -> UInt64 {
        dispatchPrecondition(condition: .onQueue(.main))
        nextID += 1
        readersLock.withLock { readers[nextID] = read }
        readReplies[nextID] = { result in reply(result.map { $0 as! Read }) }
        own(type, fields, by: port)
        post(type, fields, id: nextID)
        return nextID
    }

    /// Keeps which store has each thread open.
    private func own(_ type: String, _ fields: [String: Any], by port: Int) {
        guard type == "open_thread" || type == "close_thread", let threadID = fields["thread_id"] as? String else { return }
        portsLock.withLock {
            if type == "open_thread" {
                owners[threadID] = port
            } else if owners[threadID] == port {
                owners[threadID] = nil
            }
        }
    }

    private func post(_ type: String, _ fields: [String: Any], id: UInt64) {
        var command = fields
        command["type"] = type
        command["id"] = id
        guard let json = Self.json(command) else { return }
        json.withCString { motile_send($0) }
    }

    fileprivate func received(_ data: Data) {
        decoding.async { [weak self] in
            guard let self, let event = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else { return }
            let type = event["type"] as? String
            if type == "reply" {
                let id = (event["id"] as? NSNumber)?.uint64Value ?? 0
                let value = event["value"] as? [String: Any] ?? [:]
                let reader = self.readersLock.withLock { self.readers.removeValue(forKey: id) }
                let read = event["ok"] as? Bool == true ? reader?(value) : nil
                self.hand { self.answer(id: id, ok: event["ok"] as? Bool == true, value: value, read: read) }
                self.opened { $0.command == id }
                return
            }
            if type == "replayed" {
                return self.replayed(event)
            }
            for decode in self.decoders(of: event, type: type) {
                guard let apply = decode(event) else { continue }
                // The rows a thread opens with are shown at once, not a frame after what came before them.
                let opens = type == "rows" && event["reset"] as? Bool == true
                self.hand(apply, now: opens)
                if opens { self.opened { $0.threadID == event["thread_id"] as? String } }
            }
        }
    }

    /// The main thread waiting for an opening thread's rows has them, or the core's answer that
    /// they aren't coming.
    private func opened(_ matches: ((threadID: String, command: UInt64, ready: DispatchSemaphore)) -> Bool) {
        let ready = decodedLock.withLock { opening.flatMap { matches($0) ? $0.ready : nil } }
        ready?.signal()
    }

    /// Who decodes the event: the store that has its thread open, or else every store that isn't
    /// waiting for its replay.
    private func decoders(of event: [String: Any], type: String?) -> [([String: Any]) -> (() -> Void)?] {
        portsLock.withLock {
            if let type, Self.ofThreads.contains(type) {
                let threadID = event[type == "page" ? "chat_id" : "thread_id"] as? String
                let owner = threadID.flatMap { owners[$0] }
                let port = ports.first { $0.id == owner } ?? ports.first
                return port?.decode.map { [$0] } ?? []
            }
            return ports.filter { $0.replaying == nil }.compactMap(\.decode)
        }
    }

    private func replayed(_ event: [String: Any]) {
        let id = (event["id"] as? NSNumber)?.uint64Value ?? 0
        let decode: (([String: Any]) -> (() -> Void)?)? = portsLock.withLock {
            guard let index = ports.firstIndex(where: { $0.replaying == id }) else { return nil }
            ports[index].replaying = nil
            return ports[index].decode
        }
        guard let decode else { return }
        let applies = (event["events"] as? [[String: Any]] ?? []).compactMap(decode)
        hand { applies.forEach { $0() } }
    }

    private func hand(_ work: @escaping () -> Void, now: Bool = false) {
        let delay: TimeInterval? = decodedLock.withLock {
            decoded.append(work)
            guard !takesDecoded else { return now ? 0 : nil }
            takesDecoded = true
            return now ? 0 : max(0, tookDecoded + Self.frame - ProcessInfo.processInfo.systemUptime)
        }
        guard let delay else { return }
        guard delay > 0 else { return DispatchQueue.main.async { [weak self] in self?.takeDecoded() } }
        DispatchQueue.main.asyncAfter(deadline: .now() + delay) { [weak self] in self?.takeDecoded() }
    }

    /// Applies what the core sent for at most `budget`, and the rest on the next turn of the run
    /// loop, after the window has drawn: a flood of events never holds the main thread. `all`
    /// applies everything now.
    private func takeDecoded(all: Bool = false) {
        let work = decodedLock.withLock {
            defer { decoded = [] }
            return decoded
        }
        let started = ProcessInfo.processInfo.systemUptime
        var done = 0
        takingDecoded = true
        while done < work.count {
            work[done]()
            done += 1
            if !all, ProcessInfo.processInfo.systemUptime - started > Self.budget { break }
        }
        takingDecoded = false
        let more = decodedLock.withLock {
            if done < work.count { decoded = Array(work[done...]) + decoded }
            guard decoded.isEmpty else { return true }
            takesDecoded = false
            tookDecoded = ProcessInfo.processInfo.systemUptime
            return false
        }
        if more { DispatchQueue.main.async { [weak self] in self?.takeDecoded() } }
    }

    private func answer(id: UInt64, ok: Bool, value: [String: Any], read: Any?) {
        let failure = CoreError(
            message: value["error"] as? String ?? "Something went wrong.",
            offline: value["offline"] as? Bool == true,
            install: (value["install"] as? JSON).map(InstallCommand.init)
        )
        if let reply = readReplies.removeValue(forKey: id) {
            reply(read.map { .success($0) } ?? .failure(failure))
            return
        }
        guard let reply = replies.removeValue(forKey: id) else { return }
        reply(ok ? .success(value) : .failure(failure))
    }

    private static func json(_ object: [String: Any]) -> String? {
        guard let data = try? JSONSerialization.data(withJSONObject: object) else { return nil }
        return String(data: data, encoding: .utf8)
    }
}

private func coreEvent(_ json: UnsafePointer<CChar>?, _ context: UnsafeMutableRawPointer?) {
    guard let json, let context else { return }
    let data = Data(bytes: json, count: strlen(json))
    Unmanaged<CoreHub>.fromOpaque(context).takeUnretainedValue().received(data)
}

extension CoreBridge {
    /// Whether a message of `text` is shown cut, answered at once on any thread.
    static func collapses(_ text: String) -> Bool {
        text.withCString { motile_collapses($0) }
    }

    /// Whether the composer has a menu for the word that ends `beforeCursor`, answered at once on any thread.
    static func opensMenu(_ beforeCursor: String) -> Bool {
        beforeCursor.withCString { motile_opens_menu($0) }
    }

    /// The last part of a server's path, `x` of `/a/x` and of `C:\a\x`, answered at once on any thread.
    static func pathName(_ path: String) -> String {
        answer(path) { motile_path_name($0) }
    }

    /// The folder a server's path is in, empty at a root, answered at once on any thread.
    static func pathParent(_ path: String) -> String {
        answer(path) { motile_path_parent($0) }
    }

    /// What a server's path says before its name: `C:\a\` of `C:\a\x`, `src/` of `src/x`.
    static func pathFolder(_ path: String) -> String {
        let name = pathName(path)
        return path.hasSuffix(name) ? String(path.dropLast(name.count)) : ""
    }

    private static func answer(_ input: String, _ ask: (UnsafePointer<CChar>) -> UnsafeMutablePointer<CChar>?) -> String {
        guard let answer = input.withCString(ask) else { return "" }
        defer { motile_free_string(answer) }
        return String(cString: answer)
    }

    /// Asks the core's map maths (`map::map_json`) a question, answered at once on any thread:
    /// a camera, a line or nothing.
    static func uiMap(_ question: [String: Any]) -> Any? {
        guard let data = try? JSONSerialization.data(withJSONObject: question), let json = String(data: data, encoding: .utf8) else { return nil }
        guard let answer = json.withCString({ motile_ui_map($0) }) else { return nil }
        defer { motile_free_string(answer) }
        return try? JSONSerialization.jsonObject(with: Data(bytes: answer, count: strlen(answer)), options: .fragmentsAllowed)
    }
}

extension CoreBridge.CoreError {
    /// What the core answers when `server` can't install an update itself, for the demos.
    static func demoUpdateByHand(_ server: Server) -> Self {
        let message = "\(server.shortName) can't install updates by itself. Run this on its machine, as the user the server runs as. From then on it updates itself."
        let spans = [0, 4, 5, 5, 5, 4, 11, 20, 3, 32, 1, 2, 34, 2, 5]
        return Self(message: message, install: InstallCommand(command: "curl -fsSL https://motile.app/i | sh", spans: spans))
    }
}
