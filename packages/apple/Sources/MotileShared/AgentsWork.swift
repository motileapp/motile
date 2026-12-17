import Foundation

/// What the agents of every server do together, as the widget and the Live Activity show it: what
/// waits for the user first, then what works, then what ended, the latest first.
public struct AgentsWork: Equatable, Sendable {
    /// How long the widget trusts what it was last told of an agent that works or waits.
    public static let staleAfter: TimeInterval = 10 * 60
    /// How long a thread that ended stays, as the servers keep it (`ENDED_WORK_STAYS_SECS`).
    public static let endedStays: TimeInterval = 15 * 60

    public struct Item: Hashable, Identifiable, Sendable {
        public let serverId: String
        public let threadId: String
        public let title: String
        public let project: String
        public let state: WorkState
        public let since: Double
        /// When its server last said what it does.
        public let heard: Double

        public var id: String { "\(serverId)/\(threadId)" }
        public var link: URL { ThreadLink(serverId: serverId, threadId: threadId).url }

        /// It works or waits, but the server said so too long ago to be sure it still does.
        public func isStale(at now: Date) -> Bool {
            state.isActive && now.timeIntervalSince1970 - heard > AgentsWork.staleAfter
        }
    }

    public let items: [Item]
    public let working: Int
    public let waiting: Int

    /// `working` and `waiting` stand for the servers' own counts when known.
    public init(_ servers: [ServerWork], working: Int? = nil, waiting: Int? = nil) {
        self.working = working ?? servers.reduce(0) { $0 + $1.working }
        self.waiting = waiting ?? servers.reduce(0) { $0 + $1.waiting }
        var seen = Set<String>()
        items = servers
            .flatMap { server in
                server.items.map {
                    Item(
                        serverId: server.serverId, threadId: $0.threadId, title: $0.title, project: $0.project,
                        state: $0.state, since: $0.since, heard: server.at
                    )
                }
            }
            .sorted { ($0.state.rank, -$0.since) < ($1.state.rank, -$1.since) }
            .filter { seen.insert($0.threadId).inserted }
    }

    public var active: Int { working + waiting }

    /// "2 working", "1 needs you"; "No agents working" when none works or waits.
    public var summaryParts: [String] {
        guard active > 0 else { return ["No agents working"] }
        var parts: [String] = []
        if working > 0 { parts.append("\(working) working") }
        if waiting > 0 { parts.append(waiting == 1 ? "1 needs you" : "\(waiting) need you") }
        return parts
    }

    /// "2 working · 1 needs you".
    public var summary: String {
        summaryParts.joined(separator: " · ")
    }

    /// What matters most, in a few words: "1 needs you", else "2 working", else "Done".
    public var headline: String {
        guard active > 0 else { return "Done" }
        guard waiting == 0 else { return waiting == 1 ? "1 needs you" : "\(waiting) need you" }
        return "\(working) working"
    }
}

private extension WorkState {
    var rank: Int {
        switch self {
        case .waiting: 0
        case .working: 1
        default: 2
        }
    }
}

/// The link that opens a thread: `motile://thread/<server>/<thread>` as a message writes it,
/// `motile://thread/<thread>` for a thread of the message's own server, or
/// `motile://thread?server=…&thread=…` as the widgets and the notifications open it. A bot's,
/// `motile://bot/<server>/<bot>`, names the bot rather than its chat, and a group chat's,
/// `motile://group/<server>/<group>`, the group.
public struct ThreadLink: Equatable, Sendable {
    /// Empty when the link doesn't name it.
    public let serverId: String
    public let threadId: String
    /// The bot whose chat it opens, for a link to a bot.
    public let botId: String
    /// The group whose chat it opens, for a link to a group chat.
    public let groupId: String
    /// Its composer takes the keyboard, as a widget's box to write in asks.
    public let compose: Bool

    public init(serverId: String, threadId: String, botId: String = "", groupId: String = "", compose: Bool = false) {
        self.serverId = serverId
        self.threadId = threadId
        self.botId = botId
        self.groupId = groupId
        self.compose = compose
    }

    public init?(url: URL) {
        if url.scheme == "motile", url.host == "bot" || url.host == "group" {
            let path = url.path.split(separator: "/").map(String.init)
            guard path.count == 2 else { return nil }
            guard url.host == "group" else {
                self.init(serverId: path[0], threadId: "", botId: path[1])
                return
            }
            self.init(serverId: path[0], threadId: "", groupId: path[1])
            return
        }
        guard url.scheme == "motile", url.host == "thread" else { return nil }
        let query = URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems ?? []
        if let server = query.first(where: { $0.name == "server" })?.value, let thread = query.first(where: { $0.name == "thread" })?.value {
            self.init(serverId: server, threadId: thread, compose: query.contains { $0.name == "compose" && $0.value == "1" })
            return
        }
        let path = url.path.split(separator: "/").map(String.init)
        switch path.count {
        case 1: self.init(serverId: "", threadId: path[0])
        case 2: self.init(serverId: path[0], threadId: path[1])
        default: return nil
        }
    }

    public var url: URL {
        var components = URLComponents()
        components.scheme = "motile"
        components.host = "thread"
        components.queryItems = [URLQueryItem(name: "server", value: serverId), URLQueryItem(name: "thread", value: threadId)]
            + (compose ? [URLQueryItem(name: "compose", value: "1")] : [])
        return components.url!
    }
}
