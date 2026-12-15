import Foundation

/// A bot as the Bot widget shows it and opens its chat, from what the app last left.
public struct WidgetBot: Codable, Equatable, Sendable, Identifiable {
    public let serverId: String
    public let serverName: String
    public let botId: String
    /// The thread its chat is kept in, which a tap opens even before the app has heard of the bot.
    public let chatId: String
    public let name: String
    /// Its face's shape, "cloud", and colour, "blue".
    public let shape: String
    public let color: String

    public init(serverId: String, serverName: String, botId: String, chatId: String, name: String, shape: String, color: String) {
        self.serverId = serverId
        self.serverName = serverName
        self.botId = botId
        self.chatId = chatId
        self.name = name
        self.shape = shape
        self.color = color
    }

    /// Stays the same while the bot is renamed or given another face.
    public var id: String { "\(serverId)/\(botId)" }

    public var link: URL { ThreadLink(serverId: serverId, threadId: chatId).url }
}

/// The widgets' kinds, which the app reloads the timelines of.
public enum WidgetKind {
    public static let agents = "Agents"
    public static let bot = "Bot"
}
