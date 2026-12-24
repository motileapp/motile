import Foundation

/// What the core's events have the main thread do, in the order the events came. Each lane's events
/// are decoded on a queue of their own. One that takes long holds up what came after it in the other
/// lanes for `patience` at most, so that nothing the client waits for keeps an open thread from showing.
struct Arrivals {
    enum Lane: Hashable {
        /// The account, its servers and the lists.
        case account
        /// One thread's events.
        case thread(String)
        /// The answers read into what the client keeps, and their highlighting.
        case answers
    }

    typealias Work = () -> Void

    private struct Arrival {
        let id: UInt64
        let at: TimeInterval
        /// Nil until it is decoded.
        var work: [Work]?
    }

    static let patience: TimeInterval = 0.05

    private var lastID: UInt64 = 0
    private var arrivals: [Arrival] = []

    var count: Int { arrivals.count }

    /// An event came, which `decoded` follows once it is.
    mutating func arrived(at now: TimeInterval) -> UInt64 {
        lastID += 1
        arrivals.append(Arrival(id: lastID, at: now))
        return lastID
    }

    /// What the event has the main thread do, which may be nothing.
    mutating func decoded(_ id: UInt64, _ work: [Work]) {
        guard let index = arrivals.firstIndex(where: { $0.id == id }) else { return }
        guard !work.isEmpty else {
            arrivals.remove(at: index)
            return
        }
        arrivals[index].work = work
    }

    /// How long until the next work may be done, nil while none is decoded.
    func wait(at now: TimeInterval) -> TimeInterval? {
        guard let next = arrivals.firstIndex(where: { $0.work != nil }) else { return nil }
        guard next > 0 else { return 0 }
        return max(0, arrivals[next - 1].at + Self.patience - now)
    }

    /// Takes the next work. With `atOnce` it doesn't wait for what came before it.
    mutating func next(at now: TimeInterval, atOnce: Bool = false) -> [Work]? {
        guard let wait = wait(at: now), atOnce || wait == 0, let next = arrivals.firstIndex(where: { $0.work != nil }) else { return nil }
        return arrivals.remove(at: next).work
    }
}
