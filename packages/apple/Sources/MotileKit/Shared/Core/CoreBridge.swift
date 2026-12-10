import CMotileCore
import Foundation

/// The client's end of the Rust core: commands go in as JSON, events come out as JSON. Events are
/// decoded on a background queue, in the order they were sent, and handed to the main thread.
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
    var decode: (([String: Any]) -> (() -> Void)?)?

    private let decoding = DispatchQueue(label: "app.motile.events", qos: .userInitiated)
    private var nextID: UInt64 = 0
    private var replies: [UInt64: Reply] = [:]
    /// What turns a large answer into what the client keeps, off the main thread, and where that goes.
    private var readers: [UInt64: ([String: Any]) -> Any] = [:]
    private var readReplies: [UInt64: (Result<Any, CoreError>) -> Void] = [:]
    private let readersLock = NSLock()
    /// The decoded events' work the main thread hasn't done yet, in order. It takes it at most once
    /// a frame, so that a burst of events is shown once rather than once for each.
    private var decoded: [() -> Void] = []
    private var takesDecoded = false
    private var tookDecoded: TimeInterval = 0
    private let decodedLock = NSLock()
    private static let frame: TimeInterval = 1.0 / 60
    private static let budget: TimeInterval = 0.008

    func start(config: [String: Any]) -> Bool {
        guard let json = Self.json(config) else { return false }
        let context = Unmanaged.passUnretained(self).toOpaque()
        ScreenStreams.shared.start()
        return json.withCString { motile_start($0, coreEvent, context) }
    }

    /// Sends a command. `reply` is called on the main thread with the answer. Answers with the
    /// command's id, which the events that belong to it carry.
    @discardableResult
    func send(_ type: String, _ fields: [String: Any] = [:], reply: Reply? = nil) -> UInt64 {
        dispatchPrecondition(condition: .onQueue(.main))
        nextID += 1
        if let reply { replies[nextID] = reply }
        post(type, fields, id: nextID)
        return nextID
    }

    /// Sends a command whose answer is large: `read` turns it into what the client keeps, off the
    /// main thread, and `reply` gets that on the main thread.
    @discardableResult
    func send<Read>(
        _ type: String, _ fields: [String: Any], read: @escaping ([String: Any]) -> Read, reply: @escaping (Result<Read, CoreError>) -> Void
    ) -> UInt64 {
        dispatchPrecondition(condition: .onQueue(.main))
        nextID += 1
        readersLock.withLock { readers[nextID] = read }
        readReplies[nextID] = { result in reply(result.map { $0 as! Read }) }
        post(type, fields, id: nextID)
        return nextID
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
            if event["type"] as? String == "reply" {
                let id = (event["id"] as? NSNumber)?.uint64Value ?? 0
                let value = event["value"] as? [String: Any] ?? [:]
                let reader = self.readersLock.withLock { self.readers.removeValue(forKey: id) }
                let read = event["ok"] as? Bool == true ? reader?(value) : nil
                self.hand { self.answer(id: id, ok: event["ok"] as? Bool == true, value: value, read: read) }
                return
            }
            guard let apply = self.decode?(event) else { return }
            // The rows a thread opens with are shown at once, not a frame after what came before them.
            let opens = event["type"] as? String == "rows" && event["reset"] as? Bool == true
            self.hand(apply, now: opens)
        }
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
    /// loop, after the window has drawn: a flood of events never holds the main thread.
    private func takeDecoded() {
        let work = decodedLock.withLock {
            defer { decoded = [] }
            return decoded
        }
        let started = ProcessInfo.processInfo.systemUptime
        var done = 0
        while done < work.count {
            work[done]()
            done += 1
            if ProcessInfo.processInfo.systemUptime - started > Self.budget { break }
        }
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
    Unmanaged<CoreBridge>.fromOpaque(context).takeUnretainedValue().received(data)
}

extension CoreBridge {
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
