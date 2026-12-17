import Foundation

/// A bot as the Bot widget shows it and opens its chat, from what the app or a push last told.
public struct WidgetBot: Codable, Equatable, Sendable, Identifiable {
    public enum State: String, Codable, Sendable {
        case idle, working, needsYou = "needs_you", resting
    }

    public let serverId: String
    public let serverName: String
    public let botId: String
    /// The thread its chat is kept in, which a tap opens even before the app has heard of the bot.
    public let chatId: String
    public let name: String
    /// Its face's shape, "cloud", and colour, "blue".
    public let shape: String
    public let color: String
    /// What it said last, or what it is for before it has said anything.
    public var preview: String
    public var lastAt: Double?
    public var state: State
    /// The routine that runs now.
    public var routine: String?

    public init(
        serverId: String, serverName: String, botId: String, chatId: String, name: String, shape: String, color: String,
        preview: String = "", lastAt: Double? = nil, state: State = .idle, routine: String? = nil
    ) {
        self.serverId = serverId
        self.serverName = serverName
        self.botId = botId
        self.chatId = chatId
        self.name = name
        self.shape = shape
        self.color = color
        self.preview = preview
        self.lastAt = lastAt
        self.state = state
        self.routine = routine
    }

    private enum CodingKeys: String, CodingKey {
        case serverId, serverName, botId, chatId, name, shape, color, preview, lastAt, state, routine
    }

    /// What an older app left reads as a bot that hasn't said anything.
    public init(from decoder: Decoder) throws {
        let values = try decoder.container(keyedBy: CodingKeys.self)
        self.init(
            serverId: try values.decode(String.self, forKey: .serverId), serverName: try values.decode(String.self, forKey: .serverName),
            botId: try values.decode(String.self, forKey: .botId), chatId: try values.decode(String.self, forKey: .chatId),
            name: try values.decode(String.self, forKey: .name), shape: try values.decode(String.self, forKey: .shape),
            color: try values.decode(String.self, forKey: .color), preview: try values.decodeIfPresent(String.self, forKey: .preview) ?? "",
            lastAt: try values.decodeIfPresent(Double.self, forKey: .lastAt),
            state: (try? values.decodeIfPresent(State.self, forKey: .state)) ?? .idle,
            routine: try values.decodeIfPresent(String.self, forKey: .routine)
        )
    }

    /// Stays the same while the bot is renamed or given another face.
    public var id: String { "\(serverId)/\(botId)" }

    public var link: URL { ThreadLink(serverId: serverId, threadId: chatId).url }

    /// Opens the chat with the keyboard in its composer.
    public var composeLink: URL { ThreadLink(serverId: serverId, threadId: chatId, compose: true).url }

    /// What the bot is up to, or when it last spoke.
    public func status(now: Date = .now, calendar: Calendar = .current) -> String {
        switch state {
        case .needsYou: "Needs you"
        case .working: routine.map { "Running \($0)" } ?? "Working"
        case .resting: "Resting"
        case .idle: lastAt.map { Self.saidAt(Date(timeIntervalSince1970: $0), now: now, calendar: calendar) } ?? serverName
        }
    }

    /// The bot as an alert of its chat leaves it: what it said, or that it waits for the user.
    public func hearing(_ alert: PushedAlert) -> WidgetBot {
        var bot = self
        switch alert.kind {
        case .replied, .routine:
            bot.preview = Self.latestText(alert.body)
            bot.lastAt = alert.at
            bot.state = state == .resting ? .resting : .idle
            bot.routine = nil
        case .approval, .question, .plan, .dialog:
            bot.state = .needsYou
        default:
            break
        }
        return bot
    }

    /// As much of a reply as the server sends of a bot's latest.
    private static let latestChars = 160

    /// The start of a reply on one line, as the server cuts a bot's latest.
    static func latestText(_ text: String) -> String {
        let line = text.split(whereSeparator: \.isWhitespace).joined(separator: " ")
        guard line.count > latestChars else { return line }
        return String(line.prefix(latestChars)).trimmingCharacters(in: .whitespaces) + "…"
    }

    /// "9:41 AM" today, then "Yesterday", the day of the week for six days, and then the date.
    static func saidAt(_ date: Date, now: Date, calendar: Calendar) -> String {
        let days = calendar.dateComponents([.day], from: calendar.startOfDay(for: date), to: calendar.startOfDay(for: now)).day ?? 0
        switch days {
        case ...0: return date.formatted(date: .omitted, time: .shortened)
        case 1: return "Yesterday"
        case 2..<7: return date.formatted(.dateTime.weekday(.wide))
        default: return date.formatted(.dateTime.month(.abbreviated).day())
        }
    }
}

/// The widgets' kinds, which the app reloads the timelines of.
public enum WidgetKind {
    public static let agents = "Agents"
    public static let bot = "Bot"
}
